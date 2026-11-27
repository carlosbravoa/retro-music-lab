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

/// The `k=v` keys each block kind understands. A key not listed is kept
/// in the file and reported by the checker as ignored; a wave that adds a
/// key adds it here.
pub mod known_keys {
    /// TRACK line (`channel`, `program`, `instrument` and `notes` are read by the parser).
    pub const TRACK: &[&str] = &["channel", "program", "instrument", "notes", "vol", "pan", "mute", "solo", "echo", "echo_vol", "echo_n", "reverb", "chorus"];
    /// Header keys kept in `Song::extra_header` that the engine reads (the
    /// parser reads title, tempo, key and the rest itself).
    pub const HEADER: &[&str] = &["strict", "master", "reverb_type", "reverb_time", "artist", "album"];
    /// SECTION line.
    pub const SECTION: &[&str] = &["bars", "repeat", "inst", "transpose", "key"];
    /// TEMPO line (none besides the position and bpm).
    pub const TEMPO: &[&str] = &[];
    /// AUTOMATION line.
    pub const AUTOMATION: &[&str] = &["track", "param"];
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
    /// What the author wrote that playback does not need: a spelling other
    /// than the key's and the comments that travel with the note. None for
    /// most notes (boxed so a plain note stays small).
    pub written: Option<Box<Written>>,
}

impl Note {
    pub fn new(start: Tick, dur: Tick, pitch: u8, vel: u8) -> Self {
        Note { start, dur, pitch, vel, effects: Vec::new(), written: None }
    }
    pub fn end(&self) -> Tick {
        self.start + self.dur
    }
    /// The spelling the note was written with, while it still names the
    /// note's pitch (an edit that changes the pitch drops it).
    pub fn spelling(&self) -> Option<&Spelling> {
        self.written.as_ref()?.spelling.as_ref().filter(|s| s.pitch == self.pitch)
    }
    /// A copy without its comments (its spelling stays): a paste does not
    /// repeat the original's comments.
    pub fn without_comments(&self) -> Note {
        let written = self.written.as_ref().and_then(|w| w.spelling).map(|sp| Box::new(Written { spelling: Some(sp), comments: Comments::default() }));
        Note { written, ..self.clone() }
    }
    /// The note's comments (full lines before it, a trailing one on its line).
    pub fn comments(&self) -> Option<&Comments> {
        self.written.as_ref().map(|w| &w.comments).filter(|c| !c.is_empty())
    }
}

/// A note's name as written when it differs from the key's spelling
/// (`E#4`, `Cb5`, a flat in a sharp key): letter 0 = C .. 6 = B,
/// accidental -2..2, and the pitch it named (the spelling is ignored once
/// the note's pitch differs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spelling {
    pub letter: u8,
    pub acc: i8,
    pub pitch: u8,
}

/// Comment lines that belong to a note, block or point: full lines written
/// before it (each with its `#`) and the comment at the end of its own line.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Comments {
    pub before: Vec<String>,
    pub trailing: Option<String>,
}

impl Comments {
    pub fn is_empty(&self) -> bool {
        self.before.is_empty() && self.trailing.is_none()
    }
}

/// See [`Note::written`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Written {
    pub spelling: Option<Spelling>,
    pub comments: Comments,
}

