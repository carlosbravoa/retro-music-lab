//! Note clipboard: Ctrl+C / Ctrl+X / Ctrl+V in the roll and the grid. A clip
//! keeps its notes relative to the start of the bar that held the earliest
//! one, so a paste at another bar start lands on the same beats. Copying also
//! puts the notes on the system clipboard as `.score` note lines.

use score::{Note, Song, Tick, PPQ};
use std::fmt::Write as _;

/// Notes copied from one track, stored relative to the start of the bar that
/// held the earliest note, so a paste lands on the same beat of another bar.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    /// Notes with starts relative to the anchor bar start, sorted by start.
    pub notes: Vec<Note>,
    /// Whole bars covered, rounded up (at least one bar).
    pub span_ticks: Tick,
    /// The source track was a drum track.
    pub percussion: bool,
}

impl Clip {
    /// A clip of `notes` (absolute ticks in `song`); None when `notes` is empty.
    pub fn from_notes(song: &Song, notes: &[Note], percussion: bool) -> Option<Clip> {
        let tpb = song.ticks_per_bar().max(1);
        let first = notes.iter().map(|n| n.start).min()?;
        let anchor = first / tpb * tpb;
        let end = notes.iter().map(|n| n.end()).max().unwrap_or(first);
        let span_ticks = (end - anchor).div_ceil(tpb).max(1) * tpb;
        let mut rel: Vec<Note> = notes.iter().map(|n| Note { start: n.start - anchor, ..n.clone() }).collect();
        rel.sort_by_key(|n| (n.start, n.pitch));
        Some(Clip { notes: rel, span_ticks, percussion })
    }

    /// The notes placed with their bar start at `anchor` (a bar start).
    pub fn paste_at(&self, anchor: Tick) -> Vec<Note> {
        self.notes.iter().map(|n| Note { start: n.start + anchor, ..n.clone() }).collect()
    }

    /// The notes placed so the earliest one starts at `at` (grid paste).
    pub fn paste_first_at(&self, at: Tick) -> Vec<Note> {
        let first = self.notes.iter().map(|n| n.start).min().unwrap_or(0);
        self.notes.iter().map(|n| Note { start: n.start - first + at, ..n.clone() }).collect()
    }

    /// One `.score` note line per note, positions rebased to bar 1, so the
    /// text can be pasted into a track of a `.score` file or read by an agent.
    pub fn as_score_lines(&self, song: &Song) -> String {
        let mut o = String::new();
        for n in &self.notes {
            let name = if self.percussion { score::notes::drum_name(n.pitch).map(str::to_string).unwrap_or_else(|| score::notes::note_name(n.pitch)) } else { score::notes::note_name(n.pitch) };
            let dur = score::write::fmt_beats(n.dur as f64 / PPQ as f64);
            let _ = write!(o, "{}  {:<9} {:>6}  v{}", score::write::fmt_pos(song, n.start), name, dur, n.vel);
            for (k, v) in &n.effects {
                if v.contains(' ') {
                    let _ = write!(o, "  {k}=\"{v}\"");
                } else {
                    let _ = write!(o, "  {k}={v}");
                }
            }
            o.push('\n');
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> Song {
        Song::default() // 4/4
    }

    #[test]
    fn from_notes_rebases_to_the_bar_start_and_rounds_the_span_up() {
        let s = song();
        let bar = s.ticks_per_bar();
        let q = PPQ as Tick;
        // bar 3 beat 2 and bar 4 beat 4 (ends just past bar 4)
        let notes = vec![Note::new(2 * bar + q, q, 60, 100), Note::new(3 * bar + 3 * q, q + 1, 64, 90)];
        let c = Clip::from_notes(&s, &notes, false).unwrap();
        assert_eq!(c.notes[0].start, q);
        assert_eq!(c.notes[1].start, bar + 3 * q);
        assert_eq!(c.span_ticks, 3 * bar);
        // a single short note still spans one bar
        let c = Clip::from_notes(&s, &[Note::new(5, 10, 60, 100)], false).unwrap();
        assert_eq!(c.span_ticks, bar);
        assert!(Clip::from_notes(&s, &[], false).is_none());
    }

    #[test]
    fn paste_at_shifts_across_bars() {
        let s = song();
        let bar = s.ticks_per_bar();
        let q = PPQ as Tick;
        let c = Clip::from_notes(&s, &[Note::new(bar + q, q, 60, 100), Note::new(bar + 2 * q, q, 62, 100)], false).unwrap();
        let p = c.paste_at(5 * bar);
        assert_eq!(p.iter().map(|n| n.start).collect::<Vec<_>>(), vec![5 * bar + q, 5 * bar + 2 * q]);
        assert_eq!(p[1].pitch, 62);
        let g = c.paste_first_at(7);
        assert_eq!(g.iter().map(|n| n.start).collect::<Vec<_>>(), vec![7, 7 + q]);
    }

    #[test]
    fn score_lines_round_trip_through_the_parser() {
        let s = song();
        let bar = s.ticks_per_bar();
        let q = PPQ as Tick;
        let mut n = Note::new(2 * bar + q / 2, q, 69, 90);
        n.effects.push(("arp".into(), "0,3,7".into()));
        let c = Clip::from_notes(&s, &[Note::new(2 * bar, q * 2, 57, 100), n], false).unwrap();
        let text = c.as_score_lines(&s);
        assert!(text.starts_with("001:01.00  A3"), "{text}");
        let doc = format!("# SCORE v2\ntempo: 120 bpm\ntime_signature: 4/4\n\n## TRACK 0  \"Lead\"  channel=0  program=80\n{text}");
        let parsed = score::parse::parse_score(&doc).unwrap();
        assert_eq!(parsed.tracks[0].notes, c.notes);
        // drums use GM names
        let d = Clip::from_notes(&s, &[Note::new(0, q / 4, 36, 110)], true).unwrap();
        assert!(!d.as_score_lines(&s).contains("C2"), "{}", d.as_score_lines(&s));
    }
}
