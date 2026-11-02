//! What a track sounds like, as opposed to what is written: the written notes
//! plus the non-destructive track and section settings applied at playback.
//! Playback, the MIDI exporter, the checker and the roll all read this, so
//! they agree.
//!
//! - `echo=<beats> echo_vol=<percent> echo_n=<repeats>` on a TRACK line adds
//!   delayed, quieter copies of every note, clipped to the song end.
//! - `inst=track:instrument,...` on a SECTION line swaps a track's sound for
//!   the notes that start in that section (echoes follow their written note).
//! - `transpose=+2` on a SECTION line shifts the melodic notes that start in
//!   it (not drum tracks or kits).

use crate::model::{attr, Note, Song, Tick, Track, PPQ};

/// A track's echo settings (`echo=`, `echo_vol=`, `echo_n=` attributes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Echo {
    /// Delay between repeats, in beats.
    pub beats: f64,
    /// Each repeat's velocity as a percent of the one before (default 50).
    pub vol: f64,
    /// Number of repeats (default 1, at most [`Echo::MAX_REPEATS`]).
    pub repeats: u32,
}

impl Echo {
    pub const MAX_REPEATS: u32 = 16;

    /// The track's echo, if `echo=` is set to a positive number of beats.
    pub fn of(track: &Track) -> Option<Echo> {
        let beats = attr(&track.attrs, "echo")?.parse::<f64>().ok().filter(|b| *b > 0.0 && b.is_finite())?;
        let vol = attr(&track.attrs, "echo_vol").and_then(|v| v.trim_end_matches('%').parse::<f64>().ok()).unwrap_or(50.0).clamp(1.0, 100.0);
        let repeats = attr(&track.attrs, "echo_n").and_then(|v| v.parse::<u32>().ok()).unwrap_or(1).clamp(1, Self::MAX_REPEATS);
        Some(Echo { beats, vol, repeats })
    }

    /// Delay in ticks (at least one tick).
    pub fn delay(&self) -> Tick {
        ((self.beats * PPQ as f64).round() as Tick).max(1)
    }
}

/// One note as it sounds.
#[derive(Debug, Clone, PartialEq)]
pub struct Sounding {
    pub note: Note,
    /// Index of the written note it comes from (its effects apply).
    pub src: usize,
    /// 0 for the written note, k for its k-th echo.
    pub echo: u32,
    /// The section's sound swap for this note, if any (`Section::instruments`).
    pub inst: Option<u32>,
}

/// The echo copies of a track's notes (not the written notes themselves),
/// each repeat `vol` percent of the one before, dropped once it rounds below
/// velocity 1 and clipped to `song_end`.
pub fn echo_notes(track: &Track, song_end: Tick) -> Vec<Sounding> {
    let Some(e) = Echo::of(track) else { return Vec::new() };
    let delay = e.delay();
    let mut out = Vec::new();
    for (i, n) in track.notes.iter().enumerate() {
        let mut vel = n.vel as f64;
        for k in 1..=e.repeats {
            vel *= e.vol / 100.0;
            let start = n.start + delay * k as Tick;
            if vel.round() < 1.0 || start >= song_end {
                break;
            }
            let dur = n.dur.min(song_end - start).max(1);
            let mut note = Note { start, dur, pitch: n.pitch, vel: vel.round() as u8, effects: n.effects.clone() };
            note.vel = note.vel.max(1);
            out.push(Sounding { note, src: i, echo: k, inst: None });
        }
    }
    out
}

/// Every note of track `ti` as it sounds: written notes then their echoes,
/// sorted by start.
pub fn sounding_notes(song: &Song, ti: usize) -> Vec<Sounding> {
    let Some(track) = song.tracks.get(ti) else { return Vec::new() };
    let mut out: Vec<Sounding> = track.notes.iter().enumerate().map(|(i, n)| Sounding { note: n.clone(), src: i, echo: 0, inst: None }).collect();
    out.extend(echo_notes(track, song.end_tick()));
    for s in &mut out {
        let src_start = track.notes[s.src].start;
        s.inst = song.section_instrument(ti, src_start);
        let tr = song.section_transpose(ti, src_start);
        if tr != 0 {
            s.note.pitch = (s.note.pitch as i32 + tr as i32).clamp(0, 127) as u8;
        }
    }
    out.sort_by_key(|s| (s.note.start, s.note.pitch, s.echo));
    out
}

