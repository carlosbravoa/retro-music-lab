//! [`Song`] -> `.score` v2 text.

use crate::model::*;
use crate::notes::{drum_name, gm_name, note_label, note_name, KeySpelling};
use std::fmt::Write as _;

/// Decimals for a value `x` (beats) that stands for `tick` ticks: the
/// exact decimal when it has at most 6 digits (a 64th is 0.0625), else the
/// fewest that parse back to the same tick (a triplet is 0.333); at least 2.
fn decimals(x: f64, same_tick: impl Fn(f64) -> bool) -> usize {
    let exact = (2..=6).find(|&d| {
        let back: f64 = format!("{x:.d$}").parse().unwrap_or(f64::NAN);
        ((back - x) * PPQ as f64).abs() < 1e-6
    });
    exact.or_else(|| (2..=6).find(|&d| same_tick(format!("{x:.d$}").parse().unwrap_or(f64::NAN)))).unwrap_or(6)
}

/// Beats with as many decimals as the tick needs, at least 2: 1.50,
/// 1.333 (a triplet), 1.0625 (a 64th).
pub fn fmt_beats(beats: f64) -> String {
    let tick = (beats * PPQ as f64).round();
    let d = decimals(beats, |back| (back * PPQ as f64).round() == tick);
    format!("{beats:.d$}")
}

/// `bar:beat` for a tick, with as many decimals as the tick needs.
pub fn fmt_pos(song: &Song, tick: Tick) -> String {
    let bar = song.bar_at(tick);
    let rem = tick - song.tick_of_bar(bar);
    let beat = rem as f64 / PPQ as f64 + 1.0;
    let d = decimals(beat, |back| ((back - 1.0) * PPQ as f64).round() == rem as f64);
    let b = format!("{beat:.d$}");
    // pad beat to at least "01.00"
    let b = if b.find('.').unwrap_or(b.len()) < 2 { format!("0{b}") } else { b };
    format!("{bar:03}:{b}")
}

/// Write `c.before` (each a full `#` line) to `o`.
fn write_before(o: &mut String, c: Option<&Comments>) {
    for l in c.map(|c| &c.before[..]).unwrap_or(&[]) {
        let _ = writeln!(o, "{l}");
    }
}

/// `line` with `c`'s trailing comment, then a newline.
fn write_line(o: &mut String, line: &str, c: Option<&Comments>) {
    o.push_str(line);
    if let Some(t) = c.and_then(|c| c.trailing.as_deref()) {
        let _ = write!(o, "  {t}");
    }
    o.push('\n');
}

/// Some(c) when `c` has anything to write.
fn some(c: &Comments) -> Option<&Comments> {
    (!c.is_empty()).then_some(c)
}

fn fmt_attrs(attrs: &[(String, String)]) -> String {
    attrs.iter().map(|(k, v)| {
        if v.contains(' ') { format!("{k}=\"{v}\"") } else { format!("{k}={v}") }
    }).collect::<Vec<_>>().join("  ")
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "'"))
}

/// A PLAY entry as written: the name (quoted when it has spaces or would
/// read as something else), `+n` glued to it, ` xN` after it.
pub fn play_entry_text(e: &PlayEntry) -> String {
    let n = &e.name;
    let plain = !n.is_empty()
        && !n.chars().any(|c| c.is_whitespace() || c == '"' || c == '#')
        && !(n.len() > 1 && (n.starts_with('x') || n.starts_with('X')) && n[1..].chars().all(|c| c.is_ascii_digit()))
        && !n.rfind(['+', '-']).is_some_and(|i| n[i + 1..].chars().all(|c| c.is_ascii_digit()))
        && !n.contains('=');
    let mut t = if plain { n.clone() } else { quoted(n) };
    if e.transpose != 0 {
        let _ = write!(t, "{:+}", e.transpose);
    }
    if e.times > 1 {
        let _ = write!(t, " x{}", e.times);
    }
    t
}

