//! Smart assist: drum patterns and fills, accompaniment from a chord
//! progression, quantize/humanize, key detection and harmony analysis.
//! Pure functions on the song model; the UI and the MCP tools call them.

use crate::theory::{Key, Mode};
use score::{Note, Song, Tick, TimeSig, Track, PPQ};

// ---------------------------------------------------------------- drums

pub const DRUM_STYLES: [&str; 7] = ["rock", "funk", "breakbeat", "halftime", "four", "march", "shuffle"];

/// Steps of a sixteenth; `x` accent, `o` soft, `.` rest. 16 steps for
/// 4/4, 12 for the 3/4 and 6/8 patterns.
struct Pat {
    kick: &'static str,
    snare: &'static str,
    hat: &'static str,
    ohat: &'static str,
    /// Swing applied to off-16ths, percent.
    swing: f32,
}

fn pattern(style: &str) -> Option<Pat> {
    Some(match style {
        "rock" => Pat { kick: "x...x...x...x.o.", snare: "....x.......x...", hat: "x.o.x.o.x.o.x.o.", ohat: "................", swing: 0.0 },
        "funk" => Pat { kick: "x..x..x...x..x..", snare: "....x..o....x..o", hat: "xoxoxoxoxoxoxoxo", ohat: "..........x.....", swing: 20.0 },
        "breakbeat" => Pat { kick: "x.....x..x..x...", snare: "....x..o.o..x...", hat: "x.x.x.x.x.x.x.x.", ohat: "......x.........", swing: 0.0 },
        "halftime" => Pat { kick: "x.......o.x.....", snare: "........x.......", hat: "x.o.x.o.x.o.x.o.", ohat: "..............x.", swing: 0.0 },
        "four" => Pat { kick: "x...x...x...x...", snare: "....x.......x...", hat: "..x...x...x...x.", ohat: "................", swing: 0.0 },
        "march" => Pat { kick: "x.......x.......", snare: "x.o.x.o.x.o.xoxo", hat: "................", ohat: "................", swing: 0.0 },
        "shuffle" => Pat { kick: "x.....x.x.....x.", snare: "....x.......x...", hat: "x.ox.ox.ox.ox.o.", ohat: "................", swing: 66.0 },
        _ => return None,
    })
}

/// The 3/4 pattern of a style: a waltz feel, kick on one, snare on two and three.
fn pattern_3_4(style: &str) -> Option<Pat> {
    let swing = pattern(style)?.swing;
    Some(match style {
        "rock" => Pat { kick: "x.......o...", snare: "....x...x...", hat: "x.o.x.o.x.o.", ohat: "............", swing },
        "funk" => Pat { kick: "x..x......x.", snare: "....x..o..o.", hat: "xoxoxoxoxoxo", ohat: "......x.....", swing },
        "breakbeat" => Pat { kick: "x.....x..x..", snare: "....x.....x.", hat: "x.x.x.x.x.x.", ohat: "..........x.", swing },
        "halftime" => Pat { kick: "x.......o...", snare: "........x...", hat: "x.o.x.o.x.o.", ohat: "..........x.", swing },
        "four" => Pat { kick: "x...x...x...", snare: "....x...x...", hat: "..x...x...x.", ohat: "............", swing },
        "march" => Pat { kick: "x.......x...", snare: "x.o.x.o.xoxo", hat: "............", ohat: "............", swing },
        "shuffle" => Pat { kick: "x.....x.....", snare: "....x...x...", hat: "x.ox.ox.ox.o", ohat: "............", swing },
        _ => return None,
    })
}

/// The 6/8 pattern of a style: two dotted-quarter beats, the backbeat on
/// the fourth eighth, hats on the eighths.
fn pattern_6_8(style: &str) -> Option<Pat> {
    let swing = pattern(style)?.swing;
    Some(match style {
        "rock" => Pat { kick: "x.........x.", snare: "......x.....", hat: "x.o.o.x.o.o.", ohat: "............", swing },
        "funk" => Pat { kick: "x...x.....x.", snare: "......x...o.", hat: "xoxoxoxoxoxo", ohat: "....x.......", swing },
        "breakbeat" => Pat { kick: "x...x....x..", snare: "......x...x.", hat: "x.x.x.x.x.x.", ohat: "..........x.", swing },
        "halftime" => Pat { kick: "x.......o...", snare: "......x.....", hat: "x.o.o.x.o.o.", ohat: "..........x.", swing },
        "four" => Pat { kick: "x.....x.....", snare: "......x.....", hat: "..x.x...x.x.", ohat: "............", swing },
        "march" => Pat { kick: "x.....x.....", snare: "x.o.o.x.o.xo", hat: "............", ohat: "............", swing },
        "shuffle" => Pat { kick: "x.....x...x.", snare: "......x.....", hat: "x.ox.ox.ox.o", ohat: "............", swing },
        _ => return None,
    })
}

