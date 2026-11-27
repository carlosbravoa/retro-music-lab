//! Audio-thread side: transport, event scheduling, synth routing.
//!
//! # Invariants of the audio callback (`AudioEngine::render`)
//!
//! Proven by `tests/audio_thread.rs` (a counting allocator over 200 blocks
//! of all four chips, a sampler, GM, live notes, controllers, extra chip
//! units, a song swap and a MIDI device as an output; and a source check
//! for blocking calls):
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

use crate::playable::{Arp, EventKind, Playable, RouteKind};
use chips::Rack;
use score::{Accent, Tick, PPQ};
use sf2::GmSynth;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

pub enum Command {
    /// Attach (or detach with None) the ring to the MIDI output thread.
    SetMidiOut(Option<rtrb::Producer<MidiEvent>>),
    /// How late the MIDI device plays in [`Output::Both`], in milliseconds,
    /// so it lines up with the speakers (None: one audio buffer, the
    /// default). In [`Output::Midi`] the device is never delayed.
    SetDeviceDelay(Option<u32>),
    /// Where sound goes: the speakers, the MIDI output, or both (see [`Output`]).
    SetOutput(Output),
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
    /// The same song with another mix (volumes, pans, sends, master): the
    /// notes sounding go on, the new pans, sends and master apply at once
    /// and the volumes from the next note (as a volume lane's). A playable
    /// with other events is swapped in as [`Command::SetSong`] does.
    SetSongMix(Arc<Playable>),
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

/// Where the app's sound goes. With a MIDI device in it, every track (chip,
/// sample, SoundFont, `midi=out`), the live keys and the controllers go to
/// the port, each track on its route's channel and program
/// ([`crate::Route`]). Without a port attached it is the speakers whatever
/// the setting, so an unplugged device falls back to local sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Output {
    /// The app's own synths (chips, sampler, SoundFont); `midi=out` tracks
    /// play on the SoundFont.
    #[default]
    Local,
    /// The MIDI device only: the local synths stay silent (the metronome
    /// click still plays here: it is not a note).
    Midi,
    /// The MIDI device and the local synths together.
    Both,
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
    /// Each track's level in the output (post-fader, after the master
    /// level), the highest since the UI last took it: f32 bits, indexed by
    /// track, [`METER_TRACKS`] of them. See [`Status::take_track_level`].
    pub track_levels: Vec<AtomicU32>,
    /// The output's left and right peak since the UI last took them (f32 bits).
    pub out_peak: [AtomicU32; 2],
    /// The smallest gain the chip mix's limiter and the master limiter
    /// applied since the UI last took them (f32 bits; 1.0: none).
    pub rack_limit: AtomicU32,
    pub master_limit: AtomicU32,
    /// The master limiter had to act (the mix would have passed full
    /// scale). Latches until the UI clears it (the mixer's clip light).
    pub clipped: AtomicBool,
}

/// Tracks the meters keep a level for; later tracks show none.
pub const METER_TRACKS: usize = 256;

/// The largest of `v` and the f32 in `a` (positive floats order as their bits).
fn store_max(a: &AtomicU32, v: f32) {
    a.fetch_max(v.max(0.0).to_bits(), Ordering::Relaxed);
}

fn store_min(a: &AtomicU32, v: f32) {
    a.fetch_min(v.max(0.0).to_bits(), Ordering::Relaxed);
}

impl Status {
    pub fn position(&self) -> Tick {
        self.position.load(Ordering::Relaxed)
    }
    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }

    /// Track `track`'s level since the last call (0..1 of full scale), then
    /// starts over. The UI side of the meters.
    pub fn take_track_level(&self, track: usize) -> f32 {
        self.track_levels.get(track).map(|a| f32::from_bits(a.swap(0, Ordering::Relaxed))).unwrap_or(0.0)
    }

    /// The output's left and right peaks since the last call.
    pub fn take_out_peak(&self) -> [f32; 2] {
        [0, 1].map(|i| f32::from_bits(self.out_peak[i].swap(0, Ordering::Relaxed)))
    }

    /// The smallest gain of the chip limiter and of the master limiter
    /// since the last call (1.0: they did nothing).
    pub fn take_limits(&self) -> (f32, f32) {
        let one = 1f32.to_bits();
        (f32::from_bits(self.rack_limit.swap(one, Ordering::Relaxed)), f32::from_bits(self.master_limit.swap(one, Ordering::Relaxed)))
    }
}

impl Default for Status {
    fn default() -> Self {
        let one = || AtomicU32::new(1f32.to_bits());
        Status {
            position: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            underruns: AtomicU32::new(0),
            load_pct: AtomicU32::new(0),
            sample_rate: AtomicU32::new(0),
            buffer_frames: AtomicU32::new(0),
            chip_units: Default::default(),
            chip_voices: Default::default(),
            countin: AtomicU64::new(0),
            loop_wraps: AtomicU32::new(0),
            scope: std::sync::Mutex::new(Vec::new()),
            peak: AtomicU32::new(0),
            active_keys: Default::default(),
            voices: std::sync::Mutex::new(Vec::new()),
            track_levels: (0..METER_TRACKS).map(|_| AtomicU32::new(0)).collect(),
            out_peak: Default::default(),
            rack_limit: one(),
            master_limit: one(),
            clipped: AtomicBool::new(false),
        }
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
    MidiOut(rtrb::Producer<MidiEvent>),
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
    /// (track, key, where it went, the key and channel the MIDI device
    /// got) for notes sounding from the sequencer, for clean stops (a
    /// section's sound swap routes a note elsewhere).
    active: Vec<(u16, u8, RouteKind, DevKey)>,
    /// Program last sent on each GM channel (255: unknown), so a section's
    /// sound swap changes it only when needed.
    chan_prog: [u8; 16],
    /// A `slide=` note's pitch glide sent to the MIDI device as pitch bend,
    /// per channel.
    glides: [Glide; 16],
    sample_rate: f64,
    metronome: bool,
    /// Count-in ticks remaining; while > 0 the transport clicks but does not move.
    countin: f64,
    countin_total: f64,
    /// Beat index the last click was produced for (absolute beat number, or count-in beat).
    last_click_beat: i64,
    /// Every click the metronome gave (tick, or -1000 - n in a count-in), for tests.
    #[cfg(test)]
    click_log: Vec<(i64, Accent)>,
    click: Click,
    loop_wraps: u32,
    free_run: bool,
}

/// Tracks the sequencer keeps a mute flag for (buffers are sized for this
/// at creation so a song swap never grows them).
pub const MAX_TRACKS: usize = 1024;

/// Mono samples the oscilloscope buffer in [`Status::scope`] keeps.
pub const SCOPE_LEN: usize = 2048;

/// A note's `slide=` on a MIDI device: pitch bend from the centre to
/// `semis` over the chip's glide time, then back to the centre at its note-off.
#[derive(Default, Clone, Copy)]
struct Glide {
    on: bool,
    key: u8,
    semis: f32,
    /// Seconds since the note started.
    t: f32,
    /// Last bend sent (-8192..=8191).
    sent: i16,
}

/// Seconds a chip `slide=` takes to reach its interval (as the rack's voices).
const GLIDE_S: f32 = score::midi::GLIDE_SECONDS as f32;

/// A tiny synthesized metronome click (decaying sine).
#[derive(Default)]
struct Click {
    remaining: u32,
    phase: f32,
    step: f32,
    amp: f32,
}

impl Click {
    fn trigger(&mut self, sample_rate: f64, accent: Accent) {
        self.remaining = (sample_rate * 0.03) as u32;
        self.phase = 0.0;
        // a bar's first beat high and loud, a group's first (the fourth
        // eighth of 6/8) between, the other beats low
        let (hz, amp) = match accent {
            Accent::Bar => (1760.0, 0.5),
            Accent::Group => (1397.0, 0.42),
            Accent::Beat => (1175.0, 0.35),
        };
        self.step = hz / sample_rate as f32 * std::f32::consts::TAU;
        self.amp = amp;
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
        Sequencer { playable: None, playing: false, pos: 0.0, next_event: 0, looping: None, mutes: Vec::with_capacity(MAX_TRACKS), active: Vec::with_capacity(256), chan_prog: [255; 16], glides: [Glide::default(); 16], sample_rate: sample_rate as f64, metronome: false, countin: 0.0, countin_total: 0.0, last_click_beat: i64::MIN, #[cfg(test)] click_log: Vec::new(), click: Click::default(), loop_wraps: 0, free_run: false }
    }

    /// Swap in a song. Returns what must be freed elsewhere: the previous
    /// song, and the rack's previous instrument map.
    fn set_song(&mut self, p: Arc<Playable>, synths: &mut Synths) -> (Option<Arc<Playable>>, Arc<chips::rack::DefMap>) {
        self.all_notes_off(synths);
        let accurate = score::is_strict(&p.song);
        synths.rack.accurate = accurate;
        synths.rack.max_units = if accurate { 1 } else { chips::rack::MAX_UNITS };
        let old_defs = synths.rack.set_defs(p.rack_defs.clone());
        self.rack_pans(&p, synths);
        synths.set_fx(&p);
        // the mutes buffer was sized at creation; songs with more tracks than
        // that never mute the extra ones (no allocation here)
        self.mutes.clear();
        let room = self.mutes.capacity();
        self.mutes.extend(p.routes.iter().map(|r| r.muted).take(room));
        self.setup_channels(&p, synths);
        synths.device_setup(&p, false, self.pos as Tick);
        self.next_event = p.event_index_at(self.pos as Tick);
        (self.playable.replace(p), old_defs)
    }

    /// Swap in the same song with another mix: no notes stop; pans, sends
    /// and the master level move now. The rack keeps its instrument map (the
    /// same sounds). Returns the previous song, to be freed elsewhere.
    fn set_mix(&mut self, p: Arc<Playable>, synths: &mut Synths) -> Option<Arc<Playable>> {
        self.rack_pans(&p, synths);
        synths.set_fx(&p);
        synths.gm_pan = [255; 16];
        for (ti, r) in p.routes.iter().enumerate() {
            if matches!(r.kind, RouteKind::Gm | RouteKind::Midi) && !r.shares_channel {
                synths.gm_pan(r.channel, pan_cc(p.pan_at(ti, self.pos as Tick)));
            }
        }
        synths.device_setup(&p, false, self.pos as Tick);
        self.playable.replace(p)
    }

    /// Bank, program and pan of every SoundFont channel the song uses (GM
    /// tracks, and `midi=out` tracks, which play there when the output is
    /// the speakers).
    fn setup_channels(&mut self, p: &Playable, synths: &mut Synths) {
        synths.gm_pan = [255; 16];
        for (ti, r) in p.routes.iter().enumerate() {
            if matches!(r.kind, RouteKind::Gm | RouteKind::Midi) {
                self.chan_prog[r.channel as usize & 15] = r.program;
                if let Some(gm) = synths.gm.as_mut() {
                    gm.bank_select(r.channel, r.bank);
                    gm.program_change(r.channel, r.program);
                }
                if !r.shares_channel {
                    synths.gm_pan(r.channel, pan_cc(p.pan_at(ti, self.pos as Tick)));
                }
            }
        }
    }

    /// Which tracks' chip notes the rack pans on the speakers, and where.
    fn rack_pans(&self, p: &Playable, synths: &mut Synths) {
        synths.rack.clear_track_pans();
        for (ti, _) in p.routes.iter().enumerate().filter(|(_, r)| r.panned) {
            synths.rack.set_track_pan(ti as u16, Some(p.pan_at(ti, self.pos as Tick)));
        }
    }

    fn all_notes_off(&mut self, synths: &mut Synths) {
        self.all_notes_off_and(synths, 0);
    }

    /// All notes off; the MIDI device also gets CC 123 on the channels in `mask`.
    fn all_notes_off_and(&mut self, synths: &mut Synths, mask: u16) {
        if let Some(p) = &self.playable {
            for (track, key, kind, dev) in self.active.drain(..) {
                if let Some(r) = p.routes.get(track as usize) {
                    synths.note_off(kind, r.channel, key, dev);
                }
            }
        }
        self.active.clear();
        self.end_glides(synths);
        synths.all_notes_off(mask);
    }

    /// All notes off everywhere, the MIDI device getting CC 123 on every
    /// channel the song uses as well as those that sounded (stop, output
    /// change, panic).
    fn all_notes_off_everywhere(&mut self, synths: &mut Synths) {
        let mask = self.playable.as_ref().map(|p| p.routes.iter().fold(0u16, |m, r| m | 1 << (r.channel & 15))).unwrap_or(0);
        self.all_notes_off_and(synths, mask);
    }

    /// Centre the pitch bend of every channel a glide moved.
    fn end_glides(&mut self, synths: &mut Synths) {
        for (ch, g) in self.glides.iter_mut().enumerate() {
            if g.on {
                if g.sent != 0 {
                    synths.dev_bend(ch as u8, 0);
                }
                *g = Glide::default();
            }
        }
    }

    /// Move the device's glides on by `secs` of audio.
    fn advance_glides(&mut self, secs: f32, synths: &mut Synths) {
        let range = synths.rack.bend_range.max(1.0);
        for (ch, g) in self.glides.iter_mut().enumerate() {
            if !g.on {
                continue;
            }
            g.t += secs;
            let bend = ((g.semis / range) * (g.t / GLIDE_S).min(1.0) * 8192.0).round().clamp(-8192.0, 8191.0) as i16;
            // a step of 64 is a 64th of the range: smooth enough, few messages
            if (bend - g.sent).abs() >= 64 || (g.t >= GLIDE_S && bend != g.sent) {
                g.sent = bend;
                synths.dev_bend(ch as u8, bend);
            }
        }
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
                // volume automation is read at the note's start (a held note
                // keeps its level); a MIDI device gets the velocity as written
                // and the volume as CC 7, unless its channel is another track's
                let gain = r.gain * p.volume_at(e.track as usize, e.tick);
                // on another track's channel (or channel 10 for a swapped-in
                // drum) the track's volume goes into the velocity
                let folded = r.shares_channel || e.dev_channel != r.channel;
                let dev_vel = if folded { ((vel as f32 * gain).round() as i32).clamp(1, 127) as u8 } else { vel };
                let vel = ((vel as f32 * gain).round() as i32).clamp(1, 127) as u8;
                let ch = r.channel as usize & 15;
                // a section's swap (or the end of one) changes the channel's program
                let want = e.program.unwrap_or(r.program);
                if kind == RouteKind::Gm && self.chan_prog[ch] != want {
                    self.chan_prog[ch] = want;
                    synths.gm_program(r.channel, want);
                }
                if synths.device() {
                    if r.bank != 128 {
                        synths.dev_program(r.channel, want);
                    }
                    // vibrato as the mod wheel: the note's own, else the sound's
                    synths.dev_cc(r.channel, 1, score::midi::modulation_cc(effects, r.modulation));
                    let slide = score::midi::slide_semis(effects);
                    let g = &mut self.glides[ch];
                    if let Some(semis) = slide {
                        if g.sent != 0 {
                            synths.dev_bend(r.channel, 0);
                        }
                        *g = Glide { on: true, key, semis, t: 0.0, sent: 0 };
                    } else if g.on {
                        // a plain note on the channel ends the glide
                        if g.sent != 0 {
                            synths.dev_bend(r.channel, 0);
                        }
                        *g = Glide::default();
                    }
                }
                let arp = if matches!(kind, RouteKind::Inst(_)) { e.arp } else { None };
                let dev = DevKey { key: e.dev_key, channel: e.dev_channel };
                synths.note_on(e.track, kind, r.channel, key, vel, effects, DevNote { key: e.dev_key, channel: e.dev_channel, vel: dev_vel, arp });
                if self.active.len() < self.active.capacity() {
                    self.active.push((e.track, key, kind, dev));
                }
            }
            EventKind::NoteOff { key } => {
                synths.note_off(kind, r.channel, key, DevKey { key: e.dev_key, channel: e.dev_channel });
                let g = &mut self.glides[r.channel as usize & 15];
                if g.on && g.key == key {
                    if g.sent != 0 {
                        synths.dev_bend(r.channel, 0);
                    }
                    *g = Glide::default();
                }
                if let Some(i) = self.active.iter().position(|a| (a.0, a.1) == (e.track, key)) {
                    self.active.swap_remove(i);
                }
            }
        }
    }

