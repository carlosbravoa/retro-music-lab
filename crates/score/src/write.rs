//! [`Song`] -> `.score` v2 text.

use crate::model::*;
use crate::notes::{drum_name, gm_name, note_name};
use std::fmt::Write as _;

/// Beats with 2 decimals, or 3 when needed (triplets): 1.50, 1.333.
pub fn fmt_beats(beats: f64) -> String {
    let two = format!("{beats:.2}");
    if (two.parse::<f64>().unwrap() - beats).abs() < 0.0005 {
        two
    } else {
        format!("{beats:.3}")
    }
}

pub fn fmt_pos(song: &Song, tick: Tick) -> String {
    let (bar, beat) = song.bar_beat(tick);
    let b = fmt_beats(beat);
    // pad beat to at least "01.00"
    let b = if b.find('.').unwrap_or(b.len()) < 2 { format!("0{b}") } else { b };
    format!("{bar:03}:{b}")
}

fn fmt_attrs(attrs: &[(String, String)]) -> String {
    attrs.iter().map(|(k, v)| {
        if v.contains(' ') { format!("{k}=\"{v}\"") } else { format!("{k}={v}") }
    }).collect::<Vec<_>>().join("  ")
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "'"))
}

pub fn write_score(song: &Song) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "# SCORE v2");
    if !song.title.is_empty() {
        let _ = writeln!(o, "title: {}", song.title);
    }
    if !song.source.is_empty() {
        let _ = writeln!(o, "source: {}", song.source);
    }
    let _ = writeln!(o, "tempo: {} bpm", fmt_beats(song.initial_bpm()).trim_end_matches('0').trim_end_matches('.'));
    let _ = writeln!(o, "time_signature: {}/{}", song.time_sig.num, song.time_sig.den);
    let _ = writeln!(o, "grid: 1/{} note ({} units per beat)", song.grid * 4, song.grid);
    if let Some(k) = &song.key {
        let _ = writeln!(o, "key: {k}");
    }
    if song.swing != 0.0 {
        let _ = writeln!(o, "swing: {}%", song.swing);
    }
    let _ = writeln!(o, "preset: {}", song.preset);
    let _ = writeln!(o, "length_bars: {}", song.length_bars());
    let _ = writeln!(o, "tracks: {}", song.tracks.len());
    for (k, v) in &song.extra_header {
        let _ = writeln!(o, "{k}: {v}");
    }
    o.push('\n');
    let _ = writeln!(o, "# Columns:  bar:beat  note  dur(beats)  velocity  [effect=value ...]");
    let _ = writeln!(o, "# Positions are 1-based. Percussion tracks (channel=9) use GM drum names.");
    o.push('\n');

    if !song.instruments.is_empty() {
        for i in &song.instruments {
            let _ = writeln!(o, "## INSTRUMENT {}  {}  {}", i.id, quoted(&i.name), fmt_attrs(&i.params));
        }
        o.push('\n');
    }
    if !song.sections.is_empty() {
        for s in &song.sections {
            let mut rep = if s.repeat > 1 { format!("  repeat={}", s.repeat) } else { String::new() };
            if s.transpose != 0 {
                let _ = write!(rep, "  transpose={:+}", s.transpose);
            }
            if !s.instruments.is_empty() {
                let pairs: Vec<String> = s.instruments.iter().map(|(t, i)| format!("{t}:{i}")).collect();
                let _ = write!(rep, "  inst={}", pairs.join(","));
            }
            if !s.attrs.is_empty() {
                let _ = write!(rep, "  {}", fmt_attrs(&s.attrs));
            }
            let _ = writeln!(o, "## SECTION {}  bars={}-{}{}", quoted(&s.name), s.start_bar, s.end_bar, rep);
        }
        o.push('\n');
    }
    if song.tempos.len() > 1 {
        for t in song.tempos.iter().skip(1) {
            let _ = writeln!(o, "## TEMPO {}  {} bpm", fmt_pos(song, t.tick), fmt_beats(t.bpm).trim_end_matches('0').trim_end_matches('.'));
        }
        o.push('\n');
    }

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
        let _ = writeln!(o, "{head}");
        for n in &tr.notes {
            let name = if tr.is_percussion() {
                drum_name(n.pitch).map(str::to_string).unwrap_or_else(|| note_name(n.pitch))
            } else {
                note_name(n.pitch)
            };
            let dur = fmt_beats(n.dur as f64 / PPQ as f64);
            let _ = write!(o, "{}  {:<9} {:>6}  v{}", fmt_pos(song, n.start), name, dur, n.vel);
            if !n.effects.is_empty() {
                let _ = write!(o, "  {}", fmt_attrs(&n.effects));
            }
            o.push('\n');
        }
        o.push('\n');
    }
    for a in &song.automation {
        let _ = writeln!(o, "## AUTOMATION track={}  param={}", a.track, a.param);
        for (t, v) in &a.points {
            let v = if (v - v.round()).abs() < 0.005 { format!("{v:.0}") } else { format!("{v:.1}") };
            let _ = writeln!(o, "{}  {v}", fmt_pos(song, *t));
        }
        o.push('\n');
    }
    // blocks from a newer build, verbatim
    for b in &song.extra_blocks {
        let _ = writeln!(o, "{b}");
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
    }
}
