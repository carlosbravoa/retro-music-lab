//! Voice allocation across chip units. By default a song is not bound to the
//! hardware: when a chip runs out of voices another unit of it is spawned (up
//! to `max_units`) and drum hits ring out side by side. `accurate` keeps one
//! chip's limits: voices are stolen instead of added and a kit shares one
//! voice per kind, so drums cut each other as on the real thing.

use crate::core::{ChipCore, VoiceKind, VoiceState};
use crate::cores::new_core;
use crate::instrument::{ActiveNote, EnvState, InstrumentDef, NoteEffects, FRAME_HZ};
use std::collections::HashMap;
use std::sync::Arc;

struct Unit {
    chip: &'static str,
    core: Box<dyn ChipCore>,
    slots: Vec<Option<ActiveNote>>,
    /// Voice reserved as the second half of a 16-bit POKEY pair.
    partner_of: Vec<Option<usize>>,
    /// Consecutive macro ticks with no voice allocated. Past `IDLE_TICKS` the
    /// core is not rendered: every voice has been set silent, so running the
    /// cycle-exact emulation would only burn battery.
    idle_ticks: u32,
    /// The panned track this unit plays alone (None: shared by the centred
    /// tracks and mixed as it comes). See [`Rack::set_track_pan`].
    owner: Option<u16>,
    /// Left and right gains an owned unit's mix got at the end of the last
    /// rendered chunk (each chunk ramps from here to the owner's pan).
    gain: [f32; 2],
}

/// Ticks a unit stays rendered after its last voice ends: one for the silent
/// voice state to take effect, one more for the decimator to flush.
const IDLE_TICKS: u32 = 2;

/// The instrument set the rack plays, by id. Built on the main thread (in
/// the engine's `Playable`) and swapped in whole.
pub type DefMap = HashMap<u32, Arc<InstrumentDef>>;

/// Chips the rack can spawn, by canonical name.
const POOL_CHIPS: [&str; 5] = ["nes", "gameboy", "c64", "atari", "sampler"];

/// Units of each chip the rack may run at once (the escape hatch's cap).
pub const MAX_UNITS: usize = 16;

pub struct Rack {
    sample_rate: u32,
    units: Vec<Unit>,
    /// Spare units, built with the rack (on the main thread) so that adding a
    /// chip while playing only moves one out of here: the audio thread never
    /// builds a core.
    pool: Vec<Unit>,
    /// Shared so a note-on takes a reference count, not a copy, and a song
    /// swap is a pointer swap.
    defs: Arc<DefMap>,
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
    /// Peak limiter on the mix (after the DC blockers): several units summed
    /// can pass full scale, which the sequencer would hard-clip. On by default;
    /// off only to compare in tests.
    pub limit: bool,
    /// Limiter envelope: the recent absolute peak, instant attack, ~200 ms
    /// release. The gain is 1 / env while env is above 1.0, else exactly 1.
    env: f32,
    /// Per-sample release factor of `env`.
    env_release: f32,
    /// Live controllers per track (index = track, up to [`LIVE_TRACKS`]).
    live: Vec<LiveCtl>,
    /// Pitch bend range in semitones (a full bend moves this far).
    pub bend_range: f32,
    /// Speaker pan per track (index = track, up to [`LIVE_TRACKS`]), -1..1;
    /// None: the track is centred and shares units. A panned track's notes
    /// get units of their own, mixed with an equal-power law.
    pans: Vec<Option<f32>>,
    /// Scratch for one owned unit's chunk before it is panned into `mix`.
    scratch: Vec<f32>,
    /// Reverb and chorus send per track (index = track, up to
    /// [`LIVE_TRACKS`]), 0..1. A track with a send gets units of its own
    /// (as a panned one does) so its signal can be sent; with `accurate`
    /// the whole chip mix is sent by the largest send instead.
    sends: Vec<[f32; 2]>,
    /// The largest send of any track (the `accurate` mix's send).
    max_send: [f32; 2],
    /// Scratch send buses for one 60 Hz frame: reverb and chorus, stereo
    /// interleaved, before the DC blockers and the limiter's gain.
    send_mix: [Vec<f32>; 2],
    send_dc: [[(f32, f32); 2]; 2],
}

/// Tracks the rack keeps live controller state for; notes of later tracks
/// ignore the controllers.
pub const LIVE_TRACKS: usize = 256;

/// Vibrato the mod wheel adds at full depth: semitones and rate.
pub const MOD_DEPTH_SEMIS: f32 = 0.5;
pub const MOD_RATE_HZ: f32 = 5.5;

/// What a MIDI controller is doing to one track's chip voices right now.
/// Not saved: a performance, like a held key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveCtl {
    /// Pitch bend, -1..1 of `bend_range`.
    pub bend: f32,
    /// Mod wheel 0..1: added vibrato depth.
    pub modulation: f32,
    /// CC 7, as a gain (1.0 = as written).
    pub volume: f32,
    /// CC 11, as a gain (1.0 = full).
    pub expression: f32,
}

impl Default for LiveCtl {
    fn default() -> Self {
        LiveCtl { bend: 0.0, modulation: 0.0, volume: 1.0, expression: 1.0 }
    }
}