    fn maybe_click(&mut self, beat: i64, accent: Accent) {
        if self.metronome && beat != self.last_click_beat {
            self.last_click_beat = beat;
            #[cfg(test)]
            self.click_log.push((beat, accent));
            self.click.trigger(self.sample_rate, accent);
        }
    }

    /// The volume and pan lanes at the playhead, once per block: CC 7 and
    /// CC 10 to the MIDI device and CC 10 to the SoundFont, each only when
    /// its value changed (a flat lane sends nothing). Tracks without lanes
    /// keep the values set when playback started.
    fn lanes(&mut self, p: &Playable, synths: &mut Synths) {
        let tick = self.pos as Tick;
        let (device, local) = (synths.device(), synths.local());
        for (ti, r) in p.routes.iter().enumerate() {
            let (vol, pan) = p.has_lanes(ti);
            if pan && r.panned {
                // the rack pans the track's own chip units on the speakers
                synths.rack.set_track_pan(ti as u16, Some(p.pan_at(ti, tick)));
            }
            if r.shares_channel {
                continue;
            }
            let ch = r.channel & 15;
            if pan {
                let v = pan_cc(p.pan_at(ti, tick));
                if local && matches!(r.kind, RouteKind::Gm | RouteKind::Midi) {
                    synths.gm_pan(ch, v);
                }
                if device && synths.lane_sent[ch as usize][1] != v {
                    synths.lane_sent[ch as usize][1] = v;
                    synths.dev_cc(ch, 10, v);
                }
            }
            if vol && device {
                let v = p.device_volume(ti, tick);
                if synths.lane_sent[ch as usize][0] != v {
                    synths.lane_sent[ch as usize][0] = v;
                    synths.dev_cc(ch, 7, v);
                }
            }
        }
    }

    /// Advance transport and render `out.len()/2` frames.
    fn render(&mut self, out: &mut [f32], synths: &mut Synths) {
        let total = out.len() / 2;
        if !self.playing || self.playable.is_none() {
            synths.render_add(out);
            synths.step_arps();
            self.click.render_add(out);
            return;
        }
        let p = self.playable.clone().unwrap();
        self.lanes(&p, synths);
        let mut done = 0usize;
        // count-in: click through the bar without moving the song
        if self.countin > 0.0 {
            let bpm = p.song.bpm_at(self.pos as Tick);
            let tpf = bpm / 60.0 * PPQ as f64 / self.sample_rate;
            let total_ticks = self.countin_total;
            // one bar of the signature at the record point, in its own clicks
            let sig = p.song.sig_at(self.pos as Tick);
            let unit = sig.click_ticks() as f64;
            while done < total && self.countin > 0.0 {
                let elapsed = total_ticks - self.countin;
                let beat = (elapsed / unit).floor() as i64;
                self.maybe_click(-1000 - beat, sig.click_accent(beat.rem_euclid(sig.num.max(1) as i64) as u32));
                let to_next_beat = ((beat + 1) as f64 * unit - elapsed).max(1e-6);
                let frames = ((to_next_beat.min(self.countin)) / tpf).ceil().max(1.0) as usize;
                let frames = frames.min(total - done);
                synths.render_add(&mut out[done * 2..(done + frames) * 2]);
                synths.step_arps();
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
            // the notes due now first, then the arpeggio steps due now
            if p.events.get(self.next_event).is_some_and(|e| (e.tick as f64) <= self.pos) {
                self.fire(self.next_event, synths);
                self.next_event += 1;
                continue;
            }
            synths.step_arps();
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
            // a MIDI device's arpeggio steps on time: split at the next one
            if let Some(secs) = synths.next_arp_step() {
                let t = self.pos + secs * self.sample_rate * tpf;
                if t < boundary && t > self.pos {
                    boundary = t;
                    hit_loop = false;
                }
            }
            // metronome: split at the next click so clicks land on the
            // beat; each bar clicks its own signature's beats
            if self.metronome {
                let (click, accent) = p.song.click_at_or_after(self.pos.floor());
                if click as f64 <= self.pos && self.pos - (click as f64) < 1.0 {
                    self.maybe_click(click as i64, accent);
                }
                let (next, _) = p.song.click_at_or_after(self.pos.floor() + 1.0);
                let next_beat_tick = next as f64;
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
                self.advance_glides((frames as f64 / self.sample_rate) as f32, synths);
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
                let tail = p.end_tick as f64 + p.song.sig_at(p.end_tick).bar_ticks() as f64;
                if self.pos > tail {
                    self.playing = false;
                    synths.render_add(&mut out[done * 2..]);
                    return;
                }
            }
        }
    }
}

/// A 3-byte MIDI message for the external output thread.
pub type MidiMsg = [u8; 3];

/// A MIDI message and when the output thread should send it. The audio
/// thread stamps it with the time its sample position will be heard: the
/// block's start plus the frames rendered before it, plus the device delay
/// in [`Output::Both`] (the speakers hear a block about one buffer after it
/// is rendered, so without the delay the device would play a buffer early).
#[derive(Debug, Clone, Copy)]
pub struct MidiEvent {
    pub msg: MidiMsg,
    pub due: std::time::Instant,
}

/// All synths living on the audio thread.
pub struct Synths {
    /// Boxed so the synth can arrive later through a command (the SoundFont
    /// loads on a thread) as a pointer move.
    pub gm: Option<Box<GmSynth>>,
    pub rack: Rack,
    pub chips: Vec<Box<dyn chips::ChipSynth>>,
    /// Ring to the MIDI output thread (None = no port open).
    pub midi: Option<rtrb::Producer<MidiEvent>>,
    /// Where notes go (see [`Output`]).
    pub output: Output,
    /// What the MIDI device was last sent per channel, so a song swap only
    /// sends what changed (255: unknown): program, bank (CC 0), mod (CC 1),
    /// volume (CC 7), pan (CC 10), reverb (CC 91), chorus (CC 93).
    dev_prog: [u8; 16],
    dev_cc: [[u8; 6]; 16],
    /// Channels the device got a note-on on since their last CC 123.
    dev_used: u16,
    /// Arpeggios stepping on the device (fixed size: no allocation).
    dev_arps: [DevArp; DEV_ARPS],
    /// The device's CC 7 and CC 10 per channel as the volume and pan lanes
    /// last set them (255: unknown), so a flat lane sends nothing and a live
    /// controller is not overridden until the lane moves.
    lane_sent: [[u8; 2]; 16],
    /// CC 10 last sent on each SoundFont channel (255: unknown).
    gm_pan: [u8; 16],
    sample_rate: f64,
    /// The audio buffer in frames (the automatic device delay).
    buffer_frames: u32,
    /// The device delay chosen in Setup (None: `buffer_frames`).
    delay_override: Option<u32>,
    /// When the block being rendered started, and the frames of it rendered
    /// so far: a message's due time is `block_start + block_offset` (+ the delay).
    block_start: std::time::Instant,
    block_offset: u32,
    /// The song's reverb and chorus and their send buses.
    pub fx: Fx,
}

/// Frames the effects process at once (their send buses' size).
const FX_CHUNK: usize = 1024;

/// The shared reverb and chorus, their send buses, and the master stage.
pub struct Fx {
    pub reverb: crate::fx::Reverb,
    pub chorus: crate::fx::Chorus,
    /// Interleaved stereo send buses, [`FX_CHUNK`] frames.
    rev: Vec<f32>,
    cho: Vec<f32>,
    /// The song has sends: everything renders through the buses.
    pub enabled: bool,
    /// `master:` as a gain.
    pub master: f32,
    pub limiter: crate::fx::Limiter,
}

impl Fx {
    fn new(sample_rate: u32) -> Fx {
        Fx { reverb: crate::fx::Reverb::new(sample_rate), chorus: crate::fx::Chorus::new(sample_rate), rev: vec![0.0; FX_CHUNK * 2], cho: vec![0.0; FX_CHUNK * 2], enabled: false, master: 1.0, limiter: crate::fx::Limiter::new(sample_rate) }
    }