/// The pattern of a style for a bar of `sig`: its own in 4/4, 3/4 and
/// 6/8 (true), else the 4/4 pattern cut or run on to the bar (false).
fn pattern_for(style: &str, sig: TimeSig) -> Option<(Pat, bool)> {
    match (sig.num, sig.den) {
        (3, 4) => pattern_3_4(style).map(|p| (p, true)),
        (6, 8) => pattern_6_8(style).map(|p| (p, true)),
        (4, 4) => pattern(style).map(|p| (p, true)),
        _ => pattern(style).map(|p| (p, false)),
    }
}

/// Sixteenth steps in bar `bar`.
fn steps_in(song: &Song, bar: u32) -> usize {
    (song.bar_ticks(bar) / (PPQ as Tick / 4)).max(1) as usize
}

/// What the drum generators did with the signatures of `bars`, for the
/// status line: None when every bar is 4/4, 3/4 or 6/8 (each has its own
/// patterns), else which signatures took the 4/4 pattern cut or run on.
pub fn drum_fit_note(song: &Song, bars: (u32, u32)) -> Option<String> {
    let mut odd: Vec<TimeSig> = Vec::new();
    for bar in bars.0.max(1)..=bars.1.max(bars.0) {
        let sig = song.sig_at_bar(bar);
        if !matches!((sig.num, sig.den), (4, 4) | (3, 4) | (6, 8)) && !odd.contains(&sig) {
            odd.push(sig);
        }
    }
    if odd.is_empty() {
        return None;
    }
    let names: Vec<String> = odd.iter().map(|s| format!("{s} ({})", if s.bar_ticks() < 4 * PPQ as Tick { "cut" } else { "run on" })).collect();
    Some(format!("the 4/4 pattern was fitted to the {} bars", names.join(", ")))
}

/// Lay `steps` from the bar's start, one sixteenth each, cycled to fill the
/// bar and cut at its end.
#[allow(clippy::too_many_arguments)]
fn lay(notes: &mut Vec<Note>, song: &Song, bar: u32, steps: &str, key: u8, accent: u8, soft: u8, swing: f32) {
    let base = song.tick_of_bar(bar);
    let step = PPQ as Tick / 4;
    let pat: Vec<char> = steps.chars().collect();
    if pat.is_empty() {
        return;
    }
    for i in 0..steps_in(song, bar) {
        let vel = match pat[i % pat.len()] {
            'x' => accent,
            'o' => soft,
            _ => continue,
        };
        let mut t = base + i as Tick * step;
        if i % 2 == 1 {
            t += (step as f32 * swing / 100.0 / 3.0) as Tick;
        }
        notes.push(Note::new(t, step / 2, key, vel));
    }
}

/// GM-keyed drum pattern (36 kick, 38 snare, 42/46 hats) for the bar range,
/// each bar in its own signature (see [`drum_fit_note`]).
pub fn drum_pattern(song: &Song, style: &str, bars: (u32, u32)) -> Option<Vec<Note>> {
    pattern(style)?;
    let mut notes = Vec::new();
    for bar in bars.0.max(1)..=bars.1.max(bars.0) {
        let (p, _) = pattern_for(style, song.sig_at_bar(bar))?;
        lay(&mut notes, song, bar, p.kick, 36, 118, 95, p.swing);
        lay(&mut notes, song, bar, p.snare, 38, 112, 80, p.swing);
        lay(&mut notes, song, bar, p.hat, 42, 85, 55, p.swing);
        lay(&mut notes, song, bar, p.ohat, 46, 90, 70, p.swing);
    }
    notes.sort_by_key(|n| (n.start, n.pitch));
    Some(notes)
}

