//! Song structure: sections as blocks of bars that can be reordered,
//! duplicated and unrolled, plus one-click variations of a bar range.

use crate::theory::Key;
use score::{Note, Section, Song, Tick};

fn range_ticks(song: &Song, bars: (u32, u32)) -> (Tick, Tick) {
    (song.tick_of_bar(bars.0.max(1)), song.tick_of_bar(bars.1.max(bars.0) + 1))
}

/// Shift everything (notes, sections, tempo changes) at or after `at` by `delta` ticks.
fn shift_from(song: &mut Song, at: Tick, delta: i64) {
    let tpb = song.ticks_per_bar() as i64;
    for t in &mut song.tracks {
        for n in &mut t.notes {
            if n.start >= at {
                n.start = (n.start as i64 + delta).max(0) as Tick;
            }
        }
    }
    for tc in &mut song.tempos {
        if tc.tick >= at && tc.tick > 0 {
            tc.tick = (tc.tick as i64 + delta).max(0) as Tick;
        }
    }
    for a in &mut song.automation {
        for p in &mut a.points {
            if p.0 >= at {
                p.0 = (p.0 as i64 + delta).max(0) as Tick;
            }
        }
    }
    let at_bar = (at / song.ticks_per_bar()) as i64 + 1;
    let dbars = delta / tpb;
    for s in &mut song.sections {
        if s.start_bar as i64 >= at_bar {
            s.start_bar = (s.start_bar as i64 + dbars).max(1) as u32;
            s.end_bar = (s.end_bar as i64 + dbars).max(1) as u32;
        } else if s.end_bar as i64 >= at_bar {
            s.end_bar = (s.end_bar as i64 + dbars).max(s.start_bar as i64) as u32;
        }
    }
}

/// Insert `count` empty bars before `at_bar` (1-based).
pub fn insert_bars(song: &mut Song, at_bar: u32, count: u32) {
    let at = song.tick_of_bar(at_bar.max(1));
    let delta = (count as Tick * song.ticks_per_bar()) as i64;
    shift_from(song, at, delta);
}

/// Delete the bars (inclusive), closing the gap.
pub fn delete_bars(song: &mut Song, bars: (u32, u32)) {
    let (lo, hi) = range_ticks(song, bars);
    for t in &mut song.tracks {
        t.notes.retain(|n| n.start < lo || n.start >= hi);
    }
    song.tempos.retain(|tc| tc.tick == 0 || tc.tick < lo || tc.tick >= hi);
    for a in &mut song.automation {
        a.points.retain(|p| p.0 < lo || p.0 >= hi);
    }
    song.sections.retain(|s| !(s.start_bar >= bars.0 && s.end_bar <= bars.1));
    shift_from(song, hi, -((hi - lo) as i64));
    song.sort_all();
}

/// Copy the notes of all tracks in `bars` so that they start at `to_bar`,
/// inserting room first (later material moves right).
pub fn duplicate_bars(song: &mut Song, bars: (u32, u32), to_bar: u32) {
    let (lo, hi) = range_ticks(song, bars);
    let len = hi - lo;
    let copies: Vec<Vec<Note>> = song
        .tracks
        .iter()
        .map(|t| t.notes.iter().filter(|n| n.start >= lo && n.start < hi).cloned().collect())
        .collect();
    let auto_copies: Vec<Vec<(Tick, f32)>> = song.automation.iter().map(|a| a.points.iter().filter(|p| p.0 >= lo && p.0 < hi).copied().collect()).collect();
    let n_bars = bars.1.max(bars.0) - bars.0.max(1) + 1;
    insert_bars(song, to_bar, n_bars);
    let dest = song.tick_of_bar(to_bar.max(1));
    for (a, pts) in song.automation.iter_mut().zip(auto_copies) {
        a.points.extend(pts.into_iter().map(|(t, v)| (t - lo + dest, v)));
        a.points.sort_by_key(|p| p.0);
        a.points.dedup_by_key(|p| p.0);
    }
    for (t, notes) in song.tracks.iter_mut().zip(copies) {
        for mut n in notes {
            n.start = n.start - lo + dest;
            t.notes.push(n);
        }
    }
    let _ = len;
    song.sort_all();
}

