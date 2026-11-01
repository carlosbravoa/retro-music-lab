//! Voice allocation across chip units. By default a song is not bound to the
//! hardware: when a chip runs out of voices another unit of it is spawned (up
//! to `max_units`) and drum hits ring out side by side. `accurate` keeps one
//! chip's limits: voices are stolen instead of added and a kit shares one
//! voice per kind, so drums cut each other as on the real thing.

use crate::core::{ChipCore, VoiceKind, VoiceState};
use crate::cores::new_core;
use crate::instrument::{ActiveNote, EnvState, InstrumentDef, NoteEffects, FRAME_HZ};
use std::collections::HashMap;

struct Unit {
    chip: String,
    core: Box<dyn ChipCore>,
    slots: Vec<Option<ActiveNote>>,
    /// Voice reserved as the second half of a 16-bit POKEY pair.
    partner_of: Vec<Option<usize>>,
    /// Consecutive macro ticks with no voice allocated. Past `IDLE_TICKS` the
    /// core is not rendered: every voice has been set silent, so running the
    /// cycle-exact emulation would only burn battery.
    idle_ticks: u32,
}

/// Ticks a unit stays rendered after its last voice ends: one for the silent
/// voice state to take effect, one more for the decimator to flush.
const IDLE_TICKS: u32 = 2;

pub struct Rack {
    sample_rate: u32,
    units: Vec<Unit>,
    defs: HashMap<u32, InstrumentDef>,
    pub max_units: usize,
    /// Hardware-accurate mode: kit hits of the same voice kind cut each other
    /// (same-tick hits resolved by `kit_priority`). Set `max_units` to 1 too.
    pub accurate: bool,
    frame_acc: f64,
    age: u64,
    silent: VoiceState,
    /// Scratch mix of all units, DC-blocked before adding to the output
    /// (narrow duties and poly noise sit off-centre on the real chips).
    mix: Vec<f32>,
    dc: [(f32, f32); 2],
}

impl Rack {
    pub fn new(sample_rate: u32) -> Self {
        Rack { sample_rate, units: Vec::new(), defs: HashMap::new(), max_units: 16, accurate: false, frame_acc: 0.0, age: 0, silent: VoiceState::default(), mix: Vec::new(), dc: [(0.0, 0.0); 2] }
    }

    /// Replace the instrument set. Units stay (and keep sounding notes).
    pub fn configure(&mut self, defs: Vec<InstrumentDef>) {
        self.defs = defs.into_iter().map(|d| (d.id, d)).collect();
        for u in &mut self.units {
            for d in self.defs.values().filter(|d| d.chip == u.chip) {
                for (k, v) in &d.chip_params {
                    u.core.set_param(usize::MAX, k, v);
                }
            }
        }
    }

    pub fn has_instrument(&self, id: u32) -> bool {
        self.defs.contains_key(&id)
    }

    pub fn unit_count(&self, chip: &str) -> usize {
        self.units.iter().filter(|u| u.chip == chip).count()
    }

    pub fn active_voices(&self, chip: &str) -> usize {
        self.units.iter().filter(|u| u.chip == chip).map(|u| u.slots.iter().filter(|s| s.is_some()).count()).sum()
    }

    fn spawn_unit(&mut self, chip: &str) -> Option<usize> {
        if self.unit_count(chip) >= self.max_units {
            return None;
        }
        let core = new_core(chip, self.sample_rate)?;
        let n = core.voices().len();
        let mut unit = Unit { chip: chip.to_string(), core, slots: (0..n).map(|_| None).collect(), partner_of: vec![None; n], idle_ticks: 0 };
        for d in self.defs.values().filter(|d| d.chip == chip) {
            for (k, v) in &d.chip_params {
                unit.core.set_param(usize::MAX, k, v);
            }
        }
        self.units.push(unit);
        Some(self.units.len() - 1)
    }

    fn voice_fits(kind: VoiceKind, want: VoiceKind) -> bool {
        kind == want
    }