/// A one-bar fill in `bar`: variant 0 = snare build, 1 = tom descent, 2 =
/// syncopated kick/snare + crash. The groove takes the first half of the
/// bar and the fill the second, in any signature.
pub fn drum_fill(song: &Song, style: &str, bar: u32, variant: u8) -> Vec<Note> {
    let sig = song.sig_at_bar(bar);
    let p = pattern_for(style, sig).or_else(|| pattern_for("rock", sig)).map(|(p, _)| p).unwrap_or_else(|| pattern("rock").unwrap());
    let n = steps_in(song, bar);
    let half = n / 2;
    let base = song.tick_of_bar(bar);
    let step = PPQ as Tick / 4;
    let mut notes = Vec::new();
    // `steps` cycled over the first half of the bar
    let first_half = |steps: &str| -> String { steps.chars().cycle().take(half).chain(std::iter::repeat_n('.', n - half)).collect() };
    let snare_at_two: String = (0..n).map(|i| if i == 4 && i < half { 'x' } else { '.' }).collect();
    match variant % 3 {
        0 => {
            // first half groove, second half snare roll with rising velocity
            lay(&mut notes, song, bar, &first_half(p.kick), 36, 118, 95, 0.0);
            lay(&mut notes, song, bar, &first_half(p.hat), 42, 85, 55, 0.0);
            lay(&mut notes, song, bar, &snare_at_two, 38, 112, 80, 0.0);
            for i in half..n {
                let vel = 70 + ((i - half) * 7).min(57) as u8;
                notes.push(Note::new(base + i as Tick * step, step / 2, 38, vel.min(127)));
            }
        }
        1 => {
            let kicks: String = (0..n).map(|i| if i == 0 || i == half { 'x' } else { '.' }).collect();
            lay(&mut notes, song, bar, &kicks, 36, 118, 95, 0.0);
            lay(&mut notes, song, bar, &snare_at_two, 38, 112, 80, 0.0);
            let toms = [50u8, 48, 47, 45, 43, 41];
            for (k, i) in (half..n).enumerate() {
                let tom = toms[(k / 2).min(toms.len() - 1)];
                let key = if i % 2 == 0 { tom } else { 38 };
                notes.push(Note::new(base + i as Tick * step, step / 2, key, if i % 2 == 0 { 110 } else { 85 }));
            }
        }
        _ => {
            lay(&mut notes, song, bar, "x..x..x...x.x...", 36, 118, 100, 0.0);
            lay(&mut notes, song, bar, "....x....x....xx", 38, 112, 90, 0.0);
            lay(&mut notes, song, bar, "x.x.x.x.x.x.x...", 42, 80, 55, 0.0);
            let crash: String = (0..n).map(|i| if i + 2 == n { 'x' } else { '.' }).collect();
            lay(&mut notes, song, bar, &crash, 49, 110, 90, 0.0);
        }
    }
    notes.sort_by_key(|n| (n.start, n.pitch));
    notes
}

// ---------------------------------------------------------------- chords

#[derive(Debug, Clone, PartialEq)]
pub struct ChordSym {
    /// Root pitch class 0..11.
    pub root: u8,
    pub minor: bool,
    pub dim: bool,
    pub seventh: bool,
    pub name: String,
}

impl ChordSym {
    /// Pitches of the chord in close voicing starting at or above `low`.
    pub fn voicing(&self, low: u8) -> Vec<u8> {
        let mut root = low + ((self.root as i32 - low as i32).rem_euclid(12)) as u8;
        if root > 127 {
            root -= 12;
        }
        let third = if self.minor || self.dim { 3 } else { 4 };
        let fifth = if self.dim { 6 } else { 7 };
        let mut v = vec![root, root + third, root + fifth];
        if self.seventh {
            v.push(root + if self.minor || self.dim { 10 } else if self.name.contains("maj7") { 11 } else { 10 });
        }
        v.into_iter().filter(|p| *p <= 127).collect()
    }
}

fn parse_root(s: &str) -> Option<(u8, &str)> {
    let mut chars = s.chars();
    let letter = chars.next()?;
    let mut pc: i32 = match letter.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let mut rest = &s[1..];
    if let Some(r) = rest.strip_prefix('#') {
        pc += 1;
        rest = r;
    } else if let Some(r) = rest.strip_prefix('b') {
        pc -= 1;
        rest = r;
    }
    Some((pc.rem_euclid(12) as u8, rest))
}