impl LiveCtl {
    /// `st` (an instrument frame) with the controllers applied: bend and mod
    /// as a frequency multiplier, volume and expression as a gain. Kit hits
    /// keep their pitch. `frame` is the note's age in 60 Hz frames.
    pub fn apply(&self, st: &VoiceState, bend_range: f32, frame: u32, kit: bool) -> VoiceState {
        let mut out = *st;
        if !kit {
            let mut semis = self.bend * bend_range;
            if self.modulation > 0.0 {
                let t = frame as f32 / FRAME_HZ;
                semis += self.modulation * MOD_DEPTH_SEMIS * (std::f32::consts::TAU * MOD_RATE_HZ * t).sin();
            }
            if semis != 0.0 {
                out.freq_hz *= (semis / 12.0).exp2();
            }
        }
        out.volume = (out.volume * self.volume * self.expression).clamp(0.0, 1.0);
        out
    }

    fn is_neutral(&self) -> bool {
        *self == LiveCtl::default()
    }
}

/// What one hardware channel of one chip unit is doing (the channel view).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceInfo {
    /// Chip id, as in `presets::CHIPS`.
    pub chip: &'static str,
    /// Index of the unit among the units of this chip (0 = the first chip).
    pub unit: u8,
    /// Channel index in hardware order.
    pub voice: u8,
    pub kind: VoiceKind,
    /// The note on it, if any.
    pub note: Option<VoiceNote>,
}

/// The note a channel is playing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceNote {
    /// Instrument (sound) id of the song.
    pub inst: u32,
    pub key: u8,
    pub vel: u8,
    /// Key still held (false while the release rings out).
    pub gate: bool,
    /// Current level, 0..=15.
    pub volume: u8,
    /// The song track that played it (`u16::MAX`: none, e.g. an audition).
    pub track: u16,
}

/// Limiter release time constant in seconds.
const LIMIT_RELEASE_S: f32 = 0.2;

impl Rack {
    pub fn new(sample_rate: u32) -> Self {
        let pool: Vec<Unit> = POOL_CHIPS.iter().flat_map(|c| (0..MAX_UNITS).filter_map(move |_| Unit::new(c, sample_rate))).collect();
        let spf = (sample_rate as f64 / FRAME_HZ as f64).ceil() as usize + 1;
        Rack { sample_rate, units: Vec::with_capacity(pool.len()), pool, defs: Arc::new(HashMap::new()), max_units: 16, accurate: false, frame_acc: 0.0, age: 0, silent: VoiceState::default(), mix: vec![0.0; spf * 2], dc: [(0.0, 0.0); 2], limit: true, env: 0.0, env_release: (-1.0 / (LIMIT_RELEASE_S * sample_rate.max(1) as f32)).exp(), live: vec![LiveCtl::default(); LIVE_TRACKS], bend_range: 2.0, pans: vec![None; LIVE_TRACKS], scratch: vec![0.0; spf * 2], sends: vec![[0.0; 2]; LIVE_TRACKS], max_send: [0.0; 2], send_mix: [vec![0.0; spf * 2], vec![0.0; spf * 2]], send_dc: [[(0.0, 0.0); 2]; 2] }
    }

    /// Replace the instrument set. Units stay (and keep sounding notes).
    /// Builds the map: for offline use; the engine swaps in a prebuilt one
    /// with [`Rack::set_defs`].
    pub fn configure(&mut self, defs: Vec<InstrumentDef>) {
        self.set_defs(Arc::new(def_map(defs)));
    }

    /// Swap in an instrument set built elsewhere and return the old one.
    /// Allocation-free: the caller keeps the old map alive (the engine's
    /// previous `Playable` holds it) so it is not freed here either.
    pub fn set_defs(&mut self, defs: Arc<DefMap>) -> Arc<DefMap> {
        let old = std::mem::replace(&mut self.defs, defs);
        for u in &mut self.units {
            for d in self.defs.values().filter(|d| d.chip == u.chip) {
                for (k, v) in &d.chip_params {
                    u.core.set_param(usize::MAX, k, v);
                }
            }
        }
        old
    }

    /// Fill `out` with one entry per channel of every unit, units in the
    /// order they were spawned. Never grows the buffer: channels past its
    /// capacity are left out (reserve [`Rack::max_channels`] on the main
    /// thread), so the audio thread can call it.
    pub fn snapshot_into(&self, out: &mut Vec<VoiceInfo>) {
        out.clear();
        for (ui, u) in self.units.iter().enumerate() {
            let chip = u.chip;
            let unit = self.units[..ui].iter().filter(|o| o.chip == u.chip).count() as u8;
            for (v, slot) in u.slots.iter().enumerate() {
                let note = slot.as_ref().map(|n| VoiceNote { inst: n.inst, key: n.key, vel: n.vel, gate: n.gate, volume: (n.state.volume.clamp(0.0, 1.0) * 15.0).round() as u8, track: n.track });
                if out.len() == out.capacity() {
                    return;
                }
                out.push(VoiceInfo { chip, unit, voice: v as u8, kind: u.core.voices()[v], note });
            }
        }
    }

