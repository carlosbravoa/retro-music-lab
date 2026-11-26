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
    /// WAVs the song's sample instruments play, read once and kept here (see
    /// [`chips::sample::SampleBank`]). A mutex only so `playable(&self)` can fill it.
    samples: std::sync::Mutex<chips::sample::SampleBank>,
}

impl Document {
    pub fn new(song: Song, path: Option<PathBuf>) -> Self {
        Document { song, path, dirty: false, undo: Vec::new(), redo: Vec::new(), revision: 0, last_edit: None, samples: Default::default() }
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

    /// Like `edit`, but when the last edit had the same label it joins that
    /// undo step whatever the time between them: the rest of one gesture (a
    /// fader drag), whose first change was an `edit`.
    pub fn edit_merge(&mut self, label: &str, f: impl FnOnce(&mut Song)) {
        let same = self.last_edit.as_ref().is_some_and(|(l, _)| l == label);
        if same && !self.undo.is_empty() {
            f(&mut self.song);
            self.song.sort_all();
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
        self.playable_of(self.song.clone())
    }

    /// A playable of another song with this document's samples and sample
    /// folder: a preview (the sound picker's audition) that is not an edit.
    pub fn playable_of(&self, song: Song) -> Arc<Playable> {
        let base = self.sample_base();
        let mut bank = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        Arc::new(Playable::with_samples(Arc::new(song), &mut |p| bank.get(&score::resolve_sample_path(base.as_deref(), p)).ok()))
    }

    /// The directory relative sample paths start from: the score's folder
    /// (None before the first save: the current directory).
    pub fn sample_base(&self) -> Option<PathBuf> {
        self.path.as_ref().and_then(|p| p.parent()).map(|p| if p.as_os_str().is_empty() { PathBuf::from(".") } else { p.to_path_buf() })
    }

    /// Forget cached samples that failed to load, so the next
    /// [`Document::playable`] looks for them again (after an import).
    pub fn reload_missing_samples(&self) {
        self.samples.lock().unwrap_or_else(|e| e.into_inner()).retry_missing();
    }

    /// Copy every sample the song plays from outside the score's folder into
    /// `<score name>.samples/` beside `score`, and point the instrument at
    /// the copy with a relative path, so the song folder is self-contained.
    /// Missing files are left as they are (the checker reports them).
    /// Returns how many files were copied.
    pub fn gather_samples(&mut self, score: &std::path::Path) -> std::io::Result<usize> {
        let old_base = self.sample_base();
        let dir = score.parent().map(|p| if p.as_os_str().is_empty() { std::path::Path::new(".") } else { p }).unwrap_or(std::path::Path::new("."));
        let stem = score.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "song".into());
        let folder = format!("{stem}.samples");
        let mut copied = 0;
        for inst in &mut self.song.instruments {
            let kit = score::attr(&inst.params, "kit") == Some("sample");
            for (k, v) in inst.params.iter_mut() {
                if !(k == "sample" || (kit && score::model::sample_kit_key(k).is_some())) {
                    continue;
                }
                let src = score::resolve_sample_path(old_base.as_deref(), v);
                if !src.is_file() {
                    continue;
                }
                let inside = std::path::Path::new(v.as_str()).is_relative() && old_base.as_deref().map(|b| same_dir(b, dir)).unwrap_or(false);
                if inside {
                    continue; // already beside the score
                }
                let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "sample.wav".into());
                let target_dir = dir.join(&folder);
                std::fs::create_dir_all(&target_dir)?;
                let bytes = std::fs::read(&src)?;
                // a different file of the same name gets a number
                let (base, ext) = name.rsplit_once('.').map(|(b, e)| (b.to_string(), format!(".{e}"))).unwrap_or((name.clone(), String::new()));
                let mut n = 1;
                let target = loop {
                    let file = if n == 1 { name.clone() } else { format!("{base}-{n}{ext}") };
                    let t = target_dir.join(&file);
                    match std::fs::read(&t) {
                        Ok(existing) if existing == bytes => break (file, false),
                        Ok(_) => n += 1,
                        Err(_) => break (file, true),
                    }
                };
                if target.1 {
                    std::fs::write(target_dir.join(&target.0), &bytes)?;
                    copied += 1;
                }
                *v = format!("{folder}/{}", target.0);
            }
        }
        Ok(copied)
    }

    pub fn text(&self) -> String {
        score::write_score(&self.song)
    }

    pub fn save(&mut self) -> anyhow::Result<PathBuf> {
        let path = self.path.clone().ok_or_else(|| anyhow::anyhow!("no file path"))?;
        self.save_as(&path)?;
        Ok(path)
    }