    /// The buses are in use: the song sends, or a tail still rings.
    fn active(&self) -> bool {
        self.enabled || self.reverb.ringing() || self.chorus.ringing()
    }

    /// Ringing (the WAV render waits for the tail).
    pub fn ringing(&self) -> bool {
        self.reverb.ringing() || self.chorus.ringing()
    }
}

/// CC 10 for a pan of -1..1 (the MIDI export's mapping).
fn pan_cc(pan: f32) -> u8 {
    score::midi::pan_cc(pan)
}

/// What a MIDI device gets for a note: its key (see
/// [`crate::playable::DevKeys`]), its velocity, and an arpeggio to step.
#[derive(Debug, Clone, Copy)]
pub struct DevNote {
    pub key: u8,
    /// The device channel (the track's, or 9 for a swapped-in drum).
    pub channel: u8,
    pub vel: u8,
    pub arp: Option<Arp>,
}

/// The key and channel a MIDI device got for a note, so its note-off
/// goes to the same place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DevKey {
    pub key: u8,
    pub channel: u8,
}

/// An arpeggio sounding on the MIDI device: note `base` on `channel`
/// plays `cur` now, stepping as the chip rack would (60 Hz frames).
#[derive(Debug, Clone, Copy, Default)]
struct DevArp {
    on: bool,
    channel: u8,
    base: u8,
    cur: u8,
    vel: u8,
    steps: [i8; 16],
    n: u8,
    speed: u8,
    step: u8,
    /// Seconds since the note started.
    t: f64,
}

/// Arpeggios the device can step at once; more play their first key only.
const DEV_ARPS: usize = 32;

impl DevArp {
    fn key(&self, step: u8) -> u8 {
        (self.base as i32 + self.steps[step as usize % self.n.max(1) as usize] as i32).clamp(0, 127) as u8
    }
    /// Seconds a step lasts.
    fn step_secs(&self) -> f64 {
        self.speed.max(1) as f64 / chips::instrument::FRAME_HZ as f64
    }
}

impl Synths {
    fn new(gm: Option<Box<GmSynth>>, rack: Rack, sample_rate: u32, buffer_frames: u32) -> Synths {
        Synths { gm, rack, chips: Vec::new(), midi: None, output: Output::Local, dev_prog: [255; 16], dev_cc: [[255; 6]; 16], dev_used: 0, sample_rate: sample_rate.max(1) as f64, buffer_frames, delay_override: None, block_start: std::time::Instant::now(), block_offset: 0, dev_arps: [DevArp::default(); DEV_ARPS], lane_sent: [[255; 2]; 16], gm_pan: [255; 16], fx: Fx::new(sample_rate) }
    }

    /// CC 10 on a SoundFont channel when it differs from the last one sent.
    fn gm_pan(&mut self, channel: u8, value: u8) {
        let ch = channel as usize & 15;
        if self.gm_pan[ch] != value {
            self.gm_pan[ch] = value;
            self.gm_cc(ch as u8, 10, value);
        }
    }

    /// Send the arpeggio steps that are due: the previous step's key off,
    /// the next one's on. Called after the notes due at the same moment
    /// fired, so a note that ends on a step boundary does not step first.
    fn step_arps(&mut self) {
        if !self.device() {
            return;
        }
        for i in 0..DEV_ARPS {
            let mut a = self.dev_arps[i];
            if !a.on {
                continue;
            }
            // a hair of slack so a block ending exactly on a boundary steps
            let step = (((a.t + 1e-7) / a.step_secs()).floor() as u64 % a.n.max(1) as u64) as u8;
            if step != a.step {
                a.step = step;
                let key = a.key(step);
                if key != a.cur {
                    self.midi_send([0x80 | a.channel, a.cur, 0]);
                    self.midi_send([0x90 | a.channel, key, a.vel]);
                    a.cur = key;
                }
            }
            self.dev_arps[i] = a;
        }
    }

    /// Seconds until the next arpeggio step on the device (None: no arpeggio).
    fn next_arp_step(&self) -> Option<f64> {
        if !self.device() {
            return None;
        }
        self.dev_arps.iter().filter(|a| a.on).map(|a| (((a.t + 1e-7) / a.step_secs()).floor() + 1.0) * a.step_secs() - a.t).reduce(f64::min)
    }

    /// Move the device's arpeggios' clocks on by `secs` (the steps go out
    /// in [`Synths::step_arps`]).
    fn advance_arps(&mut self, secs: f64) {
        for a in self.dev_arps.iter_mut().filter(|a| a.on) {
            a.t += secs;
        }
    }

    /// Frames the device waits for in [`Output::Both`] (0 otherwise).
    pub fn device_delay(&self) -> u32 {
        if self.output == Output::Both {
            match self.delay_override {
                Some(ms) => (ms as f64 * self.sample_rate / 1000.0).round() as u32,
                None => self.buffer_frames,
            }
        } else {
            0
        }
    }

    /// The local synths play: the output is the speakers (or both), or the
    /// MIDI device is not attached.
    fn local(&self) -> bool {
        self.output != Output::Midi || self.midi.is_none()
    }

    /// The MIDI device plays: the output includes it and a port is attached.
    pub fn device(&self) -> bool {
        self.output != Output::Local && self.midi.is_some()
    }