    /// Channels of every unit the rack could ever run (the capacity
    /// [`Rack::snapshot_into`] needs to never leave one out).
    pub fn max_channels(&self) -> usize {
        self.units.iter().chain(self.pool.iter()).map(|u| u.slots.len()).sum()
    }

    /// Gain the limiter applies right now (1.0 when the mix is below full scale).
    pub fn limiter_gain(&self) -> f32 {
        if self.env > 1.0 { 1.0 / self.env } else { 1.0 }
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

    /// The core of unit `unit` (0 = the first) of `chip`, spawning units up
    /// to it if needed (offline use: the NSF export reads the NES registers).
    pub fn core_mut(&mut self, chip: &str, unit: usize) -> Option<&mut dyn ChipCore> {
        while self.unit_count(chip) <= unit {
            self.spawn_unit(chip)?;
        }
        let ui = self.units.iter().enumerate().filter(|(_, u)| u.chip == chip).nth(unit)?.0;
        Some(self.units[ui].core.as_mut())
    }

    /// Add a unit of `chip`, taken from the pool (no allocation).
    fn spawn_unit(&mut self, chip: &str) -> Option<usize> {
        self.spawn_unit_for(chip, None)
    }

    /// Add a unit of `chip` owned by `owner` (see [`Unit::owner`]).
    fn spawn_unit_for(&mut self, chip: &str, owner: Option<u16>) -> Option<usize> {
        // a sampler is not hardware: it may always grow to 16 units
        let max = if chip == "sampler" { self.max_units.max(MAX_UNITS) } else { self.max_units };
        if self.unit_count(chip) >= max {
            return None;
        }
        let i = self.pool.iter().position(|u| u.chip == chip)?;
        let mut unit = self.pool.swap_remove(i);
        for d in self.defs.values().filter(|d| d.chip == chip) {
            for (k, v) in &d.chip_params {
                unit.core.set_param(usize::MAX, k, v);
            }
        }
        if self.units.len() == self.units.capacity() {
            return None; // cannot happen: capacity is the whole pool
        }
        unit.owner = owner;
        unit.gain = Self::unit_gain(&self.pans, self.accurate, owner);
        self.units.push(unit);
        Some(self.units.len() - 1)
    }

    fn voice_fits(kind: VoiceKind, want: VoiceKind) -> bool {
        kind == want
    }

    /// Find (unit, voice) for a new note, stealing or spawning as needed.
    /// `owner`: the panned track the note belongs to (None: a centred one);
    /// only units with the same owner are used, an empty unit of another
    /// owner is taken over before a new one is spawned.
    fn allocate(&mut self, def: &InstrumentDef, kind: VoiceKind, paired: bool, owner: Option<u16>) -> Option<(usize, usize)> {
        let fits = |u: &Unit, v: usize| -> bool {
            Self::voice_fits(u.core.voices()[v], kind)
                && u.partner_of[v].is_none()
                && (!paired || (v.is_multiple_of(2) && v + 1 < u.slots.len() && u.slots[v + 1].is_none() && u.partner_of[v + 1].is_none()))
        };
        // 1. free voice in an existing unit
        for (ui, u) in self.units.iter().enumerate() {
            if u.chip != def.chip || u.owner != owner {
                continue;
            }
            for v in 0..u.slots.len() {
                if u.slots[v].is_none() && fits(u, v) {
                    return Some((ui, v));
                }
            }
        }
        // 1b. a silent unit another track owned (only when some track is
        // panned: with every track centred all units are shared)
        let silent = self.units.iter().position(|u| u.chip == def.chip && u.owner != owner && u.slots.iter().all(Option::is_none));
        if let Some(ui) = silent {
            let gain = Self::unit_gain(&self.pans, self.accurate, owner);
            let u = &mut self.units[ui];
            u.owner = owner;
            u.gain = gain;
            for v in 0..u.slots.len() {
                if fits(u, v) {
                    return Some((ui, v));
                }
            }
        }
        // 2. spawn another unit (escape hatch)
        if let Some(ui) = self.spawn_unit_for(&def.chip, owner) {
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
            if u.chip != def.chip || u.owner != owner {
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
        self.note_on_track(u16::MAX, inst, key, vel, effects)
    }

    /// The live controllers of `track` (default values for an unknown one).
    pub fn live(&self, track: u16) -> LiveCtl {
        self.live.get(track as usize).copied().unwrap_or_default()
    }

    /// Change `track`'s live controllers and re-push its sounding voices at
    /// once (a bend is heard before the next 60 Hz frame). Allocation-free.
    pub fn set_live(&mut self, track: u16, f: impl FnOnce(&mut LiveCtl)) {
        let Some(slot) = self.live.get_mut(track as usize) else { return };
        f(slot);
        let (ctl, range) = (*slot, self.bend_range);
        for u in &mut self.units {
            for (v, s) in u.slots.iter().enumerate() {
                if let Some(n) = s.as_ref().filter(|n| n.track == track) {
                    u.core.set_voice(v, &ctl.apply(&n.state, range, n.frame, n.kit));
                }
            }
        }
    }

    /// Every track's controllers back to rest (bend centred, no mod, full volume).
    pub fn reset_live(&mut self) {
        if self.live.iter().all(LiveCtl::is_neutral) {
            return;
        }
        for t in 0..self.live.len() {
            if !self.live[t].is_neutral() {
                self.set_live(t as u16, |c| *c = LiveCtl::default());
            }
        }
    }

    /// Pan `track`'s chip notes on the speakers: Some(-1..1) gives the
    /// track units of its own (never shared with another track) whose mix
    /// is panned with an equal-power law; None (the default) shares units
    /// and leaves them centred, exactly as without pan. Ignored when
    /// `accurate` (one real chip has one mono mix). Allocation-free.
    pub fn set_track_pan(&mut self, track: u16, pan: Option<f32>) {
        if let Some(p) = self.pans.get_mut(track as usize) {
            *p = pan.map(|v| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 });
        }
    }

    /// The pan [`Rack::set_track_pan`] gave `track`.
    pub fn track_pan(&self, track: u16) -> Option<f32> {
        self.pans.get(track as usize).copied().flatten()
    }

    /// Every track centred and sharing units again (a song swap).
    pub fn clear_track_pans(&mut self) {
        self.pans.fill(None);
    }

    /// The reverb and chorus send of `track`, 0..1 each ([0, 0]: none, the
    /// default). A track with a send plays on units of its own.
    pub fn set_track_sends(&mut self, track: u16, sends: [f32; 2]) {
        if let Some(s) = self.sends.get_mut(track as usize) {
            *s = sends.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 });
        }
        self.max_send = self.sends.iter().fold([0.0f32; 2], |m, s| [m[0].max(s[0]), m[1].max(s[1])]);
    }

