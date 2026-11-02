//! Audio-thread side: transport, event scheduling, synth routing.
//!
//! # Invariants of the audio callback (`AudioEngine::render`)
//!
//! Proven by `tests/audio_thread.rs` (a counting allocator over 200 blocks
//! of all four chips, a sampler, GM, live notes, controllers, extra chip
//! units and a song swap; and a source check for blocking calls):
//!
//! - **It never allocates.** Everything it needs is built on the control
//!   thread: the song's events, routes and instrument map in
//!   [`Playable`] (`Playable::with_samples`), the spare chip units in
//!   `Rack::new` (adding a chip moves one out of the pool), the status
//!   buffers in [`create`]. Buffers it fills (`active`, `mutes`, the voice
//!   snapshot, the scope, the rack's mix, the GM scratch) have a fixed
//!   capacity and are never grown; what does not fit is left out.
//! - **It never frees.** What it is done with (the previous song, the
//!   rack's previous instrument map, a replaced MIDI ring) goes back through
//!   the [`Trash`] ring and is dropped by [`EngineHandle::reclaim`] (called by
//!   `send` and once per UI frame). Samples are kept alive by the app's
//!   sample bank and DPCM bytes by `chips::sample::dpcm_cached`, so a voice
//!   never holds the last reference to one.
//! - **It never blocks.** Commands arrive through a wait-free ring; the
//!   shared readings in [`Status`] are atomics or `try_lock`ed buffers (the
//!   UI side may lock, the callback only tries).

use crate::playable::{EventKind, Playable, RouteKind};
use chips::Rack;
use score::{Tick, PPQ};
use sf2::GmSynth;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

pub enum Command {
    /// Attach (or detach with None) the ring to the MIDI output thread.
    SetMidiOut(Option<rtrb::Producer<MidiMsg>>),
    /// Send General MIDI tracks to the MIDI output instead of the SoundFont.
    SetGmToMidi(bool),
    Play,
    /// Click for this many ticks at the current tempo, then play from the current position.
    PlayCountIn(Tick),
    Stop,
    SetMetronome(bool),
    Seek(Tick),
    SetLoop(Option<(Tick, Tick)>),
    /// Keep playing past the end of the song (linear recording).
    FreeRun(bool),
    SetSong(Arc<Playable>),
    /// Swap in the SoundFont synth (built on another thread: the SoundFont
    /// loads after the window opens) or remove it with None. A pointer move;
    /// the old synth goes back through the trash ring.
    SetGm(Option<Box<GmSynth>>),
    SetMute(u16, bool),
    /// Live note from the keyboard, routed like notes of `track`.
    NoteOn { track: u16, key: u8, vel: u8 },
    NoteOff { track: u16, key: u8 },
    /// A live controller (MIDI keyboard wheels, the on-screen ribbon) moved
    /// on `track`. Not saved; `Panic` puts every controller back at rest.
    Control { track: u16, ctl: Control },
    /// Semitones a full pitch bend moves (1..=12; default 2).
    SetBendRange(u8),
    Panic,
}

/// A live controller value (see [`Command::Control`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// Pitch bend, -8192..=8191 (0 = centre), of the bend range.
    Bend(i16),
    /// Mod wheel (CC 1), 0..=127: vibrato on chips, CC 1 on GM.
    Mod(u8),
    /// Channel volume (CC 7), 0..=127: a live track gain on chips (100 = as
    /// written, as GM's default), CC 7 on GM.
    Volume(u8),
    /// Expression (CC 11), 0..=127 (127 = full).
    Expression(u8),
}

impl Control {
    /// Pitch in semitones for a bend of `value` with `range` semitones.
    pub fn bend_semis(value: i16, range: f32) -> f32 {
        value.clamp(-8192, 8191) as f32 / 8192.0 * range
    }
}

/// Lock-free status the UI polls every frame.
#[derive(Default)]
pub struct Status {
    pub position: AtomicU64,
    pub playing: AtomicBool,
    pub underruns: AtomicU32,
    /// Render load in percent of the callback's wall budget (last block).
    pub load_pct: AtomicU32,
    pub sample_rate: AtomicU32,
    pub buffer_frames: AtomicU32,
    /// Chip units in use, indexed like `chips::presets::CHIPS` (nes, gameboy, c64, atari).
    pub chip_units: [AtomicU32; 4],
    pub chip_voices: [AtomicU32; 4],
    /// Ticks of count-in still to go (0 when none).
    pub countin: AtomicU64,
    /// Incremented every time the loop wraps, so recording can commit a pass.
    pub loop_wraps: AtomicU32,
    /// Last rendered mono samples for the oscilloscope (try-locked by both sides).
    pub scope: std::sync::Mutex<Vec<f32>>,
    /// Output peak of the last block, 0..1.
    pub peak: AtomicU32,
    /// Bitset of MIDI keys currently sounding from the sequencer (all tracks).
    pub active_keys: [AtomicU64; 2],
    /// Every chip channel and what is on it, refreshed once per block (the
    /// channel view; try-locked by both sides like `scope`).
    pub voices: std::sync::Mutex<Vec<chips::VoiceInfo>>,
}

impl Status {
    pub fn position(&self) -> Tick {
        self.position.load(Ordering::Relaxed)
    }
    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }
}

