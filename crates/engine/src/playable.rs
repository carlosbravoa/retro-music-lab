//! An immutable, playback-ready snapshot of a song (repeated sections written
//! out, so its ticks are played time): flattened note events in
//! tick order (the sounding notes of `score::expand`: echoes included) plus
//! per-track synth routing. Built on the UI thread, swapped into
//! the audio thread atomically.

use chips::instrument::InstrumentDef;
use chips::sample::Sample;
use score::{Song, Tick, Track};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteKind {
    /// Rendered by the SoundFont synth on this MIDI channel.
    Gm,
    /// Rendered by the chip rack through instrument `id`.
    Inst(u32),
    /// Sent to the external MIDI output on this channel.
    Midi,
    /// Rendered by an extra test synth `idx`.
    Chip(u16),
}

#[derive(Debug, Clone)]
pub struct Route {
    pub kind: RouteKind,
    /// The track's MIDI channel 0..15: the SoundFont's channel for a GM
    /// track, and for every kind the channel a MIDI device gets the track on
    /// (see [`allocate_routes`]).
    pub channel: u8,
    /// The General MIDI program on `channel` (a chip sound's nearest GM
    /// program, see [`gm_for_sound`]).
    pub program: u8,
    /// 128 marks a percussion bank.
    pub bank: u8,
    /// CC 1 (mod wheel) a MIDI device gets for the track's sound: its
    /// vibrato (`vib=`) as a depth, 0 without.
    pub modulation: u8,
    pub muted: bool,
    /// Track volume 0..1 (from `vol=0..100`), applied to velocity (on a
    /// MIDI device it is CC 7 instead, see [`Playable::device_volume`]).
    pub gain: f32,
    /// -1..1 (from `pan=-100..100`); the SoundFont, a MIDI device and,
    /// for chip notes, the rack (see `panned`).
    pub pan: f32,
    /// The track is not centred (`pan=` not 0, or a pan lane with a point
    /// off centre): its chip notes get rack units of their own, panned on
    /// the speakers (`Rack::set_track_pan`). Set by [`Playable::with_samples`].
    pub panned: bool,
    /// How a MIDI device plays the track's keys (as written, one drum key,
    /// or a noise sound's pitches on the drum ladder).
    pub dev_keys: DevKeys,
    /// An earlier track has the same channel: that track's volume and pan
    /// are the channel's CC 7 and CC 10, and this one's volume goes into
    /// its velocities on the device too.
    pub shares_channel: bool,
    /// The track's sound's arpeggio (`arp=` on a chip instrument), stepped
    /// on a MIDI device; live keys use it.
    pub arp: Option<Arp>,
    /// Reverb and chorus send, 0..1 (`reverb=`, `chorus=`; 0 without).
    pub sends: [f32; 2],
}

/// The song's effects and master level, read from the header and the tracks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FxSettings {
    /// `master:` as a gain (1.0 without).
    pub master: f32,
    pub reverb: score::ReverbType,
    /// `reverb_time:` in seconds (the room's own without).
    pub reverb_time: f32,
    /// Some track sends to the reverb or the chorus: the effects run (a song
    /// without sends renders exactly as before they existed).
    pub any_send: bool,
}

impl FxSettings {
    pub fn of(song: &Song) -> FxSettings {
        FxSettings { master: score::master(song), reverb: score::reverb_type(song), reverb_time: score::reverb_time(song), any_send: score::has_sends(song) }
    }
}

/// An arpeggio a MIDI device plays as separate keys: semitone `steps`
/// (the first `n`), each held for `speed` frames of 60 Hz, as the chip
/// rack steps it. A fixed array, so it travels in events without allocating.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arp {
    pub steps: [i8; 16],
    pub n: u8,
    pub speed: u8,
}

impl Arp {
    /// From steps as written (`0,4,7`); None when there are none.
    pub fn new(steps: impl IntoIterator<Item = i8>, speed: u8) -> Option<Arp> {
        let mut a = Arp { steps: [0; 16], n: 0, speed: speed.max(1) };
        for s in steps.into_iter().take(16) {
            a.steps[a.n as usize] = s;
            a.n += 1;
        }
        (a.n > 0).then_some(a)
    }