    /// The sends [`Rack::set_track_sends`] gave `track`.
    pub fn track_sends(&self, track: u16) -> [f32; 2] {
        self.sends.get(track as usize).copied().unwrap_or([0.0; 2])
    }

    /// No track sends (a song swap).
    pub fn clear_track_sends(&mut self) {
        self.sends.fill([0.0; 2]);
        self.max_send = [0.0; 2];
    }

    /// The unit owner a note of `track` needs: the track when it is
    /// panned or sends to the reverb or chorus.
    fn owner_for(&self, track: u16) -> Option<u16> {
        let sends = self.track_sends(track);
        (!self.accurate && (self.track_pan(track).is_some() || sends[0] > 0.0 || sends[1] > 0.0)).then_some(track)
    }

    /// Each sounding chip note's level as `f(track, level)`: its channel's
    /// volume (0..1) times the chip's output at full volume, an estimate of
    /// what the track adds to the mix (the meters). Allocation-free.
    pub fn for_each_note_level(&self, mut f: impl FnMut(u16, f32)) {
        for u in &self.units {
            let amp = chip_level(u.chip) * u.gain[0].max(u.gain[1]);
            for n in u.slots.iter().flatten() {
                f(n.track, n.state.volume.clamp(0.0, 1.0) * amp);
            }
        }
    }

    /// Target left/right gains of a unit owned by `owner`.
    fn unit_gain(pans: &[Option<f32>], accurate: bool, owner: Option<u16>) -> [f32; 2] {
        match owner.and_then(|t| pans.get(t as usize).copied().flatten()) {
            Some(p) if !accurate => pan_gains(p),
            _ => [1.0, 1.0],
        }
    }

