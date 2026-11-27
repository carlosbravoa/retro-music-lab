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
    /// TIME line (none besides the bar and the signature).
    pub const TIME: &[&str] = &[];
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

    /// Length of one bar in ticks (at least 1).
    pub fn bar_ticks(&self) -> Tick {
        ((self.quarters_per_bar() * PPQ as f64).round() as Tick).max(1)
    }

    /// Ticks of one click of the metronome: the signature's own unit (a
    /// quarter in 3/4, an eighth in 6/8 and 7/8, a half in 2/2).
    pub fn click_ticks(&self) -> Tick {
        (4 * PPQ as Tick / self.den.max(1) as Tick).max(1)
    }

    /// The accent of click `k` (0-based) of a bar: the bar's first, the
    /// first of each later group (6/8 and 12/8 in threes, 5/x as 3+2, 7/8
    /// as 2+2+3, 7/4 as 4+3, other x/8 and x/16 in twos), else a beat.
    pub fn click_accent(&self, k: u32) -> Accent {
        if k == 0 {
            return Accent::Bar;
        }
        if self.group_starts().any(|g| g == k) {
            Accent::Group
        } else {
            Accent::Beat
        }
    }

    /// The clicks (0-based) where a group after the first starts.
    fn group_starts(&self) -> impl Iterator<Item = u32> {
        let n = self.num as u32;
        let groups: &'static [u32] = match (n, self.den >= 8) {
            (5, _) => &[3],
            (7, true) => &[2, 4],
            (7, false) => &[4],
            _ => &[],
        };
        // compound metres (6/8, 9/8, 12/8...) and the other x/8, x/16
        let step = if self.den >= 8 && n > 3 && groups.is_empty() { if n.is_multiple_of(3) { 3 } else { 2 } } else { 0 };
        let regular = (1..n).filter(move |k| step > 0 && k % step == 0);
        groups.iter().copied().chain(regular)
    }

    /// Where the roll draws beat lines in a bar (tick offsets after the
    /// bar line): every click in x/2 and x/4, the start of each group in
    /// x/8 and x/16 (the dotted quarters of 6/8).
    pub fn beat_offsets(&self) -> impl Iterator<Item = Tick> + '_ {
        let unit = self.click_ticks();
        (1..self.num as u32).filter(move |&k| self.den <= 4 || self.click_accent(k) != Accent::Beat || self.num <= 3).map(move |k| k as Tick * unit)
    }

    /// A signature `n/d` with `n` 1..=255 and `d` a power of two 1..=64.
    pub fn parse(text: &str) -> Option<TimeSig> {
        let (n, d) = text.trim().split_once('/')?;
        let num: u8 = n.trim().parse().ok()?;
        let den: u8 = d.trim().parse().ok()?;
        (num > 0 && den > 0 && den <= 64 && den.is_power_of_two()).then_some(TimeSig { num, den })
    }

    /// A bar of `ticks` as a signature over 4, 8 or 16 (None when it is
    /// no whole number of sixteenths, or longer than 255 of them).
    pub fn of_length(ticks: Tick) -> Option<TimeSig> {
        let q = PPQ as Tick;
        [(4u8, q), (8, q / 2), (16, q / 4)].into_iter().find(|(_, u)| ticks > 0 && ticks.is_multiple_of(*u) && ticks / u <= 255).map(|(den, u)| TimeSig { num: (ticks / u) as u8, den })
    }
}

impl std::fmt::Display for TimeSig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.num, self.den)
    }
}

/// How hard the metronome clicks: a bar's first beat, the first beat of a
/// group inside the bar (the fourth eighth of 6/8), any other beat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accent {
    Bar,
    Group,
    Beat,
}

/// A `## TIME <bar> <num>/<den>` line: from written bar `bar` (2 or later)
/// on, bars have signature `sig`, until the next one.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeChange {
    pub bar: u32,
    pub sig: TimeSig,
    /// `k=v` attributes this build does not know (kept for the round trip).
    pub attrs: Attrs,
    /// Comments before the TIME line and at its end.
    pub comments: Comments,
}