/// Where a comment outside tracks, sections and lanes sits in the file.
#[derive(Debug, Clone, PartialEq)]
pub enum CommentAnchor {
    /// Before header line `key` (`title`, `tempo`, a custom key...).
    Header(String),
    /// After the last header line, before the first block.
    HeaderEnd,
    /// Before `## INSTRUMENT id`.
    Instrument(u32),
    /// Before the `## TEMPO` line at this tick.
    Tempo(Tick),
    /// Before the `## PLAY` lines (and the first line's trailing comment).
    Play,
    /// At the end of the file.
    End,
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
    /// The chip the instrument plays on: `chip=`, or `sampler` for a
    /// sample instrument written without one (`sample=` or `kit=sample`).
    pub fn chip(&self) -> Option<&str> {
        self.get("chip").or_else(|| (!self.is_sf2() && self.uses_samples()).then_some("sampler"))
    }
    /// The instrument plays WAV files: `sample=` or `kit=sample`.
    pub fn uses_samples(&self) -> bool {
        self.get("sample").is_some() || self.get("kit") == Some("sample")
    }
    /// Every WAV the instrument names, as written: `sample=` (key None) and,
    /// for `kit=sample`, each drum key's file (`Kick="kick.wav"`).
    pub fn sample_refs(&self) -> Vec<(Option<u8>, &str)> {
        let mut out = Vec::new();
        if let Some(p) = self.get("sample") {
            out.push((None, p));
        }
        if self.get("kit") == Some("sample") {
            for (k, v) in &self.params {
                if let Some(key) = sample_kit_key(k) {
                    out.push((Some(key), v.as_str()));
                }
            }
        }
        out
    }
    pub fn is_sf2(&self) -> bool {
        self.get("sf2").is_some()
    }
}

/// The drum key a `kit=sample` parameter names (`Kick`, `HiHatC`, `n36`),
/// or None for any other parameter.
pub fn sample_kit_key(param: &str) -> Option<u8> {
    crate::notes::drum_to_midi(param).or_else(|| param.strip_prefix('n').and_then(|n| n.parse::<u8>().ok()).filter(|n| *n <= 127))
}

