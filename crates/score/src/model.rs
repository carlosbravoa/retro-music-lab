//! The in-memory song model shared by the text format, MIDI I/O, the engine
//! and the MCP server.

/// Ticks per quarter note. 960 divides evenly by 2,3,4,5,6,8,10,12,15,16,...
pub const PPQ: u32 = 960;

/// Absolute time position in ticks from the start of the song.
pub type Tick = u64;

/// Key-value attributes kept in order so text round-trips keep their layout.
pub type Attrs = Vec<(String, String)>;

pub fn attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

pub fn set_attr(attrs: &mut Attrs, key: &str, value: impl Into<String>) {
    let value = value.into();
    if let Some(slot) = attrs.iter_mut().find(|(k, _)| k == key) {
        slot.1 = value;
    } else {
        attrs.push((key.to_string(), value));
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoChange {
    pub tick: Tick,
    pub bpm: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeSig {
    pub num: u8,
    pub den: u8,
}

impl TimeSig {
    /// Beats per bar where a beat is always a quarter note (matches the text format).
    pub fn quarters_per_bar(&self) -> f64 {
        self.num as f64 * 4.0 / self.den as f64
    }
}

impl Default for TimeSig {
    fn default() -> Self {
        TimeSig { num: 4, den: 4 }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub start: Tick,
    pub dur: Tick,
    pub pitch: u8,
    pub vel: u8,
    /// Per-note effects (`arp=0,3,7`, `slide=+2`, `duty=25`...). Empty for plain notes.
    pub effects: Attrs,
}

impl Note {
    pub fn new(start: Tick, dur: Tick, pitch: u8, vel: u8) -> Self {
        Note { start, dur, pitch, vel, effects: Vec::new() }
    }
    pub fn end(&self) -> Tick {
        self.start + self.dur
    }
}

/// An instrument definition (`## INSTRUMENT n "name" k=v ...`).
/// `chip=nes voice=pulse duty=50` or `sf2=gm bank=0 program=80`.
#[derive(Debug, Clone, PartialEq)]
pub struct Instrument {
    pub id: u32,
    pub name: String,
    pub params: Attrs,
}

impl Instrument {
    pub fn get(&self, key: &str) -> Option<&str> {
        attr(&self.params, key)
    }
    pub fn chip(&self) -> Option<&str> {
        self.get("chip")
    }
    pub fn is_sf2(&self) -> bool {
        self.get("sf2").is_some()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub name: String,
    /// 1-based inclusive bar range.
    pub start_bar: u32,
    pub end_bar: u32,
    pub repeat: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub name: String,
    pub instrument: Option<u32>,
    pub channel: u8,
    pub program: u8,
    pub notes: Vec<Note>,
    /// Other `k=v` attributes from the TRACK line (`mute=1`, `pan=-20`...).
    pub attrs: Attrs,
}

impl Track {
    pub fn new(name: impl Into<String>, channel: u8, program: u8) -> Self {
        Track { name: name.into(), instrument: None, channel, program, notes: Vec::new(), attrs: Vec::new() }
    }
    pub fn is_percussion(&self) -> bool {
        self.channel == 9
    }
    pub fn sort_notes(&mut self) {
        self.notes.sort_by_key(|n| (n.start, n.pitch));
    }
    pub fn end_tick(&self) -> Tick {
        self.notes.iter().map(Note::end).max().unwrap_or(0)
    }
    pub fn pitch_range(&self) -> Option<(u8, u8)> {
        let lo = self.notes.iter().map(|n| n.pitch).min()?;
        let hi = self.notes.iter().map(|n| n.pitch).max()?;
        Some((lo, hi))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    pub title: String,
    pub source: String,
    /// Sorted by tick; always at least one entry at tick 0.
    pub tempos: Vec<TempoChange>,
    pub time_sig: TimeSig,
    /// Text-format grid, units per beat (4 = sixteenths).
    pub grid: u32,
    pub key: Option<String>,
    /// Swing amount 0..=100 (percent) applied to off-beat grid units at playback.
    pub swing: f32,
    /// Default preset for new tracks: `gm`, `nes`, `c64`, `atari`, `gameboy`.
    pub preset: String,
    pub instruments: Vec<Instrument>,
    pub sections: Vec<Section>,
    pub tracks: Vec<Track>,
    /// Header lines we do not interpret, preserved verbatim (`key: value`).
    pub extra_header: Attrs,
}

impl Default for Song {
    fn default() -> Self {
        Song {
            title: String::new(),
            source: String::new(),
            tempos: vec![TempoChange { tick: 0, bpm: 120.0 }],
            time_sig: TimeSig::default(),
            grid: 4,
            key: None,
            swing: 0.0,
            preset: "gm".to_string(),
            instruments: Vec::new(),
            sections: Vec::new(),
            tracks: Vec::new(),
            extra_header: Vec::new(),
        }
    }
}

impl Song {
    pub fn initial_bpm(&self) -> f64 {
        self.tempos.first().map(|t| t.bpm).unwrap_or(120.0)
    }

    pub fn ticks_per_bar(&self) -> Tick {
        (self.time_sig.quarters_per_bar() * PPQ as f64).round() as Tick
    }

    pub fn end_tick(&self) -> Tick {
        self.tracks.iter().map(Track::end_tick).max().unwrap_or(0)
    }

    /// Number of bars needed to contain every note (at least 1).
    pub fn length_bars(&self) -> u32 {
        let tpb = self.ticks_per_bar().max(1);
        let end = self.end_tick();
        end.div_ceil(tpb).max(1) as u32
    }

    /// `(bar, beat)` 1-based for a tick; beat is fractional (1.0 = downbeat).
    pub fn bar_beat(&self, tick: Tick) -> (u32, f64) {
        let tpb = self.ticks_per_bar().max(1);
        let bar = tick / tpb;
        let rem = tick - bar * tpb;
        (bar as u32 + 1, rem as f64 / PPQ as f64 + 1.0)
    }

    /// Tick for a 1-based `bar:beat` position.
    pub fn tick_at(&self, bar: u32, beat: f64) -> Tick {
        let bars = (bar.max(1) - 1) as f64 * self.ticks_per_bar() as f64;
        let beats = (beat - 1.0).max(0.0) * PPQ as f64;
        (bars + beats).round() as Tick
    }

    pub fn tick_of_bar(&self, bar: u32) -> Tick {
        (bar.max(1) as Tick - 1) * self.ticks_per_bar()
    }

    /// Tempo in effect at `tick`.
    pub fn bpm_at(&self, tick: Tick) -> f64 {
        let mut bpm = self.initial_bpm();
        for t in &self.tempos {
            if t.tick <= tick {
                bpm = t.bpm;
            } else {
                break;
            }
        }
        bpm
    }

    /// Set the tempo from `tick` on, replacing a change at the same tick;
    /// tick 0 sets the initial tempo. Keeps `tempos` sorted.
    pub fn set_tempo_at(&mut self, tick: Tick, bpm: f64) {
        if let Some(t) = self.tempos.iter_mut().find(|t| t.tick == tick) {
            t.bpm = bpm;
        } else {
            self.tempos.push(TempoChange { tick, bpm });
            self.tempos.sort_by_key(|t| t.tick);
        }
    }

    /// Remove the tempo change at exactly `tick`. The initial tempo (tick 0)
    /// stays. Returns whether one was removed.
    pub fn remove_tempo_at(&mut self, tick: Tick) -> bool {
        let before = self.tempos.len();
        self.tempos.retain(|t| t.tick == 0 || t.tick != tick);
        self.tempos.len() != before
    }

    /// Next tempo change strictly after `tick`, if any.
    pub fn next_tempo_change(&self, tick: Tick) -> Option<&TempoChange> {
        self.tempos.iter().find(|t| t.tick > tick)
    }

    /// Wall-clock seconds from song start to `tick`, honoring the tempo map.
    pub fn tick_to_seconds(&self, tick: Tick) -> f64 {
        let mut secs = 0.0;
        let mut pos: Tick = 0;
        let mut bpm = self.initial_bpm();
        for t in &self.tempos {
            if t.tick >= tick {
                break;
            }
            if t.tick > pos {
                secs += (t.tick - pos) as f64 / PPQ as f64 * 60.0 / bpm;
                pos = t.tick;
            }
            bpm = t.bpm;
        }
        secs + (tick.saturating_sub(pos)) as f64 / PPQ as f64 * 60.0 / bpm
    }

    pub fn duration_seconds(&self) -> f64 {
        self.tick_to_seconds(self.end_tick())
    }

    pub fn instrument(&self, id: u32) -> Option<&Instrument> {
        self.instruments.iter().find(|i| i.id == id)
    }

    pub fn instrument_for_track(&self, track: &Track) -> Option<&Instrument> {
        track.instrument.and_then(|id| self.instrument(id))
    }

    pub fn sort_all(&mut self) {
        for t in &mut self.tracks {
            t.sort_notes();
        }
        self.tempos.sort_by_key(|t| t.tick);
        self.sections.sort_by_key(|s| s.start_bar);
    }

    /// Smallest unused instrument id.
    pub fn next_instrument_id(&self) -> u32 {
        (0..).find(|id| self.instrument(*id).is_none()).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions() {
        let s = Song::default();
        assert_eq!(s.ticks_per_bar(), 4 * PPQ as Tick);
        assert_eq!(s.tick_at(1, 1.0), 0);
        assert_eq!(s.tick_at(3, 2.5), 2 * 4 * PPQ as Tick + (PPQ as f64 * 1.5) as Tick);
        let (bar, beat) = s.bar_beat(s.tick_at(5, 3.25));
        assert_eq!(bar, 5);
        assert!((beat - 3.25).abs() < 1e-9);
    }

    #[test]
    fn tempo_map_seconds() {
        let s = Song {
            tempos: vec![TempoChange { tick: 0, bpm: 120.0 }, TempoChange { tick: 4 * PPQ as Tick, bpm: 60.0 }],
            ..Default::default()
        };
        // 4 beats at 120 = 2s, then 4 beats at 60 = 4s
        assert!((s.tick_to_seconds(8 * PPQ as Tick) - 6.0).abs() < 1e-9);
        assert_eq!(s.bpm_at(0), 120.0);
        assert_eq!(s.bpm_at(4 * PPQ as Tick), 60.0);
    }

    #[test]
    fn set_and_remove_tempo_changes() {
        let mut s = Song::default();
        let bar3 = s.tick_of_bar(3);
        s.set_tempo_at(bar3, 170.0);
        s.set_tempo_at(s.tick_of_bar(2), 140.0);
        assert_eq!(s.tempos.iter().map(|t| t.bpm).collect::<Vec<_>>(), vec![120.0, 140.0, 170.0]);
        s.set_tempo_at(bar3, 160.0);
        assert_eq!(s.tempos.len(), 3);
        assert_eq!(s.bpm_at(bar3), 160.0);
        s.set_tempo_at(0, 100.0);
        assert_eq!(s.initial_bpm(), 100.0);
        assert!(s.remove_tempo_at(bar3));
        assert!(!s.remove_tempo_at(0), "the initial tempo stays");
        assert_eq!(s.tempos.len(), 2);
    }
}