fn parse_roman(tok: &str, key: &Key) -> Option<ChordSym> {
    let t = tok.trim_end_matches('7').trim_end_matches('°').trim_end_matches("dim");
    let upper = t.to_ascii_uppercase();
    let degree = match upper.as_str() {
        "I" => 0,
        "II" => 1,
        "III" => 2,
        "IV" => 3,
        "V" => 4,
        "VI" => 5,
        "VII" => 6,
        _ => return None,
    };
    let iv = key.harmony().mode.intervals();
    if degree >= iv.len() {
        return None;
    }
    let root_pitch = key.tonic + iv[degree];
    let tri = key.chord(60 + root_pitch % 12, false);
    let third = (tri[1] as i32 - tri[0] as i32).rem_euclid(12);
    let fifth = (tri[2] as i32 - tri[0] as i32).rem_euclid(12);
    let dim = tok.contains('°') || tok.contains("dim") || fifth == 6;
    let minor = t.chars().all(|c| c.is_lowercase()) && !dim || (third == 3 && !dim && t.chars().all(|c| c.is_lowercase()));
    let minor = if t.chars().all(|c| c.is_uppercase()) { false } else { minor || third == 3 };
    Some(ChordSym { root: root_pitch % 12, minor, dim, seventh: tok.ends_with('7'), name: tok.to_string() })
}

/// Parse one chord token: `Am`, `F#m7`, `Bdim`, `G7`, `Cmaj7`, or a roman numeral (needs a key).
pub fn parse_chord(tok: &str, key: Option<&Key>) -> Option<ChordSym> {
    if let Some(k) = key {
        if tok.chars().next().map(|c| "iIvV".contains(c)).unwrap_or(false) && !tok.starts_with("Im") {
            if let Some(c) = parse_roman(tok, k) {
                return Some(c);
            }
        }
    }
    let (root, rest) = parse_root(tok)?;
    let rest_l = rest.to_ascii_lowercase();
    let dim = rest_l.starts_with("dim") || rest_l.starts_with('°');
    let minor = !dim && (rest_l.starts_with('m') && !rest_l.starts_with("maj"));
    let seventh = rest_l.contains('7');
    Some(ChordSym { root, minor, dim, seventh, name: tok.to_string() })
}

/// A chord placed in time.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedChord {
    pub start: Tick,
    pub end: Tick,
    pub chord: ChordSym,
}

/// Parse a progression like `Am F C G`, `Am | F | C G`, or `i VI III VII` and
/// spread it over `bars`, repeating as needed. Bars separated by `|` hold
/// their chords evenly; without `|` each chord takes one bar.
pub fn parse_progression(text: &str, key: Option<&Key>, song: &Song, bars: (u32, u32)) -> Result<Vec<PlacedChord>, String> {
    let segments: Vec<Vec<ChordSym>> = if text.contains('|') {
        text.split('|')
            .map(|seg| seg.split_whitespace().map(|t| parse_chord(t, key).ok_or_else(|| format!("unknown chord '{t}'"))).collect::<Result<Vec<_>, _>>())
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        text.split_whitespace().map(|t| parse_chord(t, key).map(|c| vec![c]).ok_or_else(|| format!("unknown chord '{t}'"))).collect::<Result<Vec<_>, _>>()?
    };
    if segments.is_empty() {
        return Err("empty progression".into());
    }
    let mut out = Vec::new();
    for (i, bar) in (bars.0.max(1)..=bars.1.max(bars.0)).enumerate() {
        let seg = &segments[i % segments.len()];
        let base = song.tick_of_bar(bar);
        // the bar's own length: the bass and comp styles fill each chord
        let len = song.bar_ticks(bar) / seg.len() as Tick;
        for (k, c) in seg.iter().enumerate() {
            out.push(PlacedChord { start: base + k as Tick * len, end: base + (k as Tick + 1) * len, chord: c.clone() });
        }
    }
    Ok(out)
}

pub const ACCOMP_STYLES: [&str; 6] = ["eighths", "walking", "octaves", "arp16", "stabs", "pad"];

