//! Audio-thread side: transport, event scheduling, synth routing.
//! Nothing here allocates or blocks on the hot path except swapping songs.

use crate::playable::{EventKind, Playable, RouteKind};
use chips::instrument::InstrumentDef;
use chips::Rack;
use score::{Tick, PPQ};
use sf2::GmSynth;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

pub enum Command {
    Play,
    Stop,
    Seek(Tick),
    SetLoop(Option<(Tick, Tick)>),
    SetSong(Arc<Playable>),
    SetMute(u16, bool),
    /// Live note from the keyboard, routed like notes of `track`.
    NoteOn { track: u16, key: u8, vel: u8 },
    NoteOff { track: u16, key: u8 },
    Panic,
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
    pub status: Arc<Status>,
}

impl EngineHandle {
    pub fn send(&mut self, cmd: Command) {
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
    /// (track, key) pairs currently sounding from the sequencer, for clean stops.
    active: Vec<(u16, u8)>,
    sample_rate: f64,
}

impl Sequencer {
    fn new(sample_rate: u32) -> Self {
        Sequencer { playable: None, playing: false, pos: 0.0, next_event: 0, looping: None, mutes: Vec::new(), active: Vec::with_capacity(256), sample_rate: sample_rate as f64 }
    }

    fn set_song(&mut self, p: Arc<Playable>, synths: &mut Synths) {
        self.all_notes_off(synths);
        let defs: Vec<InstrumentDef> = p.song.instruments.iter().filter_map(|i| InstrumentDef::from_params(i.id, &i.name, &i.params)).collect();
        synths.rack.max_units = match score::attr(&p.song.extra_header, "strict") {
            Some("1") | Some("true") | Some("yes") => 1,
            _ => 4,
        };
        synths.rack.configure(defs);
        if self.mutes.len() != p.routes.len() {
            self.mutes = p.routes.iter().map(|r| r.muted).collect();
        }
        for r in &p.routes {
            if let RouteKind::Gm = r.kind {
                if let Some(gm) = synths.gm.as_mut() {
                    gm.bank_select(r.channel, r.bank);
                    gm.program_change(r.channel, r.program);
                }
            }
        }
        self.next_event = p.event_index_at(self.pos as Tick);
        self.playable = Some(p);
    }