    /// Find (unit, voice) for a new note, stealing or spawning as needed.
    fn allocate(&mut self, def: &InstrumentDef, kind: VoiceKind, paired: bool) -> Option<(usize, usize)> {
        let fits = |u: &Unit, v: usize| -> bool {
            Self::voice_fits(u.core.voices()[v], kind)
                && u.partner_of[v].is_none()
                && (!paired || (v.is_multiple_of(2) && v + 1 < u.slots.len() && u.slots[v + 1].is_none() && u.partner_of[v + 1].is_none()))
        };
        // 1. free voice in an existing unit
        for (ui, u) in self.units.iter().enumerate() {
            if u.chip != def.chip {
                continue;
            }
            for v in 0..u.slots.len() {
                if u.slots[v].is_none() && fits(u, v) {
                    return Some((ui, v));
                }
            }
        }
        // 2. spawn another unit (escape hatch)
        if let Some(ui) = self.spawn_unit(&def.chip) {
            let u = &self.units[ui];
            for v in 0..u.slots.len() {
                if fits(u, v) {
                    return Some((ui, v));
                }
            }
        }
        // 3. steal: released notes first, then the oldest
        let mut best: Option<(usize, usize, u64, bool)> = None;
        for (ui, u) in self.units.iter().enumerate() {
            if u.chip != def.chip {
                continue;
            }
            for v in 0..u.slots.len() {
                if !Self::voice_fits(u.core.voices()[v], kind) || u.partner_of[v].is_some() {
                    continue;
                }
                if let Some(n) = &u.slots[v] {
                    let key = (ui, v, n.age, !n.gate);
                    let better = match best {
                        None => true,
                        Some((_, _, age, released)) => (key.3, std::cmp::Reverse(n.age)) > (released, std::cmp::Reverse(age)),
                    };
                    if better {
                        best = Some(key);
                    }
                }
            }
        }
        best.map(|(ui, v, _, _)| (ui, v))
    }

    pub fn note_on(&mut self, inst: u32, key: u8, vel: u8, effects: &[(String, String)]) {
        let Some(def) = self.defs.get(&inst).cloned() else { return };
        // polyphony limit per instrument: retire its oldest note
        let active: usize = self.units.iter().map(|u| u.slots.iter().flatten().filter(|n| n.inst == inst).count()).sum();
        if active >= def.poly_limit(self.accurate) {
            let mut oldest: Option<(usize, usize, u64)> = None;
            for (ui, u) in self.units.iter().enumerate() {
                for (v, s) in u.slots.iter().enumerate() {
                    if let Some(n) = s {
                        if n.inst == inst && oldest.map(|o| n.age < o.2).unwrap_or(true) {
                            oldest = Some((ui, v, n.age));
                        }
                    }
                }
            }
            if let Some((ui, v, _)) = oldest {
                self.free(ui, v);
            }
        }
        if def.poly == 0 && !self.accurate && def.kit.is_none() {
            // Automatic polyphony: a note of this sound that is only ringing out
            // gives its voice to the new one, as a mono voice would. Held notes
            // keep theirs, so a chord still sounds; a melody does not leave a
            // trail of release tails that would each need another chip.
            let mut releasing: Option<(usize, usize, u64)> = None;
            for (ui, u) in self.units.iter().enumerate() {
                for (v, s) in u.slots.iter().enumerate() {
                    if let Some(n) = s {
                        if n.inst == inst && !n.gate && releasing.map(|o| n.age < o.2).unwrap_or(true) {
                            releasing = Some((ui, v, n.age));
                        }
                    }
                }
            }
            if let Some((ui, v, _)) = releasing {
                self.free(ui, v);
            }
        }
        let kit_sound = def.kit.as_ref().and_then(|k| k.sound(key)).cloned();
        if def.kit.is_some() && kit_sound.is_none() {
            return; // unmapped drum key
        }
        let kind = kit_sound.as_ref().map(|s| s.kind).unwrap_or(def.kind);
        let paired = def.chip == "atari" && def.voice_params.iter().any(|(k, v)| k == "pair" && v == "1");
        // Without accuracy a kit only chokes the open hat with a closed/pedal one.
        if def.kit.is_some() && !self.accurate && matches!(key, 42 | 44) {
            for ui in 0..self.units.len() {
                for vi in 0..self.units[ui].slots.len() {
                    if self.units[ui].slots[vi].as_ref().map(|n| n.inst == inst && n.key == 46).unwrap_or(false) {
                        self.free(ui, vi);
                    }
                }
            }
        }
        // Accurate: drum kits live on one channel per voice kind, so a new hit cuts
        // the previous one of the same kind instead of grabbing another voice.
        if def.kit.is_some() && self.accurate {
            let mut hit: Option<(usize, usize)> = None;
            for (ui, u) in self.units.iter().enumerate() {
                for (vi, s) in u.slots.iter().enumerate() {
                    if let Some(n) = s {
                        if n.inst == inst && n.kit_sound.as_ref().map(|k| k.kind) == Some(kind) {
                            hit = Some((ui, vi));
                        }
                    }
                }
            }
            if let Some((ui, vi)) = hit {
                // Two hits on the same tick (the earlier one has not rendered a frame
                // yet) collide instead of following each other: the one that matters
                // more wins, so a hat never silences the kick written under it.
                if let Some(prev) = self.units[ui].slots[vi].as_ref() {
                    if prev.fresh && kit_priority(prev.key, prev.vel) >= kit_priority(key, vel) {
                        return;
                    }
                }
                self.free(ui, vi);
            }
        }
        let Some((ui, v)) = self.allocate(&def, kind, paired) else { return };
        self.free(ui, v);
        let unit = &mut self.units[ui];
        for (k, val) in &def.voice_params {
            unit.core.set_param(v, k, val);
        }
        if let Some(s) = &kit_sound {
            for (k, val) in &s.params {
                unit.core.set_param(v, k, val);
            }
        }
        if paired {
            unit.partner_of[v + 1] = Some(v);
        }
        self.age += 1;
        let effects = NoteEffects::parse(&def.chip, kind, effects);
        let mut note = ActiveNote { inst, key, vel, gate: true, env: EnvState::new(), frame: 0, age: self.age, fresh: true, effects, kit_sound, state: VoiceState::default() };
        // push the first frame immediately so short notes are never missed
        let st = note.frame(&def);
        unit.core.set_voice(v, &st);
        unit.slots[v] = Some(note);
        unit.idle_ticks = 0;
    }