pub struct Accomp {
    pub bass: Vec<Note>,
    pub comp: Vec<Note>,
}

/// Bass and comp/arp parts for placed chords. Bass styles: eighths, walking,
/// octaves; comp styles: arp16, stabs, pad. Unknown style = eighths + stabs.
pub fn accompany(chords: &[PlacedChord], bass_style: &str, comp_style: &str) -> Accomp {
    let e = PPQ as Tick / 2;
    let s16 = PPQ as Tick / 4;
    let mut bass = Vec::new();
    let mut comp = Vec::new();
    for pc in chords {
        let root = pc.chord.voicing(36)[0]; // C2..B2
        let fifth = root + if pc.chord.dim { 6 } else { 7 };
        let len = pc.end - pc.start;
        match bass_style {
            "walking" => {
                let seq = [root, root + if pc.chord.minor || pc.chord.dim { 3 } else { 4 }, fifth, root + 12];
                let mut t = pc.start;
                let mut i = 0;
                while t < pc.end {
                    bass.push(Note::new(t, PPQ as Tick - 20, seq[i % 4], 100));
                    t += PPQ as Tick;
                    i += 1;
                }
            }
            "octaves" => {
                let mut t = pc.start;
                let mut i = 0;
                while t < pc.end {
                    bass.push(Note::new(t, e - 20, if i % 2 == 0 { root } else { root + 12 }, if i % 2 == 0 { 110 } else { 90 }));
                    t += e;
                    i += 1;
                }
            }
            _ => {
                let mut t = pc.start;
                let mut i = 0;
                while t < pc.end {
                    let p = if i % 8 == 6 { fifth } else if i % 8 == 7 { root + 12 } else { root };
                    bass.push(Note::new(t, e - 20, p, if i % 2 == 0 { 110 } else { 92 }));
                    t += e;
                    i += 1;
                }
            }
        }
        let voicing = pc.chord.voicing(60);
        match comp_style {
            "pad" => {
                for p in &voicing {
                    comp.push(Note::new(pc.start, len - 10, *p, 80));
                }
            }
            "arp16" => {
                let mut cycle: Vec<u8> = voicing.clone();
                cycle.extend(voicing.iter().map(|p| p + 12));
                let mut t = pc.start;
                let mut i = 0;
                while t < pc.end {
                    let up = (i / cycle.len()).is_multiple_of(2);
                    let idx = if up { i % cycle.len() } else { cycle.len() - 1 - i % cycle.len() };
                    comp.push(Note::new(t, s16 - 10, cycle[idx], if i % 4 == 0 { 100 } else { 84 }));
                    t += s16;
                    i += 1;
                }
            }
            _ => {
                // stabs on the off-beats (the "and" of 2 and 4) plus the downbeat
                let hits = [(0, 95), (3 * e, 85), (7 * e, 85)];
                for (off, vel) in hits {
                    if off < len {
                        for p in &voicing {
                            comp.push(Note::new(pc.start + off, e / 2, *p, vel));
                        }
                    }
                }
            }
        }
    }
    bass.sort_by_key(|n| (n.start, n.pitch));
    comp.sort_by_key(|n| (n.start, n.pitch));
    Accomp { bass, comp }
}

// ---------------------------------------------------------------- timing

/// Snap starts (and lengths) toward the grid. `strength` 0..1, `swing` percent
/// delays every second grid unit by up to a third of a unit.
pub fn quantize(notes: &mut [Note], grid: Tick, strength: f32, swing: f32) {
    let grid = grid.max(1);
    for n in notes.iter_mut() {
        let unit = (n.start + grid / 2) / grid;
        let mut target = unit * grid;
        if unit % 2 == 1 {
            target += (grid as f32 * swing / 100.0 / 3.0) as Tick;
        }
        let delta = target as i64 - n.start as i64;
        n.start = (n.start as i64 + (delta as f32 * strength).round() as i64).max(0) as Tick;
        let d = ((n.dur + grid / 2) / grid).max(1) * grid;
        let ddelta = d as i64 - n.dur as i64;
        n.dur = (n.dur as i64 + (ddelta as f32 * strength).round() as i64).max(1) as Tick;
    }
}