pub struct EngineHandle {
    tx: rtrb::Producer<Command>,
    /// What the audio thread hands back to be freed here.
    trash: rtrb::Consumer<Trash>,
    pub status: Arc<Status>,
}

/// Heap objects the audio thread is done with. It never frees memory: it
/// pushes them here and the control thread drops them (see
/// [`EngineHandle::reclaim`]).
pub enum Trash {
    Song(Arc<Playable>),
    Defs(Arc<chips::rack::DefMap>),
    MidiOut(rtrb::Producer<MidiMsg>),
    Gm(Box<GmSynth>),
}

impl EngineHandle {
    /// Drop what the audio thread handed back (old songs, the old MIDI
    /// ring...), here on the control thread. `send` calls it too.
    pub fn reclaim(&mut self) {
        while let Ok(t) = self.trash.pop() {
            drop(t);
        }
    }

    pub fn send(&mut self, cmd: Command) {
        self.reclaim();
        // The ring is sized generously; dropping on overflow beats blocking the UI.
        let _ = self.tx.push(cmd);
    }
}

pub struct Sequencer {
    playable: Option<Arc<Playable>>,
    playing: bool,
    pos: f64,
    next_event: usize,
    looping: Option<(Tick, Tick)>,
    mutes: Vec<bool>,
    /// (track, key, where it went) for notes sounding from the sequencer,
    /// for clean stops (a section's sound swap routes a note elsewhere).
    active: Vec<(u16, u8, RouteKind)>,
    /// Program last sent on each GM channel (255: unknown), so a section's
    /// sound swap changes it only when needed.
    chan_prog: [u8; 16],
    sample_rate: f64,
    metronome: bool,
    /// Count-in ticks remaining; while > 0 the transport clicks but does not move.
    countin: f64,
    countin_total: f64,
    /// Beat index the last click was produced for (absolute beat number, or count-in beat).
    last_click_beat: i64,
    click: Click,
    loop_wraps: u32,
    free_run: bool,
}

/// Tracks the sequencer keeps a mute flag for (buffers are sized for this
/// at creation so a song swap never grows them).
pub const MAX_TRACKS: usize = 1024;

/// Mono samples the oscilloscope buffer in [`Status::scope`] keeps.
pub const SCOPE_LEN: usize = 2048;

/// A tiny synthesized metronome click (decaying sine).
#[derive(Default)]
struct Click {
    remaining: u32,
    phase: f32,
    step: f32,
    amp: f32,
}

impl Click {
    fn trigger(&mut self, sample_rate: f64, accent: bool) {
        self.remaining = (sample_rate * 0.03) as u32;
        self.phase = 0.0;
        self.step = (if accent { 1760.0 } else { 1175.0 }) / sample_rate as f32 * std::f32::consts::TAU;
        self.amp = if accent { 0.5 } else { 0.35 };
    }
    fn render_add(&mut self, out: &mut [f32]) {
        if self.remaining == 0 {
            return;
        }
        for frame in out.chunks_exact_mut(2) {
            if self.remaining == 0 {
                break;
            }
            let v = self.phase.sin() * self.amp;
            self.phase += self.step;
            self.amp *= 0.9975;
            self.remaining -= 1;
            frame[0] += v;
            frame[1] += v;
        }
    }
}

impl Sequencer {
    fn new(sample_rate: u32) -> Self {
        Sequencer { playable: None, playing: false, pos: 0.0, next_event: 0, looping: None, mutes: Vec::with_capacity(MAX_TRACKS), active: Vec::with_capacity(256), chan_prog: [255; 16], sample_rate: sample_rate as f64, metronome: false, countin: 0.0, countin_total: 0.0, last_click_beat: i64::MIN, click: Click::default(), loop_wraps: 0, free_run: false }
    }

    /// Swap in a song. Returns what must be freed elsewhere: the previous
    /// song, and the rack's previous instrument map.
    fn set_song(&mut self, p: Arc<Playable>, synths: &mut Synths) -> (Option<Arc<Playable>>, Arc<chips::rack::DefMap>) {
        self.all_notes_off(synths);
        let accurate = score::is_strict(&p.song);
        synths.rack.accurate = accurate;
        synths.rack.max_units = if accurate { 1 } else { chips::rack::MAX_UNITS };
        let old_defs = synths.rack.set_defs(p.rack_defs.clone());
        // the mutes buffer was sized at creation; songs with more tracks than
        // that never mute the extra ones (no allocation here)
        self.mutes.clear();
        let room = self.mutes.capacity();
        self.mutes.extend(p.routes.iter().map(|r| r.muted).take(room));
        self.setup_channels(&p, synths, true);
        self.next_event = p.event_index_at(self.pos as Tick);
        (self.playable.replace(p), old_defs)
    }