    pub fn note_off(&mut self, inst: u32, key: u8) {
        for u in &mut self.units {
            for s in u.slots.iter_mut().flatten() {
                if s.inst == inst && s.key == key && s.gate {
                    s.gate = false;
                    if s.kit_sound.is_some() {
                        // drums ring out fully
                        s.gate = true;
                    }
                }
            }
        }
    }

    fn free(&mut self, ui: usize, v: usize) {
        let unit = &mut self.units[ui];
        if unit.slots[v].is_some() {
            unit.core.set_voice(v, &self.silent);
            unit.slots[v] = None;
        }
        if let Some(p) = unit.partner_of.iter().position(|p| *p == Some(v)) {
            unit.partner_of[p] = None;
            unit.core.set_param(v, "pair", "0");
        }
    }

    pub fn all_notes_off(&mut self) {
        for ui in 0..self.units.len() {
            for v in 0..self.units[ui].slots.len() {
                self.free(ui, v);
            }
            self.units[ui].core.reset();
        }
    }

    /// Advance the 60 Hz macro clock: update every sounding voice.
    fn tick(&mut self) {
        let defs = &self.defs;
        for u in &mut self.units {
            if u.slots.iter().all(Option::is_none) {
                u.idle_ticks = u.idle_ticks.saturating_add(1);
            } else {
                u.idle_ticks = 0;
            }
            for v in 0..u.slots.len() {
                let mut done = false;
                if let Some(n) = u.slots[v].as_mut() {
                    if n.fresh {
                        // Its note-on state has not produced a sample yet: a tick
                        // right after the trigger would otherwise skip a one-frame
                        // sound (closed hat, stick) entirely.
                        n.fresh = false;
                        continue;
                    }
                    if let Some(def) = defs.get(&n.inst) {
                        let st = n.frame(def);
                        u.core.set_voice(v, &st);
                        done = n.finished();
                    } else {
                        done = true;
                    }
                }
                if done {
                    u.core.set_voice(v, &self.silent);
                    u.slots[v] = None;
                    if let Some(p) = u.partner_of.iter().position(|p| *p == Some(v)) {
                        u.partner_of[p] = None;
                        u.core.set_param(v, "pair", "0");
                    }
                }
            }
        }
    }

