//! UI-side song ownership with snapshot undo/redo. Songs are small, so each
//! edit stores a full copy; labels name the edit for the history panel.

use crate::playable::Playable;
use score::Song;
use std::path::PathBuf;
use std::sync::Arc;

pub struct Document {
    song: Song,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    undo: Vec<(String, Song)>,
    redo: Vec<(String, Song)>,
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
        self.undo.push((label.clone(), self.song.clone()));
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
        f(&mut self.song);
        self.song.sort_all();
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

    pub fn undo(&mut self) -> Option<String> {
        let (label, prev) = self.undo.pop()?;
        self.redo.push((label.clone(), std::mem::replace(&mut self.song, prev)));
        self.dirty = true;
        self.revision += 1;
        Some(label)
    }

    pub fn redo(&mut self) -> Option<String> {
        let (label, next) = self.redo.pop()?;
        self.undo.push((label.clone(), std::mem::replace(&mut self.song, next)));
        self.dirty = true;
        self.revision += 1;
        Some(label)
    }

    pub fn undo_labels(&self) -> impl Iterator<Item = &str> {
        self.undo.iter().rev().map(|(l, _)| l.as_str())
    }

    /// Labels of the redo steps, most recent (the next redo) first.
    pub fn redo_labels(&self) -> impl Iterator<Item = &str> {
        self.redo.iter().rev().map(|(l, _)| l.as_str())
    }

    /// Undo up to `n` steps; the label of the last one undone.
    pub fn undo_n(&mut self, n: usize) -> Option<String> {
        let mut last = None;
        for _ in 0..n {
            match self.undo() {
                Some(l) => last = Some(l),
                None => break,
            }
        }
        last
    }

    /// Redo up to `n` steps; the label of the last one redone.
    pub fn redo_n(&mut self, n: usize) -> Option<String> {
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