    /// Bank, program and pan of every GM channel the song uses (and of the
    /// MIDI-out channels when `midi` is set).
    fn setup_channels(&mut self, p: &Playable, synths: &mut Synths, midi: bool) {
        for r in &p.routes {
            match r.kind {
                RouteKind::Gm => {
                    self.chan_prog[r.channel as usize & 15] = r.program;
                    if let Some(gm) = synths.gm.as_mut() {
                        gm.bank_select(r.channel, r.bank);
                        gm.program_change(r.channel, r.program);
                        gm.control_change(r.channel, 10, ((r.pan + 1.0) * 63.5).round().clamp(0.0, 127.0) as u8);
                    }
                    if synths.gm_to_midi && midi {
                        synths.midi_send([0xB0 | r.channel, 0, r.bank]);
                        synths.midi_send([0xC0 | r.channel, r.program, 0]);
                    }
                }
                RouteKind::Midi if midi => {
                    synths.midi_send([0xB0 | r.channel, 0, r.bank]);
                    synths.midi_send([0xC0 | r.channel, r.program, 0]);
                }
                _ => {}
            }
        }
    }

    fn all_notes_off(&mut self, synths: &mut Synths) {
        if let Some(p) = &self.playable {
            for (track, key, kind) in self.active.drain(..) {
                if let Some(r) = p.routes.get(track as usize) {
                    synths.note_off(kind, r.channel, key);
                }
            }
        }
        self.active.clear();
        synths.all_notes_off();
    }

    fn seek(&mut self, tick: Tick, synths: &mut Synths) {
        self.all_notes_off(synths);
        self.pos = tick as f64;
        if let Some(p) = &self.playable {
            self.next_event = p.event_index_at(tick);
        }
    }

    fn fire(&mut self, idx: usize, synths: &mut Synths) {
        let Some(p) = self.playable.clone() else { return };
        let e = p.events[idx];
        let Some(r) = p.routes.get(e.track as usize) else { return };
        let kind = e.route.unwrap_or(r.kind);
        match e.kind {
            EventKind::NoteOn { key, vel } => {
                if self.mutes.get(e.track as usize).copied().unwrap_or(false) {
                    return;
                }
                let effects: &[(String, String)] = p.song.tracks.get(e.track as usize).and_then(|t| t.notes.get(e.note as usize)).map(|n| n.effects.as_slice()).unwrap_or(&[]);
                // volume automation is read at the note's start (a held note keeps its level)
                let gain = r.gain * p.volume_at(e.track as usize, e.tick);
                let vel = ((vel as f32 * gain).round() as i32).clamp(1, 127) as u8;
                if kind == RouteKind::Gm {
                    // a section's swap (or the end of one) changes the channel's program
                    let ch = r.channel as usize & 15;
                    let want = e.program.unwrap_or(r.program);
                    if self.chan_prog[ch] != want {
                        self.chan_prog[ch] = want;
                        synths.program_change(r.channel, want);
                    }
                }
                synths.note_on(e.track, kind, r.channel, key, vel, effects);
                if self.active.len() < self.active.capacity() {
                    self.active.push((e.track, key, kind));
                }
            }
            EventKind::NoteOff { key } => {
                synths.note_off(kind, r.channel, key);
                if let Some(i) = self.active.iter().position(|a| (a.0, a.1) == (e.track, key)) {
                    self.active.swap_remove(i);
                }
            }
        }
    }

    fn maybe_click(&mut self, beat: i64, accent: bool) {
        if self.metronome && beat != self.last_click_beat {
            self.last_click_beat = beat;
            self.click.trigger(self.sample_rate, accent);
        }
    }