    /// Write the song to `path`: `.score` text, or for a `.mid` / `.midi`
    /// path a MIDI file (an export: the document keeps its own path and
    /// stays unsaved, since a MIDI file cannot hold all of a song).
    pub fn save_as(&mut self, path: &std::path::Path) -> anyhow::Result<()> {
        let midi = path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("mid") || e.eq_ignore_ascii_case("midi")).unwrap_or(false);
        if midi {
            let bytes = crate::export::export_midi(self.song()).map_err(|e| anyhow::anyhow!("{e}"))?;
            std::fs::write(path, bytes)?;
            return Ok(());
        }
        self.gather_samples(path)?;
        let text = self.text();
        std::fs::write(path, text)?;
        self.path = Some(path.to_path_buf());
        self.dirty = false;
        Ok(())
    }
}

fn same_dir(a: &std::path::Path, b: &std::path::Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

#[cfg(test)]
pub(crate) mod tests {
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

    /// A tiny 16-bit mono WAV.
    pub(crate) fn wav_bytes(frames: &[i16], rate: u32) -> Vec<u8> {
        let data: Vec<u8> = frames.iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        for v in [16u32.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), rate.to_le_bytes().to_vec(), (rate * 2).to_le_bytes().to_vec(), 2u16.to_le_bytes().to_vec(), 16u16.to_le_bytes().to_vec()] {
            b.extend_from_slice(&v);
        }
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(data.len() as u32).to_le_bytes());
        b.extend_from_slice(&data);
        b
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("retromusiclab-doc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Finding 2: saving to a `.mid` path writes a MIDI file, not score text.
    #[test]
    fn saving_as_mid_writes_a_midi_file() {
        let dir = scratch("as-mid");
        let mut d = Document::new(song(), None);
        let path = dir.join("out.mid");
        d.save_as(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..4], b"MThd");
        assert_eq!(score::midi::import_midi(&bytes).unwrap().tracks.len(), 2);
        assert!(d.path.is_none(), "an export: the document keeps its own path");
    }

    #[test]
    fn saving_copies_samples_beside_the_score_and_loads_them() {
        let dir = scratch("gather");
        let outside = dir.join("elsewhere");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("kick.wav"), wav_bytes(&[1000; 100], 22050)).unwrap();
        let abs = outside.join("kick.wav").to_string_lossy().into_owned();
        let text = format!("## INSTRUMENT 1 \"k\" sample=\"{abs}\"\n## INSTRUMENT 2 \"kit\" kit=sample Snare=\"{abs}\" Kick=gone.wav\n## TRACK \"a\" channel=0 instrument=1\n001:01.00 C4 1 v100\n");
        let mut d = Document::new(score::parse_score(&text).unwrap(), None);
        let song_dir = dir.join("songs");
        std::fs::create_dir_all(&song_dir).unwrap();
        let path = song_dir.join("tune.score");
        d.save_as(&path).unwrap();
        assert!(song_dir.join("tune.samples/kick.wav").is_file(), "copied");
        let i1 = d.song().instrument(1).unwrap();
        assert_eq!(i1.get("sample"), Some("tune.samples/kick.wav"));
        let i2 = d.song().instrument(2).unwrap();
        assert_eq!(i2.get("Snare"), Some("tune.samples/kick.wav"), "the same file is copied once");
        assert_eq!(i2.get("Kick"), Some("gone.wav"), "a missing file is left alone");
        assert!(std::fs::read_to_string(&path).unwrap().contains("sample=tune.samples/kick.wav"));
        // saved again in place: nothing more to copy
        assert_eq!(d.gather_samples(&path).unwrap(), 0);
        // the playable has the data; a missing file stays silent
        let p = d.playable();
        let def = p.defs.iter().find(|d| d.id == 1).unwrap();
        let s = def.sample.as_ref().unwrap().data.as_ref().expect("loaded");
        assert_eq!((s.rate, s.data.len()), (22050, 100));
        let kit = p.defs.iter().find(|d| d.id == 2).unwrap();
        assert!(kit.sample_for(38).unwrap().data.is_some());
        assert!(kit.sample_for(36).unwrap().data.is_none());
        // a different file with the same name does not overwrite the first copy
        std::fs::write(outside.join("kick.wav"), wav_bytes(&[-1000; 50], 22050)).unwrap();
        d.edit("other", |s| score::set_attr(&mut s.instruments[0].params, "sample", abs.clone()));
        d.save_as(&path).unwrap();
        assert_eq!(d.song().instrument(1).unwrap().get("sample"), Some("tune.samples/kick-2.wav"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