/// Where a sample path written in a score points: absolute paths as they
/// are, relative ones against the score file's directory (`base`), or the
/// current directory when the song has not been saved.
pub fn resolve_sample_path(base: Option<&std::path::Path>, path: &str) -> std::path::PathBuf {
    let p = std::path::Path::new(path);
    match base {
        Some(b) if p.is_relative() => b.join(p),
        _ => p.to_path_buf(),
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Section {
    pub name: String,
    /// 1-based inclusive bar range.
    pub start_bar: u32,
    pub end_bar: u32,
    pub repeat: u32,
    /// Sound swaps inside the section (`inst=0:2,1:3`): (track index,
    /// instrument id). Notes starting in the section play that instrument.
    pub instruments: Vec<(u32, u32)>,
    /// Semitones added at playback to the melodic notes that start in the
    /// section (`transpose=+2`); drum tracks and kits are left alone.
    pub transpose: i8,
    /// The key inside the section (`key="Bb major"`), as written: the key
    /// its written notes are in (before `transpose=`). None: the song's.
    pub key: Option<String>,
    /// `k=v` attributes this build does not know, kept in order so a file
    /// from a newer build survives a round trip.
    pub attrs: Attrs,
    /// Comments before the SECTION line and at its end.
    pub comments: Comments,
}

/// One entry of the play order (`## PLAY Intro Verse Chorus+2 x2`): a
/// section by name, played `times` times there, each pass transposed by
/// `transpose` semitones on top of the section's own `transpose=`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayEntry {
    pub name: String,
    pub transpose: i8,
    pub times: u32,
}

impl PlayEntry {
    pub fn new(name: impl Into<String>) -> PlayEntry {
        PlayEntry { name: name.into(), transpose: 0, times: 1 }
    }

    /// Longest `xN` an entry takes.
    pub const MAX_TIMES: u32 = 64;
}

/// An automation lane (`## AUTOMATION track=N param=volume`): points of
/// (tick, value), linear between points, flat before the first and after
/// the last. Parameters: `volume` (0..100, a percent of the track's level)
/// and `pan` (-100 left .. 0 centre .. 100 right).
#[derive(Debug, Clone, PartialEq)]
pub struct Automation {
    /// Index into `Song::tracks`.
    pub track: usize,
    pub param: String,
    /// Sorted by tick, one point per tick.
    pub points: Vec<(Tick, f32)>,
    /// `k=v` attributes this build does not know (kept for the round trip).
    pub attrs: Attrs,
    /// Comments before the AUTOMATION line and at its end.
    pub comments: Comments,
    /// Comments inside the lane, by the tick of the point they go with.
    pub point_comments: Vec<(Tick, Comments)>,
}

impl Automation {
    /// Parameters playback understands.
    pub const PARAMS: [&'static str; 2] = ["volume", "pan"];

    /// The values a lane of `param` may take: -100..100 for `pan`, else 0..100.
    pub fn range(param: &str) -> (f32, f32) {
        if param == "pan" {
            (-100.0, 100.0)
        } else {
            (0.0, 100.0)
        }
    }

    /// The lane's value at `tick` (None with no points). Allocation-free,
    /// so the audio thread can call it.
    pub fn value_at(points: &[(Tick, f32)], tick: Tick) -> Option<f32> {
        let first = points.first()?;
        if tick <= first.0 {
            return Some(first.1);
        }
        let i = points.partition_point(|p| p.0 <= tick);
        if i >= points.len() {
            return points.last().map(|p| p.1);
        }
        let (a, b) = (points[i - 1], points[i]);
        let f = (tick - a.0) as f32 / (b.0 - a.0).max(1) as f32;
        Some(a.1 + (b.1 - a.1) * f)
    }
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
    /// Comments before the TRACK line and at its end.
    pub comments: Comments,
}

impl Track {
    pub fn new(name: impl Into<String>, channel: u8, program: u8) -> Self {
        Track { name: name.into(), instrument: None, channel, program, notes: Vec::new(), attrs: Vec::new(), comments: Comments::default() }
    }
    /// Track volume as a factor, `vol=` percent / 100 (0..1.5; 1 without).
    pub fn gain(&self) -> f32 {
        attr(&self.attrs, "vol").and_then(|v| v.parse::<f32>().ok()).map(|v| (v / 100.0).clamp(0.0, 1.5)).unwrap_or(1.0)
    }
    /// Track pan -1..1 from `pan=-100..100` (0 without).
    pub fn pan(&self) -> f32 {
        attr(&self.attrs, "pan").and_then(|v| v.parse::<f32>().ok()).map(|v| (v / 100.0).clamp(-1.0, 1.0)).unwrap_or(0.0)
    }
    /// Reverb send 0..1 from `reverb=0..100` (0 without: a track sends nothing).
    pub fn reverb(&self) -> f32 {
        send_level(attr(&self.attrs, "reverb"))
    }
    /// Chorus send 0..1 from `chorus=0..100` (0 without).
    pub fn chorus(&self) -> f32 {
        send_level(attr(&self.attrs, "chorus"))
    }
    /// Set one of the mixer's keys (`vol`, `pan`, `reverb`, `chorus`) to
    /// `value`, rounded to a whole number and clamped to the key's range;
    /// at its default (vol 100, the others 0) the key is removed, so an
    /// untouched track's line stays as it was.
    pub fn set_mix(&mut self, key: &str, value: f32) {
        let (lo, hi, default) = match key {
            "vol" => (0.0, 150.0, 100.0),
            "pan" => (-100.0, 100.0, 0.0),
            _ => (0.0, 100.0, 0.0),
        };
        let v = value.clamp(lo, hi).round();
        if v == default {
            self.attrs.retain(|(k, _)| k != key);
        } else {
            set_attr(&mut self.attrs, key, format!("{v:.0}"));
        }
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

/// A send level 0..1 from a `0..100` value (0 when absent or unreadable).
fn send_level(v: Option<&str>) -> f32 {
    v.and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite()).map(|v| (v / 100.0).clamp(0.0, 1.0)).unwrap_or(0.0)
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
    /// The order the sections play in (`## PLAY`); empty: the written
    /// order, bar 1 to the end, with in-place repeats.
    pub play: Vec<PlayEntry>,
    pub tracks: Vec<Track>,
    /// Automation lanes, at most one per track and parameter.
    pub automation: Vec<Automation>,
    /// Header lines we do not interpret, preserved verbatim (`key: value`).
    pub extra_header: Attrs,
    /// `## BLOCK` kinds this build does not know: each entry is the block
    /// line followed by its body lines (up to the next `##`), joined by
    /// newlines, written back verbatim after the known blocks (comment lines
    /// written before the block are the entry's first lines).
    pub extra_blocks: Vec<String>,
    /// Comments in the header, before instruments and tempo changes, and
    /// at the end of the file (those of notes, tracks, sections and lanes
    /// are kept with them).
    pub comments: Vec<(CommentAnchor, Comments)>,
    /// `k=v` attributes on `## TEMPO` lines that this build does not know,
    /// by the tempo change's tick (kept for the round trip).
    pub tempo_attrs: Vec<(Tick, Attrs)>,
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
            play: Vec::new(),
            tracks: Vec::new(),
            automation: Vec::new(),
            extra_header: Vec::new(),
            extra_blocks: Vec::new(),
            comments: Vec::new(),
            tempo_attrs: Vec::new(),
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

    /// Points of track `track`'s lane for `param` (empty when it has none).
    pub fn automation_points(&self, track: usize, param: &str) -> &[(Tick, f32)] {
        self.automation.iter().find(|a| a.track == track && a.param == param).map(|a| &a.points[..]).unwrap_or(&[])
    }

    /// Replace a lane's points (sorted, one per tick, values clamped to
    /// the parameter's [`Automation::range`]); an empty list removes the lane.
    pub fn set_automation(&mut self, track: usize, param: &str, mut points: Vec<(Tick, f32)>) {
        points.sort_by_key(|p| p.0);
        points.dedup_by_key(|p| p.0);
        let (lo, hi) = Automation::range(param);
        for p in &mut points {
            p.1 = p.1.clamp(lo, hi);
        }
        if points.is_empty() {
            self.automation.retain(|a| !(a.track == track && a.param == param));
        } else {
            let old = self.automation.iter().position(|a| a.track == track && a.param == param).map(|i| self.automation.remove(i));
            let (attrs, comments, point_comments) = old.map(|a| (a.attrs, a.comments, a.point_comments)).unwrap_or_default();
            self.automation.push(Automation { track, param: param.to_string(), points, attrs, comments, point_comments });
            self.automation.sort_by(|a, b| (a.track, &a.param).cmp(&(b.track, &b.param)));
        }
    }

    /// The key text at `tick`: its section's `key=`, else the song's `key:`.
    pub fn key_text_at(&self, tick: Tick) -> Option<&str> {
        self.section_at_bar(self.bar_beat(tick).0).and_then(|s| s.key.as_deref()).or(self.key.as_deref())
    }

    /// The section whose `key=` applies at `tick` (None: the song's key).
    pub fn key_section_at(&self, tick: Tick) -> Option<&Section> {
        self.section_at_bar(self.bar_beat(tick).0).filter(|s| s.key.is_some())
    }

    /// The play order resolved against the sections: (section index,
    /// transpose, times) per entry; entries naming no section are left out.
    pub fn play_order(&self) -> Vec<(usize, i8, u32)> {
        self.play.iter().filter_map(|e| self.sections.iter().position(|s| s.name == e.name).map(|i| (i, e.transpose, e.times.max(1)))).collect()
    }

    /// Some section has a `key=` of its own.
    pub fn has_section_keys(&self) -> bool {
        self.sections.iter().any(|s| s.key.is_some())
    }

    /// The section bar `bar` (1-based) is in; the first match when they overlap.
    pub fn section_at_bar(&self, bar: u32) -> Option<&Section> {
        self.sections.iter().find(|s| bar >= s.start_bar && bar <= s.end_bar)
    }

    /// The instrument a note of track `ti` starting at `tick` plays, when its
    /// section swaps it (`inst=` on the SECTION line).
    pub fn section_instrument(&self, ti: usize, tick: Tick) -> Option<u32> {
        let sec = self.section_at_bar(self.bar_beat(tick).0)?;
        sec.instruments.iter().find(|(t, _)| *t as usize == ti).map(|(_, i)| *i)
    }

    /// The track plays drums: channel 9, or a kit / bank 128 sound.
    pub fn track_is_drums(&self, ti: usize) -> bool {
        let Some(t) = self.tracks.get(ti) else { return false };
        t.is_percussion() || self.instrument_for_track(t).map(|i| i.get("kit").is_some() || i.get("bank") == Some("128")).unwrap_or(false)
    }

    /// Semitones a note of track `ti` starting at `tick` is transposed by at
    /// playback (its section's `transpose=`; 0 for drum tracks).
    pub fn section_transpose(&self, ti: usize, tick: Tick) -> i8 {
        if self.track_is_drums(ti) {
            return 0;
        }
        self.section_at_bar(self.bar_beat(tick).0).map(|s| s.transpose).unwrap_or(0)
    }

    /// The comments kept at `anchor` (None when there are none).
    pub fn comments_at(&self, anchor: &CommentAnchor) -> Option<&Comments> {
        self.comments.iter().find(|(a, _)| a == anchor).map(|(_, c)| c)
    }

    /// Remove track `i` and what refers to it (automation, section sound
    /// swaps); later tracks' references follow them.
    pub fn remove_track(&mut self, i: usize) -> Track {
        self.automation.retain(|a| a.track != i);
        for a in &mut self.automation {
            if a.track > i {
                a.track -= 1;
            }
        }
        for s in &mut self.sections {
            s.instruments.retain(|(t, _)| *t as usize != i);
            for p in &mut s.instruments {
                if p.0 as usize > i {
                    p.0 -= 1;
                }
            }
        }
        self.tracks.remove(i)
    }

    /// Swap tracks `i` and `j`, automation included.
    pub fn swap_tracks(&mut self, i: usize, j: usize) {
        self.tracks.swap(i, j);
        for a in &mut self.automation {
            if a.track == i {
                a.track = j;
            } else if a.track == j {
                a.track = i;
            }
        }
        for s in &mut self.sections {
            for p in &mut s.instruments {
                if p.0 as usize == i {
                    p.0 = j as u32;
                } else if p.0 as usize == j {
                    p.0 = i as u32;
                }
            }
        }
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
    fn automation_interpolates_and_is_flat_at_the_edges() {
        let pts = [(100, 100.0), (200, 50.0), (300, 50.0), (400, 0.0)];
        let v = |t| Automation::value_at(&pts, t).unwrap();
        assert_eq!(v(0), 100.0, "flat before the first point");
        assert_eq!(v(100), 100.0);
        assert_eq!(v(150), 75.0);
        assert_eq!(v(200), 50.0);
        assert_eq!(v(250), 50.0);
        assert_eq!(v(350), 25.0);
        assert_eq!(v(400), 0.0);
        assert_eq!(v(10_000), 0.0, "flat after the last");
        assert_eq!(Automation::value_at(&[], 5), None);
        assert_eq!(Automation::value_at(&[(50, 30.0)], 0), Some(30.0));
    }

    #[test]
    fn automation_follows_track_moves_and_deletes() {
        let mut s = Song::default();
        for n in ["a", "b", "c"] {
            s.tracks.push(Track::new(n, 0, 0));
        }
        s.set_automation(2, "volume", vec![(10, 150.0), (0, 20.0), (10, 99.0)]);
        assert_eq!(s.automation_points(2, "volume"), &[(0, 20.0), (10, 100.0)], "sorted, one per tick, clamped");
        s.swap_tracks(1, 2);
        assert_eq!(s.automation_points(1, "volume").len(), 2);
        s.remove_track(0);
        assert_eq!(s.automation[0].track, 0);
        s.remove_track(0);
        assert!(s.automation.is_empty());
        s.set_automation(0, "volume", vec![]);
        assert!(s.automation.is_empty());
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