    /// Advance transport and render `out.len()/2` frames.
    fn render(&mut self, out: &mut [f32], synths: &mut Synths) {
        let total = out.len() / 2;
        if !self.playing || self.playable.is_none() {
            synths.render_add(out);
            self.click.render_add(out);
            return;
        }
        let p = self.playable.clone().unwrap();
        let mut done = 0usize;
        // count-in: click through the bar without moving the song
        if self.countin > 0.0 {
            let bpm = p.song.bpm_at(self.pos as Tick);
            let tpf = bpm / 60.0 * PPQ as f64 / self.sample_rate;
            let total_ticks = self.countin_total;
            while done < total && self.countin > 0.0 {
                let elapsed = total_ticks - self.countin;
                let beat = (elapsed / PPQ as f64).floor() as i64;
                let beats_per_bar = p.song.time_sig.quarters_per_bar().round() as i64;
                self.maybe_click(-1000 + beat, beat % beats_per_bar.max(1) == 0);
                let to_next_beat = ((beat + 1) as f64 * PPQ as f64 - elapsed).max(1e-6);
                let frames = ((to_next_beat.min(self.countin)) / tpf).ceil().max(1.0) as usize;
                let frames = frames.min(total - done);
                synths.render_add(&mut out[done * 2..(done + frames) * 2]);
                self.click.render_add(&mut out[done * 2..(done + frames) * 2]);
                done += frames;
                self.countin -= frames as f64 * tpf;
            }
            if self.countin > 0.0 {
                return;
            }
            self.countin = 0.0;
            self.last_click_beat = i64::MIN;
        }
        while done < total {
            let bpm = p.song.bpm_at(self.pos as Tick);
            let tpf = bpm / 60.0 * PPQ as f64 / self.sample_rate; // ticks per frame
            let remaining = (total - done) as f64;
            let mut boundary = self.pos + remaining * tpf;
            let mut hit_loop = false;
            if let Some((_, end)) = self.looping {
                if (end as f64) < boundary && (end as f64) > self.pos {
                    boundary = end as f64;
                    hit_loop = true;
                } else if self.pos >= end as f64 {
                    boundary = self.pos;
                    hit_loop = true;
                }
            }
            if let Some(tc) = p.song.next_tempo_change(self.pos as Tick) {
                if (tc.tick as f64) < boundary && (tc.tick as f64) > self.pos {
                    boundary = tc.tick as f64;
                    hit_loop = false;
                }
            }
            if let Some(e) = p.events.get(self.next_event) {
                if (e.tick as f64) <= self.pos {
                    self.fire(self.next_event, synths);
                    self.next_event += 1;
                    continue;
                }
                if (e.tick as f64) < boundary {
                    boundary = e.tick as f64;
                    hit_loop = false;
                }
            }
            // metronome: split at the next beat so clicks land on the beat
            let beat_now = (self.pos / PPQ as f64).floor() as i64;
            let next_beat_tick = (beat_now + 1) as f64 * PPQ as f64;
            if self.metronome {
                let bpb = p.song.time_sig.quarters_per_bar().round() as i64;
                let on_beat = (self.pos - beat_now as f64 * PPQ as f64) < 1.0;
                if on_beat {
                    self.maybe_click(beat_now, beat_now % bpb.max(1) == 0);
                }
                if next_beat_tick < boundary && next_beat_tick > self.pos {
                    boundary = next_beat_tick;
                    hit_loop = false;
                }
            }
            let frames = ((boundary - self.pos) / tpf).ceil().max(0.0) as usize;
            let frames = frames.min(total - done);
            if frames > 0 {
                synths.render_add(&mut out[done * 2..(done + frames) * 2]);
                self.click.render_add(&mut out[done * 2..(done + frames) * 2]);
                done += frames;
                self.pos += frames as f64 * tpf;
            }
            if hit_loop && self.pos >= boundary - 1e-6 {
                let start = self.looping.unwrap().0;
                self.seek(start, synths);
                self.loop_wraps = self.loop_wraps.wrapping_add(1);
                self.last_click_beat = i64::MIN;
            } else if frames == 0 && !hit_loop {
                // boundary coincided with pos (event exactly here); loop again to fire it
                if p.events.get(self.next_event).map(|e| (e.tick as f64) > self.pos).unwrap_or(true) {
                    // nothing fireable; avoid spinning
                    self.pos = boundary.max(self.pos + 1e-9);
                }
            }
            if self.looping.is_none() && !self.free_run && self.next_event >= p.events.len() && self.active.is_empty() {
                let tail = p.end_tick as f64 + p.song.ticks_per_bar() as f64;
                if self.pos > tail {
                    self.playing = false;
                    synths.render_add(&mut out[done * 2..]);
                    return;
                }
            }
        }
    }
}

/// All synths living on the audio thread.
/// A 3-byte MIDI message for the external output thread.
pub type MidiMsg = [u8; 3];

pub struct Synths {
    /// Boxed so the synth can arrive later through a command (the SoundFont
    /// loads on a thread) as a pointer move.
    pub gm: Option<Box<GmSynth>>,
    pub rack: Rack,
    pub chips: Vec<Box<dyn chips::ChipSynth>>,
    /// Ring to the MIDI output thread (None = no port open).
    pub midi: Option<rtrb::Producer<MidiMsg>>,
    /// Route General MIDI tracks to the MIDI output instead of the SoundFont.
    pub gm_to_midi: bool,
}

impl Synths {
    fn note_on(&mut self, track: u16, kind: RouteKind, channel: u8, key: u8, vel: u8, effects: &[(String, String)]) {
        match kind {
            RouteKind::Gm if self.gm_to_midi && self.midi.is_some() => self.midi_send([0x90 | (channel & 15), key & 127, vel.clamp(1, 127)]),
            RouteKind::Gm => {
                if let Some(g) = self.gm.as_mut() {
                    g.note_on(channel, key, vel)
                }
            }
            RouteKind::Inst(id) => self.rack.note_on_track(track, id, key, vel, effects),
            RouteKind::Midi => self.midi_send([0x90 | (channel & 15), key & 127, vel.clamp(1, 127)]),
            RouteKind::Chip(i) => {
                if let Some(c) = self.chips.get_mut(i as usize) {
                    c.note_on(channel, key, vel)
                }
            }
        }
    }
    fn note_off(&mut self, kind: RouteKind, channel: u8, key: u8) {
        match kind {
            RouteKind::Gm if self.gm_to_midi && self.midi.is_some() => self.midi_send([0x80 | (channel & 15), key & 127, 0]),
            RouteKind::Gm => {
                if let Some(g) = self.gm.as_mut() {
                    g.note_off(channel, key)
                }
            }
            RouteKind::Inst(id) => self.rack.note_off(id, key),
            RouteKind::Midi => self.midi_send([0x80 | (channel & 15), key & 127, 0]),
            RouteKind::Chip(i) => {
                if let Some(c) = self.chips.get_mut(i as usize) {
                    c.note_off(channel, key)
                }
            }
        }
    }
    /// Program change on a GM channel (SoundFont, or the MIDI output when GM
    /// tracks go there).
    fn program_change(&mut self, channel: u8, program: u8) {
        if self.gm_to_midi && self.midi.is_some() {
            self.midi_send([0xC0 | (channel & 15), program & 127, 0]);
        } else if let Some(g) = self.gm.as_mut() {
            g.program_change(channel, program);
        }
    }
    /// A control change to the GM synth's channel (and the MIDI output when
    /// GM tracks go there).
    fn gm_cc(&mut self, channel: u8, cc: u8, value: u8) {
        if self.gm_to_midi && self.midi.is_some() {
            self.midi_send([0xB0 | (channel & 15), cc, value]);
        } else if let Some(g) = self.gm.as_mut() {
            g.control_change(channel, cc, value);
        }
    }
    fn midi_send(&mut self, msg: MidiMsg) {
        if let Some(tx) = self.midi.as_mut() {
            let _ = tx.push(msg);
        }
    }