/// Replace `repeat=n` markers by actual copies (so the roll shows what plays).
pub fn unroll_repeats(song: &mut Song) {
    while let Some(idx) = song.sections.iter().position(|s| s.repeat > 1) {
        let s = song.sections[idx].clone();
        let n = s.end_bar - s.start_bar + 1;
        let times = s.repeat - 1;
        song.sections[idx].repeat = 1;
        for k in 0..times {
            duplicate_bars(song, (s.start_bar, s.end_bar), s.end_bar + 1 + k * n);
        }
        // the duplicated range widened the section: extend it to cover all copies
        if let Some(sec) = song.sections.iter_mut().find(|x| x.name == s.name && x.start_bar == s.start_bar) {
            sec.end_bar = s.end_bar + times * n;
        }
    }
}

/// Rebuild the timeline so sections play in `order` (indices into `song.sections`).
/// Bars not covered by any section keep their place relative to the preceding section.
pub fn reorder_sections(song: &mut Song, order: &[usize]) {
    if order.len() != song.sections.len() || song.sections.is_empty() {
        return;
    }
    let tpb = song.ticks_per_bar();
    let mut blocks: Vec<(Section, Vec<Vec<Note>>)> = Vec::new();
    let mut sorted = song.sections.clone();
    sorted.sort_by_key(|s| s.start_bar);
    for &i in order {
        let s = song.sections[i].clone();
        let (lo, hi) = range_ticks(song, (s.start_bar, s.end_bar));
        let notes = song.tracks.iter().map(|t| t.notes.iter().filter(|n| n.start >= lo && n.start < hi).cloned().collect()).collect();
        blocks.push((s, notes));
    }
    // material outside any section stays at the front, in its original order
    let covered = |n: &Note| sorted.iter().any(|s| n.start >= song.tick_of_bar(s.start_bar) && n.start < song.tick_of_bar(s.end_bar + 1));
    let mut loose: Vec<Vec<Note>> = song.tracks.iter().map(|t| t.notes.iter().filter(|n| !covered(n)).cloned().collect()).collect();
    let loose_end = loose.iter().flatten().map(|n| n.end()).max().unwrap_or(0);
    let mut cursor = loose_end.div_ceil(tpb) * tpb;
    let mut new_sections = Vec::new();
    for (sec, notes) in blocks {
        let n_bars = sec.end_bar - sec.start_bar + 1;
        let lo = song.tick_of_bar(sec.start_bar);
        for (ti, ns) in notes.into_iter().enumerate() {
            for mut n in ns {
                n.start = n.start - lo + cursor;
                loose[ti].push(n);
            }
        }
        let start_bar = (cursor / tpb) as u32 + 1;
        new_sections.push(Section { name: sec.name, start_bar, end_bar: start_bar + n_bars - 1, repeat: sec.repeat });
        cursor += n_bars as Tick * tpb;
    }
    for (t, ns) in song.tracks.iter_mut().zip(loose) {
        t.notes = ns;
    }
    song.sections = new_sections;
    song.sort_all();
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Variation {
    /// Chromatic semitones.
    Transpose(i32),
    /// Scale steps (needs a key; falls back to chromatic thirds).
    Diatonic(i32),
    Octave(i32),
    /// Mirror pitches around the range's centre, snapped to the key.
    Invert,
    /// Drop notes that start off the beat (keeps every quarter).
    Thin,
    /// Reverse the order of notes in time.
    Retrograde,
    /// Velocity accent on beats, softer elsewhere.
    Accent,
}

pub const VARIATIONS: [(&str, Variation); 9] = [
    ("Up a 3rd (diatonic)", Variation::Diatonic(2)),
    ("Down a 3rd (diatonic)", Variation::Diatonic(-2)),
    ("Octave up", Variation::Octave(1)),
    ("Octave down", Variation::Octave(-1)),
    ("Transpose +2", Variation::Transpose(2)),
    ("Invert", Variation::Invert),
    ("Thin out", Variation::Thin),
    ("Retrograde", Variation::Retrograde),
    ("Accent beats", Variation::Accent),
];

/// Apply a variation to one track's notes inside `bars`.
pub fn vary(song: &mut Song, track: usize, bars: (u32, u32), v: Variation, key: Option<&Key>) {
    let (lo, hi) = range_ticks(song, bars);
    let Some(t) = song.tracks.get_mut(track) else { return };
    let beat = score::PPQ as Tick;
    let in_range = |n: &Note| n.start >= lo && n.start < hi;
    match v {
        Variation::Transpose(s) => {
            for n in t.notes.iter_mut().filter(|n| in_range(n)) {
                n.pitch = (n.pitch as i32 + s).clamp(0, 127) as u8;
            }
        }
        Variation::Octave(o) => {
            for n in t.notes.iter_mut().filter(|n| in_range(n)) {
                n.pitch = (n.pitch as i32 + 12 * o).clamp(0, 127) as u8;
            }
        }
        Variation::Diatonic(steps) => {
            for n in t.notes.iter_mut().filter(|n| in_range(n)) {
                n.pitch = match key {
                    Some(k) => k.step(k.snap(n.pitch), steps),
                    None => (n.pitch as i32 + steps * 2).clamp(0, 127) as u8,
                };
            }
        }
        Variation::Invert => {
            let sel: Vec<u8> = t.notes.iter().filter(|n| in_range(n)).map(|n| n.pitch).collect();
            if sel.is_empty() {
                return;
            }
            let centre = (sel.iter().map(|p| *p as i32).sum::<i32>() as f32 / sel.len() as f32).round() as i32;
            for n in t.notes.iter_mut().filter(|n| in_range(n)) {
                let p = (2 * centre - n.pitch as i32).clamp(0, 127) as u8;
                n.pitch = key.map(|k| k.snap(p)).unwrap_or(p);
            }
        }
        Variation::Thin => t.notes.retain(|n| !in_range(n) || n.start % beat == 0),
        Variation::Retrograde => {
            let mut sel: Vec<&mut Note> = t.notes.iter_mut().filter(|n| in_range(n)).collect();
            let starts: Vec<Tick> = sel.iter().map(|n| n.start).collect();
            let ends: Vec<Tick> = sel.iter().map(|n| n.end()).collect();
            let m = sel.len();
            for (i, n) in sel.iter_mut().enumerate() {
                // note i takes the mirrored slot of note m-1-i
                let j = m - 1 - i;
                n.start = lo + (hi - ends[j]).min(hi - lo - 1);
                let _ = starts[j];
            }
        }
        Variation::Accent => {
            for n in t.notes.iter_mut().filter(|n| in_range(n)) {
                n.vel = if n.start % beat == 0 { 115 } else if n.start % (beat / 2) == 0 { 90 } else { 72 };
            }
        }
    }
    t.sort_notes();
}

/// A counter-line for `bars`: on each beat where the lead sounds, a note a
/// diatonic 3rd (odd beats) or 6th (even beats) below, half-beat long; rests
/// where the lead rests. Meant for a second voice.
pub fn counter_line(song: &Song, lead: usize, bars: (u32, u32), key: &Key) -> Vec<Note> {
    let (lo, hi) = range_ticks(song, bars);
    let beat = score::PPQ as Tick;
    let Some(t) = song.tracks.get(lead) else { return vec![] };
    let mut out = Vec::new();
    let mut tick = lo;
    let mut i = 0;
    while tick < hi {
        if let Some(n) = t.notes.iter().filter(|n| n.start <= tick && n.end() > tick).max_by_key(|n| n.start) {
            let steps = if i % 2 == 0 { -2 } else { -5 };
            let p = key.step(key.snap(n.pitch), steps);
            out.push(Note::new(tick, beat / 2, p, 70));
        }
        tick += beat;
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::demo_song;

    #[test]
    fn insert_delete_duplicate() {
        let mut s = demo_song("gm");
        let before: usize = s.tracks.iter().map(|t| t.notes.len()).sum();
        insert_bars(&mut s, 5, 2);
        assert_eq!(s.length_bars(), 10);
        assert_eq!(s.sections[1].start_bar, 7);
        assert_eq!(s.sections[0].end_bar, 4);
        delete_bars(&mut s, (5, 6));
        assert_eq!(s.length_bars(), 8);
        assert_eq!(s.sections[1].start_bar, 5);
        assert_eq!(s.tracks.iter().map(|t| t.notes.len()).sum::<usize>(), before);
        duplicate_bars(&mut s, (1, 4), 9);
        assert_eq!(s.length_bars(), 12);
        let t0 = &s.tracks[0];
        let a: Vec<(Tick, u8)> = t0.notes.iter().filter(|n| n.start < s.tick_of_bar(5)).map(|n| (n.start, n.pitch)).collect();
        let b: Vec<(Tick, u8)> = t0.notes.iter().filter(|n| n.start >= s.tick_of_bar(9)).map(|n| (n.start - s.tick_of_bar(9), n.pitch)).collect();
        assert_eq!(a, b);
    }

    #[test]
    fn unroll_and_reorder() {
        let mut s = demo_song("gm");
        s.sections[0].repeat = 2;
        unroll_repeats(&mut s);
        assert_eq!(s.length_bars(), 12);
        assert_eq!(s.sections[0].end_bar, 8);
        assert_eq!(s.sections[1].start_bar, 9);
        let mut s = demo_song("gm");
        let b_first: Vec<u8> = s.tracks[0].notes.iter().filter(|n| n.start >= s.tick_of_bar(5)).map(|n| n.pitch).collect();
        reorder_sections(&mut s, &[1, 0]);
        assert_eq!(s.sections[0].name, "B");
        assert_eq!(s.sections[0].start_bar, 1);
        assert_eq!(s.sections[1].start_bar, 5);
        let now_first: Vec<u8> = s.tracks[0].notes.iter().filter(|n| n.start < s.tick_of_bar(5)).map(|n| n.pitch).collect();
        assert_eq!(b_first, now_first);
    }

    #[test]
    fn variations() {
        let key = Key::parse("A minor").unwrap();
        let mut s = demo_song("gm");
        let orig = s.tracks[0].notes.clone();
        vary(&mut s, 0, (1, 2), Variation::Octave(1), Some(&key));
        assert_eq!(s.tracks[0].notes[0].pitch, orig[0].pitch + 12);
        vary(&mut s, 0, (1, 2), Variation::Octave(-1), Some(&key));
        vary(&mut s, 0, (1, 8), Variation::Diatonic(2), Some(&key));
        assert!(s.tracks[0].notes.iter().all(|n| key.in_scale(n.pitch)));
        let n = s.tracks[0].notes.len();
        vary(&mut s, 0, (1, 8), Variation::Thin, None);
        assert!(s.tracks[0].notes.len() < n);
        let mut s = demo_song("gm");
        vary(&mut s, 0, (1, 1), Variation::Retrograde, None);
        assert_eq!(s.tracks[0].notes.iter().filter(|n| n.start < s.tick_of_bar(2)).count(), 8);
        let s = demo_song("gm");
        let cl = counter_line(&s, 0, (1, 2), &key);
        assert_eq!(cl.len(), 8);
        assert!(cl.iter().all(|n| key.in_scale(n.pitch)));
    }
}