    /// The arpeggio a note plays on chip sound `def`: the note's own `arp=`,
    /// else the sound's. None for drum kits, fixed-pitch and percussion sounds.
    pub fn for_note(def: &InstrumentDef, effects: &[(String, String)]) -> Option<Arp> {
        if def.kit.is_some() || def.fixed_hz.is_some() || gm_for_sound(def).1 {
            return None;
        }
        // the note's `arpspeed=` over the sound's
        let speed = score::attr(effects, "arpspeed").and_then(|v| v.trim().parse::<u8>().ok()).unwrap_or(def.arp_speed);
        match score::attr(effects, "arp") {
            Some(v) => Arp::new(v.split(',').filter_map(|x| x.trim().parse::<i8>().ok()), speed),
            None => Arp::new(def.arp.iter().copied(), speed),
        }
    }
}

/// How a MIDI device plays a track's keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DevKeys {
    /// The keys as written (melodic tracks, drum tracks, drum kits).
    #[default]
    Written,
    /// Every note plays this drum key (`gmkey=`).
    Fixed(u8),
    /// A noise sound written at pitches: low to high onto kick, snare,
    /// closed hat, open hat, crash ([`drum_ladder`]).
    Ladder,
}

impl DevKeys {
    /// The key the device gets for written key `key`.
    pub fn map(self, key: u8) -> u8 {
        match self {
            DevKeys::Written => key,
            DevKeys::Fixed(k) => k,
            DevKeys::Ladder => drum_ladder(key),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    NoteOn { key: u8, vel: u8 },
    NoteOff { key: u8 },
}

#[derive(Debug, Clone, Copy)]
pub struct Event {
    pub tick: Tick,
    pub track: u16,
    /// Index of the note in its track (for per-note effects).
    pub note: u32,
    pub kind: EventKind,
    /// A section's sound swap: route to this chip instrument instead of the
    /// track's route (None: the track's route).
    pub route: Option<RouteKind>,
    /// A section's sound swap: play the track's channel with this program
    /// (the SoundFont sound's on a GM track; on a MIDI device also the GM
    /// program nearest to a swapped-in chip sound).
    pub program: Option<u8>,
    /// The key a MIDI device plays (see [`DevKeys`]; the written key for most).
    pub dev_key: u8,
    /// The channel a MIDI device plays it on: the track's, or 9 (channel
    /// 10) when a section swaps a melodic track to a percussion chip sound.
    /// A note-on and its note-off carry the same one.
    pub dev_channel: u8,
    /// A chip note's arpeggio, stepped on a MIDI device (note-ons only).
    pub arp: Option<Arp>,
}

#[derive(Debug)]
pub struct Playable {
    pub song: Arc<Song>,
    pub events: Vec<Event>,
    pub routes: Vec<Route>,
    pub end_tick: Tick,
    /// Volume automation per track (index = track; empty = none), 0..100.
    pub volume: Vec<Vec<(Tick, f32)>>,
    /// Pan automation per track (index = track; empty = none), -100..100.
    pub pan: Vec<Vec<(Tick, f32)>>,
    /// The song's chip and sampler instruments, parsed and with their
    /// samples loaded, ready for the rack (nothing is read on the audio thread).
    pub defs: Vec<InstrumentDef>,
    /// The same instruments as the rack's map, built here so a song swap on
    /// the audio thread is a pointer swap.
    pub rack_defs: Arc<chips::rack::DefMap>,
    /// Reverb room, master level, whether any track sends.
    pub fx: FxSettings,
}

impl Playable {
    /// A playable song whose sample instruments are silent (no files read).
    pub fn new(song: Arc<Song>) -> Playable {
        Self::with_samples(song, &mut |_| None)
    }

    /// A playable song with its samples: `load` turns a path as written in
    /// the score into the decoded WAV (None: missing, the voice stays silent).
    pub fn with_samples(song: Arc<Song>, load: &mut dyn FnMut(&str) -> Option<Sample>) -> Playable {
        // repeated sections play written out (see `arrange::RepeatMap`): the
        // playable, and so the transport's ticks, are in played time
        // (and a play order plays its sections in its order)
        let song = if song.sections.iter().any(|s| s.repeat > 1) || !song.play_order().is_empty() { Arc::new(crate::arrange::played_song(&song)) } else { song };
        let defs: Vec<InstrumentDef> = song
            .instruments
            .iter()
            .filter_map(|i| {
                let mut d = InstrumentDef::from_params(i.id, &i.name, &i.params)?;
                d.load_samples(load);
                Some(d)
            })
            .collect();
        let routes = allocate_routes(&song, &defs);
        let mut events = Vec::new();
        for (ti, r) in routes.iter().enumerate() {
            let perc_track = song.tracks[ti].is_percussion();
            let track_def = match r.kind {
                RouteKind::Inst(id) => defs.iter().find(|d| d.id == id),
                _ => None,
            };
            // written notes plus echoes (score::expand); `note` stays the
            // written note's index so its effects apply to the copies too
            for snd in score::expand::sounding_notes(&song, ti) {
                let (n, ni) = (&snd.note, snd.src);
                let (route, program) = swap_route(&song, &defs, r, snd.inst);
                // the sound this note plays: a section's swapped-in chip sound, else the track's
                let def = match route {
                    Some(RouteKind::Inst(id)) => defs.iter().find(|d| d.id == id),
                    _ => track_def,
                };
                let dev_key = match (route, def) {
                    (Some(_), Some(d)) => device_keys(d, perc_track),
                    _ => r.dev_keys,
                }
                .map(n.pitch);
                // a swapped-in percussion sound plays its drums on channel 10
                let dev_channel = match (route, def) {
                    (Some(_), Some(d)) if gm_for_sound(d).1 => 9,
                    _ => r.channel,
                };
                let arp = def.and_then(|d| Arp::for_note(d, &n.effects));
                events.push(Event { tick: n.start, track: ti as u16, note: ni as u32, kind: EventKind::NoteOn { key: n.pitch, vel: n.vel }, route, program, dev_key, dev_channel, arp });
                // `cut=<beats>` shortens the sounding length (staccato) without changing the written one
                let cut = score::attr(&n.effects, "cut").and_then(|v| v.parse::<f64>().ok()).filter(|b| *b > 0.0).map(|b| (b * score::PPQ as f64).round() as score::Tick);
                let off = cut.map(|c| (n.start + c).min(n.end()).max(n.start + 1)).unwrap_or_else(|| n.end());
                events.push(Event { tick: off, track: ti as u16, note: ni as u32, kind: EventKind::NoteOff { key: n.pitch }, route, program, dev_key, dev_channel, arp: None });
            }
        }
        // offs before ons at the same tick so retriggers work
        events.sort_by_key(|e| (e.tick, matches!(e.kind, EventKind::NoteOn { .. })));
        let end_tick = song.end_tick();
        let volume = (0..song.tracks.len()).map(|ti| song.automation_points(ti, "volume").to_vec()).collect();
        let pan = (0..song.tracks.len()).map(|ti| song.automation_points(ti, "pan").to_vec()).collect();
        let rack_defs = Arc::new(chips::rack::def_map(defs.clone()));
        let mut routes = routes;
        for (r, lane) in routes.iter_mut().zip(&pan) {
            let lane: &Vec<(Tick, f32)> = lane;
            r.panned = if lane.is_empty() { r.pan != 0.0 } else { lane.iter().any(|(_, v)| *v != 0.0) };
        }
        let fx = FxSettings::of(&song);
        Playable { song, events, routes, end_tick, volume, pan, defs, rack_defs, fx }
    }

    /// Track `track`'s volume automation at `tick` as a gain factor (1.0
    /// without a lane). Allocation-free, called from the audio thread.
    pub fn volume_at(&self, track: usize, tick: Tick) -> f32 {
        self.volume.get(track).and_then(|pts| score::Automation::value_at(pts, tick)).map(|v| v / 100.0).unwrap_or(1.0)
    }

    /// Track `track`'s pan at `tick`, -1..1: its pan lane's value, else the
    /// track's `pan=`. Allocation-free.
    pub fn pan_at(&self, track: usize, tick: Tick) -> f32 {
        let lane = self.pan.get(track).and_then(|pts| score::Automation::value_at(pts, tick));
        lane.map(|v| (v / 100.0).clamp(-1.0, 1.0)).unwrap_or_else(|| self.routes.get(track).map(|r| r.pan).unwrap_or(0.0))
    }

    /// CC 7 a MIDI device gets for track `track` at `tick`: the track
    /// volume (`vol=100` is 100, GM's default) times its volume lane.
    pub fn device_volume(&self, track: usize, tick: Tick) -> u8 {
        let gain = self.routes.get(track).map(|r| r.gain).unwrap_or(1.0);
        score::midi::volume_cc(gain * self.volume_at(track, tick))
    }

    /// The track has a volume or pan lane (its CC 7 / CC 10 move while playing).
    pub fn has_lanes(&self, track: usize) -> (bool, bool) {
        (self.volume.get(track).is_some_and(|v| !v.is_empty()), self.pan.get(track).is_some_and(|v| !v.is_empty()))
    }

    /// Index of the first event at or after `tick`.
    pub fn event_index_at(&self, tick: Tick) -> usize {
        self.events.partition_point(|e| e.tick < tick)
    }
}

/// Where a section's sound swap sends a note: a chip instrument goes to the
/// rack (and a MIDI device plays its nearest GM program on the track's
/// channel); a SoundFont sound on a GM track changes the channel's program;
/// any other swap (a SoundFont sound on a chip or MIDI track) keeps the
/// track's sound, which the checker reports.
pub(crate) fn swap_route(song: &Song, defs: &[InstrumentDef], route: &Route, inst: Option<u32>) -> (Option<RouteKind>, Option<u8>) {
    let Some(i) = inst.and_then(|id| song.instrument(id)) else { return (None, None) };
    if i.chip().is_some() {
        // a swapped-in percussion sound keeps the channel's program
        let program = defs.iter().find(|d| d.id == i.id).map(gm_for_sound).filter(|(_, perc)| !perc).map(|(p, _)| p).filter(|_| route.bank != 128);
        return (Some(RouteKind::Inst(i.id)), program);
    }
    if i.is_sf2() && route.kind == RouteKind::Gm && route.bank != 128 {
        let program = i.get("program").and_then(|p| p.parse::<u8>().ok()).unwrap_or(0) & 127;
        return (None, Some(program));
    }
    (None, None)
}

fn is_muted(tr: &Track) -> bool {
    matches!(score::attr(&tr.attrs, "mute"), Some("1") | Some("true") | Some("yes"))
}

/// Track volume as a factor (`vol=` / 100, see [`Track::gain`]).
pub fn track_gain(tr: &Track) -> f32 {
    tr.gain()
}

/// Track pan -1..1 (`pan=` / 100, see [`Track::pan`]).
pub fn track_pan(tr: &Track) -> f32 {
    tr.pan()
}

/// Effective mute: muted, or some track is soloed and this one is not.
pub fn effective_mutes(song: &Song) -> Vec<bool> {
    let any_solo = song.tracks.iter().any(|t| matches!(score::attr(&t.attrs, "solo"), Some("1")));
    song.tracks
        .iter()
        .map(|t| {
            let solo = matches!(score::attr(&t.attrs, "solo"), Some("1"));
            is_muted(t) || (any_solo && !solo)
        })
        .collect()
}

/// The General MIDI program a MIDI device plays for a chip or sample sound,
/// and whether it is percussion (then it goes to channel 10, where the key
/// picks the drum). The one table for "what does this chip voice sound like
/// on a GM synth":
///
/// | sound                                   | GM program            |
/// |-----------------------------------------|-----------------------|
/// | pulse / square (NES, Game Boy)          | 80 Lead 1 (square)    |
/// | NES triangle                            | 38 Synth Bass 1       |
/// | Game Boy wave                           | 81 Lead 2 (sawtooth)  |
/// | SID: saw / pulse / triangle waveform    | 81 / 80 / 38          |
/// | POKEY pure tone and buzzes              | 80 Lead 1 (square)    |
/// | sample (`sample=`)                      | 0 Acoustic Grand      |
/// | noise, POKEY white noise, NES DMC, SID noise, any kit | percussion |
///
/// A sound's own `gm=N` overrides the table (and makes a noise sound a
/// melodic one with program N); `gmkey=K` makes any sound percussion.
pub fn gm_for_sound(def: &InstrumentDef) -> (u8, bool) {
    use chips::VoiceKind as V;
    if def.kit.is_some() || def.gm_key.is_some() {
        return (0, true);
    }
    if let Some(p) = def.gm {
        return (p & 127, false);
    }
    match def.kind {
        V::Pulse => (80, false),
        V::Triangle => (38, false),
        V::Wave => (81, false),
        V::Noise | V::Dpcm => (0, true),
        // SID waveform bits: 1 tri, 2 saw, 4 pulse, 8 noise
        V::Sid if def.timbre & 8 != 0 => (0, true),
        V::Sid if def.timbre & 2 != 0 => (81, false),
        V::Sid if def.timbre & 4 != 0 => (80, false),
        V::Sid => (38, false),
        // POKEY distortion 4 is poly17 (white noise)
        V::Pokey if def.timbre == 4 => (0, true),
        V::Pokey => (80, false),
        V::Sample => (0, false),
    }
}

/// The drum a percussion sound written at pitches plays on a MIDI device
/// (channel 10), low to high, octave by octave:
///
/// | written key          | GM drum            |
/// |----------------------|--------------------|
/// | below C3 (< 48)      | 36 Bass Drum 1     |
/// | C3–B3 (48–59)        | 38 Acoustic Snare  |
/// | C4–B4 (60–71)        | 42 Closed Hi-Hat   |
/// | C5–B5 (72–83)        | 46 Open Hi-Hat     |
/// | C6 and up (≥ 84)     | 49 Crash Cymbal 1  |
pub fn drum_ladder(key: u8) -> u8 {
    match key {
        0..=47 => 36,
        48..=59 => 38,
        60..=71 => 42,
        72..=83 => 46,
        _ => 49,
    }
}

/// How a MIDI device plays the keys of chip sound `def` on a track
/// (`perc_track`: a drum track, whose keys are drum names already):
/// `gmkey=` pins one key; a kit or a drum track keeps the written keys; a
/// percussion sound (noise...) on a melodic track goes on the drum ladder.
pub fn device_keys(def: &InstrumentDef, perc_track: bool) -> DevKeys {
    if let Some(k) = def.gm_key {
        return DevKeys::Fixed(k);
    }
    if def.kit.is_some() || perc_track || !gm_for_sound(def).1 {
        return DevKeys::Written;
    }
    DevKeys::Ladder
}

/// CC 1 for a sound's vibrato: its depth (a quarter semitone and more is
/// the full wheel), 0 without vibrato.
fn modulation_for(def: Option<&InstrumentDef>) -> u8 {
    match def.and_then(|d| d.vib) {
        Some(v) if v.depth_semis > 0.0 => (v.depth_semis / 0.25 * 127.0).round().clamp(16.0, 127.0) as u8,
        _ => 0,
    }
}

/// The channel a MIDI device plays each track on (0..15) and whether an
/// earlier track has it already ([`Route::shares_channel`]). For the
/// checker and the app's views: builds the routes without loading samples.
pub fn device_channels(song: &Song) -> Vec<(u8, bool)> {
    let defs: Vec<InstrumentDef> = song.instruments.iter().filter_map(|i| InstrumentDef::from_params(i.id, &i.name, &i.params)).collect();
    allocate_routes(song, &defs).iter().map(|r| (r.channel, r.shares_channel)).collect()
}

/// MIDI channels, programs and banks for every track, so the SoundFont and
/// a MIDI device can play them. Percussion (a GM drum track on channel 10,
/// a drum kit, a noise or DMC voice) shares channel 10 (index 9). A
/// `midi=out` sound keeps the channel it names. Every other track keeps its
/// own `channel` when no earlier track took it, else gets the next free one
/// of 1–9, 11–16; past 15 melodic tracks they wrap around and share.
fn allocate_routes(song: &Song, defs: &[InstrumentDef]) -> Vec<Route> {
    let melodic: [u8; 15] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 14, 15];
    let mutes = effective_mutes(song);
    let mut routes: Vec<Route> = song
        .tracks
        .iter()
        .zip(mutes)
        .map(|(tr, muted)| {
            let inst = song.instrument_for_track(tr);
            let (gain, pan) = (track_gain(tr), track_pan(tr));
            let sends = [tr.reverb(), tr.chorus()];
            if let Some(i) = inst.filter(|i| i.chip().is_some()) {
                let def = defs.iter().find(|d| d.id == i.id);
                let (table, sound_perc) = def.map(gm_for_sound).unwrap_or((0, false));
                let perc = sound_perc || tr.is_percussion();
                // the sound's `gm=`, else the track's own program when it
                // names one (0 is the default), else the table's
                let program = def.and_then(|d| d.gm).unwrap_or(if tr.program != 0 { tr.program } else { table });
                let dev_keys = def.map(|d| device_keys(d, tr.is_percussion())).unwrap_or_default();
                let arp = def.and_then(|d| Arp::for_note(d, &[]));
                return Route { kind: RouteKind::Inst(i.id), channel: if perc { 9 } else { 255 }, program: program & 127, bank: if perc { 128 } else { 0 }, modulation: modulation_for(def), muted, gain, pan, dev_keys, shares_channel: false, panned: false, arp, sends };
            }
            if let Some(i) = inst.filter(|i| i.get("midi").is_some()) {
                let ch = i.get("channel").and_then(|c| c.parse::<u8>().ok()).unwrap_or(tr.channel) & 15;
                let program = i.get("program").and_then(|p| p.parse::<u8>().ok()).unwrap_or(tr.program) & 127;
                let bank = i.get("bank").and_then(|b| b.parse::<u8>().ok()).unwrap_or(0);
                return Route { kind: RouteKind::Midi, channel: ch, program, bank, modulation: 0, muted, gain, pan, dev_keys: DevKeys::Written, shares_channel: false, panned: false, arp: None, sends };
            }
            let is_perc = tr.is_percussion()
                || inst.map(|i| i.get("bank") == Some("128") || i.get("kit").is_some()).unwrap_or(false);
            let program = inst
                .and_then(|i| i.get("program"))
                .and_then(|p| p.parse::<u8>().ok())
                .unwrap_or(tr.program);
            Route { kind: RouteKind::Gm, channel: if is_perc { 9 } else { 255 }, program: program & 127, bank: if is_perc { 128 } else { 0 }, modulation: 0, muted, gain, pan, dev_keys: DevKeys::Written, shares_channel: false, panned: false, arp: None, sends }
        })
        .collect();
    // channels: midi=out sounds first (they name theirs), then each melodic
    // track's own when free, then the next free one for the rest
    let mut taken = [false; 16];
    taken[9] = true;
    for r in routes.iter().filter(|r| r.kind == RouteKind::Midi) {
        taken[r.channel as usize] = true;
    }
    for (tr, r) in song.tracks.iter().zip(routes.iter_mut()) {
        if r.channel == 255 && !taken[tr.channel as usize & 15] {
            r.channel = tr.channel & 15;
            taken[r.channel as usize] = true;
        }
    }
    let mut next = 0usize;
    for r in routes.iter_mut().filter(|r| r.channel == 255) {
        let free = melodic.iter().copied().find(|c| !taken[*c as usize]);
        r.channel = match free {
            Some(c) => {
                taken[c as usize] = true;
                c
            }
            None => {
                next += 1;
                melodic[(next - 1) % melodic.len()]
            }
        };
    }
    let mut owned = 0u16;
    for r in routes.iter_mut() {
        let bit = 1u16 << (r.channel & 15);
        r.shares_channel = owned & bit != 0;
        owned |= bit;
    }
    routes
}

#[cfg(test)]
mod route_tests {
    use super::*;