    fn all_notes_off(&mut self) {
        if let Some(g) = self.gm.as_mut() {
            g.all_notes_off();
        }
        self.rack.all_notes_off();
        if self.midi.is_some() {
            for ch in 0..16u8 {
                self.midi_send([0xB0 | ch, 123, 0]);
            }
        }
        for c in &mut self.chips {
            c.all_notes_off();
        }
    }
    fn render_add(&mut self, out: &mut [f32]) {
        if let Some(g) = self.gm.as_mut() {
            g.render_add(out);
        }
        self.rack.render_add(out);
        for c in &mut self.chips {
            c.render_add(out);
        }
    }
}

pub struct AudioEngine {
    seq: Sequencer,
    synths: Synths,
    rx: rtrb::Consumer<Command>,
    trash: rtrb::Producer<Trash>,
    status: Arc<Status>,
    gain: f32,
}

impl AudioEngine {
    fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::Play => {
                self.seq.playing = true;
                if let Some(p) = &self.seq.playable {
                    self.seq.next_event = p.event_index_at(self.seq.pos as Tick);
                }
            }
            Command::PlayCountIn(ticks) => {
                self.seq.countin = ticks as f64;
                self.seq.countin_total = ticks as f64;
                self.seq.last_click_beat = i64::MIN;
                self.seq.playing = true;
                if let Some(p) = &self.seq.playable {
                    self.seq.next_event = p.event_index_at(self.seq.pos as Tick);
                }
            }
            Command::Stop => {
                self.seq.playing = false;
                self.seq.countin = 0.0;
                self.seq.all_notes_off(&mut self.synths);
            }
            Command::SetMetronome(on) => self.seq.metronome = on,
            Command::SetGmToMidi(on) => {
                self.seq.all_notes_off(&mut self.synths);
                self.synths.gm_to_midi = on;
                if let Some(pl) = self.seq.playable.clone() {
                    for r in &pl.routes {
                        if matches!(r.kind, RouteKind::Gm | RouteKind::Midi) {
                            self.synths.midi_send([0xB0 | r.channel, 0, r.bank]);
                            self.synths.midi_send([0xC0 | r.channel, r.program, 0]);
                        }
                    }
                }
            }
            Command::SetMidiOut(p) => {
                if let Some(old) = std::mem::replace(&mut self.synths.midi, p) {
                    self.discard(Trash::MidiOut(old));
                }
                // re-send programs for MIDI routes
                if let Some(pl) = self.seq.playable.clone() {
                    for r in &pl.routes {
                        if let RouteKind::Midi = r.kind {
                            self.synths.midi_send([0xB0 | r.channel, 0, r.bank]);
                            self.synths.midi_send([0xC0 | r.channel, r.program, 0]);
                        }
                    }
                }
            }
            Command::Seek(t) => self.seq.seek(t, &mut self.synths),
            Command::SetLoop(l) => self.seq.looping = l,
            Command::FreeRun(on) => self.seq.free_run = on,
            Command::SetSong(p) => {
                let (old, defs) = self.seq.set_song(p, &mut self.synths);
                if let Some(old) = old {
                    self.discard(Trash::Song(old));
                }
                self.discard(Trash::Defs(defs));
            }
            Command::SetMute(t, m) => {
                if let Some(slot) = self.seq.mutes.get_mut(t as usize) {
                    *slot = m;
                }
                if m {
                    if let Some(p) = self.seq.playable.clone() {
                        if let Some(r) = p.routes.get(t as usize) {
                            let ch = r.channel;
                            let mut i = 0;
                            while i < self.seq.active.len() {
                                if self.seq.active[i].0 == t {
                                    let (_, key, kind) = self.seq.active.swap_remove(i);
                                    self.synths.note_off(kind, ch, key);
                                } else {
                                    i += 1;
                                }
                            }
                        }
                    }
                }
            }
            Command::NoteOn { track, key, vel } => {
                if let Some(p) = &self.seq.playable {
                    if let Some(r) = p.routes.get(track as usize) {
                        let gain = r.gain * p.volume_at(track as usize, self.seq.pos as Tick);
                        let vel = ((vel as f32 * gain).round() as i32).clamp(1, 127) as u8;
                        self.synths.note_on(track, r.kind, r.channel, key, vel, &[]);
                    }
                } else {
                    self.synths.note_on(track, RouteKind::Gm, 0, key, vel, &[]);
                }
            }
            Command::NoteOff { track, key } => {
                if let Some(p) = &self.seq.playable {
                    if let Some(r) = p.routes.get(track as usize) {
                        self.synths.note_off(r.kind, r.channel, key);
                    }
                } else {
                    self.synths.note_off(RouteKind::Gm, 0, key);
                }
            }
            Command::Control { track, ctl } => self.control(track, ctl),
            Command::SetGm(gm) => {
                if let Some(g) = self.synths.gm.as_mut() {
                    g.all_notes_off();
                }
                if let Some(old) = std::mem::replace(&mut self.synths.gm, gm) {
                    self.discard(Trash::Gm(old));
                }
                if let Some(p) = self.seq.playable.clone() {
                    self.seq.setup_channels(&p, &mut self.synths, false);
                }
                let semis = self.synths.rack.bend_range.round() as u8;
                if semis != 2 {
                    self.handle(Command::SetBendRange(semis));
                }
            }
            Command::SetBendRange(semis) => {
                let semis = semis.clamp(1, 12);
                self.synths.rack.bend_range = semis as f32;
                for ch in 0..16u8 {
                    // RPN 0 (pitch bend sensitivity), then the null RPN
                    for (cc, v) in [(101, 0), (100, 0), (6, semis), (38, 0), (101, 127), (100, 127)] {
                        self.synths.gm_cc(ch, cc, v);
                    }
                }
                // re-push sounding voices with the new range
                for t in 0..chips::rack::LIVE_TRACKS as u16 {
                    if self.synths.rack.live(t).bend != 0.0 {
                        self.synths.rack.set_live(t, |_| {});
                    }
                }
            }
            Command::Panic => {
                self.seq.all_notes_off(&mut self.synths);
                self.synths.rack.reset_live();
                for ch in 0..16u8 {
                    self.synths.gm_cc(ch, 121, 0);
                }
            }
        }
    }

    /// A live controller on `track`: the rack keeps it per track (the
    /// track's chip notes, section swaps included); a GM or MIDI-out track
    /// also gets the message on its channel.
    fn control(&mut self, track: u16, ctl: Control) {
        let rack = &mut self.synths.rack;
        match ctl {
            Control::Bend(v) => rack.set_live(track, |c| c.bend = v.clamp(-8192, 8191) as f32 / 8192.0),
            Control::Mod(v) => rack.set_live(track, |c| c.modulation = v.min(127) as f32 / 127.0),
            Control::Volume(v) => rack.set_live(track, |c| c.volume = v.min(127) as f32 / 100.0),
            Control::Expression(v) => rack.set_live(track, |c| c.expression = v.min(127) as f32 / 127.0),
        }
        let Some(p) = &self.seq.playable else { return };
        let Some(r) = p.routes.get(track as usize) else { return };
        if !matches!(r.kind, RouteKind::Gm | RouteKind::Midi) {
            return;
        }
        let ch = r.channel & 15;
        let to_midi = r.kind == RouteKind::Midi || (self.synths.gm_to_midi && self.synths.midi.is_some());
        match ctl {
            Control::Bend(v) => {
                let b = (v.clamp(-8192, 8191) as i32 + 8192) as u16;
                if to_midi {
                    self.synths.midi_send([0xE0 | ch, (b & 0x7f) as u8, (b >> 7) as u8]);
                } else if let Some(g) = self.synths.gm.as_mut() {
                    g.pitch_bend(ch, b);
                }
            }
            Control::Mod(v) | Control::Volume(v) | Control::Expression(v) => {
                let cc = match ctl {
                    Control::Mod(_) => 1,
                    Control::Volume(_) => 7,
                    _ => 11,
                };
                if to_midi {
                    self.synths.midi_send([0xB0 | ch, cc, v.min(127)]);
                } else if let Some(g) = self.synths.gm.as_mut() {
                    g.control_change(ch, cc, v.min(127));
                }
            }
        }
    }

    /// Hand `t` to the control thread to free. If the ring is full (the UI
    /// has not run for a long time) it is dropped here, the only case where
    /// the callback frees memory.
    fn discard(&mut self, t: Trash) {
        if let Err(rtrb::PushError::Full(t)) = self.trash.push(t) {
            drop(t);
        }
    }

    /// The chip rack, for offline renders that read the chips' state (the
    /// NSF export). Not for the audio callback's owner to use while playing.
    pub fn rack_mut(&mut self) -> &mut Rack {
        &mut self.synths.rack
    }

    /// Fill `out` (interleaved stereo f32). Call from the audio callback.
    pub fn render(&mut self, out: &mut [f32]) {
        let t0 = std::time::Instant::now();
        while let Ok(cmd) = self.rx.pop() {
            self.handle(cmd);
        }
        out.fill(0.0);
        self.seq.render(out, &mut self.synths);
        for s in out.iter_mut() {
            *s = (*s * self.gain).clamp(-1.0, 1.0);
        }
        self.status.position.store(self.seq.pos as Tick, std::sync::atomic::Ordering::Relaxed);
        for (i, chip) in chips::presets::CHIPS.iter().enumerate() {
            self.status.chip_units[i].store(self.synths.rack.unit_count(chip) as u32, Ordering::Relaxed);
            self.status.chip_voices[i].store(self.synths.rack.active_voices(chip) as u32, Ordering::Relaxed);
        }
        self.status.playing.store(self.seq.playing, std::sync::atomic::Ordering::Relaxed);
        self.status.countin.store(self.seq.countin.max(0.0) as u64, Ordering::Relaxed);
        self.status.loop_wraps.store(self.seq.loop_wraps, Ordering::Relaxed);
        let frames = out.len() / 2;
        let mut peak = 0f32;
        for f in out.chunks_exact(2) {
            peak = peak.max(f[0].abs()).max(f[1].abs());
        }
        self.status.peak.store((peak * 1000.0) as u32, Ordering::Relaxed);
        let mut bits = [0u64; 2];
        for (_, key, _) in &self.seq.active {
            bits[(key / 64) as usize & 1] |= 1u64 << (key % 64);
        }
        self.status.active_keys[0].store(bits[0], Ordering::Relaxed);
        self.status.active_keys[1].store(bits[1], Ordering::Relaxed);
        // both buffers were reserved in `create`; neither grows here
        if let Ok(mut v) = self.status.voices.try_lock() {
            self.synths.rack.snapshot_into(&mut v);
        }
        if let Ok(mut sc) = self.status.scope.try_lock() {
            let room = sc.capacity().min(SCOPE_LEN);
            let n = frames.min(room);
            let len = sc.len();
            if len + n > room {
                sc.drain(..(len + n - room).min(len));
            }
            for f in out.chunks_exact(2).skip(frames - n) {
                sc.push((f[0] + f[1]) * 0.5);
            }
        }
        let budget = frames as f64 / self.seq.sample_rate;
        let pct = (t0.elapsed().as_secs_f64() / budget * 100.0) as u32;
        self.status.load_pct.store(pct, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Build the engine and its handle on the control thread: everything the
/// callback will ever need is allocated here (spare chip units, status
/// buffers), so `AudioEngine::render` never allocates.
pub fn create(sample_rate: u32, buffer_frames: u32, gm: Option<GmSynth>) -> (AudioEngine, EngineHandle) {
    let (tx, rx) = rtrb::RingBuffer::new(1024);
    let (trash_tx, trash_rx) = rtrb::RingBuffer::new(256);
    let rack = Rack::new(sample_rate);
    let status = Arc::new(Status { voices: std::sync::Mutex::new(Vec::with_capacity(rack.max_channels())), scope: std::sync::Mutex::new(Vec::with_capacity(SCOPE_LEN)), ..Default::default() });
    status.sample_rate.store(sample_rate, Ordering::Relaxed);
    status.buffer_frames.store(buffer_frames, Ordering::Relaxed);
    let engine = AudioEngine { seq: Sequencer::new(sample_rate), synths: Synths { gm: gm.map(Box::new), rack, chips: Vec::new(), midi: None, gm_to_midi: false }, rx, trash: trash_tx, status: status.clone(), gain: 0.8 };
    (engine, EngineHandle { tx, trash: trash_rx, status })
}

#[cfg(test)]
mod tests {
    use super::*;
    use score::*;

    /// A fake synth that records note events so we can check scheduling without a SoundFont.
    struct Rec(std::sync::Arc<std::sync::Mutex<Vec<(u8, u8, bool)>>>);
    impl chips::ChipSynth for Rec {
        fn note_on(&mut self, v: u8, k: u8, _: u8) { self.0.lock().unwrap().push((v, k, true)); }
        fn note_off(&mut self, v: u8, k: u8) { self.0.lock().unwrap().push((v, k, false)); }
        fn set_param(&mut self, _: u8, _: &str, _: &str) {}
        fn all_notes_off(&mut self) {}
        fn render_add(&mut self, _: &mut [f32]) {}
    }

    #[test]
    fn schedules_notes_in_order_and_loops() {
        let mut song = Song::default();
        let mut t = Track::new("a", 0, 0);
        t.notes.push(Note::new(0, PPQ as Tick, 60, 100));
        t.notes.push(Note::new(PPQ as Tick, PPQ as Tick, 62, 100));
        song.tracks.push(t);
        let mut p = Playable::new(Arc::new(song));
        for r in &mut p.routes { r.kind = RouteKind::Chip(0); }
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (mut eng, mut h) = create(48000, 256, None);
        eng.synths.chips.push(Box::new(Rec(log.clone())));
        h.send(Command::SetSong(Arc::new(p)));
        h.send(Command::SetLoop(Some((0, 2 * PPQ as Tick))));
        h.send(Command::Play);
        // 2 beats at 120 bpm = 1 s = 48000 frames; render 1.5 s in 256-frame blocks
        let mut buf = vec![0f32; 512];
        for _ in 0..(72000 / 256) { eng.render(&mut buf); }
        let l = log.lock().unwrap();
        assert_eq!(l[0], (0, 60, true));
        assert_eq!(l[1], (0, 60, false));
        assert_eq!(l[2], (0, 62, true));
        assert_eq!(l[3], (0, 62, false));
        // looped: C again
        assert_eq!(l[4], (0, 60, true));
        assert!(h.status.position() < 2 * PPQ as Tick);
    }

    #[test]
    fn a_mid_song_tempo_change_moves_later_notes() {
        // 4 beats at 120 (2 s), then 240: a note at beat 8 starts at 2 + 1 = 3 s
        let mut song = Song::default();
        song.set_tempo_at(4 * PPQ as Tick, 240.0);
        let mut t = Track::new("a", 0, 0);
        t.notes.push(Note::new(0, PPQ as Tick, 60, 100));
        t.notes.push(Note::new(8 * PPQ as Tick, PPQ as Tick, 62, 100));
        song.tracks.push(t);
        let mut p = Playable::new(Arc::new(song));
        for r in &mut p.routes { r.kind = RouteKind::Chip(0); }
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (mut eng, mut h) = create(48000, 256, None);
        eng.synths.chips.push(Box::new(Rec(log.clone())));
        h.send(Command::SetSong(Arc::new(p)));
        h.send(Command::Play);
        let mut buf = vec![0f32; 512];
        let mut frames = 0usize;
        while !log.lock().unwrap().contains(&(0, 62, true)) {
            eng.render(&mut buf);
            frames += 256;
            assert!(frames < 48000 * 5, "the second note never started");
        }
        let secs = frames as f64 / 48000.0;
        assert!((secs - 3.0).abs() < 0.01, "second note at {secs} s");
    }

    #[test]
    fn status_carries_the_chip_channels_every_block() {
        let (mut eng, h) = create(48000, 256, None);
        let p: Vec<(String, String)> = [("chip", "nes"), ("voice", "pulse")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        eng.synths.rack.configure(vec![chips::instrument::InstrumentDef::from_params(3, "lead", &p).unwrap()]);
        eng.synths.rack.note_on(3, 69, 100, &[]);
        let mut buf = vec![0f32; 512];
        eng.render(&mut buf);
        let v = h.status.voices.lock().unwrap().clone();
        assert_eq!(v.len(), 5, "an NES has five channels");
        assert_eq!(v[0].note.map(|n| (n.inst, n.key)), Some((3, 69)));
    }

    #[test]
    fn bend_math() {
        assert_eq!(Control::bend_semis(0, 2.0), 0.0);
        assert!((Control::bend_semis(8191, 2.0) - 2.0).abs() < 0.001);
        assert_eq!(Control::bend_semis(-8192, 12.0), -12.0);
        assert_eq!(Control::bend_semis(i16::MIN, 2.0), -2.0, "clamped");
        let st = chips::VoiceState { freq_hz: 440.0, volume: 0.5, ..Default::default() };
        let up = chips::LiveCtl { bend: 1.0, ..Default::default() }.apply(&st, 2.0, 0, false);
        assert!((up.freq_hz - 440.0 * 2f32.powf(2.0 / 12.0)).abs() < 0.01, "{}", up.freq_hz);
        let kit = chips::LiveCtl { bend: 1.0, volume: 0.5, ..Default::default() }.apply(&st, 2.0, 0, true);
        assert_eq!((kit.freq_hz, kit.volume), (440.0, 0.25), "drums keep their pitch, not their level");
    }

    /// Rising zero crossings per second of the left channel.
    fn pitch_of(buf: &[f32]) -> f32 {
        let l: Vec<f32> = buf.chunks_exact(2).map(|f| f[0]).collect();
        let ups = l.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        ups as f32 / (l.len() as f32 / 48000.0)
    }

    #[test]
    fn a_bend_command_moves_the_chip_track_and_panic_centres_it() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 1 \"sq\" chip=nes voice=pulse duty=50 env=0,0,1,0\n## TRACK 0 \"L\" channel=0 program=80 instrument=1\n";
        let song = score::parse_score(text).unwrap();
        let (mut eng, mut h) = create(48000, 256, None);
        h.send(Command::SetSong(Arc::new(Playable::new(Arc::new(song)))));
        h.send(Command::NoteOn { track: 0, key: 57, vel: 120 }); // A3, 220 Hz
        let mut buf = vec![0f32; 2 * 4800];
        eng.render(&mut buf);
        buf.fill(0.0);
        eng.render(&mut buf);
        let plain = pitch_of(&buf);
        assert!((plain - 220.0).abs() < 5.0, "unbent {plain} Hz");
        h.send(Command::SetBendRange(12));
        h.send(Command::Control { track: 0, ctl: Control::Bend(8191) });
        buf.fill(0.0);
        eng.render(&mut buf);
        buf.fill(0.0);
        eng.render(&mut buf);
        let bent = pitch_of(&buf);
        assert!((bent - 440.0).abs() < 8.0, "a full bend of 12 semitones: {bent} Hz");
        assert!((eng.synths.rack.live(0).bend - 1.0).abs() < 0.001);
        // another track's controllers do not touch this one
        h.send(Command::Control { track: 1, ctl: Control::Mod(127) });
        h.send(Command::Control { track: 0, ctl: Control::Volume(50) });
        buf.fill(0.0);
        eng.render(&mut buf);
        assert_eq!(eng.synths.rack.live(0).modulation, 0.0);
        assert_eq!(eng.synths.rack.live(1).modulation, 1.0);
        assert!((eng.synths.rack.live(0).volume - 0.5).abs() < 0.001);
        h.send(Command::Panic);
        buf.fill(0.0);
        eng.render(&mut buf);
        assert_eq!(eng.synths.rack.live(0), chips::LiveCtl::default());
        assert_eq!(eng.synths.rack.live(1), chips::LiveCtl::default());
    }
}
