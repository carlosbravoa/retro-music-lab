//! UI-side song ownership with snapshot undo/redo. Songs are small, so each
//! edit stores a full copy; labels name the edit for the history panel, and
//! an [`EditSpan`] says where in the song it happened so the views can show it.

use crate::playable::Playable;
use score::{Note, Song, Tick};
use std::path::PathBuf;
use std::sync::Arc;

/// Where an undo step changed the song: the tracks it touched and the box
/// (ticks and pitches) around the notes that differ between before and after.
/// An edit that changed no note (tempo, a track's sound or volume) has
/// `notes == 0` and only lists the tracks whose attributes changed, if any.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EditSpan {
    /// Track indices with a change, ascending.
    pub tracks: Vec<usize>,
    /// First tick of the changed notes (inclusive).
    pub lo: Tick,
    /// Last tick of the changed notes (exclusive end of the latest one).
    pub hi: Tick,
    pub pitch_lo: u8,
    pub pitch_hi: u8,
    /// How many notes are in one version but not the other (0: no note changed).
    pub notes: usize,
}

impl EditSpan {
    /// Diff two versions of a song. The span is the same whichever is "before".
    pub fn between(a: &Song, b: &Song) -> EditSpan {
        let mut span = EditSpan { lo: Tick::MAX, pitch_lo: u8::MAX, ..Default::default() };
        let n = a.tracks.len().max(b.tracks.len());
        for ti in 0..n {
            let (ta, tb) = (a.tracks.get(ti), b.tracks.get(ti));
            if ta == tb {
                continue;
            }
            span.tracks.push(ti);
            let na: &[Note] = ta.map(|t| &t.notes[..]).unwrap_or(&[]);
            let nb: &[Note] = tb.map(|t| &t.notes[..]).unwrap_or(&[]);
            for note in note_diff(na, nb) {
                span.notes += 1;
                span.lo = span.lo.min(note.start);
                span.hi = span.hi.max(note.end().max(note.start + 1));
                span.pitch_lo = span.pitch_lo.min(note.pitch);
                span.pitch_hi = span.pitch_hi.max(note.pitch);
            }
        }
        if span.notes == 0 {
            span.lo = 0;
            span.pitch_lo = 0;
        }
        span
    }

    /// Nothing in the tracks changed (tempo, key, sections...).
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }
}

/// Notes in one list but not the other (a multiset difference both ways).
fn note_diff<'a>(a: &'a [Note], b: &'a [Note]) -> Vec<&'a Note> {
    let key = |n: &&Note| (n.start, n.pitch, n.dur, n.vel);
    let mut a: Vec<&Note> = a.iter().collect();
    let mut b: Vec<&Note> = b.iter().collect();
    a.sort_by_key(key);
    b.sort_by_key(key);
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            i += 1;
            j += 1;
        } else if key(&a[i]) <= key(&b[j]) {
            // same key with other effects counts as changed on both sides
            out.push(a[i]);
            i += 1;
        } else {
            out.push(b[j]);
            j += 1;
        }
    }
    out.extend(&a[i..]);
    out.extend(&b[j..]);
    out
}

/// One undo or redo step: its label, the song on the other side of it and
/// where it changed things.
struct Step {
    label: String,
    song: Song,
    span: EditSpan,
}

pub struct Document {
    song: Song,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Bumped on every change so views can cheaply detect staleness.
    pub revision: u64,
    last_edit: Option<(String, std::time::Instant)>,
}

impl Document {
    pub fn new(song: Song, path: Option<PathBuf>) -> Self {
        Document { song, path, dirty: false, undo: Vec::new(), redo: Vec::new(), revision: 0, last_edit: None }
    }

    pub fn song(&self) -> &Song {
        &self.song
    }

    /// Apply an edit as one undo step.
    pub fn edit(&mut self, label: impl Into<String>, f: impl FnOnce(&mut Song)) {
        let label = label.into();
        let before = self.song.clone();
        self.redo.clear();
        f(&mut self.song);
        self.song.sort_all();
        let span = EditSpan::between(&before, &self.song);
        self.undo.push(Step { label: label.clone(), song: before, span });
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.dirty = true;
        self.revision += 1;
        self.last_edit = Some((label, std::time::Instant::now()));
    }

    /// Like `edit`, but consecutive edits with the same label within a second
    /// share one undo step (sliders, typing).
    pub fn edit_coalesced(&mut self, label: &str, f: impl FnOnce(&mut Song)) {
        let fresh = self.last_edit.as_ref().map(|(l, t)| l == label && t.elapsed().as_secs_f32() < 1.0).unwrap_or(false);
        if fresh && !self.undo.is_empty() {
            f(&mut self.song);
            self.song.sort_all();
            // the step's span covers everything since its original
            if let Some(step) = self.undo.last_mut() {
                step.span = EditSpan::between(&step.song, &self.song);
            }
            self.dirty = true;
            self.revision += 1;
            self.last_edit = Some((label.to_string(), std::time::Instant::now()));
        } else {
            self.edit(label, f);
        }
    }

    /// Replace the whole song (file open, agent `song.replace`).
    pub fn replace(&mut self, label: impl Into<String>, song: Song) {
        self.edit(label, |s| *s = song);
    }