/// Deterministic small random offsets: timing in ticks, velocity in units.
pub fn humanize(notes: &mut [Note], timing: Tick, velocity: u8, seed: u64) {
    let mut s = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    let mut next = || {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((s >> 33) as f32 / u32::MAX as f32 * 2.0) * 2.0 - 1.0 // -1..1
    };
    for n in notes.iter_mut() {
        let dt = (next() * timing as f32) as i64;
        n.start = (n.start as i64 + dt).max(0) as Tick;
        let dv = (next() * velocity as f32) as i32;
        n.vel = (n.vel as i32 + dv).clamp(1, 127) as u8;
    }
}

/// Strict chiptune: full quantize, velocities to 4 levels, no overlaps within a pitch.
pub fn strictify(notes: &mut Vec<Note>, grid: Tick) {
    quantize(notes, grid, 1.0, 0.0);
    for n in notes.iter_mut() {
        n.vel = match n.vel {
            0..=50 => 48,
            51..=85 => 80,
            86..=110 => 100,
            _ => 120,
        };
    }
    notes.sort_by_key(|n| (n.start, n.pitch));
    notes.dedup_by(|a, b| a.start == b.start && a.pitch == b.pitch);
}

// ---------------------------------------------------------------- harmony

const MAJOR_PROFILE: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR_PROFILE: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

fn pitch_class_weights(song: &Song, range: Option<(Tick, Tick)>) -> [f32; 12] {
    let mut w = [0f32; 12];
    for t in song.tracks.iter().filter(|t| !t.is_percussion()) {
        for n in &t.notes {
            if let Some((lo, hi)) = range {
                if n.start >= hi || n.end() <= lo {
                    continue;
                }
            }
            w[(n.pitch % 12) as usize] += n.dur as f32 / PPQ as f32 * (0.5 + n.vel as f32 / 254.0);
        }
    }
    w
}

fn correlation(a: &[f32; 12], b: &[f32; 12]) -> f32 {
    let ma = a.iter().sum::<f32>() / 12.0;
    let mb = b.iter().sum::<f32>() / 12.0;
    let mut num = 0.0;
    let mut da = 0.0;
    let mut db = 0.0;
    for i in 0..12 {
        num += (a[i] - ma) * (b[i] - mb);
        da += (a[i] - ma).powi(2);
        db += (b[i] - mb).powi(2);
    }
    if da == 0.0 || db == 0.0 {
        0.0
    } else {
        num / (da * db).sqrt()
    }
}

/// Krumhansl-Schmuckler key finding over the whole song (major/minor).
pub fn detect_key(song: &Song) -> Option<(Key, f32)> {
    let mut w = pitch_class_weights(song, None);
    if w.iter().all(|x| *x == 0.0) {
        return None;
    }
    // Relative keys share every pitch class; songs start on their tonic, so the
    // first bar (and its lowest notes) breaks the tie.
    // (with a pickup, the upbeat and the first full bar)
    let first_end = if song.bar_ticks(1) < song.bar_ticks(2) { song.tick_of_bar(3) } else { song.bar_ticks(1) };
    let first = pitch_class_weights(song, Some((0, first_end)));
    let total: f32 = w.iter().sum();
    let ftotal: f32 = first.iter().sum::<f32>().max(1e-6);
    for i in 0..12 {
        w[i] += first[i] / ftotal * total * 0.5;
    }
    let mut best: Option<(Key, f32)> = None;
    for tonic in 0..12u8 {
        for (mode, profile) in [(Mode::Major, &MAJOR_PROFILE), (Mode::Minor, &MINOR_PROFILE)] {
            let mut rotated = [0f32; 12];
            for i in 0..12 {
                rotated[i] = profile[(i + 12 - tonic as usize) % 12];
            }
            let c = correlation(&w, &rotated);
            if best.map(|b| c > b.1).unwrap_or(true) {
                best = Some((Key { tonic, mode }, c));
            }
        }
    }
    best
}

#[derive(Debug, Clone, PartialEq)]
pub struct BarChord {
    pub bar: u32,
    pub chord: ChordSym,
    pub roman: String,
    pub confidence: f32,
}