    #[allow(clippy::too_many_arguments)]
    fn note_on(&mut self, track: u16, kind: RouteKind, channel: u8, key: u8, vel: u8, effects: &[(String, String)], dev: DevNote) {
        if self.device() {
            let ch = dev.channel & 15;
            self.dev_used |= 1 << ch;
            let vel = dev.vel.clamp(1, 127);
            let mut first = dev.key & 127;
            if let Some(arp) = dev.arp {
                if let Some(slot) = self.dev_arps.iter_mut().find(|a| !a.on) {
                    *slot = DevArp { on: true, channel: ch, base: dev.key & 127, cur: 0, vel, steps: arp.steps, n: arp.n, speed: arp.speed, step: 0, t: 0.0 };
                    first = slot.key(0);
                    slot.cur = first;
                }
            }
            self.midi_send([0x90 | ch, first, vel]);
        }
        if !self.local() {
            return;
        }
        match kind {
            RouteKind::Gm | RouteKind::Midi => {
                if let Some(g) = self.gm.as_mut() {
                    g.note_on(channel, key, vel)
                }
            }
            RouteKind::Inst(id) => self.rack.note_on_track(track, id, key, vel, effects),
            RouteKind::Chip(i) => {
                if let Some(c) = self.chips.get_mut(i as usize) {
                    c.note_on(channel, key, vel)
                }
            }
        }
    }
    fn note_off(&mut self, kind: RouteKind, channel: u8, key: u8, dev: DevKey) {
        if self.device() {
            let (ch, dev_key) = (dev.channel & 15, dev.key);
            // an arpeggio's note-off ends the key it is on
            let arp = self.dev_arps.iter().position(|a| a.on && a.channel == ch && a.base == dev_key & 127);
            let off = match arp {
                Some(i) => {
                    self.dev_arps[i].on = false;
                    self.dev_arps[i].cur
                }
                None => dev_key & 127,
            };
            self.midi_send([0x80 | ch, off, 0]);
        }
        // local voices get their note-off whatever the output: one may have
        // started before the output changed
        match kind {
            RouteKind::Gm | RouteKind::Midi => {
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
    /// Program change on a SoundFont channel.
    fn gm_program(&mut self, channel: u8, program: u8) {
        if let Some(g) = self.gm.as_mut() {
            g.program_change(channel, program);
        }
    }
    /// A control change to the SoundFont's channel.
    fn gm_cc(&mut self, channel: u8, cc: u8, value: u8) {
        if let Some(g) = self.gm.as_mut() {
            g.control_change(channel, cc, value);
        }
    }
    /// Program change on the device's channel, when it differs from the last one sent.
    fn dev_program(&mut self, channel: u8, program: u8) {
        let ch = channel as usize & 15;
        if self.device() && self.dev_prog[ch] != program & 127 {
            self.dev_prog[ch] = program & 127;
            self.midi_send([0xC0 | ch as u8, program & 127, 0]);
        }
    }
    /// A control change on the device's channel; bank, mod, volume and pan
    /// only when they differ from the last value sent.
    fn dev_cc(&mut self, channel: u8, cc: u8, value: u8) {
        if !self.device() {
            return;
        }
        let ch = channel as usize & 15;
        let slot = match cc {
            0 => Some(0),
            1 => Some(1),
            7 => Some(2),
            10 => Some(3),
            91 => Some(4),
            93 => Some(5),
            _ => None,
        };
        if let Some(i) = slot {
            if self.dev_cc[ch][i] == value & 127 {
                return;
            }
            self.dev_cc[ch][i] = value & 127;
            if cc == 0 {
                // a new bank takes effect with the next program change
                self.dev_prog[ch] = 255;
            }
        }
        self.midi_send([0xB0 | ch as u8, cc, value & 127]);
    }
    /// Pitch bend on the device's channel, -8192..=8191.
    fn dev_bend(&mut self, channel: u8, value: i16) {
        if self.device() {
            let b = (value.clamp(-8192, 8191) as i32 + 8192) as u16;
            self.midi_send([0xE0 | (channel & 15), (b & 0x7f) as u8, (b >> 7) as u8]);
        }
    }
    /// Bank, program, volume, pan, sends, mod and bend range of every channel the
    /// song uses, on the MIDI device. `force` sends them all (playback starts,
    /// the device became the output); otherwise only what changed (a song
    /// edit, a track's new sound).
    fn device_setup(&mut self, p: &Playable, force: bool, tick: Tick) {
        if !self.device() {
            return;
        }
        if force {
            self.dev_prog = [255; 16];
            self.dev_cc = [[255; 6]; 16];
        }
        let semis = self.rack.bend_range.round().clamp(1.0, 12.0) as u8;
        for (ti, r) in p.routes.iter().enumerate() {
            let ch = r.channel & 15;
            let fresh = self.dev_prog[ch as usize] == 255 && self.dev_cc[ch as usize][2] == 255;
            self.dev_cc(ch, 0, if r.bank < 128 { r.bank } else { 0 });
            self.dev_program(ch, r.program);
            if !r.shares_channel {
                // the channel's volume and pan are its first track's
                let (vol, pan) = (p.device_volume(ti, tick), pan_cc(p.pan_at(ti, tick)));
                self.lane_sent[ch as usize] = [vol, pan];
                self.dev_cc(ch, 7, vol);
                self.dev_cc(ch, 10, pan);
                // the sends as CC 91 / CC 93 when the song has any (or the
                // device was given one before: back to 0 when they go)
                for (k, cc) in [(0usize, 91u8), (1, 93)] {
                    if p.fx.any_send || !matches!(self.dev_cc[ch as usize][4 + k], 0 | 255) {
                        self.dev_cc(ch, cc, score::midi::send_cc(r.sends[k]));
                    }
                }
            }
            self.dev_cc(ch, 1, r.modulation);
            if fresh {
                // RPN 0 (pitch bend sensitivity), then the null RPN
                for (cc, v) in [(101, 0), (100, 0), (6, semis), (38, 0), (101, 127), (100, 127)] {
                    self.midi_send([0xB0 | ch, cc, v]);
                }
            }
        }
    }
    fn midi_send(&mut self, msg: MidiMsg) {
        if self.midi.is_none() {
            return;
        }
        let frames = self.block_offset as u64 + self.device_delay() as u64;
        let due = self.block_start + std::time::Duration::from_nanos((frames as f64 * 1e9 / self.sample_rate) as u64);
        if let Some(tx) = self.midi.as_mut() {
            let _ = tx.push(MidiEvent { msg, due });
        }
    }

    /// Silence the local synths, and on the MIDI device send CC 123 on the
    /// channels that sounded and those in `mask`.
    fn all_notes_off(&mut self, mask: u16) {
        if let Some(g) = self.gm.as_mut() {
            g.all_notes_off();
        }
        self.rack.all_notes_off();
        if self.device() {
            for i in 0..DEV_ARPS {
                let a = self.dev_arps[i];
                if a.on {
                    self.midi_send([0x80 | a.channel, a.cur, 0]);
                }
            }
            let chans = self.dev_used | mask;
            for ch in 0..16u8 {
                if chans & (1 << ch) != 0 {
                    self.midi_send([0xB0 | ch, 123, 0]);
                }
            }
            self.dev_used = 0;
        }
        for a in &mut self.dev_arps {
            a.on = false;
        }
        for c in &mut self.chips {
            c.all_notes_off();
        }
    }
    fn render_add(&mut self, out: &mut [f32]) {
        if self.fx.active() {
            self.render_add_fx(out);
        } else {
            // a song without sends: exactly the mix it had before the effects
            if let Some(g) = self.gm.as_mut() {
                g.render_add(out);
            }
            self.rack.render_add(out);
            for c in &mut self.chips {
                c.render_add(out);
            }
        }
        let frames = out.len() / 2;
        self.block_offset += frames as u32;
        self.advance_arps(frames as f64 / self.sample_rate);
    }
}

impl Synths {
    /// The mix with the send buses: SoundFont and chips add their sends,
    /// then the reverb and the chorus add their output.
    fn render_add_fx(&mut self, out: &mut [f32]) {
        for chunk in out.chunks_mut(FX_CHUNK * 2) {
            let n = chunk.len();
            let (rev, cho) = (&mut self.fx.rev[..n], &mut self.fx.cho[..n]);
            rev.fill(0.0);
            cho.fill(0.0);
            if let Some(g) = self.gm.as_mut() {
                g.render_add_sends(chunk, rev, cho);
            }
            self.rack.render_add_sends(chunk, rev, cho);
            for c in &mut self.chips {
                c.render_add(chunk);
            }
            self.fx.reverb.process_add(rev, chunk);
            self.fx.chorus.process_add(cho, chunk);
        }
    }

    /// Each track's sends on the SoundFont's channels and in the rack, the
    /// reverb's room and the master level (a song swap; nothing allocates).
    fn set_fx(&mut self, p: &Playable) {
        let fx = p.fx;
        if self.fx.reverb.kind() != fx.reverb || self.fx.reverb.time() != fx.reverb_time {
            self.fx.reverb.set(fx.reverb, fx.reverb_time);
        }
        self.fx.enabled = fx.any_send;
        self.fx.master = fx.master;
        self.rack.clear_track_sends();
        let mut chan = [[0f32; 2]; 16];
        for (ti, r) in p.routes.iter().enumerate() {
            if r.sends != [0.0; 2] {
                self.rack.set_track_sends(ti as u16, r.sends);
            }
            let c = &mut chan[r.channel as usize & 15];
            *c = [c[0].max(r.sends[0]), c[1].max(r.sends[1])];
        }
        if let Some(g) = self.gm.as_mut() {
            for (ch, [rev, cho]) in chan.into_iter().enumerate() {
                g.set_sends(ch as u8, rev, cho);
            }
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
    /// Scratch for the chip tracks' levels, [`METER_TRACKS`] of them.
    meters: Vec<f32>,
    /// Offline stems: no master limiter and no clamp, so the stems of a
    /// song add up to its unlimited mix (see [`AudioEngine::set_unlimited`]).
    unlimited: bool,
}

impl AudioEngine {
    fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::Play => {
                self.seq.playing = true;
                if let Some(p) = self.seq.playable.clone() {
                    self.seq.next_event = p.event_index_at(self.seq.pos as Tick);
                    self.synths.device_setup(&p, true, self.seq.pos as Tick);
                }
            }
            Command::PlayCountIn(ticks) => {
                self.seq.countin = ticks as f64;
                self.seq.countin_total = ticks as f64;
                self.seq.last_click_beat = i64::MIN;
                self.seq.playing = true;
                if let Some(p) = self.seq.playable.clone() {
                    self.seq.next_event = p.event_index_at(self.seq.pos as Tick);
                    self.synths.device_setup(&p, true, self.seq.pos as Tick);
                }
            }
            Command::Stop => {
                self.seq.playing = false;
                self.seq.countin = 0.0;
                self.seq.all_notes_off_everywhere(&mut self.synths);
            }
            Command::SetMetronome(on) => self.seq.metronome = on,
            Command::SetOutput(o) => {
                // notes sounding where sound went until now stop there
                self.seq.all_notes_off_everywhere(&mut self.synths);
                self.synths.output = o;
                if let Some(p) = self.seq.playable.clone() {
                    self.synths.device_setup(&p, true, self.seq.pos as Tick);
                }
            }
            Command::SetMidiOut(p) => {
                self.seq.all_notes_off_everywhere(&mut self.synths);
                if let Some(old) = std::mem::replace(&mut self.synths.midi, p) {
                    self.discard(Trash::MidiOut(old));
                }
                if let Some(pl) = self.seq.playable.clone() {
                    self.synths.device_setup(&pl, true, self.seq.pos as Tick);
                }
            }
            Command::SetDeviceDelay(frames) => self.synths.delay_override = frames,
            Command::Seek(t) => self.seq.seek(t, &mut self.synths),
            Command::SetLoop(l) => self.seq.looping = l,
            Command::FreeRun(on) => self.seq.free_run = on,
            Command::SetSongMix(p) => {
                let same = self.seq.playable.as_ref().is_some_and(|o| o.events.len() == p.events.len() && o.end_tick == p.end_tick && o.routes.len() == p.routes.len());
                if same {
                    if let Some(old) = self.seq.set_mix(p, &mut self.synths) {
                        self.discard(Trash::Song(old));
                    }
                } else {
                    self.handle(Command::SetSong(p));
                }
            }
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
                            let g = &mut self.seq.glides[ch as usize & 15];
                            if g.on && g.sent != 0 {
                                self.synths.dev_bend(ch, 0);
                            }
                            if g.on {
                                *g = Glide::default();
                            }
                            let mut i = 0;
                            while i < self.seq.active.len() {
                                if self.seq.active[i].0 == t {
                                    let (_, key, kind, dev) = self.seq.active.swap_remove(i);
                                    self.synths.note_off(kind, ch, key, dev);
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
                        let scaled = ((vel as f32 * gain).round() as i32).clamp(1, 127) as u8;
                        let dev = DevNote { key: r.dev_keys.map(key), channel: r.channel, vel: if r.shares_channel { scaled } else { vel }, arp: r.arp };
                        self.synths.note_on(track, r.kind, r.channel, key, scaled, &[], dev);
                    }
                } else {
                    self.synths.note_on(track, RouteKind::Gm, 0, key, vel, &[], DevNote { key, channel: 0, vel, arp: None });
                }
            }
            Command::NoteOff { track, key } => {
                if let Some(p) = &self.seq.playable {
                    if let Some(r) = p.routes.get(track as usize) {
                        self.synths.note_off(r.kind, r.channel, key, DevKey { key: r.dev_keys.map(key), channel: r.channel });
                    }
                } else {
                    self.synths.note_off(RouteKind::Gm, 0, key, DevKey { key, channel: 0 });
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
                    self.seq.setup_channels(&p, &mut self.synths);
                    self.synths.set_fx(&p);
                }
                let semis = self.synths.rack.bend_range.round() as u8;
                if semis != 2 {
                    self.handle(Command::SetBendRange(semis));
                }
            }
            Command::SetBendRange(semis) => {
                let semis = semis.clamp(1, 12);
                self.synths.rack.bend_range = semis as f32;
                let device_mask = match &self.seq.playable {
                    Some(p) if self.synths.device() => p.routes.iter().fold(0u16, |m, r| m | 1 << (r.channel & 15)),
                    _ => 0,
                };
                for ch in 0..16u8 {
                    // RPN 0 (pitch bend sensitivity), then the null RPN
                    for (cc, v) in [(101, 0), (100, 0), (6, semis), (38, 0), (101, 127), (100, 127)] {
                        self.synths.gm_cc(ch, cc, v);
                        if device_mask & (1 << ch) != 0 {
                            self.synths.dev_cc(ch, cc, v);
                        }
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
                self.seq.all_notes_off_everywhere(&mut self.synths);
                self.synths.rack.reset_live();
                self.synths.fx.reverb.clear();
                self.synths.fx.chorus.clear();
                let device_mask = match &self.seq.playable {
                    Some(p) if self.synths.device() => p.routes.iter().fold(0u16, |m, r| m | 1 << (r.channel & 15)),
                    _ => 0,
                };
                for ch in 0..16u8 {
                    self.synths.gm_cc(ch, 121, 0);
                    if device_mask & (1 << ch) != 0 {
                        // reset all controllers; CC 7 and CC 10 go back to the track's
                        self.synths.dev_cc(ch, 121, 0);
                        self.synths.dev_bend(ch, 0);
                    }
                }
                if let Some(p) = self.seq.playable.clone() {
                    self.synths.device_setup(&p, true, self.seq.pos as Tick);
                }
            }
        }
    }

    /// A live controller on `track`: the rack keeps it per track (the
    /// track's chip notes, section swaps included); a GM or `midi=out` track
    /// also gets the message on the SoundFont's channel, and with a MIDI
    /// device as the output every track gets it on its device channel.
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
        let ch = r.channel & 15;
        let soundfont = matches!(r.kind, RouteKind::Gm | RouteKind::Midi);
        match ctl {
            Control::Bend(v) => {
                let b = (v.clamp(-8192, 8191) as i32 + 8192) as u16;
                self.synths.dev_bend(ch, v);
                if soundfont {
                    if let Some(g) = self.synths.gm.as_mut() {
                        g.pitch_bend(ch, b);
                    }
                }
            }
            Control::Mod(v) | Control::Volume(v) | Control::Expression(v) => {
                let cc = match ctl {
                    Control::Mod(_) => 1,
                    Control::Volume(_) => 7,
                    _ => 11,
                };
                self.synths.dev_cc(ch, cc, v.min(127));
                if soundfont {
                    self.synths.gm_cc(ch, cc, v.min(127));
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

    /// The meters: each track's level (a SoundFont channel's measured peak,
    /// a chip track's channels' levels) and the output's peaks, scaled like
    /// the output. Allocation-free.
    fn meter(&mut self, out: &[f32], master: f32) {
        let mut l = 0f32;
        let mut r = 0f32;
        for f in out.chunks_exact(2) {
            l = l.max(f[0].abs());
            r = r.max(f[1].abs());
        }
        store_max(&self.status.out_peak[0], l);
        store_max(&self.status.out_peak[1], r);
        let scale = self.gain * master;
        let mut chan = [0f32; 16];
        if let Some(g) = self.synths.gm.as_mut() {
            g.take_channel_peaks(&mut chan);
        }
        let levels = &mut self.meters;
        levels.fill(0.0);
        self.synths.rack.for_each_note_level(|t, v| {
            if let Some(x) = levels.get_mut(t as usize) {
                *x += v;
            }
        });
        let Some(p) = self.seq.playable.as_ref() else { return };
        for (ti, r) in p.routes.iter().enumerate().take(METER_TRACKS) {
            let v = match r.kind {
                RouteKind::Gm | RouteKind::Midi => chan[r.channel as usize & 15] + levels[ti],
                _ => levels[ti] + if self.seq.active.iter().any(|a| a.0 as usize == ti && matches!(a.2, RouteKind::Gm | RouteKind::Midi)) { chan[r.channel as usize & 15] } else { 0.0 },
            };
            if v > 0.0 {
                store_max(&self.status.track_levels[ti], (v * scale).min(4.0));
            }
        }
    }

    /// The effects are still ringing (a WAV render adds the tail).
    pub fn fx_ringing(&self) -> bool {
        self.synths.fx.ringing()
    }

    /// Leave out the master limiter and the clamp to full scale (offline
    /// renders only: the stems of an export, which must add up to the mix;
    /// a limiter acting on the sum cannot be split between them).
    pub fn set_unlimited(&mut self, on: bool) {
        self.unlimited = on;
    }

    /// The song sends to the effects.
    pub fn fx_enabled(&self) -> bool {
        self.synths.fx.enabled
    }

    /// The chip rack, for offline renders that read the chips' state (the
    /// NSF export). Not for the audio callback's owner to use while playing.
    pub fn rack_mut(&mut self) -> &mut Rack {
        &mut self.synths.rack
    }

    /// Fill `out` (interleaved stereo f32). Call from the audio callback.
    pub fn render(&mut self, out: &mut [f32]) {
        let t0 = std::time::Instant::now();
        self.synths.block_start = t0;
        self.synths.block_offset = 0;
        while let Ok(cmd) = self.rx.pop() {
            self.handle(cmd);
        }
        out.fill(0.0);
        self.seq.render(out, &mut self.synths);
        let master = self.synths.fx.master;
        for s in out.iter_mut() {
            *s *= self.gain;
        }
        if master != 1.0 {
            for s in out.iter_mut() {
                *s *= master;
            }
        }
        // below full scale the limiter changes nothing (a song that never
        // reaches it renders the samples it did before there was one)
        let least = if self.unlimited { 1.0 } else { self.synths.fx.limiter.process(out) };
        if !self.unlimited {
            for s in out.iter_mut() {
                *s = s.clamp(-1.0, 1.0);
            }
        }
        if least < 1.0 {
            self.status.clipped.store(true, Ordering::Relaxed);
        }
        store_min(&self.status.master_limit, least);
        store_min(&self.status.rack_limit, self.synths.rack.limiter_gain());
        self.meter(out, master);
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
        for (_, key, _, _) in &self.seq.active {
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
    let engine = AudioEngine { seq: Sequencer::new(sample_rate), synths: Synths::new(gm.map(Box::new), rack, sample_rate, buffer_frames), rx, trash: trash_tx, status: status.clone(), gain: 0.8, meters: vec![0.0; METER_TRACKS], unlimited: false };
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

    /// The clicks of a song of 4/4, 3/4 and 6/8 bars played with the
    /// metronome on (an empty track to the end of bar 4).
    fn clicks_of(changes: Vec<TimeChange>, countin: Option<Tick>) -> Vec<(i64, Accent)> {
        let mut song = Song { time_changes: changes, ..Default::default() };
        let mut t = Track::new("a", 0, 0);
        let end = song.tick_of_bar(5);
        t.notes.push(Note::new(end - 10, 5, 60, 1));
        song.tracks.push(t);
        let mut p = Playable::new(Arc::new(song));
        for r in &mut p.routes { r.kind = RouteKind::Chip(0); }
        let (mut eng, mut h) = create(48000, 256, None);
        eng.synths.chips.push(Box::new(Rec(Default::default())));
        h.send(Command::SetSong(Arc::new(p)));
        h.send(Command::SetMetronome(true));
        h.send(match countin { Some(t) => Command::PlayCountIn(t), None => Command::Play });
        let mut buf = vec![0f32; 512];
        for _ in 0..(48000 * 12 / 256) { eng.render(&mut buf); }
        eng.seq.click_log.clone()
    }

    #[test]
    fn the_click_accents_each_bars_first_beat_in_its_own_signature() {
        let q = PPQ as i64;
        let three = TimeSig { num: 3, den: 4 };
        let six = TimeSig { num: 6, den: 8 };
        // bar 1 4/4, bar 2 3/4, bars 3-4 6/8
        let log = clicks_of(vec![TimeChange::new(2, three), TimeChange::new(3, six)], None);
        let at = |t: i64| log.iter().find(|c| c.0 == t).map(|c| c.1);
        assert_eq!((0..4).map(|k| at(k * q)).collect::<Vec<_>>(), vec![Some(Accent::Bar), Some(Accent::Beat), Some(Accent::Beat), Some(Accent::Beat)]);
        assert_eq!((4..7).map(|k| at(k * q)).collect::<Vec<_>>(), vec![Some(Accent::Bar), Some(Accent::Beat), Some(Accent::Beat)]);
        // 6/8: six eighths from 7 q, the fourth lighter-accented
        let eighths: Vec<Option<Accent>> = (0..6).map(|k| at(7 * q + k * q / 2)).collect();
        use Accent::*;
        assert_eq!(eighths, vec![Some(Bar), Some(Beat), Some(Beat), Some(Group), Some(Beat), Some(Beat)]);
        assert_eq!(at(10 * q), Some(Bar), "the second 6/8 bar");
        assert_eq!(log.iter().filter(|c| c.0 >= 0 && c.0 < 13 * q).count(), 4 + 3 + 12);
        // a count-in of one 6/8 bar from bar 3
        let song = Song { time_changes: vec![TimeChange::new(2, six)], ..Default::default() };
        assert_eq!(song.bar_ticks(2), 3 * PPQ as Tick);
        let log = clicks_of(vec![TimeChange::new(1, six)], Some(3 * PPQ as Tick));
        let count: Vec<Accent> = log.iter().filter(|c| c.0 <= -1000).map(|c| c.1).collect();
        assert_eq!(count, vec![Bar, Beat, Beat, Group, Beat, Beat]);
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

    /// An engine with a MIDI ring attached (no port: the test reads the
    /// ring the port's thread would drain), the output set and `song` loaded.
    fn device_engine(song: score::Song, output: Output) -> (AudioEngine, EngineHandle, rtrb::Consumer<MidiEvent>) {
        let (mut eng, mut h) = create(48000, 256, None);
        let (tx, rx) = rtrb::RingBuffer::new(8192);
        h.send(Command::SetMidiOut(Some(tx)));
        h.send(Command::SetOutput(output));
        h.send(Command::SetSong(Arc::new(Playable::new(Arc::new(song)))));
        let mut buf = vec![0f32; 512];
        eng.render(&mut buf);
        (eng, h, rx)
    }

    fn drain(rx: &mut rtrb::Consumer<MidiEvent>) -> Vec<MidiMsg> {
        drain_timed(rx).into_iter().map(|e| e.msg).collect()
    }

    fn drain_timed(rx: &mut rtrb::Consumer<MidiEvent>) -> Vec<MidiEvent> {
        let mut v = Vec::new();
        while let Ok(m) = rx.pop() {
            v.push(m);
        }
        v
    }

    /// Render `secs` seconds; returns the output's peak.
    fn run(eng: &mut AudioEngine, secs: f64) -> f32 {
        let mut buf = vec![0f32; 512];
        let mut peak = 0f32;
        for _ in 0..(secs * 48000.0 / 256.0) as usize {
            eng.render(&mut buf);
            peak = buf.iter().fold(peak, |p, s| p.max(s.abs()));
        }
        peak
    }

    /// FNV-1a of a render's sample bits.
    fn render_hash(song: score::Song, secs: f64) -> u64 {
        let (mut eng, mut h) = create(48000, 256, None);
        h.send(Command::SetSong(Arc::new(Playable::new(Arc::new(song)))));
        h.send(Command::Play);
        let mut buf = vec![0f32; 512];
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        let mut peak = 0f32;
        for _ in 0..(secs * 48000.0 / 256.0) as usize {
            eng.render(&mut buf);
            peak = buf.iter().fold(peak, |p, s| p.max(s.abs()));
            for s in &buf {
                hash = (hash ^ s.to_bits() as u64).wrapping_mul(0x100_0000_01b3);
            }
        }
        assert!(peak > 0.05, "the render sounds");
        hash
    }

    #[test]
    fn centred_chip_songs_render_bit_identical_to_before_track_pan() {
        // hashes taken with the rack as it was before chip tracks could be
        // panned (wave K): a song whose tracks are all centred must not change
        let got: Vec<u64> = ["nes", "gameboy", "c64", "atari"].iter().map(|c| render_hash(crate::presets::demo_song(c), 3.0)).collect();
        assert_eq!(got, [3945544754899157681, 6616455152067382817, 3625082956922142847, 11154877370101891833]);
    }

    /// Left and right RMS of `secs` seconds of `text` played from the start.
    fn lr_rms(text: &str, secs: f64) -> Vec<(f32, f32)> {
        let (mut eng, mut h) = create(48000, 256, None);
        h.send(Command::SetSong(Arc::new(Playable::new(Arc::new(score::parse_score(text).unwrap())))));
        h.send(Command::Play);
        let mut buf = vec![0f32; 512];
        let mut out = Vec::new();
        // one (left, right) pair per half second
        for _ in 0..(secs * 2.0) as usize {
            let (mut l, mut r) = (0f64, 0f64);
            for _ in 0..(24000 / 256) {
                eng.render(&mut buf);
                for f in buf.chunks_exact(2) {
                    l += (f[0] as f64).powi(2);
                    r += (f[1] as f64).powi(2);
                }
            }
            out.push((l.sqrt() as f32, r.sqrt() as f32));
        }
        out
    }

    #[test]
    fn a_chip_track_panned_left_is_silent_on_the_right_and_the_others_stay_centred() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"sq\" chip=nes voice=pulse duty=50\n## INSTRUMENT 1 \"tri\" chip=nes voice=tri\n## TRACK 0 \"L\" channel=0 instrument=0 pan=-100\n001:01.00 C4 4 v100\n## TRACK 1 \"B\" channel=1 instrument=1\n002:01.00 C3 4 v100\n";
        let rms = lr_rms(text, 4.0);
        let (l, r) = rms[1];
        assert!(l > 1.0 && r < l * 0.001, "bar 1, the panned pulse alone: left {l} right {r}");
        let (l, r) = rms[5];
        assert!(r > 1.0, "bar 2: the centred triangle on both sides ({l}, {r})");
        assert!((l - r).abs() < r * 0.01, "and evenly: left {l} right {r}");
        // the same song strict: one real chip, pan is not applied
        let rms = lr_rms(&text.replace("tempo: 120 bpm\n", "tempo: 120 bpm\nstrict: 1\n"), 1.0);
        let (l, r) = rms[1];
        assert!(l > 1.0 && (l - r).abs() < l * 0.01, "strict: centred ({l}, {r})");
    }

    #[test]
    fn a_pan_lane_moves_a_chip_track_across() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"sq\" chip=nes voice=pulse duty=50\n## TRACK 0 \"L\" channel=0 instrument=0\n001:01.00 C4 8 v100\n## AUTOMATION track=0 param=pan\n001:01.00 -100\n001:04.00 -100\n002:01.00 100\n";
        let rms = lr_rms(text, 4.0);
        let (l, r) = rms[1];
        assert!(l > 1.0 && r < l * 0.001, "left in bar 1: {l} {r}");
        let (l, r) = rms[6];
        assert!(r > 1.0 && l < r * 0.001, "right in bar 2: {l} {r}");
    }

    #[test]
    fn midi_output_sends_every_chip_track_on_its_own_channel() {
        let (mut eng, mut h, mut rx) = device_engine(crate::presets::demo_song("nes"), Output::Midi);
        drain(&mut rx);
        h.send(Command::Play);
        let peak = run(&mut eng, 2.0);
        let msgs = drain(&mut rx);
        let on_chans: std::collections::BTreeSet<u8> = msgs.iter().filter(|m| m[0] & 0xF0 == 0x90).map(|m| m[0] & 15).collect();
        assert_eq!(on_chans.into_iter().collect::<Vec<_>>(), vec![0, 1, 9], "lead, bass, drums on 10");
        let first_on = msgs.iter().position(|m| m[0] & 0xF0 == 0x90).unwrap();
        let progs: Vec<(u8, u8)> = msgs[..first_on].iter().filter(|m| m[0] & 0xF0 == 0xC0).map(|m| (m[0] & 15, m[1])).collect();
        assert!(progs.contains(&(0, 80)) && progs.contains(&(1, 38)), "programs before the first note: {progs:?}");
        assert!(msgs.iter().any(|m| m[0] & 0xF0 == 0x80), "note-offs too");
        assert_eq!(peak, 0.0, "the chips stay silent with the device as the only output");
        // stop: all notes off on every channel the song uses
        h.send(Command::Stop);
        run(&mut eng, 0.01);
        let offs: Vec<u8> = drain(&mut rx).iter().filter(|m| m[0] & 0xF0 == 0xB0 && m[1] == 123).map(|m| m[0] & 15).collect();
        assert_eq!(offs, vec![0, 1, 9]);
    }

    #[test]
    fn both_plays_here_and_on_the_device_and_local_sends_nothing() {
        let (mut eng, mut h, mut rx) = device_engine(crate::presets::demo_song("nes"), Output::Both);
        h.send(Command::Play);
        assert!(run(&mut eng, 1.0) > 0.01, "the chips play");
        assert!(drain(&mut rx).iter().any(|m| m[0] & 0xF0 == 0x90), "and the device gets notes");
        let (mut eng, mut h, mut rx) = device_engine(crate::presets::demo_song("nes"), Output::Local);
        h.send(Command::Play);
        h.send(Command::NoteOn { track: 0, key: 60, vel: 100 });
        h.send(Command::Control { track: 0, ctl: Control::Bend(4000) });
        assert!(run(&mut eng, 1.0) > 0.01);
        h.send(Command::Stop);
        run(&mut eng, 0.01);
        assert!(drain(&mut rx).is_empty(), "speakers only: the port gets nothing");
    }

    #[test]
    fn switching_the_output_to_the_device_sets_its_channels_up() {
        let (mut eng, mut h, mut rx) = device_engine(crate::presets::demo_song("nes"), Output::Local);
        h.send(Command::SetOutput(Output::Midi));
        run(&mut eng, 0.01);
        let msgs = drain(&mut rx);
        assert!(msgs.contains(&[0xC0, 80, 0]) && msgs.contains(&[0xC1, 38, 0]), "{msgs:?}");
        assert!(msgs.contains(&[0xB0, 7, 100]) && msgs.contains(&[0xB0, 10, 64]), "volume and pan");
        // a song edit that changes nothing sends nothing; a new program sends one change
        let mut song = crate::presets::demo_song("nes");
        h.send(Command::SetSong(Arc::new(Playable::new(Arc::new(song.clone())))));
        run(&mut eng, 0.01);
        assert!(drain(&mut rx).is_empty());
        song.tracks[0].program = 81;
        h.send(Command::SetSong(Arc::new(Playable::new(Arc::new(song)))));
        run(&mut eng, 0.01);
        assert_eq!(drain(&mut rx), vec![[0xC0, 81, 0]]);
    }

    /// Due time of the first note-on a live key sends, as an offset from
    /// the render call: (earliest, latest) it can be.
    fn live_key_due(output: Output, delay: Option<u32>) -> (std::time::Duration, std::time::Duration) {
        let (mut eng, mut h, mut rx) = device_engine(crate::presets::demo_song("nes"), output);
        h.send(Command::SetDeviceDelay(delay));
        drain(&mut rx);
        h.send(Command::NoteOn { track: 0, key: 60, vel: 100 });
        let mut buf = vec![0f32; 512];
        let before = std::time::Instant::now();
        eng.render(&mut buf);
        let after = std::time::Instant::now();
        let on = drain_timed(&mut rx).into_iter().find(|e| e.msg[0] & 0xF0 == 0x90).unwrap();
        (on.due.saturating_duration_since(after), on.due.saturating_duration_since(before))
    }

    #[test]
    fn a_device_delay_in_milliseconds_is_converted_at_the_sample_rate() {
        let (lo, hi) = live_key_due(Output::Both, Some(100));
        let ms = std::time::Duration::from_millis(100);
        assert!(hi >= ms && lo <= ms, "100 ms later ({lo:?}..{hi:?})");
        let (mut eng, mut h, _rx) = device_engine(crate::presets::demo_song("nes"), Output::Both);
        h.send(Command::SetDeviceDelay(Some(25)));
        eng.render(&mut [0f32; 2]);
        assert_eq!(eng.synths.device_delay(), 1200, "25 ms at 48 kHz");
    }

    #[test]
    fn both_delays_the_device_by_one_buffer_and_midi_does_not() {
        let buffer = std::time::Duration::from_secs_f64(256.0 / 48000.0);
        let (lo, hi) = live_key_due(Output::Midi, None);
        assert!(lo.is_zero() && hi < buffer / 2, "Midi: at once ({lo:?}..{hi:?})");
        let (lo, hi) = live_key_due(Output::Both, None);
        assert!(hi >= buffer && lo <= buffer, "Both: one buffer later ({lo:?}..{hi:?})");
        let (_, hi) = live_key_due(Output::Both, Some(0));
        assert!(hi < buffer / 2, "Both with the delay off: at once ({hi:?})");
    }

    #[test]
    fn notes_inside_a_block_are_due_at_their_frame() {
        // a note at beat 2 lands mid-block: its due time is that block's
        // start plus the frames before it, not the block's start
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"sq\" chip=nes voice=pulse\n## TRACK 0 \"L\" channel=0 program=80 instrument=0\n001:01.00 C4 1 v100\n001:02.00 D4 1 v100\n";
        let (mut eng, mut h, mut rx) = device_engine(score::parse_score(text).unwrap(), Output::Midi);
        h.send(Command::Play);
        let mut buf = vec![0f32; 2 * 48000];
        eng.render(&mut buf);
        let ons: Vec<MidiEvent> = drain_timed(&mut rx).into_iter().filter(|e| e.msg[0] & 0xF0 == 0x90).collect();
        assert_eq!(ons.len(), 2);
        let gap = ons[1].due.duration_since(ons[0].due).as_secs_f64();
        assert!((gap - 0.5).abs() < 0.001, "a beat at 120 bpm apart: {gap}");
    }

    /// Note-ons and note-offs (status high nibble, key) on channel 1.
    fn keys_of(msgs: &[MidiMsg]) -> Vec<(u8, u8)> {
        msgs.iter().filter(|m| m[0] == 0x90 || m[0] == 0x80).map(|m| (m[0] & 0xF0, m[1])).collect()
    }

    #[test]
    fn a_note_arpspeed_steps_every_frame_on_the_device() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"sq\" chip=nes voice=pulse arp=0,12 arpspeed=3\n## TRACK 0 \"L\" channel=0 program=80 instrument=0\n001:01.00 C4 0.25 v100 arpspeed=1\n";
        let (mut eng, mut h, mut rx) = device_engine(score::parse_score(text).unwrap(), Output::Midi);
        h.send(Command::Play);
        eng.render(&mut vec![0f32; 2 * 48000]);
        let ons: Vec<std::time::Instant> = drain_timed(&mut rx).into_iter().filter(|e| e.msg[0] == 0x90).map(|e| e.due).collect();
        assert!(ons.len() >= 6, "a sixteenth at 120 bpm is 7.5 frames: {} steps", ons.len());
        for w in ons.windows(2) {
            let gap = w[1].duration_since(w[0]).as_secs_f64();
            assert!((gap - 1.0 / 60.0).abs() < 0.0002, "step gap {gap}");
        }
    }

    #[test]
    fn an_arp_note_steps_its_keys_on_the_device() {
        // arpspeed=3: a step every 3 frames of 60 Hz (50 ms); the note lasts
        // a quarter at 120 bpm (0.5 s), so 10 steps: C E G C E G C E G C
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"sq\" chip=nes voice=pulse arpspeed=3\n## TRACK 0 \"L\" channel=0 program=80 instrument=0\n001:01.00 C4 1 v100 arp=0,4,7\n";
        let (mut eng, mut h, mut rx) = device_engine(score::parse_score(text).unwrap(), Output::Midi);
        h.send(Command::Play);
        // one block, so the due times (block start + frames) compare offline
        eng.render(&mut vec![0f32; 2 * 48000]);
        let events: Vec<MidiEvent> = drain_timed(&mut rx).into_iter().filter(|e| e.msg[0] == 0x90 || e.msg[0] == 0x80).collect();
        let keys = keys_of(&events.iter().map(|e| e.msg).collect::<Vec<_>>());
        let mut want = vec![(0x90, 60)];
        for k in [64, 67, 60, 64, 67, 60, 64, 67, 60] {
            let prev = want.last().unwrap().1;
            want.push((0x80, prev));
            want.push((0x90, k));
        }
        want.push((0x80, 60));
        assert_eq!(keys, want, "three keys in turn, each released before the next");
        // the steps are 50 ms apart, as the chip rack's frames
        let ons: Vec<std::time::Instant> = events.iter().filter(|e| e.msg[0] == 0x90).map(|e| e.due).collect();
        for w in ons.windows(2) {
            let gap = w[1].duration_since(w[0]).as_secs_f64();
            assert!((gap - 0.05).abs() < 0.0002, "step gap {gap}");
        }
    }

    #[test]
    fn an_arp_chord_sound_steps_live_keys_too_and_stop_releases_it() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"Arp chord\" chip=nes voice=pulse duty=50 env=organ arp=0,4,7\n## TRACK 0 \"L\" channel=0 program=80 instrument=0\n";
        let (mut eng, mut h, mut rx) = device_engine(score::parse_score(text).unwrap(), Output::Midi);
        drain(&mut rx);
        h.send(Command::NoteOn { track: 0, key: 57, vel: 100 });
        run(&mut eng, 0.1);
        let keys = keys_of(&drain(&mut rx));
        // a step per 60 Hz frame: A C# E A C# E...
        assert_eq!(&keys[..5], &[(0x90, 57), (0x80, 57), (0x90, 61), (0x80, 61), (0x90, 64)]);
        h.send(Command::Panic);
        run(&mut eng, 0.1);
        let after = drain(&mut rx);
        assert!(after.iter().any(|m| m[0] == 0x80), "the sounding step is released: {after:?}");
        assert!(!after.iter().any(|m| m[0] == 0x90), "and it stops stepping");
    }

    #[test]
    fn the_volume_lane_is_cc7_only_when_it_changes_and_velocity_stays_as_written() {
        // bar 1 flat at 100, then down to 50 over bar 2, flat after
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"sq\" chip=nes voice=pulse\n## TRACK 0 \"L\" channel=0 program=80 instrument=0 vol=80\n001:01.00 C4 1 v90\n003:01.00 C4 1 v90\n## AUTOMATION track=0 param=volume\n001:01.00 100\n002:01.00 100\n003:01.00 50\n## TRACK 1 \"B\" channel=1 program=38 instrument=0\n001:01.00 C3 1 v90\n";
        let (mut eng, mut h, mut rx) = device_engine(score::parse_score(text).unwrap(), Output::Midi);
        drain(&mut rx);
        h.send(Command::Play);
        run(&mut eng, 1.9);
        let first = drain(&mut rx);
        let cc7 = |msgs: &[MidiMsg], ch: u8| msgs.iter().filter(|m| m[0] == 0xB0 | ch && m[1] == 7).map(|m| m[2]).collect::<Vec<_>>();
        assert_eq!(cc7(&first, 0), vec![80], "set up at play (vol=80), then the flat bar sends nothing");
        assert!(first.contains(&[0x90, 60, 90]), "velocity as written: {first:?}");
        run(&mut eng, 2.2);
        let ramp_msgs = drain(&mut rx);
        assert!(ramp_msgs.contains(&[0x90, 60, 90]), "still the written velocity under a lane at 50 %: {ramp_msgs:?}");
        let ramp = cc7(&ramp_msgs, 0);
        assert!(ramp.len() > 10 && ramp.windows(2).all(|w| w[1] < w[0]), "a falling ramp, each value once: {ramp:?}");
        assert_eq!(*ramp.last().unwrap(), 40, "80 % of the track volume at 50 %");
        run(&mut eng, 1.0);
        let rest = drain(&mut rx);
        assert!(cc7(&rest, 0).is_empty(), "flat again: nothing");
        assert!(cc7(&first, 1) == vec![100] && cc7(&rest, 1).is_empty(), "a track without a lane only gets its setup");
    }

    #[test]
    fn a_pan_lane_is_cc10_on_the_device() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"sq\" chip=nes voice=pulse\n## TRACK 0 \"L\" channel=0 program=80 instrument=0\n001:01.00 C4 4 v90\n## AUTOMATION track=0 param=pan\n001:01.00 -100\n002:01.00 100\n";
        let (mut eng, mut h, mut rx) = device_engine(score::parse_score(text).unwrap(), Output::Midi);
        drain(&mut rx);
        h.send(Command::Play);
        run(&mut eng, 2.5);
        let pans: Vec<u8> = drain(&mut rx).iter().filter(|m| m[0] == 0xB0 && m[1] == 10).map(|m| m[2]).collect();
        assert_eq!(pans.first(), Some(&0), "hard left at the start");
        assert_eq!(pans.last(), Some(&127), "hard right after the ramp");
        assert!(pans.windows(2).all(|w| w[1] > w[0]), "{pans:?}");
    }

    #[test]
    fn gm_and_gmkey_choose_the_program_and_the_drum() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"sq\" chip=nes voice=pulse gm=19\n## INSTRUMENT 1 \"clap\" chip=nes voice=noise gmkey=Clap\n## INSTRUMENT 2 \"hat\" chip=gameboy voice=noise gmkey=42\n## TRACK 0 \"L\" channel=0 program=80 instrument=0\n001:01.00 C4 1 v90\n## TRACK 1 \"C\" channel=1 instrument=1\n001:01.00 C5 1 v90\n001:02.00 G2 1 v90\n## TRACK 2 \"H\" channel=2 instrument=2\n001:01.00 C5 1 v90\n";
        let (mut eng, mut h, mut rx) = device_engine(score::parse_score(text).unwrap(), Output::Midi);
        h.send(Command::Play);
        run(&mut eng, 1.0);
        let msgs = drain(&mut rx);
        assert!(msgs.contains(&[0xC0, 19, 0]), "gm=19 beats the track's program=80: {msgs:?}");
        let drums: Vec<u8> = msgs.iter().filter(|m| m[0] == 0x99).map(|m| m[1]).collect();
        assert_eq!(drums, vec![39, 42, 39], "every clap note is the clap key, the hat the closed hat, on channel 10");
    }

    #[test]
    fn a_noise_track_written_at_pitches_plays_the_drum_ladder() {
        let text = "# SCORE v2\ntempo: 240 bpm\n## INSTRUMENT 0 \"n\" chip=nes voice=noise\n## TRACK 0 \"N\" channel=0 instrument=0\n001:01.00 C2 1 v90\n001:02.00 D3 1 v90\n001:03.00 F#4 1 v90\n001:04.00 A5 1 v90\n002:01.00 C7 1 v90\n";
        let (mut eng, mut h, mut rx) = device_engine(score::parse_score(text).unwrap(), Output::Midi);
        h.send(Command::Play);
        run(&mut eng, 1.5);
        let msgs = drain(&mut rx);
        let ons: Vec<u8> = msgs.iter().filter(|m| m[0] == 0x99).map(|m| m[1]).collect();
        let offs: Vec<u8> = msgs.iter().filter(|m| m[0] == 0x89).map(|m| m[1]).collect();
        assert_eq!(ons, vec![36, 38, 42, 46, 49], "kick, snare, closed hat, open hat, crash");
        assert_eq!(offs, ons, "the note-offs match");
        // a kit keeps its own keys
        let (mut eng, mut h, mut rx) = device_engine(crate::presets::demo_song("nes"), Output::Midi);
        h.send(Command::Play);
        run(&mut eng, 2.0);
        let kit: std::collections::BTreeSet<u8> = drain(&mut rx).iter().filter(|m| m[0] == 0x99).map(|m| m[1]).collect();
        assert!(kit.contains(&36) && kit.contains(&38), "{kit:?}");
    }

    #[test]
    fn a_section_swap_to_a_noise_sound_plays_its_drums_on_channel_ten() {
        // bar 1 the lead (channel 1, index 0); bar 2 the section swaps it to a noise sound
        let text = "# SCORE v2\ntempo: 240 bpm\n## INSTRUMENT 0 \"sq\" chip=nes voice=pulse\n## INSTRUMENT 1 \"n\" chip=nes voice=noise\n## SECTION \"B\" bars=2-2 inst=0:1\n## TRACK 0 \"L\" channel=0 instrument=0\n001:01.00 C4 1 v90\n001:02.00 E4 1 v90\n002:01.00 C2 1 v90\n002:02.00 D3 1 v90\n002:03.00 C2 2 v90\n003:01.00 G4 1 v90\n";
        let (mut eng, mut h, mut rx) = device_engine(score::parse_score(text).unwrap(), Output::Midi);
        h.send(Command::Play);
        run(&mut eng, 3.5);
        let msgs = drain(&mut rx);
        let notes: Vec<(u8, u8)> = msgs.iter().filter(|m| m[0] & 0xE0 == 0x80).map(|m| (m[0], m[1])).collect();
        let ons = |st: u8| notes.iter().filter(|n| n.0 == st).map(|n| n.1).collect::<Vec<u8>>();
        assert_eq!(ons(0x90), vec![60, 64, 67], "the lead's own notes stay on its channel");
        assert_eq!(ons(0x99), vec![36, 38, 36], "the swapped noise plays kick, snare, kick on 10");
        assert_eq!(ons(0x89), ons(0x99), "every drum's note-off on 10");
        assert_eq!(ons(0x80), ons(0x90), "every lead note-off on its channel");
        // no drum key went to the melodic channel, and no program change for the drums
        assert!(!msgs.iter().any(|m| m[0] == 0xC9), "{msgs:?}");
        // stopping mid-drum releases it on 10 too
        let (mut eng, mut h, mut rx) = device_engine(score::parse_score(text).unwrap(), Output::Midi);
        h.send(Command::Play);
        run(&mut eng, 1.6);
        drain(&mut rx);
        h.send(Command::Stop);
        run(&mut eng, 0.05);
        let msgs = drain(&mut rx);
        assert!(msgs.contains(&[0x89, 36, 0]), "the held kick ends on 10: {msgs:?}");
    }

    #[test]
    fn a_slide_goes_out_as_pitch_bend_and_comes_back() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"sq\" chip=nes voice=pulse\n## TRACK 0 \"L\" channel=0 program=80 instrument=0\n001:01.00 C4 1 v100 slide=+2\n";
        let (mut eng, mut h, mut rx) = device_engine(score::parse_score(text).unwrap(), Output::Midi);
        h.send(Command::Play);
        run(&mut eng, 1.0);
        let bends: Vec<u16> = drain(&mut rx).iter().filter(|m| m[0] == 0xE0).map(|m| m[1] as u16 | (m[2] as u16) << 7).collect();
        assert!(bends.len() >= 3, "{bends:?}");
        assert_eq!(*bends.iter().max().unwrap(), 8191 + 8192, "two semitones is the whole default range");
        assert_eq!(*bends.last().unwrap(), 8192, "centred at the note-off");
    }

    #[test]
    fn a_midi_out_sound_still_routes_and_live_keys_follow_the_track() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"m\" midi=out channel=3 program=5\n## INSTRUMENT 1 \"sq\" chip=nes voice=pulse\n## TRACK 0 \"M\" channel=0 instrument=0\n001:01.00 C4 1 v100\n## TRACK 1 \"L\" channel=1 program=80 instrument=1\n";
        let (mut eng, mut h, mut rx) = device_engine(score::parse_score(text).unwrap(), Output::Midi);
        h.send(Command::Play);
        run(&mut eng, 0.3);
        let msgs = drain(&mut rx);
        assert!(msgs.contains(&[0xC3, 5, 0]) && msgs.contains(&[0x93, 60, 100]), "{msgs:?}");
        h.send(Command::NoteOn { track: 1, key: 64, vel: 90 });
        h.send(Command::Control { track: 1, ctl: Control::Bend(-8192) });
        h.send(Command::NoteOff { track: 1, key: 64 });
        run(&mut eng, 0.01);
        assert_eq!(drain(&mut rx), vec![[0x91, 64, 90], [0xE1, 0, 0], [0x81, 64, 0]]);
    }

    // ---- reverb, chorus, master ------------------------------------------

    /// `secs` seconds of `text` from the start, stopping the transport at
    /// `stop` seconds (None: never), with a SoundFont when `gm` is set.
    fn render_text(text: &str, secs: f64, stop: Option<f64>, gm: Option<GmSynth>) -> Vec<f32> {
        let (mut eng, mut h) = create(48000, 256, gm);
        h.send(Command::SetSong(Arc::new(Playable::new(Arc::new(score::parse_score(text).unwrap())))));
        h.send(Command::Play);
        let mut out = Vec::new();
        let mut buf = vec![0f32; 512];
        for i in 0..(secs * 48000.0 / 256.0) as usize {
            if stop.is_some_and(|t| i == (t * 48000.0 / 256.0) as usize) {
                h.send(Command::Stop);
            }
            eng.render(&mut buf);
            out.extend_from_slice(&buf);
        }
        out
    }

    fn rms_between(buf: &[f32], from: f64, to: f64) -> f32 {
        let (a, b) = ((from * 48000.0) as usize * 2, ((to * 48000.0) as usize * 2).min(buf.len()));
        (buf[a..b].iter().map(|v| v * v).sum::<f32>() / (b - a).max(1) as f32).sqrt()
    }

    const CHIP_NOTE: &str = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"lead\" chip=nes voice=pulse env=pluck\n## TRACK 0 \"Lead\" channel=0 program=80 instrument=0{keys}\n001:01.00 C5 0.5 v110\n";

    #[test]
    fn a_chip_track_with_reverb_rings_on_after_its_last_note_and_without_it_does_not() {
        let dry = render_text(&CHIP_NOTE.replace("{keys}", ""), 3.0, None, None);
        let wet = render_text(&CHIP_NOTE.replace("{keys}", " reverb=60"), 3.0, None, None);
        // the note and its pluck are over well before 1 s
        let (d, w) = (rms_between(&dry, 1.0, 2.0), rms_between(&wet, 1.0, 2.0));
        assert!(d < 1e-5, "no send, no tail: {d}");
        assert!(w > 1e-4, "reverb=60 leaves a tail: {w}");
        // reverb=0 is no send at all: the very samples of the track without the key
        assert_eq!(render_text(&CHIP_NOTE.replace("{keys}", " reverb=0 chorus=0"), 3.0, None, None), dry);
        // the tail rings on after Stop
        let stopped = render_text(&CHIP_NOTE.replace("{keys}", " reverb=60"), 3.0, Some(0.6), None);
        assert!(rms_between(&stopped, 1.0, 2.0) > 1e-4, "the tail rings out after Stop");
    }

    #[test]
    fn a_chorus_send_adds_a_delayed_copy() {
        let dry = render_text(&CHIP_NOTE.replace("{keys}", ""), 1.0, None, None);
        let wet = render_text(&CHIP_NOTE.replace("{keys}", " chorus=80"), 1.0, None, None);
        let diff: Vec<f32> = dry.iter().zip(&wet).map(|(a, b)| b - a).collect();
        assert!(rms_between(&diff, 0.0, 0.5) > 1e-3, "the chorus is heard");
    }

    #[test]
    fn a_strict_song_sends_its_whole_chip_mix_by_the_largest_send() {
        let text = CHIP_NOTE.replace("{keys}", " reverb=60").replace("tempo: 120 bpm\n", "tempo: 120 bpm\nstrict: 1\n");
        let wet = render_text(&text, 3.0, None, None);
        assert!(rms_between(&wet, 1.0, 2.0) > 1e-4);
    }

    #[test]
    fn master_50_halves_the_render() {
        let full = render_text(&CHIP_NOTE.replace("{keys}", ""), 1.0, None, None);
        let half = render_text(&CHIP_NOTE.replace("{keys}", "").replace("tempo: 120 bpm\n", "tempo: 120 bpm\nmaster: 50\n"), 1.0, None, None);
        let peak = |b: &[f32]| b.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak(&full) > 0.1 && peak(&full) < 1.0, "the limiter is idle: {}", peak(&full));
        assert!((peak(&half) / peak(&full) - 0.5).abs() < 1e-4, "{} / {}", peak(&half), peak(&full));
    }

    #[test]
    fn master_200_on_a_loud_mix_is_held_under_full_scale_and_lights_the_clip() {
        let text = CHIP_NOTE.replace("{keys}", "").replace("tempo: 120 bpm\n", "tempo: 120 bpm\nmaster: 200\n").replace("C5 0.5 v110", "C5 0.5 v127\n001:01.00 E5 0.5 v127\n001:01.00 G4 0.5 v127");
        let (mut eng, mut h) = create(48000, 256, None);
        h.send(Command::SetSong(Arc::new(Playable::new(Arc::new(score::parse_score(&text).unwrap())))));
        h.send(Command::Play);
        let mut buf = vec![0f32; 512];
        let mut peak = 0f32;
        for _ in 0..100 {
            eng.render(&mut buf);
            peak = buf.iter().fold(peak, |m, v| m.max(v.abs()));
        }
        assert!(peak <= 1.0);
        assert!(h.status.clipped.load(Ordering::Relaxed), "the clip light latches");
        assert!(h.status.take_limits().1 < 1.0, "the master limiter acted");
        assert!(h.status.take_track_level(0) > 0.0, "the track's meter moved");
        // the same mix unlimited (stems): it passes full scale, untouched
        let (mut eng, mut h) = create(48000, 256, None);
        eng.set_unlimited(true);
        h.send(Command::SetSong(Arc::new(Playable::new(Arc::new(score::parse_score(&text).unwrap())))));
        h.send(Command::Play);
        let mut peak = 0f32;
        for _ in 0..100 {
            eng.render(&mut buf);
            peak = buf.iter().fold(peak, |m, v| m.max(v.abs()));
        }
        assert!(peak > 1.0, "{peak}");
        assert_eq!(h.status.take_limits().1, 1.0, "no master limiter");
    }

    fn small_soundfont() -> Option<GmSynth> {
        let small = std::path::PathBuf::from("/usr/share/sounds/sf2/TimGM6mb.sf2");
        let path = if small.is_file() { Some(small) } else { sf2::find_soundfont() }?;
        let sf = sf2::load_soundfont(&path).ok()?;
        GmSynth::new(&sf, &path, 48000).ok()
    }

    #[test]
    fn a_soundfont_track_and_a_chip_track_with_sends_both_reach_the_reverb() {
        if small_soundfont().is_none() {
            return; // no SoundFont on this machine
        }
        // a short marimba (no long release of its own) and a chip pluck
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"lead\" chip=nes voice=pulse env=pluck\n## TRACK 0 \"Mallet\" channel=0 program=12{a}\n001:01.00 C5 0.25 v110\n## TRACK 1 \"Lead\" channel=1 program=80 instrument=0{b}\n001:01.00 C5 0.5 v110\n";
        let tail = |a: &str, b: &str| rms_between(&render_text(&text.replace("{a}", a).replace("{b}", b), 3.0, None, small_soundfont()), 1.0, 2.0);
        let dry = tail("", "");
        let gm = tail(" reverb=80", "");
        let chip = tail("", " reverb=80");
        assert!(gm > 5.0 * dry.max(1e-5), "the SoundFont track's tail: {gm} vs {dry}");
        assert!(chip > 5.0 * dry.max(1e-5), "the chip track's tail: {chip} vs {dry}");
    }

    #[test]
    fn a_soundfont_track_without_sends_stays_dry_although_its_sound_has_its_own_reverb() {
        if small_soundfont().is_none() {
            return;
        }
        // with rustysynth's effects off a channel's default CC 91 of 40 and
        // the SoundFont's instrument sends do nothing: no send, no reverb
        let text = "# SCORE v2\ntempo: 120 bpm\n## TRACK 0 \"Mallet\" channel=0 program=12\n001:01.00 C5 0.25 v110\n";
        let plain = render_text(text, 2.0, None, small_soundfont());
        let zero = render_text(&text.replace("program=12", "program=12 reverb=0"), 2.0, None, small_soundfont());
        assert_eq!(plain, zero);
    }

    #[test]
    fn a_new_mix_of_the_same_notes_keeps_them_sounding() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"organ\" chip=nes voice=pulse env=organ\n## TRACK 0 \"Lead\" channel=0 program=80 instrument=0{k}\n001:01.00 C5 4 v110\n";
        let play = |k: &str| Arc::new(Playable::new(Arc::new(score::parse_score(&text.replace("{k}", k)).unwrap())));
        let (mut eng, mut h) = create(48000, 256, None);
        // a chip note's unit is chosen when it starts: a track panned a
        // little has its own, which follows the new pan
        h.send(Command::SetSong(play(" pan=-10")));
        h.send(Command::Play);
        let mut buf = vec![0f32; 512];
        for _ in 0..40 {
            eng.render(&mut buf);
        }
        h.send(Command::SetSongMix(play(" pan=-100 reverb=50")));
        for _ in 0..40 {
            eng.render(&mut buf);
        }
        let (l, r) = buf.chunks_exact(2).fold((0f32, 0f32), |(l, r), f| (l.max(f[0].abs()), r.max(f[1].abs())));
        assert!(l > 0.01, "the held note goes on: {l}");
        assert!(r < l * 0.2, "and moves to the left: {l} / {r}");
        assert!(eng.fx_enabled(), "the sends apply");
        // other notes: a full swap, which stops what sounds
        h.send(Command::SetSongMix(Arc::new(Playable::new(Arc::new(score::parse_score(&text.replace("{k}", "").replace("C5 4 v110", "C5 4 v110\n001:02.00 E5 1 v100")).unwrap())))));
        eng.render(&mut buf);
        assert!(eng.seq.active.is_empty(), "a song with other notes is swapped in as SetSong");
    }
}