    /// Undo one step: its label and where it changed the song.
    pub fn undo(&mut self) -> Option<(String, EditSpan)> {
        let Step { label, song, span } = self.undo.pop()?;
        let after = std::mem::replace(&mut self.song, song);
        self.redo.push(Step { label: label.clone(), song: after, span: span.clone() });
        self.dirty = true;
        self.revision += 1;
        self.last_edit = None;
        Some((label, span))
    }

    /// Redo one step: its label and where it changed the song.
    pub fn redo(&mut self) -> Option<(String, EditSpan)> {
        let Step { label, song, span } = self.redo.pop()?;
        let before = std::mem::replace(&mut self.song, song);
        self.undo.push(Step { label: label.clone(), song: before, span: span.clone() });
        self.dirty = true;
        self.revision += 1;
        self.last_edit = None;
        Some((label, span))
    }

    pub fn undo_labels(&self) -> impl Iterator<Item = &str> {
        self.undo.iter().rev().map(|s| s.label.as_str())
    }

    /// Labels of the redo steps, most recent (the next redo) first.
    pub fn redo_labels(&self) -> impl Iterator<Item = &str> {
        self.redo.iter().rev().map(|s| s.label.as_str())
    }

    /// Undo up to `n` steps; the label of the last one undone and the span
    /// of the last step (the one whose state the song now shows).
    pub fn undo_n(&mut self, n: usize) -> Option<(String, EditSpan)> {
        let mut last = None;
        for _ in 0..n {
            match self.undo() {
                Some(l) => last = Some(l),
                None => break,
            }
        }
        last
    }

    /// Redo up to `n` steps; the label and span of the last one redone.
    pub fn redo_n(&mut self, n: usize) -> Option<(String, EditSpan)> {
        let mut last = None;
        for _ in 0..n {
            match self.redo() {
                Some(l) => last = Some(l),
                None => break,
            }
        }
        last
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn playable(&self) -> Arc<Playable> {
        Arc::new(Playable::new(Arc::new(self.song.clone())))
    }

    pub fn text(&self) -> String {
        score::write_score(&self.song)
    }

    pub fn save(&mut self) -> anyhow::Result<PathBuf> {
        let path = self.path.clone().ok_or_else(|| anyhow::anyhow!("no file path"))?;
        self.save_as(&path)?;
        Ok(path)
    }

    pub fn save_as(&mut self, path: &std::path::Path) -> anyhow::Result<()> {
        let text = self.text();
        std::fs::write(path, text)?;
        self.path = Some(path.to_path_buf());
        self.dirty = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use score::Track;

    fn song() -> Song {
        let mut s = Song::default();
        let mut a = Track::new("a", 0, 0);
        a.notes.push(Note::new(0, 480, 60, 100));
        a.notes.push(Note::new(480, 480, 62, 100));
        s.tracks.push(a);
        let mut b = Track::new("b", 1, 0);
        b.notes.push(Note::new(960, 240, 40, 100));
        s.tracks.push(b);
        s
    }

    #[test]
    fn span_of_an_added_note() {
        let mut d = Document::new(song(), None);
        d.edit("add note", |s| s.tracks[1].notes.push(Note::new(7680, 240, 45, 90)));
        let (label, span) = d.undo().unwrap();
        assert_eq!(label, "add note");
        assert_eq!(span, EditSpan { tracks: vec![1], lo: 7680, hi: 7920, pitch_lo: 45, pitch_hi: 45, notes: 1 });
        // the same span on the way back
        assert_eq!(d.redo().unwrap().1, span);
    }

    #[test]
    fn span_of_a_move_covers_both_places() {
        let mut d = Document::new(song(), None);
        d.edit("move notes", |s| {
            let n = &mut s.tracks[0].notes[1];
            n.start += 1920;
            n.pitch += 5;
        });
        let span = d.undo().unwrap().1;
        assert_eq!(span.tracks, vec![0]);
        assert_eq!((span.lo, span.hi), (480, 480 + 1920 + 480));
        assert_eq!((span.pitch_lo, span.pitch_hi), (62, 67));
        assert_eq!(span.notes, 2, "the old and the new note");
    }

    #[test]
    fn span_of_a_delete_across_two_tracks() {
        let mut d = Document::new(song(), None);
        d.edit("delete", |s| {
            s.tracks[0].notes.remove(0);
            s.tracks[1].notes.clear();
        });
        let span = d.undo_n(1).unwrap().1;
        assert_eq!(span.tracks, vec![0, 1]);
        assert_eq!((span.lo, span.hi, span.pitch_lo, span.pitch_hi, span.notes), (0, 1200, 40, 60, 2));
    }

    #[test]
    fn tempo_change_has_no_notes_and_coalesced_edits_span_the_whole_step() {
        let mut d = Document::new(song(), None);
        d.edit("tempo", |s| s.tempos[0].bpm = 140.0);
        let span = d.undo().unwrap().1;
        assert!(span.is_empty() && span.notes == 0);
        // a track attribute: the track only
        d.edit("rename", |s| s.tracks[1].name = "bass".into());
        let span = d.undo().unwrap().1;
        assert_eq!((span.tracks.clone(), span.notes), (vec![1], 0));
        // two coalesced velocity edits on different notes: one step, both notes
        d.edit_coalesced("velocity", |s| s.tracks[0].notes[0].vel = 50);
        d.edit_coalesced("velocity", |s| s.tracks[0].notes[1].vel = 50);
        assert_eq!(d.undo_labels().count(), 1);
        let span = d.undo().unwrap().1;
        assert_eq!((span.lo, span.hi, span.notes), (0, 960, 4));
    }
}
