//! An immutable, playback-ready snapshot of a song: flattened note events in
//! tick order (the sounding notes of `score::expand`: echoes included) plus
//! per-track synth routing. Built on the UI thread, swapped into
//! the audio thread atomically.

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
}

#[derive(Debug)]
pub struct Playable {
    pub song: Arc<Song>,
    pub events: Vec<Event>,
    pub routes: Vec<Route>,
    pub end_tick: Tick,
    /// Volume automation per track (index = track; empty = none), 0..100.
    pub volume: Vec<Vec<(Tick, f32)>>,
}

impl Playable {
    pub fn new(song: Arc<Song>) -> Playable {
        let routes = allocate_routes(&song);
        let mut events = Vec::new();
        for ti in 0..song.tracks.len() {
            // written notes plus echoes (score::expand); `note` stays the
            // written note's index so its effects apply to the copies too
            for snd in score::expand::sounding_notes(&song, ti) {
                let (n, ni) = (&snd.note, snd.src);
                events.push(Event { tick: n.start, track: ti as u16, note: ni as u32, kind: EventKind::NoteOn { key: n.pitch, vel: n.vel } });
                // `cut=<beats>` shortens the sounding length (staccato) without changing the written one
                let cut = score::attr(&n.effects, "cut").and_then(|v| v.parse::<f64>().ok()).filter(|b| *b > 0.0).map(|b| (b * score::PPQ as f64).round() as score::Tick);
                let off = cut.map(|c| (n.start + c).min(n.end()).max(n.start + 1)).unwrap_or_else(|| n.end());
                events.push(Event { tick: off, track: ti as u16, note: ni as u32, kind: EventKind::NoteOff { key: n.pitch } });
            }
        }
        // offs before ons at the same tick so retriggers work
        events.sort_by_key(|e| (e.tick, matches!(e.kind, EventKind::NoteOn { .. })));
        let end_tick = song.end_tick();
        let volume = (0..song.tracks.len()).map(|ti| song.automation_points(ti, "volume").to_vec()).collect();
        Playable { song, events, routes, end_tick, volume }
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