/// The play order as `## PLAY` line bodies, wrapped near 72 columns
/// (several PLAY lines join in order).
fn play_lines(play: &[PlayEntry]) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for e in play {
        let t = play_entry_text(e);
        if !cur.is_empty() && cur.len() + 2 + t.len() > 64 {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push_str("  ");
        }
        cur.push_str(&t);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

pub fn write_score(song: &Song) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "# SCORE v2");
    // header lines as (key, line), so comments can go before the one they preceded
    let mut head: Vec<(String, String)> = Vec::new();
    let mut h = |k: &str, line: String| head.push((k.to_string(), line));
    if !song.title.is_empty() {
        h("title", format!("title: {}", song.title));
    }
    if !song.source.is_empty() {
        h("source", format!("source: {}", song.source));
    }
    h("tempo", format!("tempo: {} bpm", fmt_beats(song.initial_bpm()).trim_end_matches('0').trim_end_matches('.')));
    h("time_signature", format!("time_signature: {}/{}", song.time_sig.num, song.time_sig.den));
    h("grid", format!("grid: 1/{} note ({} units per beat)", song.grid * 4, song.grid));
    if let Some(k) = &song.key {
        h("key", format!("key: {k}"));
    }
    if song.swing != 0.0 {
        h("swing", format!("swing: {}%", song.swing));
    }
    h("preset", format!("preset: {}", song.preset));
    h("length_bars", format!("length_bars: {}", song.length_bars()));
    h("tracks", format!("tracks: {}", song.tracks.len()));
    for (k, v) in &song.extra_header {
        h(k, format!("{k}: {v}"));
    }
    // comments whose anchor is not written go to the end of the header
    // (header lines) or of the file (blocks)
    let written_anchor = |a: &CommentAnchor| match a {
        CommentAnchor::Header(k) => head.iter().any(|(hk, _)| hk == k),
        CommentAnchor::HeaderEnd | CommentAnchor::End => true,
        CommentAnchor::Instrument(id) => song.instrument(*id).is_some(),
        CommentAnchor::Tempo(t) => song.tempos.iter().any(|x| x.tick == *t) && (*t > 0 || song.tempo_attrs.iter().any(|(x, a)| *x == 0 && !a.is_empty())),
        CommentAnchor::Play => !song.play.is_empty(),
    };
    let mut used_header: Vec<&str> = Vec::new();
    for (k, line) in &head {
        if !used_header.contains(&k.as_str()) {
            write_before(&mut o, song.comments_at(&CommentAnchor::Header(k.clone())));
            used_header.push(k);
        }
        let _ = writeln!(o, "{line}");
    }
    o.push('\n');
    let header_end: Vec<&String> = song.comments.iter().filter(|(a, _)| matches!(a, CommentAnchor::HeaderEnd) || (matches!(a, CommentAnchor::Header(_)) && !written_anchor(a))).flat_map(|(_, c)| c.before.iter()).collect();
    if !header_end.is_empty() {
        for l in header_end {
            let _ = writeln!(o, "{l}");
        }
        o.push('\n');
    }
    let _ = writeln!(o, "# Columns:  bar:beat  note  dur(beats)  velocity  [effect=value ...]");
    let _ = writeln!(o, "# Positions are 1-based. Percussion tracks (channel=9) use GM drum names.");
    o.push('\n');

    if !song.instruments.is_empty() {
        for i in &song.instruments {
            let c = song.comments_at(&CommentAnchor::Instrument(i.id));
            write_before(&mut o, c);
            write_line(&mut o, &format!("## INSTRUMENT {}  {}  {}", i.id, quoted(&i.name), fmt_attrs(&i.params)), c);
        }
        o.push('\n');
    }
    if !song.sections.is_empty() {
        for s in &song.sections {
            let mut rep = if s.repeat > 1 { format!("  repeat={}", s.repeat) } else { String::new() };
            if s.transpose != 0 {
                let _ = write!(rep, "  transpose={:+}", s.transpose);
            }
            if let Some(k) = &s.key {
                let _ = write!(rep, "  key={}", quoted(k));
            }
            if !s.instruments.is_empty() {
                let pairs: Vec<String> = s.instruments.iter().map(|(t, i)| format!("{t}:{i}")).collect();
                let _ = write!(rep, "  inst={}", pairs.join(","));
            }
            if !s.attrs.is_empty() {
                let _ = write!(rep, "  {}", fmt_attrs(&s.attrs));
            }
            write_before(&mut o, some(&s.comments));
            write_line(&mut o, &format!("## SECTION {}  bars={}-{}{}", quoted(&s.name), s.start_bar, s.end_bar, rep), some(&s.comments));
        }
        o.push('\n');
    }
    if !song.play.is_empty() {
        let c = song.comments_at(&CommentAnchor::Play);
        write_before(&mut o, c);
        for (i, line) in play_lines(&song.play).iter().enumerate() {
            let text = format!("## PLAY  {line}");
            if i == 0 {
                write_line(&mut o, &text, c);
            } else {
                let _ = writeln!(o, "{text}");
            }
        }
        o.push('\n');
    }
    if !song.time_changes.is_empty() {
        for c in &song.time_changes {
            write_before(&mut o, some(&c.comments));
            let mut line = format!("## TIME {}  {}", c.bar, c.sig);
            if !c.attrs.is_empty() {
                let _ = write!(line, "  {}", fmt_attrs(&c.attrs));
            }
            write_line(&mut o, &line, some(&c.comments));
        }
        o.push('\n');
    }
    let tempo_attrs = |tick: Tick| song.tempo_attrs.iter().find(|(t, _)| *t == tick).map(|(_, a)| &a[..]).filter(|a| !a.is_empty());
    // the first tempo is the header's; it gets a TEMPO line too only to keep attributes
    let lines: Vec<&TempoChange> = song.tempos.iter().enumerate().filter(|(i, t)| *i > 0 || tempo_attrs(t.tick).is_some()).map(|(_, t)| t).collect();
    if !lines.is_empty() {
        for t in lines {
            let c = song.comments_at(&CommentAnchor::Tempo(t.tick));
            write_before(&mut o, c);
            let mut line = format!("## TEMPO {}  {} bpm", fmt_pos(song, t.tick), fmt_beats(t.bpm).trim_end_matches('0').trim_end_matches('.'));
            if let Some(a) = tempo_attrs(t.tick) {
                let _ = write!(line, "  {}", fmt_attrs(a));
            }
            write_line(&mut o, &line, c);
        }
        o.push('\n');
    }

    let key = song.key.as_deref().and_then(KeySpelling::parse);
    // a section with a key= spells its notes in that key
    let section_keys = song.has_section_keys();
    for (idx, tr) in song.tracks.iter().enumerate() {
        let name = if tr.name.trim().is_empty() {
            if tr.is_percussion() { "Percussion".to_string() } else { gm_name(tr.program).to_string() }
        } else {
            tr.name.clone()
        };
        let mut head = format!("## TRACK {idx}  {}  channel={}  program={}", quoted(&name), tr.channel, tr.program);
        if let Some(i) = tr.instrument {
            let _ = write!(head, "  instrument={i}");
        }
        let _ = write!(head, "  notes={}", tr.notes.len());
        if !tr.attrs.is_empty() {
            let _ = write!(head, "  {}", fmt_attrs(&tr.attrs));
        }
        if tr.is_percussion() {
            head.push_str("  Percussion");
        }
        write_before(&mut o, some(&tr.comments));
        write_line(&mut o, &head, some(&tr.comments));
        for n in &tr.notes {
            let name = if tr.is_percussion() {
                drum_name(n.pitch).map(str::to_string).unwrap_or_else(|| note_name(n.pitch))
            } else if section_keys {
                note_label(n, crate::notes::key_at(song, n.start).as_ref())
            } else {
                note_label(n, key.as_ref())
            };
            let dur = fmt_beats(n.dur as f64 / PPQ as f64);
            let mut line = format!("{}  {:<9} {:>6}  v{}", fmt_pos(song, n.start), name, dur, n.vel);
            if !n.effects.is_empty() {
                let _ = write!(line, "  {}", fmt_attrs(&n.effects));
            }
            write_before(&mut o, n.comments());
            write_line(&mut o, &line, n.comments());
        }
        o.push('\n');
    }
    for a in &song.automation {
        write_before(&mut o, some(&a.comments));
        let mut line = format!("## AUTOMATION track={}  param={}", a.track, a.param);
        if !a.attrs.is_empty() {
            let _ = write!(line, "  {}", fmt_attrs(&a.attrs));
        }
        write_line(&mut o, &line, some(&a.comments));
        for (t, v) in &a.points {
            let v = if (v - v.round()).abs() < 0.005 { format!("{v:.0}") } else { format!("{v:.1}") };
            let c = a.point_comments.iter().find(|p| p.0 == *t).map(|p| &p.1);
            write_before(&mut o, c);
            write_line(&mut o, &format!("{}  {v}", fmt_pos(song, *t)), c);
        }
        o.push('\n');
    }
    // blocks from a newer build, verbatim
    for b in &song.extra_blocks {
        let _ = writeln!(o, "{b}");
        o.push('\n');
    }
    // the end of the file, and comments whose instrument or tempo change is gone
    let tail: Vec<&String> = song
        .comments
        .iter()
        .filter(|(a, _)| matches!(a, CommentAnchor::End) || (!matches!(a, CommentAnchor::Header(_)) && !written_anchor(a)))
        .flat_map(|(_, c)| c.before.iter().chain(c.trailing.iter()))
        .collect();
    if !tail.is_empty() {
        for l in tail {
            let _ = writeln!(o, "{l}");
        }
        o.push('\n');
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_score;

    #[test]
    fn roundtrip_text() {
        let mut s = Song { title: "T".into(), key: Some("C major".into()), ..Default::default() };
        s.instruments.push(Instrument { id: 0, name: "lead".into(), params: vec![("chip".into(), "nes".into()), ("voice".into(), "pulse".into())] });
        s.sections.push(Section { name: "A".into(), start_bar: 1, end_bar: 4, repeat: 2, instruments: vec![(0, 0), (1, 0)], transpose: 2, ..Default::default() });
        s.sections.push(Section { name: "B".into(), start_bar: 5, end_bar: 8, repeat: 1, transpose: -3, ..Default::default() });
        s.tempos.push(TempoChange { tick: s.tick_at(3, 1.0), bpm: 90.0 });
        let mut t = Track::new("Lead", 0, 80);
        t.instrument = Some(0);
        t.notes.push(Note::new(0, 480, 60, 100));
        let mut n = Note::new(320, 320, 62, 90);
        n.effects.push(("arp".into(), "0,4,7".into()));
        t.notes.push(n);
        s.tracks.push(t);
        let mut d = Track::new("Drums", 9, 0);
        d.notes.push(Note::new(0, 240, 36, 110));
        d.notes.push(Note::new(480, 240, 42, 70));
        s.tracks.push(d);
        s.set_automation(0, "volume", vec![(0, 100.0), (s.tick_at(5, 1.0), 60.0), (s.tick_at(9, 1.0), 100.0)]);
        let text = write_score(&s);
        let back = parse_score(&text).unwrap();
        assert_eq!(back, s, "text:\n{text}");
        assert!(text.contains("## AUTOMATION track=0  param=volume\n001:01.00  100\n005:01.00  60\n"), "{text}");
        assert!(text.contains("001:01.333"));
        assert!(text.contains("Kick"));
        assert!(text.contains("transpose=+2  inst=0:0,1:0"), "{text}");
        assert!(text.contains("transpose=-3"));
    }

    #[test]
    fn a_pan_lane_round_trips_and_files_without_one_are_unchanged() {
        let old = "# SCORE v2\ntempo: 120 bpm\n## TRACK 0 \"L\" channel=0 program=80\n001:01.00 C4 1 v100\n## AUTOMATION track=0 param=volume\n001:01.00 100\n002:01.00 50\n";
        let s = parse_score(old).unwrap();
        assert!(s.automation_points(0, "pan").is_empty());
        let out = write_score(&s);
        assert!(!out.contains("param=pan"), "{out}");
        let mut s = s;
        s.set_automation(0, "pan", vec![(0, -100.0), (s.tick_at(2, 1.0), 40.5), (s.tick_at(3, 1.0), 250.0)]);
        assert_eq!(s.automation_points(0, "pan")[2].1, 100.0, "clamped to -100..100");
        let text = write_score(&s);
        assert!(text.contains("## AUTOMATION track=0  param=pan\n001:01.00  -100\n002:01.00  40.5\n003:01.00  100\n"), "{text}");
        let back = parse_score(&text).unwrap();
        assert_eq!(back, s);
        assert!(parse_score(&text.replace("  -100\n", "  -101\n")).is_err(), "outside -100..100");
        assert!(parse_score(&old.replace("  50\n", " -5\n").replace(" 50\n", " -5\n")).is_err(), "a volume lane stays 0..100");
    }

    #[test]
    fn unknown_content_survives_a_round_trip() {
        let text = "## SECTION A bars=1-2 colour=red\n## TRACK \"a\" channel=0 shine=3\n001:01.00 C4 1 v100\n## LYRICS lang=en\n001:01.00  hello\n\n## MARKERS\n001:01.00 start\n";
        let s = parse_score(text).unwrap();
        let out = write_score(&s);
        assert!(out.contains("## SECTION \"A\"  bars=1-2  colour=red"), "{out}");
        assert!(out.contains("## LYRICS lang=en\n001:01.00  hello\n"), "{out}");
        assert!(out.contains("## MARKERS\n001:01.00 start\n"), "{out}");
        let back = parse_score(&out).unwrap();
        assert_eq!(back, s, "{out}");
        assert_eq!(write_score(&back), out, "stable on a second trip");
    }

    #[test]
    fn beats_format() {
        assert_eq!(fmt_beats(1.0), "1.00");
        assert_eq!(fmt_beats(1.5), "1.50");
        assert_eq!(fmt_beats(1.0 + 1.0 / 3.0), "1.333");
        assert_eq!(fmt_beats(0.25), "0.25");
        assert_eq!(fmt_beats(1.0625), "1.0625");
        assert_eq!(fmt_beats(0.41), "0.41");
        assert_eq!(fmt_beats(0.225), "0.225");
    }

    #[test]
    fn every_tick_of_a_beat_survives_write_and_parse() {
        let mut s = Song::default();
        let mut t = Track::new("L", 0, 0);
        for tick in 0..PPQ as Tick {
            t.notes.push(Note::new(4 * PPQ as Tick + tick, tick + 1, 60, 100));
        }
        s.tracks.push(t);
        let text = write_score(&s);
        let back = parse_score(&text).unwrap();
        for (a, b) in s.tracks[0].notes.iter().zip(&back.tracks[0].notes) {
            assert_eq!((a.start, a.dur), (b.start, b.dur), "{}", fmt_pos(&s, a.start));
        }
        assert_eq!(back, s);
        assert_eq!(fmt_pos(&s, 4 * PPQ as Tick + 60), "002:01.0625", "a 64th");
        assert_eq!(fmt_pos(&s, 4 * PPQ as Tick + 320), "002:01.333", "a triplet");
        assert_eq!(fmt_pos(&s, 4 * PPQ as Tick + 480), "002:01.50");
    }

    #[test]
    fn spellings_and_comments_survive_a_save() {
        let text = "# SCORE v2\n# the title\ntitle: T\ntempo: 80 bpm\nkey: G minor\n\n# Subject: oboe 1-2.\n# Answer: violin 3-4.\n\n## TRACK \"a\" channel=0\n# first phrase\n001:01.00 Bb4 1 v100  # the third\n001:02.00 A#4 1 v100\n001:03.00 E#4 1 v100\n001:04.00 F##4 1 v100\n002:01.00 Bbb3 1 v100\n002:02.00 F#4 1 v100\n# before the lane\n## AUTOMATION track=0 param=volume\n001:01.00 100 # full\n# end\n";
        let s = parse_score(text).unwrap();
        let out = write_score(&s);
        for want in ["# the title\ntitle: T", "# Subject: oboe 1-2.\n# Answer: violin 3-4.\n", "# first phrase\n001:01.00  Bb4", "# the third", "A#4", "E#4", "F##4", "Bbb3", "F#4", "# before the lane\n## AUTOMATION", "100  # full", "# end"] {
            assert!(out.contains(want), "{want}:\n{out}");
        }
        assert_eq!(out.matches("# SCORE v2").count(), 1);
        assert_eq!(out.matches("# Columns:").count(), 1);
        let again = parse_score(&out).unwrap();
        assert_eq!(again, s);
        assert_eq!(write_score(&again), out, "a fixed point");
        // an edit that changes the pitch drops the spelling, a delete drops the comment
        let mut s2 = s.clone();
        s2.tracks[0].notes[2].pitch += 1;
        s2.tracks[0].notes.remove(0);
        let out2 = write_score(&s2);
        assert!(!out2.contains("E#4") && out2.contains("F#4") && !out2.contains("the third"), "{out2}");
    }
}