impl TimeChange {
    pub fn new(bar: u32, sig: TimeSig) -> TimeChange {
        TimeChange { bar, sig, attrs: Vec::new(), comments: Comments::default() }
    }
}

/// One stretch of bars of one signature: its first bar and tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarRun {
    pub bar: u32,
    pub tick: Tick,
    pub sig: TimeSig,
}

impl BarRun {
    pub fn bar_ticks(&self) -> Tick {
        self.sig.bar_ticks()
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
    /// The signature of bar 1 (the header's `time_signature:`).
    pub time_sig: TimeSig,
    /// Signature changes (`## TIME 9 6/8`), sorted by bar, each at bar 2 or
    /// later, one per bar. Bar math goes through [`Song::tick_of_bar`],
    /// [`Song::bar_beat`] and the other bar-map methods.
    pub time_changes: Vec<TimeChange>,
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
            time_changes: Vec::new(),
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

    /// The length of bar 1. Only for code that has not been told which
    /// bar it asks about; bar math uses [`Song::bar_ticks`] of a bar.
    #[doc(hidden)]
    pub fn ticks_per_bar(&self) -> Tick {
        self.time_sig.bar_ticks()
    }

    pub fn end_tick(&self) -> Tick {
        self.tracks.iter().map(Track::end_tick).max().unwrap_or(0)
    }

    /// The song has a `## TIME` line (more than one signature, or a pickup).
    pub fn has_time_changes(&self) -> bool {
        !self.time_changes.is_empty()
    }

    /// The stretch of one signature holding bar `bar` (1-based).
    pub fn run_of_bar(&self, bar: u32) -> BarRun {
        let mut run = BarRun { bar: 1, tick: 0, sig: self.time_sig };
        for c in &self.time_changes {
            if c.bar > bar.max(1) {
                break;
            }
            if c.bar > run.bar {
                run.tick += (c.bar - run.bar) as Tick * run.bar_ticks();
                run.bar = c.bar;
            }
            run.sig = c.sig;
        }
        run
    }

    /// The stretch of one signature holding `tick`.
    pub fn run_at(&self, tick: Tick) -> BarRun {
        let mut run = BarRun { bar: 1, tick: 0, sig: self.time_sig };
        for c in &self.time_changes {
            let at = run.tick + (c.bar.saturating_sub(run.bar)) as Tick * run.bar_ticks();
            if at > tick {
                break;
            }
            run = BarRun { bar: c.bar.max(run.bar), tick: at, sig: c.sig };
        }
        run
    }

    /// Every stretch of one signature, from bar 1.
    pub fn runs(&self) -> Vec<BarRun> {
        let mut out = vec![BarRun { bar: 1, tick: 0, sig: self.time_sig }];
        for c in &self.time_changes {
            let last = *out.last().unwrap();
            if c.bar > last.bar {
                out.push(BarRun { bar: c.bar, tick: last.tick + (c.bar - last.bar) as Tick * last.bar_ticks(), sig: c.sig });
            } else {
                out.last_mut().unwrap().sig = c.sig;
            }
        }
        out
    }

    /// The signature of bar `bar` (1-based).
    pub fn sig_at_bar(&self, bar: u32) -> TimeSig {
        self.run_of_bar(bar).sig
    }

    /// The signature in force at `tick`.
    pub fn sig_at(&self, tick: Tick) -> TimeSig {
        self.run_at(tick).sig
    }

    /// The length of bar `bar` in ticks.
    pub fn bar_ticks(&self, bar: u32) -> Tick {
        self.sig_at_bar(bar).bar_ticks()
    }

    /// The bar (1-based) holding `tick`.
    pub fn bar_at(&self, tick: Tick) -> u32 {
        let r = self.run_at(tick);
        r.bar + ((tick - r.tick) / r.bar_ticks()) as u32
    }

    /// The start of the bar holding `tick`.
    pub fn bar_start(&self, tick: Tick) -> Tick {
        self.tick_of_bar(self.bar_at(tick))
    }

    /// `tick` is on a bar line.
    pub fn is_bar_line(&self, tick: Tick) -> bool {
        self.bar_start(tick) == tick
    }

    /// The bar whose line is nearest `tick` (ties: the earlier).
    pub fn nearest_bar(&self, tick: Tick) -> u32 {
        let b = self.bar_at(tick);
        let (lo, hi) = (self.tick_of_bar(b), self.tick_of_bar(b + 1));
        if tick - lo <= hi - tick {
            b
        } else {
            b + 1
        }
    }

    /// Number of bars needed to contain every note (at least 1).
    pub fn length_bars(&self) -> u32 {
        match self.end_tick() {
            0 => 1,
            end => self.bar_at(end - 1),
        }
    }

    /// `(bar, beat)` 1-based for a tick; beat is fractional in quarter
    /// notes (1.0 = downbeat).
    pub fn bar_beat(&self, tick: Tick) -> (u32, f64) {
        let bar = self.bar_at(tick);
        let rem = tick - self.tick_of_bar(bar);
        (bar, rem as f64 / PPQ as f64 + 1.0)
    }

    /// Tick for a 1-based `bar:beat` position (a beat past the bar's end
    /// runs on into the next bars, as the parser always allowed).
    pub fn tick_at(&self, bar: u32, beat: f64) -> Tick {
        let beats = ((beat - 1.0).max(0.0) * PPQ as f64).round() as Tick;
        self.tick_of_bar(bar) + beats
    }

    /// The first tick of bar `bar` (1-based; bar 0 counts as 1).
    pub fn tick_of_bar(&self, bar: u32) -> Tick {
        let r = self.run_of_bar(bar);
        r.tick + (bar.max(1) - r.bar) as Tick * r.bar_ticks()
    }

    /// The start and end (exclusive) of bars `lo..=hi`.
    pub fn bars_ticks(&self, lo: u32, hi: u32) -> (Tick, Tick) {
        (self.tick_of_bar(lo.max(1)), self.tick_of_bar(hi.max(lo).max(1) + 1))
    }

    /// The bar lines from `lo` up to (not including) `hi`, with their bar
    /// number and signature.
    pub fn bar_lines(&self, lo: Tick, hi: Tick) -> Vec<(u32, Tick, TimeSig)> {
        let mut out = Vec::new();
        let mut bar = self.bar_at(lo);
        let mut t = self.tick_of_bar(bar);
        while t < hi {
            let sig = self.sig_at_bar(bar);
            if t >= lo {
                out.push((bar, t, sig));
            }
            t += sig.bar_ticks();
            bar += 1;
        }
        out
    }

    /// The next metronome click at or after `tick` (fractional ticks, as the
    /// sequencer counts) and its accent. Allocation-free.
    pub fn click_at_or_after(&self, tick: f64) -> (Tick, Accent) {
        let t = tick.max(0.0).ceil() as Tick;
        let r = self.run_at(t);
        let bar = r.bar + ((t - r.tick) / r.bar_ticks()) as u32;
        let start = r.tick + (bar - r.bar) as Tick * r.bar_ticks();
        let unit = r.sig.click_ticks();
        let k = (t - start).div_ceil(unit);
        if k < r.sig.num as Tick && start + k * unit < start + r.bar_ticks() {
            return (start + k * unit, r.sig.click_accent(k as u32));
        }
        (start + r.bar_ticks(), Accent::Bar)
    }

    /// Bar `bar` and the bars after it get signature `sig`, until the next
    /// change (bar 1 sets the header's). The music keeps its ticks and the
    /// bar lines after the change move; a later TIME line, and a section
    /// starting or ending later, keep their tick when it is still on a bar
    /// line, else move to the nearest one. Returns what moved, for the
    /// status line. A change that repeats the signature before it is dropped.
    pub fn set_time_sig_at(&mut self, bar: u32, sig: TimeSig) -> Vec<String> {
        let bar = bar.max(1);
        let at = self.tick_of_bar(bar);
        let later: Vec<(Tick, TimeChange)> = self.time_changes.iter().filter(|c| c.bar > bar).map(|c| (self.tick_of_bar(c.bar), c.clone())).collect();
        let secs: Vec<(usize, Tick, Tick)> = self
            .sections
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let (lo, hi) = self.bars_ticks(s.start_bar, s.end_bar);
                (i, lo, hi)
            })
            .filter(|(_, _, hi)| *hi > at)
            .collect();
        self.time_changes.retain(|c| c.bar < bar || (c.bar == bar && bar > 1));
        if bar == 1 {
            self.time_sig = sig;
        } else if let Some(c) = self.time_changes.iter_mut().find(|c| c.bar == bar) {
            c.sig = sig;
        } else {
            self.time_changes.push(TimeChange::new(bar, sig));
        }
        let mut said = Vec::new();
        for (tick, mut c) in later {
            let nb = self.nearest_bar(tick);
            if nb <= self.time_changes.last().map(|l| l.bar).unwrap_or(1).max(bar) {
                said.push(format!("the {} change at bar {} fell on bar {} and was dropped", c.sig, c.bar, nb));
                continue;
            }
            if self.tick_of_bar(nb) != tick {
                said.push(format!("the {} change moved to bar {nb} (its old place is no bar line now)", c.sig));
            }
            c.bar = nb;
            self.time_changes.push(c);
        }
        for (i, lo, hi) in secs {
            let a = self.nearest_bar(lo);
            let b = self.nearest_bar(hi).max(a + 1) - 1;
            let moved = self.tick_of_bar(a) != lo || self.tick_of_bar(b + 1) != hi;
            let s = &mut self.sections[i];
            if moved {
                said.push(format!("section {} moved to bars {a}-{b} (its old start or end is no bar line now)", s.name));
            }
            s.start_bar = a;
            s.end_bar = b;
        }
        self.drop_redundant_time_changes();
        said
    }

    /// Remove the change at bar `bar` (2 or later): its bars take the
    /// signature before it ([`Song::set_time_sig_at`]). False when there is none.
    pub fn remove_time_sig_at(&mut self, bar: u32) -> Option<Vec<String>> {
        if bar < 2 || !self.time_changes.iter().any(|c| c.bar == bar) {
            return None;
        }
        let before = self.sig_at_bar(bar - 1);
        let said = self.set_time_sig_at(bar, before);
        self.time_changes.retain(|c| c.bar != bar);
        Some(said)
    }

    /// Drop changes that repeat the signature before them (kept when they
    /// carry comments or attributes, as written).
    fn drop_redundant_time_changes(&mut self) {
        let mut prev = self.time_sig;
        self.time_changes.sort_by_key(|c| c.bar);
        self.time_changes.dedup_by_key(|c| c.bar);
        self.time_changes.retain(|c| {
            let keep = c.sig != prev || !c.comments.is_empty() || !c.attrs.is_empty();
            prev = c.sig;
            keep
        });
    }

    /// The signature of every bar from 1 to `bars`, each with the TIME line
    /// written there (for [`Song::splice_bars`]).
    fn bar_sigs(&self, bars: u32) -> Vec<(TimeSig, Option<TimeChange>)> {
        (1..=bars).map(|b| (self.sig_at_bar(b), self.time_changes.iter().find(|c| c.bar == b).cloned())).collect()
    }

    /// Edit the bar map only: remove `remove` bars at bar `at` and put bars
    /// of the signatures `insert` there. The bars around keep their
    /// signatures (TIME lines move with their bars; a bar that no longer
    /// follows its own signature gets a TIME line). Ticks, notes and
    /// sections are the caller's.
    pub fn splice_bars(&mut self, at: u32, remove: u32, insert: &[TimeSig]) {
        let at = at.max(1);
        let last = self.time_changes.last().map(|c| c.bar).unwrap_or(1);
        let n = last.max(at + remove) + 1;
        let mut bars = self.bar_sigs(n);
        let from = (at - 1) as usize;
        let to = (from + remove as usize).min(bars.len());
        bars.splice(from..to, insert.iter().map(|s| (*s, None)));
        self.time_sig = bars[0].0;
        self.time_changes.clear();
        let mut prev = bars[0].0;
        for (i, (sig, origin)) in bars.into_iter().enumerate().skip(1) {
            let bar = i as u32 + 1;
            match origin {
                Some(mut c) => {
                    c.bar = bar;
                    self.time_changes.push(c);
                }
                None if sig != prev => self.time_changes.push(TimeChange::new(bar, sig)),
                None => {}
            }
            prev = sig;
        }
    }

    /// Lay the bar map out from signature changes at ticks (bar 1's
    /// signature, then (tick, signature) pairs in order). A change that
    /// falls inside a bar shortens that bar to end there when the part is
    /// a whole number of sixteenths, else it moves to the nearest bar line.
    pub fn set_time_map_from_ticks(&mut self, first: TimeSig, changes: &[(Tick, TimeSig)]) {
        self.time_sig = first;
        self.time_changes.clear();
        for &(tick, sig) in changes {
            if tick == 0 {
                self.time_sig = sig;
                continue;
            }
            let b = self.bar_at(tick);
            let start = self.tick_of_bar(b);
            let bar = if start == tick {
                b
            } else if let Some(short) = TimeSig::of_length(tick - start) {
                self.put_time_change(b, short);
                b + 1
            } else {
                self.nearest_bar(tick).max(2)
            };
            self.put_time_change(bar, sig);
        }
        self.drop_redundant_time_changes();
    }

    /// Set the signature from `bar` on without moving anything else.
    fn put_time_change(&mut self, bar: u32, sig: TimeSig) {
        self.time_changes.retain(|c| c.bar <= bar);
        if bar <= 1 {
            self.time_sig = sig;
            self.time_changes.clear();
        } else if let Some(c) = self.time_changes.iter_mut().find(|c| c.bar == bar) {
            c.sig = sig;
        } else {
            self.time_changes.push(TimeChange::new(bar, sig));
        }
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

    /// 4/4 bars 1-2, a 2/4 bar 3, 6/8 bars 4-5, 4/4 from bar 6.
    fn three_changes() -> Song {
        Song { time_changes: vec![TimeChange::new(3, TimeSig { num: 2, den: 4 }), TimeChange::new(4, TimeSig { num: 6, den: 8 }), TimeChange::new(6, TimeSig { num: 4, den: 4 })], ..Default::default() }
    }

    #[test]
    fn the_bar_map_goes_both_ways_in_every_bar() {
        let s = three_changes();
        let q = PPQ as Tick;
        let starts = [0, 4 * q, 8 * q, 10 * q, 13 * q, 16 * q, 20 * q, 24 * q];
        for (i, &t) in starts.iter().enumerate() {
            let bar = i as u32 + 1;
            assert_eq!(s.tick_of_bar(bar), t, "bar {bar}");
            assert_eq!(s.bar_at(t), bar);
            assert_eq!(s.bar_beat(t), (bar, 1.0));
            let len = s.bar_ticks(bar);
            assert_eq!(starts.get(i + 1).map(|n| n - t).unwrap_or(4 * q), len, "length of bar {bar}");
            // every eighth inside the bar, there and back
            for off in (0..len).step_by(q as usize / 2) {
                let (b, beat) = s.bar_beat(t + off);
                assert_eq!(b, bar);
                assert_eq!(s.tick_at(b, beat), t + off);
            }
            assert_eq!(s.bar_beat(t + len - 1).0, bar, "the last tick of bar {bar}");
        }
        assert_eq!(s.sig_at_bar(4), TimeSig { num: 6, den: 8 });
        assert_eq!(s.sig_at(12 * q), TimeSig { num: 6, den: 8 });
        assert_eq!(s.sig_at(9 * q), TimeSig { num: 2, den: 4 });
        assert_eq!(s.sig_at(100 * q), TimeSig::default());
        assert!(s.is_bar_line(10 * q) && !s.is_bar_line(11 * q));
        assert_eq!(s.nearest_bar(11 * q), 4);
        assert_eq!(s.nearest_bar(12 * q), 5);
        let lines: Vec<u32> = s.bar_lines(9 * q, 20 * q).iter().map(|l| l.0).collect();
        assert_eq!(lines, vec![4, 5, 6]);
        let mut n = s.clone();
        n.tracks.push(Track::new("t", 0, 0));
        n.tracks[0].notes.push(Note::new(13 * q, 1, 60, 100));
        assert_eq!(n.length_bars(), 5);
        n.tracks[0].notes[0].start = 16 * q;
        assert_eq!(n.length_bars(), 6);
    }

    #[test]
    fn a_change_on_bar_one_is_the_header() {
        let a = crate::parse_score("time_signature: 4/4\n## TIME 1 3/4\n## TIME 3 4/4\n## TRACK 0 \"a\"\n003:01.00 C4 1 v100\n").unwrap();
        let b = crate::parse_score("time_signature: 3/4\n## TIME 3 4/4\n## TRACK 0 \"a\"\n003:01.00 C4 1 v100\n").unwrap();
        assert_eq!(a.time_sig, TimeSig { num: 3, den: 4 });
        assert_eq!(a.time_changes, b.time_changes);
        assert_eq!(a.tracks[0].notes, b.tracks[0].notes);
        assert_eq!(a.tracks[0].notes[0].start, 6 * PPQ as Tick);
        assert_eq!(crate::write_score(&a), crate::write_score(&b));
    }

    #[test]
    fn a_song_without_time_lines_counts_as_before() {
        let mut s = Song::default();
        let q = PPQ as Tick;
        for bar in 1..40u32 {
            assert_eq!(s.tick_of_bar(bar), (bar as Tick - 1) * 4 * q);
        }
        assert_eq!(s.bar_beat(4 * q * 7 + 3 * q / 2), (8, 2.5));
        assert_eq!(s.tick_at(1, 9.0), 8 * q, "a beat past the bar runs on");
        s.time_sig = TimeSig { num: 3, den: 4 };
        assert_eq!(s.tick_of_bar(5), 12 * q);
        assert_eq!(s.length_bars(), 1);
    }

    #[test]
    fn clicks_follow_the_signature() {
        let acc = |num, den| (0..num as u32).map(|k| TimeSig { num, den }.click_accent(k)).collect::<Vec<_>>();
        use Accent::*;
        assert_eq!(acc(4, 4), vec![Bar, Beat, Beat, Beat]);
        assert_eq!(acc(3, 4), vec![Bar, Beat, Beat]);
        assert_eq!(acc(6, 8), vec![Bar, Beat, Beat, Group, Beat, Beat]);
        assert_eq!(acc(5, 4), vec![Bar, Beat, Beat, Group, Beat]);
        assert_eq!(acc(7, 8), vec![Bar, Beat, Group, Beat, Group, Beat, Beat]);
        assert_eq!(acc(12, 8).iter().filter(|a| **a == Group).count(), 3);
        assert_eq!(TimeSig { num: 6, den: 8 }.click_ticks(), PPQ as Tick / 2);
        let s = three_changes();
        let q = PPQ as Tick;
        let mut t = 0.0;
        let mut clicks = Vec::new();
        while t < 17.0 * q as f64 {
            let (c, a) = s.click_at_or_after(t);
            clicks.push((c, a));
            t = c as f64 + 1.0;
        }
        // 4 + 4 quarters, 2 quarters, 6 + 6 eighths, then quarters
        assert_eq!(clicks.iter().filter(|c| c.0 < 10 * q).count(), 10);
        assert_eq!(clicks.iter().filter(|c| c.0 >= 10 * q && c.0 < 16 * q).count(), 12);
        assert_eq!(clicks.iter().find(|c| c.0 == 10 * q).unwrap().1, Bar);
        assert_eq!(clicks.iter().find(|c| c.0 == 10 * q + 3 * q / 2).unwrap().1, Group);
        assert_eq!(clicks.iter().find(|c| c.0 == 10 * q + q / 2).unwrap().1, Beat);
        assert_eq!(clicks.iter().find(|c| c.0 == 8 * q).unwrap().1, Bar);
        assert_eq!(s.click_at_or_after(8.5 * q as f64), (9 * q, Beat));
    }

    #[test]
    fn a_new_signature_rebars_what_follows() {
        let q = PPQ as Tick;
        let mut s = Song::default();
        s.time_changes.push(TimeChange::new(9, TimeSig { num: 6, den: 8 }));
        s.sections.push(Section { name: "A".into(), start_bar: 5, end_bar: 8, ..Default::default() });
        s.sections.push(Section { name: "B".into(), start_bar: 9, end_bar: 10, ..Default::default() });
        // bars 5-8 become 2/4: bar 9 (tick 32 q) is bar 13 now
        let said = s.set_time_sig_at(5, TimeSig { num: 2, den: 4 });
        assert!(said.is_empty(), "{said:?}");
        assert_eq!(s.time_changes.iter().map(|c| (c.bar, c.sig.num)).collect::<Vec<_>>(), vec![(5, 2), (13, 6)]);
        assert_eq!((s.sections[0].start_bar, s.sections[0].end_bar), (5, 12));
        assert_eq!((s.sections[1].start_bar, s.sections[1].end_bar), (13, 14));
        assert_eq!(s.tick_of_bar(13), 32 * q);
        // 3/4 from bar 5: 32 q is no bar line (5 bars of 3/4 end at 31 q)
        let said = s.set_time_sig_at(5, TimeSig { num: 3, den: 4 });
        assert_eq!(said.len(), 3, "{said:?}");
        assert_eq!(s.time_changes.iter().map(|c| c.bar).collect::<Vec<_>>(), vec![5, 10]);
        // setting the signature before it drops the change
        let mut t = Song::default();
        t.set_time_sig_at(3, TimeSig { num: 3, den: 4 });
        t.set_time_sig_at(3, TimeSig::default());
        assert!(t.time_changes.is_empty());
        t.set_time_sig_at(3, TimeSig { num: 3, den: 4 });
        assert!(t.remove_time_sig_at(3).is_some());
        assert!(t.time_changes.is_empty());
        assert!(t.remove_time_sig_at(3).is_none());
    }

    #[test]
    fn splicing_bars_keeps_their_signatures() {
        let mut s = three_changes();
        // two 3/4 bars before bar 4: the 6/8 bars move to 6-7
        s.splice_bars(4, 0, &[TimeSig { num: 3, den: 4 }; 2]);
        let m: Vec<(u32, String)> = s.time_changes.iter().map(|c| (c.bar, c.sig.to_string())).collect();
        assert_eq!(m, vec![(3, "2/4".into()), (4, "3/4".into()), (6, "6/8".into()), (8, "4/4".into())]);
        // delete the first 6/8 bar and the 3/4 bars: the second 6/8 bar keeps its signature
        s.splice_bars(4, 3, &[]);
        let m: Vec<(u32, String)> = s.time_changes.iter().map(|c| (c.bar, c.sig.to_string())).collect();
        assert_eq!(m, vec![(3, "2/4".into()), (4, "6/8".into()), (5, "4/4".into())]);
        // a pickup: one bar of 1/4 in front
        let mut p = Song::default();
        p.splice_bars(1, 0, &[TimeSig { num: 1, den: 4 }]);
        assert_eq!(p.time_sig, TimeSig { num: 1, den: 4 });
        assert_eq!(p.time_changes, vec![TimeChange::new(2, TimeSig::default())]);
        assert_eq!(p.tick_of_bar(2), PPQ as Tick);
    }

    #[test]
    fn a_map_from_ticks_shortens_a_bar_a_change_falls_in() {
        let q = PPQ as Tick;
        let mut s = Song::default();
        s.set_time_map_from_ticks(TimeSig::default(), &[(8 * q, TimeSig { num: 3, den: 4 }), (14 * q, TimeSig::default())]);
        assert_eq!(s.time_changes.iter().map(|c| c.bar).collect::<Vec<_>>(), vec![3, 5]);
        // a change half way through bar 2: bar 2 becomes 2/4
        s.set_time_map_from_ticks(TimeSig::default(), &[(6 * q, TimeSig { num: 3, den: 4 })]);
        assert_eq!(s.time_changes.iter().map(|c| (c.bar, c.sig.to_string())).collect::<Vec<_>>(), vec![(2, "2/4".to_string()), (3, "3/4".to_string())]);
        assert_eq!(s.tick_of_bar(3), 6 * q);
    }
}