    fn routes(text: &str) -> Vec<Route> {
        Playable::new(Arc::new(score::parse_score(text).unwrap())).routes
    }

    #[test]
    fn a_chip_demo_gets_distinct_channels_and_drums_on_ten() {
        let p = Playable::new(Arc::new(crate::presets::demo_song("nes")));
        let r: Vec<(u8, u8)> = p.routes.iter().map(|r| (r.channel, r.program)).collect();
        assert_eq!(r, vec![(0, 80), (1, 38), (9, 0)], "lead, bass (the track's programs) and the kit on 10");
    }

    #[test]
    fn chip_voices_pick_gm_programs() {
        let r = routes("## INSTRUMENT 0 \"p\" chip=nes voice=pulse\n## INSTRUMENT 1 \"t\" chip=nes voice=tri\n## INSTRUMENT 2 \"w\" chip=gameboy voice=wave\n## INSTRUMENT 3 \"n\" chip=nes voice=noise\n## INSTRUMENT 4 \"s\" chip=c64 wave=saw\n## INSTRUMENT 5 \"k\" sample=\"x.wav\"\n## INSTRUMENT 6 \"v\" chip=nes voice=pulse vib=5/0.25\n## TRACK \"a\" channel=0 instrument=0\n## TRACK \"b\" channel=0 instrument=1\n## TRACK \"c\" channel=2 instrument=2\n## TRACK \"d\" channel=3 instrument=3\n## TRACK \"e\" channel=4 instrument=4\n## TRACK \"f\" channel=5 instrument=5\n## TRACK \"g\" channel=6 instrument=6\n");
        let got: Vec<(u8, u8, u8)> = r.iter().map(|r| (r.channel, r.program, r.bank)).collect();
        assert_eq!(got, vec![(0, 80, 0), (1, 38, 0), (2, 81, 0), (9, 0, 128), (4, 81, 0), (5, 0, 0), (6, 80, 0)], "the second track on channel 0 moves to the next free one; noise goes to 10");
        assert_eq!(r[6].modulation, 127, "vibrato becomes CC 1");
        assert_eq!(r[0].modulation, 0);
    }