    pub fn render_add(&mut self, out: &mut [f32]) {
        if self.units.is_empty() {
            return;
        }
        let total = out.len() / 2;
        let spf = self.sample_rate as f64 / FRAME_HZ as f64;
        let mut done = 0usize;
        while done < total {
            if self.frame_acc <= 0.0 {
                self.tick();
                self.frame_acc += spf;
            }
            let n = (self.frame_acc.ceil() as usize).min(total - done).max(1);
            if self.mix.len() < n * 2 {
                self.mix.resize(n * 2, 0.0);
            }
            if self.units.iter().all(|u| u.idle_ticks > IDLE_TICKS) {
                // nothing sounds: skip the emulation (the DC blockers have
                // settled too, so there is nothing to add)
                done += n;
                self.frame_acc -= n as f64;
                continue;
            }
            let mix = &mut self.mix[..n * 2];
            mix.fill(0.0);
            for u in &mut self.units {
                if u.idle_ticks <= IDLE_TICKS {
                    u.core.render_add(mix);
                }
            }
            for (i, f) in mix.chunks_exact(2).enumerate() {
                for ch in 0..2 {
                    let (px, py) = self.dc[ch];
                    let y = f[ch] - px + 0.9995 * py;
                    self.dc[ch] = (f[ch], y);
                    out[(done + i) * 2 + ch] += y;
                }
            }
            done += n;
            self.frame_acc -= n as f64;
        }
    }
}

