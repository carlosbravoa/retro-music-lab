//! The Check song panel (View > Check song): every finding of
//! `engine::check::check` with its level and a Go button that selects the
//! track, scrolls the roll to the place and selects the notes involved. The
//! report is cached by the document revision, so it re-runs after each edit,
//! not every frame; the status bar shows its verdict as a button.

use crate::theme::{self, TEXT_DIM};
use crate::App;
use egui::{Color32, RichText, Vec2};
use engine::check::{Finding, Level, Report};

/// Largest body height of the section, in points: it sizes to its list up
/// to this, then the list scrolls.
pub const HEIGHT: f32 = 120.0;
/// Smallest body height: one line.
pub const MIN_HEIGHT: f32 = 24.0;

impl App {
    /// The check report for the current document, re-run only when the
    /// document changed since the last call.
    pub fn check_report(&mut self) -> &Report {
        let rev = self.doc.revision;
        if self.check_cache.as_ref().map(|(r, _)| *r != rev).unwrap_or(true) {
            self.check_cache = Some((rev, engine::check::check_at(self.doc.song(), self.doc.sample_base().as_deref())));
        }
        &self.check_cache.as_ref().unwrap().1
    }

    /// Jump to where a finding is: select its track, scroll the roll to its
    /// notes (selecting them) or its tick, or show the sound it is about.
    pub fn goto_finding(&mut self, f: &Finding) {
        let n = self.doc.song().tracks.len();
        let track = f.track.filter(|t| *t < n).or_else(|| f.instrument.and_then(|id| self.doc.song().tracks.iter().position(|t| t.instrument == Some(id))));
        if let Some(ti) = track {
            if self.selected != Some(ti) {
                self.selected = Some(ti);
                self.tracks_ui.scroll_to_selected = true;
            }
            self.grid.col = ti;
        }
        if f.instrument.is_some() && f.track.is_none() {
            self.uist.tab = Some(crate::ui::RightTab::Sound);
        }
        self.roll.selection.clear();
        let notes: Vec<(usize, score::Note)> = match track {
            Some(ti) => f.notes.iter().filter_map(|i| self.doc.song().tracks[ti].notes.get(*i).map(|n| (*i, n.clone()))).collect(),
            None => Vec::new(),
        };
        if !notes.is_empty() {
            self.view = crate::View::Roll;
            let lo = notes.iter().map(|(_, n)| n.start).min().unwrap();
            let hi = notes.iter().map(|(_, n)| n.end()).max().unwrap();
            let plo = notes.iter().map(|(_, n)| n.pitch).min().unwrap();
            let phi = notes.iter().map(|(_, n)| n.pitch).max().unwrap();
            self.roll.reveal(lo, hi, plo, phi);
            self.roll.selection = notes.iter().map(|(i, _)| *i).collect();
            self.grid.row = (lo / self.quant.ticks().max(1)) as usize;
            self.grid.scroll_to_cursor = true;
        } else if let Some(t) = f.tick {
            self.roll.reveal_at = Some(t);
            self.grid.row = (t / self.quant.ticks().max(1)) as usize;
            self.grid.scroll_to_cursor = true;
        }
        let first = f.text.split(';').next().unwrap_or(&f.text);
        self.set_status(first.to_string());
    }
}

/// Level glyph and colour.
fn level_mark(l: &Level) -> (&'static str, Color32) {
    match l {
        Level::Error => ("●", theme::REC),
        Level::Warning => ("▲", Color32::from_rgb(240, 190, 70)),
        Level::Info => ("i", TEXT_DIM),
    }
}

/// Status bar verdict: text and colour (`✓`, `2 warnings`, `1 error`).
pub fn verdict(r: &Report) -> (String, Color32) {
    let (e, w) = (r.errors(), r.warnings());
    if e > 0 {
        (format!("{e} error{}", if e == 1 { "" } else { "s" }), theme::REC)
    } else if w > 0 {
        (format!("{w} warning{}", if w == 1 { "" } else { "s" }), Color32::from_rgb(240, 190, 70))
    } else {
        ("✓ check".to_string(), theme::OK)
    }
}

/// The panel body: one row per finding, errors first.
pub fn check_panel(ui: &mut egui::Ui, app: &mut App) {
    let report = app.check_report().clone();
    let touch = crate::platform::touch_first();
    let mut go: Option<Finding> = None;
    let out = egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        if report.findings.is_empty() {
            ui.label(RichText::new("✓ Nothing to report: the song plays as written.").color(theme::OK));
        }
        let mut sorted: Vec<&Finding> = report.findings.iter().collect();
        sorted.sort_by_key(|f| match f.level {
            Level::Error => 0,
            Level::Warning => 1,
            Level::Info => 2,
        });
        for f in sorted {
            ui.horizontal(|ui| {
                let (mark, c) = level_mark(&f.level);
                ui.label(RichText::new(mark).color(c).strong());
                let jumps = f.track.is_some() || f.tick.is_some() || f.instrument.is_some();
                if jumps && ui.add(egui::Button::new("Go").min_size(Vec2::new(if touch { 44.0 } else { 0.0 }, if touch { 30.0 } else { 0.0 }))).on_hover_text("Select the track and show the place (the notes involved get selected)").clicked() {
                    go = Some(f.clone());
                }
                ui.add(egui::Label::new(RichText::new(&f.text).color(if f.level == Level::Info { TEXT_DIM } else { theme::TEXT })).wrap());
            });
        }
        ui.label(RichText::new(&report.summary).small().color(TEXT_DIM));
    });
    // the panel sizes to the list next frame (up to its maximum)
    app.uist.check_content_h = Some(out.content_size.y + 2.0);
    if let Some(f) = go {
        app.goto_finding(&f);
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    #[test]
    fn go_selects_the_track_and_the_notes_of_a_finding() {
        let (_eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.load_song(engine::presets::new_song("nes"), None, String::new());
        let bar = app.doc.song().ticks_per_bar();
        let q = PPQ as Tick;
        app.doc.edit("setup", |s| {
            s.key = Some("C major".into());
            s.tracks[1].notes = vec![Note::new(0, q, 48, 100), Note::new(8 * bar, q, 49, 100), Note::new(8 * bar + q, q, 51, 100)];
        });
        app.selected = Some(0);
        let f = app.check_report().findings.iter().find(|f| f.text.contains("outside C major")).cloned().expect("an out-of-key finding");
        app.goto_finding(&f);
        assert_eq!(app.selected, Some(1));
        let sel: std::collections::BTreeSet<usize> = app.roll.selection.iter().copied().collect();
        assert_eq!(sel, [1, 2].into_iter().collect());
        // cached until the document changes
        let rev = app.check_cache.as_ref().unwrap().0;
        app.check_report();
        assert_eq!(app.check_cache.as_ref().unwrap().0, rev);
        app.doc.edit("fix", |s| s.tracks[1].notes.truncate(1));
        assert!(app.check_report().findings.iter().all(|f| !f.text.contains("outside C major")));
    }
}