/// Best diatonic triad per bar from the pitch-class weights of melodic
/// tracks, in `song_key` or the bar's section key.
pub fn chords_per_bar(song: &Song, song_key: &Key) -> Vec<BarChord> {
    let mut out = Vec::new();
    for bar in 1..=song.length_bars() {
        let lo = song.tick_of_bar(bar);
        // a section with a key= names its chords in that key
        let key = &song.key_section_at(lo).and_then(|s| s.key.as_deref()).and_then(Key::parse).unwrap_or(*song_key);
        let iv = key.harmony().mode.intervals();
        let hi = song.tick_of_bar(bar + 1);
        let w = pitch_class_weights(song, Some((lo, hi)));
        let total: f32 = w.iter().sum();
        if total == 0.0 {
            continue;
        }
        let mut best: Option<(u8, f32)> = None;
        for interval in iv.iter() {
            let root = (key.tonic + interval) % 12;
            let tri = key.chord(60 + root, false);
            let score: f32 = tri.iter().enumerate().map(|(i, p)| w[(p % 12) as usize] * if i == 0 { 1.2 } else { 1.0 }).sum();
            if best.map(|b| score > b.1).unwrap_or(true) {
                best = Some((root, score));
            }
        }
        let (root, score) = best.unwrap();
        let tri = key.chord(60 + root, false);
        let third = (tri[1] as i32 - tri[0] as i32).rem_euclid(12);
        let fifth = (tri[2] as i32 - tri[0] as i32).rem_euclid(12);
        let chord = ChordSym { root, minor: third == 3 && fifth == 7, dim: fifth == 6, seventh: false, name: format!("{}{}", key.spell_pc(root), if fifth == 6 { "dim" } else if third == 3 { "m" } else { "" }) };
        out.push(BarChord { bar, roman: key.roman(60 + root), chord, confidence: (score / total).min(1.0) });
    }
    out
}

/// Indices of notes outside the key ([`Key::in_key`]: in `minor` the
/// raised sixth and seventh are in).
pub fn out_of_key(track: &Track, key: &Key) -> Vec<usize> {
    track.notes.iter().enumerate().filter(|(_, n)| !key.in_key(n.pitch)).map(|(i, _)| i).collect()
}

/// [`out_of_key`] with each note judged in the key at its start (its
/// section's `key=`, else the song's); notes where no key is known are
/// never out of key. The written pitches are judged (a section's
/// `transpose=` is not applied).
pub fn out_of_key_in(song: &Song, track: &Track) -> Vec<usize> {
    if !song.has_section_keys() {
        return match song.key.as_deref().and_then(Key::parse) {
            Some(k) => out_of_key(track, &k),
            None => Vec::new(),
        };
    }
    track.notes.iter().enumerate().filter(|(_, n)| crate::theory::key_at(song, n.start).is_some_and(|k| !k.in_key(n.pitch))).map(|(i, _)| i).collect()
}