/// Write the echo into the track as real notes and clear its echo
/// attributes ("Freeze echo to notes"). Returns how many notes were added.
pub fn freeze_echo(song: &mut Song, ti: usize) -> usize {
    let end = song.end_tick();
    let Some(track) = song.tracks.get_mut(ti) else { return 0 };
    let added = echo_notes(track, end);
    let n = added.len();
    track.notes.extend(added.into_iter().map(|s| s.note));
    track.attrs.retain(|(k, _)| !matches!(k.as_str(), "echo" | "echo_vol" | "echo_n"));
    track.sort_notes();
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::set_attr;

    fn song_with_echo(echo: &str, vol: Option<&str>, n: Option<&str>) -> Song {
        let mut s = Song::default();
        let mut t = Track::new("Lead", 0, 80);
        let q = PPQ as Tick;
        t.notes.push(Note::new(0, q / 2, 60, 100));
        t.notes.push(Note::new(4 * q, q, 64, 80));
        set_attr(&mut t.attrs, "echo", echo);
        if let Some(v) = vol {
            set_attr(&mut t.attrs, "echo_vol", v);
        }
        if let Some(v) = n {
            set_attr(&mut t.attrs, "echo_n", v);
        }
        s.tracks.push(t);
        // a second track sets the song end at bar 3
        let mut d = Track::new("Drums", 9, 0);
        d.notes.push(Note::new(8 * q, q, 36, 100));
        s.tracks.push(d);
        s
    }

    #[test]
    fn expansion_count_velocities_and_clipping() {
        let s = song_with_echo("0.75", Some("50"), Some("3"));
        let e = echo_notes(&s.tracks[0], s.end_tick());
        let q = PPQ as Tick;
        let d = q * 3 / 4;
        // note 1: three repeats at 50, 25, 13 (12.5 rounds up)
        let first: Vec<(Tick, u8)> = e.iter().filter(|x| x.src == 0).map(|x| (x.note.start, x.note.vel)).collect();
        assert_eq!(first, vec![(d, 50), (2 * d, 25), (3 * d, 13)]);
        // note 2 at beat 4 (dur 1): repeats at 4.75, 5.5, 6.25 beats, 40/20/10
        let second: Vec<u8> = e.iter().filter(|x| x.src == 1).map(|x| x.note.vel).collect();
        assert_eq!(second, vec![40, 20, 10]);
        // the song ends at beat 9; an echo past it is dropped, one across it is cut
        let s = song_with_echo("2", Some("90"), Some("4"));
        let e = echo_notes(&s.tracks[0], s.end_tick());
        assert!(e.iter().all(|x| x.note.end() <= s.end_tick()));
        let last = e.iter().filter(|x| x.src == 1).map(|x| x.note.start).max().unwrap();
        assert_eq!(last, 8 * q, "beat 4 + 2 x 2 beats; beat 10 is past the end");
        assert_eq!(sounding_notes(&s, 0).len(), 2 + e.len());
    }

    #[test]
    fn defaults_and_no_echo() {
        let s = song_with_echo("1", None, None);
        let e = Echo::of(&s.tracks[0]).unwrap();
        assert_eq!((e.vol, e.repeats), (50.0, 1));
        assert_eq!(echo_notes(&s.tracks[0], s.end_tick()).len(), 2);
        let s = song_with_echo("0", None, None);
        assert!(Echo::of(&s.tracks[0]).is_none());
        assert!(echo_notes(&s.tracks[1], s.end_tick()).is_empty());
    }

    #[test]
    fn freeze_equals_the_expansion_and_clears_the_attributes() {
        let mut s = song_with_echo("0.5", Some("60"), Some("2"));
        let want: Vec<Note> = sounding_notes(&s, 0).into_iter().map(|x| x.note).collect();
        let added = freeze_echo(&mut s, 0);
        assert_eq!(added, 4);
        let mut got = s.tracks[0].notes.clone();
        got.sort_by_key(|n| (n.start, n.pitch));
        let mut want = want;
        want.sort_by_key(|n| (n.start, n.pitch));
        assert_eq!(got, want);
        assert!(Echo::of(&s.tracks[0]).is_none());
        assert_eq!(sounding_notes(&s, 0).len(), 6, "nothing doubles after freezing");
    }

    #[test]
    fn section_swaps_the_sound_of_notes_starting_in_it() {
        let mut s = song_with_echo("2", None, None);
        s.sections.push(crate::model::Section { name: "B".into(), start_bar: 2, end_bar: 2, repeat: 1, instruments: vec![(0, 7)], ..Default::default() });
        let snd = sounding_notes(&s, 0);
        // bar 1 note and its echo (which lands in bar 1): track sound; bar 2 note: 7
        let got: Vec<(Tick, Option<u32>)> = snd.iter().map(|x| (x.note.start, x.inst)).collect();
        let q = PPQ as Tick;
        assert_eq!(got, vec![(0, None), (2 * q, None), (4 * q, Some(7)), (6 * q, Some(7))]);
        assert!(sounding_notes(&s, 1).iter().all(|x| x.inst.is_none()), "other tracks keep theirs");
    }

    #[test]
    fn transposed_section_shifts_melodic_notes_only() {
        let mut s = song_with_echo("0.5", None, None);
        s.tracks[1].notes.push(Note::new(5 * PPQ as Tick, 100, 38, 100));
        s.sections.push(crate::model::Section { name: "B".into(), start_bar: 2, end_bar: 3, repeat: 1, transpose: 2, ..Default::default() });
        let lead: Vec<u8> = sounding_notes(&s, 0).iter().map(|x| x.note.pitch).collect();
        assert_eq!(lead, vec![60, 60, 66, 66], "bar 1 as written; bar 2 note and its echo +2");
        let drums: Vec<u8> = sounding_notes(&s, 1).iter().map(|x| x.note.pitch).collect();
        assert_eq!(drums, vec![38, 36], "drums are not transposed");
    }

    #[test]
    fn writer_keeps_the_attributes() {
        let s = song_with_echo("0.75", Some("40"), Some("3"));
        let text = crate::write_score(&s);
        assert!(text.contains("echo=0.75  echo_vol=40  echo_n=3"), "{text}");
        assert_eq!(crate::parse_score(&text).unwrap(), s);
    }
}