    #[test]
    fn a_midi_out_sound_keeps_its_channel_and_others_avoid_it() {
        let r = routes("## INSTRUMENT 0 \"m\" midi=out channel=0 program=5\n## TRACK \"a\" channel=0 program=1\n## TRACK \"b\" channel=1 instrument=0\n");
        assert_eq!((r[1].kind, r[1].channel, r[1].program), (RouteKind::Midi, 0, 5));
        assert_eq!((r[0].kind, r[0].channel), (RouteKind::Gm, 1), "channel 0 is the MIDI-out sound's");
    }

    #[test]
    fn many_melodic_tracks_wrap_around() {
        let mut text = String::new();
        for i in 0..17 {
            text.push_str(&format!("## TRACK \"t{i}\" channel=0\n"));
        }
        let r = routes(&text);
        assert!(r.iter().all(|r| r.channel != 9));
        assert_eq!((r[15].channel, r[16].channel), (0, 1));
    }
}

#[cfg(test)]
mod swap_tests {
    use super::*;
    #[test]
    fn a_note_in_the_section_plays_the_swapped_sound() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"a\" chip=nes voice=pulse\n## INSTRUMENT 2 \"b\" chip=nes voice=tri\n## INSTRUMENT 3 \"pno\" sf2=gm program=0\n## SECTION \"B\" bars=2-2 inst=0:2,1:3\n## TRACK 0 \"L\" channel=0 program=80 instrument=0\n001:01.00 C4 1 v100\n002:01.00 D4 1 v100\n## TRACK 1 \"G\" channel=1 program=48\n002:01.00 E4 1 v100\n";
        let p = Playable::new(Arc::new(score::parse_score(text).unwrap()));
        let on = |track: u16, key: u8| p.events.iter().find(|e| e.track == track && e.kind == EventKind::NoteOn { key, vel: 100 }).copied().unwrap();
        assert_eq!(on(0, 60).route, None, "outside the section: the track's instrument");
        assert_eq!(on(0, 62).route, Some(RouteKind::Inst(2)));
        let off = p.events.iter().find(|e| e.track == 0 && e.kind == EventKind::NoteOff { key: 62 }).unwrap();
        assert_eq!(off.route, Some(RouteKind::Inst(2)), "the note-off goes where the note-on went");
        assert_eq!((on(1, 64).route, on(1, 64).program), (None, Some(0)), "GM track: program change");
    }
}