/// Notes landing on strong beats (1 and 3) that are not chord tones of that
/// bar's chord, with the nearest chord tone to move them to.
pub fn strong_beat_clashes(song: &Song, track: &Track, chords: &[BarChord]) -> Vec<(usize, u8)> {
    let mut out = Vec::new();
    let beat = PPQ as Tick;
    for (i, n) in track.notes.iter().enumerate() {
        let (bar, b) = song.bar_beat(n.start);
        let on_strong = (n.start % beat) == 0 && ((b - 1.0).round() as u32).is_multiple_of(2);
        if !on_strong {
            continue;
        }
        let Some(bc) = chords.iter().find(|c| c.bar == bar) else { continue };
        let tones = bc.chord.voicing(0).iter().map(|p| p % 12).collect::<Vec<_>>();
        if tones.contains(&(n.pitch % 12)) {
            continue;
        }
        let mut best = n.pitch;
        let mut dist = 99;
        for d in 1..=6u8 {
            for cand in [n.pitch.saturating_add(d), n.pitch.saturating_sub(d)] {
                if cand <= 127 && tones.contains(&(cand % 12)) && d < dist {
                    best = cand;
                    dist = d;
                }
            }
            if dist < 99 {
                break;
            }
        }
        if best != n.pitch {
            out.push((i, best));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drums_and_fills() {
        let song = Song::default();
        let p = drum_pattern(&song, "rock", (1, 2)).unwrap();
        assert!(p.iter().filter(|n| n.pitch == 36).count() >= 8);
        assert!(p.iter().all(|n| n.start < song.tick_of_bar(3)));
        for v in 0..3 {
            let f = drum_fill(&song, "rock", 4, v);
            assert!(f.len() >= 8, "variant {v}");
            assert!(f.iter().all(|n| n.start >= song.tick_of_bar(4) && n.start < song.tick_of_bar(5)));
        }
        assert!(drum_pattern(&song, "nope", (1, 1)).is_none());
    }

    #[test]
    fn progression_and_accompaniment() {
        let song = Song::default();
        let key = Key::parse("A minor").unwrap();
        let prog = parse_progression("Am F C G", Some(&key), &song, (1, 8)).unwrap();
        assert_eq!(prog.len(), 8);
        assert_eq!(prog[0].chord.root, 9);
        assert!(prog[0].chord.minor);
        assert_eq!(prog[4].chord.name, "Am");
        let roman = parse_progression("i VI III VII", Some(&key), &song, (1, 4)).unwrap();
        assert_eq!(roman[0].chord.root, 9);
        assert!(roman[0].chord.minor);
        assert_eq!(roman[1].chord.root, 5);
        assert!(!roman[1].chord.minor);
        let split = parse_progression("Am | F G", Some(&key), &song, (1, 2)).unwrap();
        assert_eq!(split.len(), 3);
        assert_eq!(split[2].start, song.tick_of_bar(2) + song.bar_ticks(2) / 2);
        assert!(parse_progression("Xm", None, &song, (1, 1)).is_err());
        let acc = accompany(&prog, "eighths", "arp16");
        assert_eq!(acc.bass.len(), 8 * 8);
        assert_eq!(acc.comp.len(), 8 * 16);
        assert!(acc.bass.iter().all(|n| n.pitch < 60));
        let acc = accompany(&prog, "walking", "pad");
        assert_eq!(acc.bass.len(), 32);
        assert_eq!(acc.comp.len(), 24);
    }

    #[test]
    fn quantize_and_humanize() {
        let g = PPQ as Tick / 4;
        let mut notes = vec![Note::new(g + 40, g - 30, 60, 100), Note::new(3 * g - 50, 2 * g + 10, 62, 100)];
        quantize(&mut notes, g, 1.0, 0.0);
        assert_eq!(notes[0].start, g);
        assert_eq!(notes[0].dur, g);
        assert_eq!(notes[1].start, 3 * g);
        assert_eq!(notes[1].dur, 2 * g);
        let mut half = vec![Note::new(g + 40, g, 60, 100)];
        quantize(&mut half, g, 0.5, 0.0);
        assert_eq!(half[0].start, g + 20);
        let mut sw = vec![Note::new(g, g, 60, 100)];
        quantize(&mut sw, g, 1.0, 100.0);
        assert_eq!(sw[0].start, g + g / 3);
        let mut h = vec![Note::new(1000, g, 60, 100); 20];
        humanize(&mut h, 20, 10, 7);
        assert!(h.iter().any(|n| n.start != 1000));
        assert!(h.iter().all(|n| (n.start as i64 - 1000).abs() <= 20 && (n.vel as i32 - 100).abs() <= 10));
        let mut st = vec![Note::new(5, g, 60, 77), Note::new(7, g, 60, 77)];
        strictify(&mut st, g);
        assert_eq!(st.len(), 1);
        assert_eq!(st[0].vel, 80);
    }

    #[test]
    fn key_detection_and_chords() {
        let song = crate::presets::demo_song("gm");
        let (key, conf) = detect_key(&song).unwrap();
        assert_eq!(key.tonic, 9, "demo is in A minor, got {}", key.name());
        assert!(conf > 0.5);
        let chords = chords_per_bar(&song, &Key::parse("A minor").unwrap());
        assert_eq!(chords.len(), 8);
        assert_eq!(chords[0].roman, "i");
        assert_eq!(chords[2].chord.name, "F");
        let clashes = strong_beat_clashes(&song, &song.tracks[0], &chords);
        assert!(clashes.len() < song.tracks[0].notes.len() / 2);
        let mut t = Track::new("x", 0, 0);
        t.notes.push(Note::new(0, 100, 61, 100));
        assert_eq!(out_of_key(&t, &key), vec![0]);
    }
}