/// Rank of a drum hit when two land on the same tick: hats give way to
/// everything, cymbals to drums, then the louder hit, then the lower key.
fn kit_priority(key: u8, vel: u8) -> (u8, u8, std::cmp::Reverse<u8>) {
    let class = match key {
        42 | 44 | 46 => 0,
        49 | 51 | 52 | 53 | 55 | 57 | 59 => 1,
        _ => 2,
    };
    (class, vel, std::cmp::Reverse(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sounding_keys(r: &Rack) -> Vec<u8> {
        let mut k: Vec<u8> = r.units.iter().flat_map(|u| u.slots.iter().flatten().map(|n| n.key)).collect();
        k.sort();
        k
    }

    #[test]
    fn one_frame_drum_sounds_even_when_a_tick_follows_the_trigger() {
        let mut r = Rack::new(48000);
        r.configure(vec![def(2, &[("chip", "nes"), ("voice", "noise"), ("kit", "basic")])]);
        r.note_on(2, 42, 85, &[]); // closed hat: 40 ms decay, one frame of sound
        let mut buf = vec![0f32; 2 * 800]; // exactly one 60 Hz frame: tick runs first
        r.render_add(&mut buf);
        assert!(buf.iter().any(|x| x.abs() > 0.001), "closed hat rendered silence");
    }

    #[test]
    fn idle_units_are_not_emulated_until_the_next_note() {
        let mut r = Rack::new(48000);
        r.configure(vec![def(1, &[("chip", "nes"), ("voice", "pulse")])]);
        let frame = 2 * 800; // one 60 Hz macro frame
        r.note_on(1, 60, 100, &[]);
        let mut buf = vec![0f32; frame];
        r.render_add(&mut buf);
        assert!(buf.iter().any(|x| x.abs() > 0.001), "note rendered silence");
        r.all_notes_off();
        for _ in 0..IDLE_TICKS + 2 {
            buf.fill(0.0);
            r.render_add(&mut buf);
        }
        assert!(r.units.iter().all(|u| u.idle_ticks > IDLE_TICKS), "unit never went idle");
        buf.fill(0.0);
        r.render_add(&mut buf);
        assert!(buf.iter().all(|x| *x == 0.0), "idle unit still wrote samples");
        // a new note wakes it before the next tick
        r.note_on(1, 64, 100, &[]);
        assert_eq!(r.units[0].idle_ticks, 0);
        let mut small = vec![0f32; 2 * 64];
        r.render_add(&mut small);
        assert!(small.iter().any(|x| x.abs() > 0.001), "woken unit rendered silence");
    }

    #[test]
    fn free_mode_lets_drums_ring_together() {
        let mut r = Rack::new(48000);
        r.configure(vec![def(2, &[("chip", "nes"), ("voice", "noise"), ("kit", "basic")])]);
        r.note_on(2, 36, 118, &[]);
        r.note_on(2, 42, 85, &[]);
        r.note_on(2, 38, 112, &[]);
        assert_eq!(sounding_keys(&r), vec![36, 38, 42]); // three noise voices: three NES units
        assert_eq!(r.unit_count("nes"), 3);
        // the closed hat still chokes the open one
        r.all_notes_off();
        r.note_on(2, 46, 90, &[]);
        r.note_on(2, 42, 85, &[]);
        assert_eq!(sounding_keys(&r), vec![42]);
    }

    #[test]
    fn simultaneous_kit_hits_keep_the_kick() {
        let mut r = Rack::new(48000);
        r.accurate = true;
        r.max_units = 1;
        r.configure(vec![def(2, &[("chip", "nes"), ("voice", "noise"), ("kit", "basic")])]);
        // kick then hat on the same tick: the hat must not cut the kick
        r.note_on(2, 36, 118, &[]);
        r.note_on(2, 42, 85, &[]);
        assert_eq!(sounding_keys(&r), vec![36]);
        // hat first, kick second: the kick replaces the hat
        r.all_notes_off();
        r.note_on(2, 42, 85, &[]);
        r.note_on(2, 36, 95, &[]);
        assert_eq!(sounding_keys(&r), vec![36]);
        // after a frame has rendered, the next hit cuts the previous one as before
        let mut buf = vec![0f32; 2 * 2000];
        r.render_add(&mut buf);
        r.note_on(2, 42, 85, &[]);
        assert_eq!(sounding_keys(&r), vec![42]);
    }

    fn def(id: u32, params: &[(&str, &str)]) -> InstrumentDef {
        let p: Vec<(String, String)> = params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        InstrumentDef::from_params(id, "t", &p).unwrap()
    }

    #[test]
    fn allocates_and_escapes() {
        let mut r = Rack::new(48000);
        r.configure(vec![def(0, &[("chip", "nes"), ("voice", "pulse"), ("poly", "4")])]);
        r.note_on(0, 60, 100, &[]);
        r.note_on(0, 64, 100, &[]);
        assert_eq!(r.unit_count("nes"), 1);
        assert_eq!(r.active_voices("nes"), 2);
        r.note_on(0, 67, 100, &[]); // third pulse: NES only has two -> second unit
        assert_eq!(r.unit_count("nes"), 2);
        r.note_off(0, 60);
        let mut buf = vec![0f32; 2 * 48000];
        r.render_add(&mut buf); // 1 s: released note finishes
        assert!(r.active_voices("nes") <= 2);
        r.all_notes_off();
        assert_eq!(r.active_voices("nes"), 0);
    }

    #[test]
    fn unset_poly_takes_chords_unless_accurate() {
        let lead = || def(0, &[("chip", "nes"), ("voice", "pulse")]);
        let mut r = Rack::new(48000);
        r.configure(vec![lead()]);
        for k in [60, 64, 67] {
            r.note_on(0, k, 100, &[]);
        }
        assert_eq!(r.active_voices("nes"), 3, "chips are added as needed: the chord sounds");
        let mut r = Rack::new(48000);
        r.accurate = true;
        r.max_units = 1;
        r.configure(vec![lead()]);
        for k in [60, 64, 67] {
            r.note_on(0, k, 100, &[]);
        }
        assert_eq!(r.active_voices("nes"), 1, "hardware accurate: one note per channel instrument");
    }

    #[test]
    fn auto_poly_reuses_a_releasing_voice_but_keeps_held_ones() {
        let mut r = Rack::new(48000);
        r.configure(vec![def(0, &[("chip", "nes"), ("voice", "tri"), ("env", "lead")])]);
        // a melody: each note released before the next starts, tails overlap
        for k in [57u8, 60, 64, 67, 69, 72] {
            r.note_on(0, k, 100, &[]);
            r.note_off(0, k);
        }
        assert_eq!(r.unit_count("nes"), 1, "release tails do not spawn chips");
        assert_eq!(r.active_voices("nes"), 1);
        // a held chord still takes a voice per note (one triangle per chip)
        for k in [57u8, 60, 64] {
            r.note_on(0, k, 100, &[]);
        }
        assert_eq!(r.active_voices("nes"), 3);
        assert_eq!(r.unit_count("nes"), 3);
    }

    #[test]
    fn polyphony_limit_steals() {
        let mut r = Rack::new(48000);
        r.configure(vec![def(1, &[("chip", "gameboy"), ("voice", "pulse"), ("poly", "1")])]);
        r.note_on(1, 60, 100, &[]);
        r.note_on(1, 62, 100, &[]);
        assert_eq!(r.active_voices("gameboy"), 1);
        assert_eq!(r.unit_count("gameboy"), 1);
    }
}