    fn all_notes_off(&mut self, synths: &mut Synths) {
        if let Some(p) = &self.playable {
            for (track, key) in self.active.drain(..) {
                if let Some(r) = p.routes.get(track as usize) {
                    synths.note_off(r.kind, r.channel, key);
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
        match e.kind {
            EventKind::NoteOn { key, vel } => {
                if self.mutes.get(e.track as usize).copied().unwrap_or(false) {
                    return;
                }
                let effects: &[(String, String)] = p.song.tracks.get(e.track as usize).and_then(|t| t.notes.get(e.note as usize)).map(|n| n.effects.as_slice()).unwrap_or(&[]);
                synths.note_on(r.kind, r.channel, key, vel, effects);
                if self.active.len() < self.active.capacity() {
                    self.active.push((e.track, key));
                }
            }
            EventKind::NoteOff { key } => {
                synths.note_off(r.kind, r.channel, key);
                if let Some(i) = self.active.iter().position(|a| *a == (e.track, key)) {
                    self.active.swap_remove(i);
                }
            }
        }
    }

    /// Advance transport and render `out.len()/2` frames.
    fn render(&mut self, out: &mut [f32], synths: &mut Synths) {
        let total = out.len() / 2;
        if !self.playing || self.playable.is_none() {
            synths.render_add(out);
            return;
        }
        let p = self.playable.clone().unwrap();
        let mut done = 0usize;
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
            let frames = ((boundary - self.pos) / tpf).ceil().max(0.0) as usize;
            let frames = frames.min(total - done);
            if frames > 0 {
                synths.render_add(&mut out[done * 2..(done + frames) * 2]);
                done += frames;
                self.pos += frames as f64 * tpf;
            }
            if hit_loop && self.pos >= boundary - 1e-6 {
                let start = self.looping.unwrap().0;
                self.seek(start, synths);
            } else if frames == 0 && !hit_loop {
                // boundary coincided with pos (event exactly here); loop again to fire it
                if p.events.get(self.next_event).map(|e| (e.tick as f64) > self.pos).unwrap_or(true) {
                    // nothing fireable; avoid spinning
                    self.pos = boundary.max(self.pos + 1e-9);
                }
            }
            if self.looping.is_none() && self.next_event >= p.events.len() && self.active.is_empty() {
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
pub struct Synths {
    pub gm: Option<GmSynth>,
    pub rack: Rack,
    pub chips: Vec<Box<dyn chips::ChipSynth>>,
}

impl Synths {
    fn note_on(&mut self, kind: RouteKind, channel: u8, key: u8, vel: u8, effects: &[(String, String)]) {
        match kind {
            RouteKind::Gm => {
                if let Some(g) = self.gm.as_mut() {
                    g.note_on(channel, key, vel)
                }
            }
            RouteKind::Inst(id) => self.rack.note_on(id, key, vel, effects),
            RouteKind::Chip(i) => {
                if let Some(c) = self.chips.get_mut(i as usize) {
                    c.note_on(channel, key, vel)
                }
            }
        }
    }
    fn note_off(&mut self, kind: RouteKind, channel: u8, key: u8) {
        match kind {
            RouteKind::Gm => {
                if let Some(g) = self.gm.as_mut() {
                    g.note_off(channel, key)
                }
            }
            RouteKind::Inst(id) => self.rack.note_off(id, key),
            RouteKind::Chip(i) => {
                if let Some(c) = self.chips.get_mut(i as usize) {
                    c.note_off(channel, key)
                }
            }
        }
    }
    fn all_notes_off(&mut self) {
        if let Some(g) = self.gm.as_mut() {
            g.all_notes_off();
        }
        self.rack.all_notes_off();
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
            Command::Stop => {
                self.seq.playing = false;
                self.seq.all_notes_off(&mut self.synths);
            }
            Command::Seek(t) => self.seq.seek(t, &mut self.synths),
            Command::SetLoop(l) => self.seq.looping = l,
            Command::SetSong(p) => self.seq.set_song(p, &mut self.synths),
            Command::SetMute(t, m) => {
                if let Some(slot) = self.seq.mutes.get_mut(t as usize) {
                    *slot = m;
                }
                if m {
                    if let Some(p) = self.seq.playable.clone() {
                        if let Some(r) = p.routes.get(t as usize) {
                            let kind = r.kind;
                            let ch = r.channel;
                            let mut i = 0;
                            while i < self.seq.active.len() {
                                if self.seq.active[i].0 == t {
                                    let (_, key) = self.seq.active.swap_remove(i);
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
                        self.synths.note_on(r.kind, r.channel, key, vel, &[]);
                    }
                } else {
                    self.synths.note_on(RouteKind::Gm, 0, key, vel, &[]);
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
            Command::Panic => self.seq.all_notes_off(&mut self.synths),
        }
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
        let frames = out.len() / 2;
        let budget = frames as f64 / self.seq.sample_rate;
        let pct = (t0.elapsed().as_secs_f64() / budget * 100.0) as u32;
        self.status.load_pct.store(pct, std::sync::atomic::Ordering::Relaxed);
    }
}

pub fn create(sample_rate: u32, buffer_frames: u32, gm: Option<GmSynth>) -> (AudioEngine, EngineHandle) {
    let (tx, rx) = rtrb::RingBuffer::new(1024);
    let status = Arc::new(Status::default());
    status.sample_rate.store(sample_rate, Ordering::Relaxed);
    status.buffer_frames.store(buffer_frames, Ordering::Relaxed);
    let engine = AudioEngine { seq: Sequencer::new(sample_rate), synths: Synths { gm, rack: Rack::new(sample_rate), chips: Vec::new() }, rx, status: status.clone(), gain: 0.8 };
    (engine, EngineHandle { tx, status })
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
}