    /// A note-on from song track `track` (`u16::MAX`: none), so the track's
    /// live controllers apply to it.
    pub fn note_on_track(&mut self, track: u16, inst: u32, key: u8, vel: u8, effects: &[(String, String)]) {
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
        let kit_sound = def.kit.as_ref().and_then(|k| k.sound(key));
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
        if def.kit.is_some() && self.accurate && def.chip != "sampler" {
            let mut hit: Option<(usize, usize)> = None;
            for (ui, u) in self.units.iter().enumerate() {
                for (vi, s) in u.slots.iter().enumerate() {
                    if let Some(n) = s {
                        if n.inst == inst && n.kit_sound(&def).map(|k| k.kind) == Some(kind) {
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
        let owner = self.owner_for(track);
        let Some((ui, v)) = self.allocate(&def, kind, paired, owner) else { return };
        self.free(ui, v);
        let unit = &mut self.units[ui];
        for (k, val) in &def.voice_params {
            unit.core.set_param(v, k, val);
        }
        if let Some(s) = kit_sound {
            for (k, val) in &s.params {
                unit.core.set_param(v, k, val);
            }
        }
        if matches!(kind, VoiceKind::Sample | VoiceKind::Dpcm) {
            unit.core.set_sample(v, def.sample_for(key));
        }
        if paired {
            unit.partner_of[v + 1] = Some(v);
        }
        self.age += 1;
        let effects = NoteEffects::parse(&def.chip, kind, effects);
        let mut note = ActiveNote { inst, key, vel, gate: true, env: EnvState::new(), frame: 0, age: self.age, fresh: true, effects, kit: kit_sound.is_some(), state: VoiceState::default(), track };
        // push the first frame immediately so short notes are never missed
        let st = note.frame(&def);
        let ctl = self.live.get(track as usize).copied().unwrap_or_default();
        unit.core.set_voice(v, &ctl.apply(&st, self.bend_range, 0, note.kit));
        unit.slots[v] = Some(note);
        unit.idle_ticks = 0;
    }

    pub fn note_off(&mut self, inst: u32, key: u8) {
        for u in &mut self.units {
            for s in u.slots.iter_mut().flatten() {
                if s.inst == inst && s.key == key && s.gate {
                    s.gate = false;
                    if s.kit {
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
        let (live, range) = (&self.live, self.bend_range);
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
                        let frame = n.frame;
                        let st = n.frame(def);
                        let ctl = live.get(n.track as usize).copied().unwrap_or_default();
                        u.core.set_voice(v, &ctl.apply(&st, range, frame, n.kit));
                        // a sample that has played to its end frees the voice too
                        done = n.finished() || u.core.voice_done(v);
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
        self.render(out, None);
    }

    /// [`Rack::render_add`], also adding the tracks' reverb and chorus
    /// sends into the interleaved stereo buses `reverb` and `chorus` (the
    /// length of `out`). The dry mix is the one `render_add` gives.
    pub fn render_add_sends(&mut self, out: &mut [f32], reverb: &mut [f32], chorus: &mut [f32]) {
        self.render(out, Some((reverb, chorus)));
    }

    fn render(&mut self, out: &mut [f32], mut sends: Option<(&mut [f32], &mut [f32])>) {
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
            // the mix holds one 60 Hz frame (sized in `new`); never grow it here
            let n = n.min(self.mix.len() / 2);
            if self.units.iter().all(|u| u.idle_ticks > IDLE_TICKS) {
                // nothing sounds: skip the emulation (the DC blockers have
                // settled too, so there is nothing to add); the limiter
                // still recovers as if it had been fed silence
                self.env *= self.env_release.powi(n as i32);
                done += n;
                self.frame_acc -= n as f64;
                continue;
            }
            let mix = &mut self.mix[..n * 2];
            mix.fill(0.0);
            let scratch = &mut self.scratch[..n * 2];
            let wants_sends = sends.is_some();
            let send_mix = &mut self.send_mix;
            if wants_sends {
                for b in send_mix.iter_mut() {
                    b[..n * 2].fill(0.0);
                }
            }
            for u in &mut self.units {
                if u.idle_ticks > IDLE_TICKS {
                    continue;
                }
                if u.owner.is_none() {
                    u.core.render_add(mix);
                    continue;
                }
                // a panned track's own unit: its mix ramps from the last
                // chunk's gains to the track's pan now
                scratch.fill(0.0);
                u.core.render_add(scratch);
                let to = Self::unit_gain(&self.pans, self.accurate, u.owner);
                let from = u.gain;
                let step = 1.0 / n as f32;
                for (i, (m, s)) in mix.chunks_exact_mut(2).zip(scratch.chunks_exact(2)).enumerate() {
                    let t = (i + 1) as f32 * step;
                    m[0] += s[0] * (from[0] + (to[0] - from[0]) * t);
                    m[1] += s[1] * (from[1] + (to[1] - from[1]) * t);
                }
                // the track's sends, after its pan (post-fader: the
                // volume is in the notes' velocities)
                let send = u.owner.and_then(|t| self.sends.get(t as usize)).copied().unwrap_or([0.0; 2]);
                if wants_sends && !self.accurate {
                    for (bus, level) in send_mix.iter_mut().zip(send) {
                        if level <= 0.0 {
                            continue;
                        }
                        for (i, (b, s)) in bus[..n * 2].chunks_exact_mut(2).zip(scratch.chunks_exact(2)).enumerate() {
                            let t = (i + 1) as f32 * step;
                            b[0] += s[0] * (from[0] + (to[0] - from[0]) * t) * level;
                            b[1] += s[1] * (from[1] + (to[1] - from[1]) * t) * level;
                        }
                    }
                }
                u.gain = to;
            }
            for (i, f) in mix.chunks_exact(2).enumerate() {
                let mut y = [0.0f32; 2];
                for ch in 0..2 {
                    let (px, py) = self.dc[ch];
                    y[ch] = f[ch] - px + 0.9995 * py;
                    self.dc[ch] = (f[ch], y[ch]);
                }
                let mut g = 1.0;
                if self.limit {
                    // instant attack (the gain is right for this very sample, so
                    // nothing passes 1.0), exponential release; below full scale
                    // the samples pass untouched
                    let peak = y[0].abs().max(y[1].abs());
                    self.env = if peak > self.env { peak } else { self.env * self.env_release };
                    if self.env > 1.0 {
                        g = 1.0 / self.env;
                        y[0] *= g;
                        y[1] *= g;
                    }
                }
                out[(done + i) * 2] += y[0];
                out[(done + i) * 2 + 1] += y[1];
                if let Some((rev, cho)) = sends.as_mut() {
                    for (k, bus) in [&mut **rev, &mut **cho].into_iter().enumerate() {
                        for ch in 0..2 {
                            // strict: the one mono chip mix, by the largest send
                            let x = if self.accurate { y[ch] * self.max_send[k] } else { self.send_mix[k][i * 2 + ch] * g };
                            let (px, py) = self.send_dc[k][ch];
                            let v = x - px + 0.9995 * py;
                            self.send_dc[k][ch] = (x, if v.abs() < 1e-20 { 0.0 } else { v });
                            bus[(done + i) * 2 + ch] += if self.accurate { x } else { v };
                        }
                    }
                }
            }
            done += n;
            self.frame_acc -= n as f64;
        }
    }
}

impl Unit {
    /// A fresh unit of `chip` (main thread: builds the core).
    fn new(chip: &'static str, sample_rate: u32) -> Option<Unit> {
        let core = new_core(chip, sample_rate)?;
        let n = core.voices().len();
        Some(Unit { chip, core, slots: (0..n).map(|_| None).collect(), partner_of: vec![None; n], idle_ticks: 0, owner: None, gain: [1.0, 1.0] })
    }
}

/// Left and right gains for pan `p` (-1..1) with an equal-power law,
/// relative to the centre: centre is exactly 1 on both sides (a centred
/// track sounds as unpanned), hard left is sqrt 2 on the left and 0 on the
/// right (the same power).
pub fn pan_gains(p: f32) -> [f32; 2] {
    if p == 0.0 {
        return [1.0, 1.0];
    }
    let a = (p.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    [a.cos() * std::f32::consts::SQRT_2, a.sin() * std::f32::consts::SQRT_2]
}

/// A chip channel's output peak at full volume, roughly (the mix before
/// the engine's output gain), for the level estimate of
/// [`Rack::for_each_note_level`]. Measured with one note per chip.
pub fn chip_level(chip: &str) -> f32 {
    match chip {
        "nes" => 0.2,
        "gameboy" => 0.26,
        "c64" => 0.17,
        "atari" => 0.26,
        _ => 0.5,
    }
}

/// The instrument map for [`Rack::set_defs`], built on the main thread.
pub fn def_map(defs: Vec<InstrumentDef>) -> DefMap {
    defs.into_iter().map(|d| (d.id, Arc::new(d))).collect()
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
    fn a_track_with_a_send_gets_units_of_its_own_and_only_it_reaches_the_bus() {
        let mut r = Rack::new(48000);
        r.configure(vec![def(0, &[("chip", "nes"), ("voice", "pulse")])]);
        r.set_track_sends(1, [0.5, 0.0]);
        r.note_on_track(0, 0, 60, 100, &[]);
        r.note_on_track(1, 0, 64, 100, &[]);
        assert_eq!(r.unit_count("nes"), 2, "the sending track plays on a unit of its own");
        let (mut out, mut rev, mut cho) = (vec![0f32; 1600], vec![0f32; 1600], vec![0f32; 1600]);
        r.render_add_sends(&mut out, &mut rev, &mut cho);
        assert!(rev.iter().any(|x| x.abs() > 1e-3), "the reverb bus gets track 1");
        assert!(cho.iter().all(|x| *x == 0.0), "no chorus send");
        // without sends on the bus path: nothing reaches it
        let mut r = Rack::new(48000);
        r.configure(vec![def(0, &[("chip", "nes"), ("voice", "pulse")])]);
        r.note_on_track(0, 0, 60, 100, &[]);
        rev.fill(0.0);
        r.render_add_sends(&mut out, &mut rev, &mut cho);
        assert!(rev.iter().all(|x| x.abs() < 1e-6));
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
    fn a_panned_track_gets_units_of_its_own() {
        let mut r = Rack::new(48000);
        r.configure(vec![def(0, &[("chip", "nes"), ("voice", "pulse")])]);
        r.set_track_pan(1, Some(-1.0));
        r.note_on_track(0, 0, 60, 100, &[]);
        r.note_on_track(1, 0, 64, 100, &[]); // a free pulse on unit 0, but track 1 is panned
        assert_eq!(r.unit_count("nes"), 2);
        assert_eq!((r.units[0].owner, r.units[1].owner), (None, Some(1)));
        r.note_on_track(1, 0, 67, 100, &[]); // its own unit's second pulse
        r.note_on_track(0, 0, 72, 100, &[]);
        assert_eq!(r.unit_count("nes"), 2);
        assert_eq!(r.units[1].slots.iter().flatten().map(|n| n.track).collect::<Vec<_>>(), vec![1, 1]);
        // hard left: the right channel of the panned unit is silent
        r.all_notes_off();
        r.note_on_track(1, 0, 60, 100, &[]);
        let y = render(&mut r, 4800);
        let (l, rt) = y.chunks_exact(2).skip(800).fold((0f32, 0f32), |(a, b), f| (a.max(f[0].abs()), b.max(f[1].abs())));
        assert!(l > 0.05 && rt < 1e-4, "left {l} right {rt}");
        // a silent unit of another track is taken over before a new one is spawned
        r.set_track_pan(1, None);
        r.all_notes_off();
        r.set_track_pan(2, Some(0.5));
        r.note_on_track(2, 0, 60, 100, &[]);
        assert_eq!(r.unit_count("nes"), 2);
        // strict: one chip, no owners
        r.accurate = true;
        assert_eq!(r.owner_for(2), None);
    }

    #[test]
    fn pan_gains_are_equal_power_and_unity_at_centre() {
        assert_eq!(pan_gains(0.0), [1.0, 1.0]);
        for p in [-1.0f32, -0.4, 0.3, 1.0] {
            let [l, r] = pan_gains(p);
            assert!((l * l + r * r - 2.0).abs() < 1e-5, "{p}: {l} {r}");
        }
        assert!(pan_gains(-1.0)[1].abs() < 1e-6 && pan_gains(1.0)[0].abs() < 1e-6);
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

    fn render(r: &mut Rack, frames: usize) -> Vec<f32> {
        let mut buf = vec![0f32; frames * 2];
        // in 256-frame blocks like the audio callback
        for chunk in buf.chunks_mut(512) {
            r.render_add(chunk);
        }
        buf
    }

    #[test]
    fn limiter_leaves_a_mix_below_full_scale_untouched() {
        let mut out = Vec::new();
        for limit in [true, false] {
            let mut r = Rack::new(48000);
            r.limit = limit;
            r.configure(vec![def(1, &[("chip", "nes"), ("voice", "pulse"), ("duty", "50")])]);
            r.note_on(1, 60, 127, &[]);
            let a = render(&mut r, 24000);
            r.note_off(1, 60);
            let b = render(&mut r, 24000);
            out.push([a, b].concat());
        }
        assert!(out[0].iter().any(|x| x.abs() > 0.05), "the note sounds");
        assert!(out[0].iter().all(|x| x.abs() < 1.0));
        assert_eq!(out[0], out[1], "bit-identical with and without the limiter");
    }

    #[test]
    fn limiter_keeps_stacked_units_under_full_scale_and_recovers() {
        // Two NES units with both pulses at full volume only reach about 0.5;
        // stack enough unison notes (one sound with chords) to pass full scale.
        let notes = [48u8, 48, 48, 48, 48, 48, 48, 48, 55, 55, 55, 55];
        let setup = |limit: bool| {
            let mut r = Rack::new(48000);
            r.limit = limit;
            r.configure(vec![def(1, &[("chip", "nes"), ("voice", "pulse"), ("duty", "50"), ("poly", "16"), ("env", "organ")])]);
            for k in notes {
                r.note_on(1, k, 127, &[]);
            }
            r
        };
        let mut raw = setup(false);
        let unlimited = render(&mut raw, 12000);
        let peak_raw = unlimited.iter().fold(0f32, |a, x| a.max(x.abs()));
        assert!(peak_raw > 1.0, "the test mix must pass full scale (peak {peak_raw})");
        let mut r = setup(true);
        assert!(r.unit_count("nes") >= 2);
        let limited = render(&mut r, 12000);
        let peak = limited.iter().fold(0f32, |a, x| a.max(x.abs()));
        assert!(peak <= 1.0, "peak {peak}");
        // the sequencer clamps at 1.0 after its 0.8 master gain: nothing reaches it
        assert!(limited.iter().all(|x| (x * 0.8).abs() < 1.0));
        assert!(r.limiter_gain() < 1.0, "limiting while the chord holds");
        for k in notes {
            r.note_off(1, k);
        }
        render(&mut r, 48000); // 1 s: release, idle, and five release time constants
        assert_eq!(r.limiter_gain(), 1.0, "gain recovers after the notes end");
        // a quiet note afterwards is untouched again
        r.note_on(1, 72, 40, &[]);
        let after = render(&mut r, 4800);
        assert!(after.iter().all(|x| x.abs() < 0.5));
        assert_eq!(r.limiter_gain(), 1.0);
    }

    fn sample_def(id: u32, params: &[(&str, &str)], data: Vec<f32>) -> InstrumentDef {
        let mut d = def(id, params);
        d.load_samples(&mut |_| Some(crate::sample::Sample::new(data.clone(), 48000)));
        d
    }

    #[test]
    fn sampler_plays_frees_when_the_sample_ends_and_shows_in_snapshots() {
        let mut r = Rack::new(48000);
        r.configure(vec![sample_def(1, &[("sample", "a.wav")], vec![0.5; 4800])]);
        r.note_on(1, 60, 100, &[]);
        let y = render(&mut r, 2400);
        assert!(y.iter().any(|v| v.abs() > 0.1), "it sounds");
        let mut snap = Vec::with_capacity(r.max_channels());
        r.snapshot_into(&mut snap);
        assert_eq!(snap.len(), crate::cores::sampler::VOICES);
        assert_eq!(snap[0].chip, "sampler");
        assert_eq!(snap[0].kind, VoiceKind::Sample);
        assert!(snap[0].note.is_some());
        // held, but the 0.1 s one-shot has ended
        render(&mut r, 9600);
        assert_eq!(r.active_voices("sampler"), 0);
    }

    #[test]
    fn sampler_is_polyphonic_even_when_accurate() {
        let mut r = Rack::new(48000);
        r.accurate = true;
        r.max_units = 1;
        r.configure(vec![sample_def(1, &[("sample", "a.wav"), ("loop", "1")], vec![0.5; 480])]);
        for k in 60..70 {
            r.note_on(1, k, 100, &[]);
        }
        assert_eq!(r.active_voices("sampler"), 8, "auto poly 8");
        let mut r = Rack::new(48000);
        r.configure(vec![sample_def(1, &[("sample", "a.wav"), ("loop", "1"), ("poly", "2")], vec![0.5; 480])]);
        for k in 60..64 {
            r.note_on(1, k, 100, &[]);
        }
        assert_eq!(r.active_voices("sampler"), 2, "poly= limits it");
    }

    #[test]
    fn sample_kit_maps_drum_keys_and_rings_out() {
        let mut r = Rack::new(48000);
        r.configure(vec![sample_def(2, &[("kit", "sample"), ("Kick", "k.wav"), ("Snare", "s.wav")], vec![0.5; 4800])]);
        r.note_on(2, 36, 100, &[]);
        r.note_on(2, 38, 100, &[]);
        r.note_on(2, 42, 100, &[]); // unmapped
        assert_eq!(r.active_voices("sampler"), 2);
        r.note_off(2, 36);
        render(&mut r, 2400);
        assert_eq!(r.active_voices("sampler"), 2, "a note-off does not cut a kit sample");
        render(&mut r, 4800);
        assert_eq!(r.active_voices("sampler"), 0);
    }

    #[test]
    fn note_off_releases_a_melodic_sample() {
        let mut r = Rack::new(48000);
        r.configure(vec![sample_def(1, &[("sample", "a.wav"), ("loop", "1")], vec![0.5; 480])]);
        r.note_on(1, 60, 100, &[]);
        render(&mut r, 2400);
        r.note_off(1, 60);
        render(&mut r, 48000 / 2);
        assert_eq!(r.active_voices("sampler"), 0, "the release ends the looped note");
    }

    #[test]
    fn dpcm_is_the_fifth_nes_channel_with_one_voice_when_accurate() {
        let mk = |accurate: bool| {
            let mut r = Rack::new(48000);
            r.accurate = accurate;
            r.max_units = if accurate { 1 } else { 16 };
            r.configure(vec![sample_def(1, &[("chip", "nes"), ("voice", "dpcm"), ("sample", "a.wav"), ("loop", "1")], vec![0.5; 4800]), def(2, &[("chip", "nes"), ("voice", "pulse")])]);
            r.note_on(2, 60, 100, &[]);
            r.note_on(1, 60, 100, &[]);
            r.note_on(1, 64, 100, &[]);
            r
        };
        let r = mk(true);
        assert_eq!((r.unit_count("nes"), r.active_voices("nes")), (1, 2), "the second DPCM note steals the channel");
        let mut snap = Vec::with_capacity(r.max_channels());
        r.snapshot_into(&mut snap);
        assert_eq!(snap.len(), 5);
        assert_eq!(snap[4].kind, VoiceKind::Dpcm);
        assert_eq!(snap[4].note.map(|n| n.key), Some(64));
        let r = mk(false);
        assert_eq!((r.unit_count("nes"), r.active_voices("nes")), (2, 3), "loose mode adds a chip");
    }

    #[test]
    fn snapshot_lists_every_channel_of_every_unit() {
        let mut r = Rack::new(48000);
        r.configure(vec![def(0, &[("chip", "nes"), ("voice", "pulse")]), def(1, &[("chip", "nes"), ("voice", "tri")])]);
        let mut v = Vec::with_capacity(16);
        r.snapshot_into(&mut v);
        assert!(v.is_empty(), "no unit yet");
        for k in [60, 64, 67] {
            r.note_on(0, k, 100, &[]); // the third pulse spawns a second NES
        }
        r.note_on(1, 45, 90, &[]);
        r.note_off(0, 64);
        r.snapshot_into(&mut v);
        assert_eq!(v.len(), 10, "two NES units, five channels each");
        assert!(v.iter().all(|i| i.chip == "nes"));
        assert_eq!(v.iter().map(|i| i.unit).collect::<Vec<_>>(), vec![0, 0, 0, 0, 0, 1, 1, 1, 1, 1]);
        assert_eq!(v[2].kind, VoiceKind::Triangle);
        let n = v[0].note.unwrap();
        assert_eq!((n.inst, n.key, n.vel, n.gate), (0, 60, 100, true));
        assert!(n.volume > 0 && n.volume <= 15);
        assert_eq!(v[1].note.map(|n| (n.key, n.gate)), Some((64, false)), "released, still ringing");
        assert_eq!(v[2].note.map(|n| n.key), Some(45));
        assert!(v[3].note.is_none(), "noise channel empty");
        assert_eq!(v[4].kind, VoiceKind::Dpcm);
        assert_eq!(v[5].note.map(|n| n.key), Some(67));
        let cap = v.capacity();
        r.snapshot_into(&mut v);
        assert_eq!(v.capacity(), cap, "buffer reused");
    }
}
