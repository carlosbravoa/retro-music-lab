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
    pub channel: u8,
    pub program: u8,
    /// 128 marks a percussion bank.
    pub bank: u8,
    pub muted: bool,
    /// Track volume 0..1 (from `vol=0..100`), applied to velocity.
    pub gain: f32,
    /// -1..1 (from `pan=-100..100`); GM only.
    pub pan: f32,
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
    /// A section's sound swap to a SoundFont sound on a GM track: play the
    /// track's channel with this program.
    pub program: Option<u8>,
}

#[derive(Debug)]
pub struct Playable {
    pub song: Arc<Song>,
    pub events: Vec<Event>,
    pub routes: Vec<Route>,
    pub end_tick: Tick,
    /// Volume automation per track (index = track; empty = none), 0..100.
    pub volume: Vec<Vec<(Tick, f32)>>,
    /// The song's chip and sampler instruments, parsed and with their
    /// samples loaded, ready for the rack (nothing is read on the audio thread).
    pub defs: Vec<InstrumentDef>,
    /// The same instruments as the rack's map, built here so a song swap on
    /// the audio thread is a pointer swap.
    pub rack_defs: Arc<chips::rack::DefMap>,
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
        let song = if song.sections.iter().any(|s| s.repeat > 1) { Arc::new(crate::arrange::played_song(&song)) } else { song };
        let defs: Vec<InstrumentDef> = song
            .instruments
            .iter()
            .filter_map(|i| {
                let mut d = InstrumentDef::from_params(i.id, &i.name, &i.params)?;
                d.load_samples(load);
                Some(d)
            })
            .collect();
        let routes = allocate_routes(&song);
        let mut events = Vec::new();
        for (ti, route) in routes.iter().enumerate() {
            // written notes plus echoes (score::expand); `note` stays the
            // written note's index so its effects apply to the copies too
            for snd in score::expand::sounding_notes(&song, ti) {
                let (n, ni) = (&snd.note, snd.src);
                let (route, program) = swap_route(&song, route, snd.inst);
                events.push(Event { tick: n.start, track: ti as u16, note: ni as u32, kind: EventKind::NoteOn { key: n.pitch, vel: n.vel }, route, program });
                // `cut=<beats>` shortens the sounding length (staccato) without changing the written one
                let cut = score::attr(&n.effects, "cut").and_then(|v| v.parse::<f64>().ok()).filter(|b| *b > 0.0).map(|b| (b * score::PPQ as f64).round() as score::Tick);
                let off = cut.map(|c| (n.start + c).min(n.end()).max(n.start + 1)).unwrap_or_else(|| n.end());
                events.push(Event { tick: off, track: ti as u16, note: ni as u32, kind: EventKind::NoteOff { key: n.pitch }, route, program });
            }
        }
        // offs before ons at the same tick so retriggers work
        events.sort_by_key(|e| (e.tick, matches!(e.kind, EventKind::NoteOn { .. })));
        let end_tick = song.end_tick();
        let volume = (0..song.tracks.len()).map(|ti| song.automation_points(ti, "volume").to_vec()).collect();
        let rack_defs = Arc::new(chips::rack::def_map(defs.clone()));
        Playable { song, events, routes, end_tick, volume, defs, rack_defs }
    }

    /// Track `track`'s volume automation at `tick` as a gain factor (1.0
    /// without a lane). Allocation-free, called from the audio thread.
    pub fn volume_at(&self, track: usize, tick: Tick) -> f32 {
        self.volume.get(track).and_then(|pts| score::Automation::value_at(pts, tick)).map(|v| v / 100.0).unwrap_or(1.0)
    }

    /// Index of the first event at or after `tick`.
    pub fn event_index_at(&self, tick: Tick) -> usize {
        self.events.partition_point(|e| e.tick < tick)
    }
}

/// Where a section's sound swap sends a note: a chip instrument goes to the
/// rack; a SoundFont sound on a GM track changes the channel's program; any
/// other swap (a SoundFont sound on a chip or MIDI track) keeps the track's
/// sound, which the checker reports.
fn swap_route(song: &Song, route: &Route, inst: Option<u32>) -> (Option<RouteKind>, Option<u8>) {
    let Some(i) = inst.and_then(|id| song.instrument(id)) else { return (None, None) };
    if i.chip().is_some() {
        return (Some(RouteKind::Inst(i.id)), None);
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

pub fn track_gain(tr: &Track) -> f32 {
    score::attr(&tr.attrs, "vol").and_then(|v| v.parse::<f32>().ok()).map(|v| (v / 100.0).clamp(0.0, 1.5)).unwrap_or(1.0)
}

pub fn track_pan(tr: &Track) -> f32 {
    score::attr(&tr.attrs, "pan").and_then(|v| v.parse::<f32>().ok()).map(|v| (v / 100.0).clamp(-1.0, 1.0)).unwrap_or(0.0)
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

/// GM tracks get distinct MIDI channels so their programs do not clash; all
/// percussion tracks share channel 9. More than 15 melodic tracks wrap around.
fn allocate_routes(song: &Song) -> Vec<Route> {
    let melodic: [u8; 15] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 14, 15];
    let mut next = 0usize;
    let mutes = effective_mutes(song);
    song.tracks
        .iter()
        .zip(mutes)
        .map(|(tr, muted)| {
            let inst = song.instrument_for_track(tr);
            let (gain, pan) = (track_gain(tr), track_pan(tr));
            if let Some(i) = inst.filter(|i| i.chip().is_some()) {
                return Route { kind: RouteKind::Inst(i.id), channel: 0, program: 0, bank: 0, muted, gain, pan };
            }
            if let Some(i) = inst.filter(|i| i.get("midi").is_some()) {
                let ch = i.get("channel").and_then(|c| c.parse::<u8>().ok()).unwrap_or(tr.channel) & 15;
                let program = i.get("program").and_then(|p| p.parse::<u8>().ok()).unwrap_or(tr.program) & 127;
                let bank = i.get("bank").and_then(|b| b.parse::<u8>().ok()).unwrap_or(0);
                return Route { kind: RouteKind::Midi, channel: ch, program, bank, muted, gain, pan };
            }
            let is_perc = tr.is_percussion()
                || inst.map(|i| i.get("bank") == Some("128") || i.get("kit").is_some()).unwrap_or(false);
            let program = inst
                .and_then(|i| i.get("program"))
                .and_then(|p| p.parse::<u8>().ok())
                .unwrap_or(tr.program);
            let channel = if is_perc {
                9
            } else {
                let c = melodic[next % melodic.len()];
                next += 1;
                c
            };
            Route { kind: RouteKind::Gm, channel, program: program & 127, bank: if is_perc { 128 } else { 0 }, muted, gain, pan }
        })
        .collect()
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