#[cfg(test)]
mod transpose_tests {
    use super::*;
    #[test]
    fn a_transposed_section_plays_higher() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## SECTION \"B\" bars=2-2 transpose=+2\n## TRACK 0 \"L\" channel=0 program=80\n001:01.00 C4 1 v100\n002:01.00 C4 1 v100\n## TRACK 1 \"D\" channel=9 program=0\n002:01.00 Kick 1 v100\n";
        let p = Playable::new(Arc::new(score::parse_score(text).unwrap()));
        let keys: Vec<(u16, u8)> = p.events.iter().filter_map(|e| match e.kind { EventKind::NoteOn { key, .. } => Some((e.track, key)), _ => None }).collect();
        assert_eq!(keys, vec![(0, 60), (0, 62), (1, 36)]);
        let off = p.events.iter().filter(|e| e.track == 0 && matches!(e.kind, EventKind::NoteOff { key: 62 })).count();
        assert_eq!(off, 1, "the note-off matches the transposed key");
    }
}

#[cfg(test)]
mod automation_tests {
    use super::*;
    #[test]
    fn volume_lane_scales_by_position() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## TRACK 0 \"L\" channel=0 program=1\n001:01.00 C4 1 v100\n## AUTOMATION track=0 param=volume\n001:01.00 100\n003:01.00 50\n";
        let p = Playable::new(Arc::new(score::parse_score(text).unwrap()));
        let bar = 4 * score::PPQ as Tick;
        assert_eq!(p.volume_at(0, 0), 1.0);
        assert_eq!(p.volume_at(0, bar), 0.75);
        assert_eq!(p.volume_at(0, 10 * bar), 0.5);
        assert_eq!(p.volume_at(1, 0), 1.0, "a track without a lane");
    }
}

#[cfg(test)]
mod echo_tests {
    use super::*;
    #[test]
    fn echo_notes_are_played() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## TRACK 0 \"L\" channel=0 program=1 echo=0.5 echo_vol=50 echo_n=2\n001:01.00 C4 0.25 v100\n002:01.00 D4 1 v100\n";
        let song = score::parse_score(text).unwrap();
        let p = Playable::new(Arc::new(song));
        let ons: Vec<(Tick, u8, u32)> = p.events.iter().filter_map(|e| match e.kind { EventKind::NoteOn { vel, .. } => Some((e.tick, vel, e.note)), _ => None }).collect();
        let q = score::PPQ as Tick;
        assert_eq!(ons, vec![(0, 100, 0), (q / 2, 50, 0), (q, 25, 0), (4 * q, 100, 1), (4 * q + q / 2, 50, 1)], "the second note's 2nd echo starts at the song end");
    }
}

#[cfg(test)]
mod cut_tests {
    use super::*;
    #[test]
    fn cut_shortens_note_off() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## TRACK 0 \"L\" channel=0 program=1\n001:01.00 C4 2 v100 cut=0.5\n001:03.00 D4 1 v100\n";
        let song = score::parse_score(text).unwrap();
        let p = Playable::new(Arc::new(song));
        let offs: Vec<Tick> = p.events.iter().filter(|e| matches!(e.kind, EventKind::NoteOff { .. })).map(|e| e.tick).collect();
        assert_eq!(offs[0], (score::PPQ / 2) as Tick);
        assert_eq!(offs[1], (score::PPQ * 3) as Tick);
    }
}
