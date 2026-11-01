//! Tracker-style pattern grid: rows are quantize steps, columns are tracks.
//! Piano keys write a note at the cursor and advance; Delete clears the cell.

use crate::roll::PALETTE;
use egui::{Color32, RichText};
use score::{Song, Tick};

pub struct GridView {
    pub row: usize,
    pub col: usize,
    /// Rows to advance after entering a note.
    pub step: usize,
    pub scroll_to_cursor: bool,
    /// Keep the play row in view; set by the caller every frame (playing and Follow on).
    pub follow_play: bool,
    /// Row to scroll to on the next frame (the play row left the view).
    scroll_to_row: Option<usize>,
}

impl Default for GridView {
    fn default() -> Self {
        GridView { row: 0, col: 0, step: 1, scroll_to_cursor: true, follow_play: false, scroll_to_row: None }
    }
}

pub enum GridAction {
    None,
    SetCursor(usize, usize),
}

impl GridView {
    pub fn rows(song: &Song, step_ticks: Tick) -> usize {
        let bars = song.length_bars().max(4) + 1;
        (song.tick_of_bar(bars + 1) / step_ticks.max(1)) as usize
    }

    pub fn show(&mut self, ui: &mut egui::Ui, song: &Song, playhead: Tick, step_ticks: Tick, selected: Option<usize>) -> GridAction {
        let step_ticks = step_ticks.max(1);
        let total_rows = Self::rows(song, step_ticks);
        self.row = self.row.min(total_rows.saturating_sub(1));
        self.col = self.col.min(song.tracks.len().saturating_sub(1));
        let mut action = GridAction::None;
        let row_h = 18.0;
        let tpb = song.ticks_per_bar();
        let play_row = (playhead / step_ticks) as usize;
        let ncols = song.tracks.len();
        let col_w = 90.0;

        // header
        ui.horizontal(|ui| {
            ui.add_sized([70.0, row_h], egui::Label::new(RichText::new("bar:beat").monospace().weak()));
            for (ti, tr) in song.tracks.iter().enumerate() {
                let c = PALETTE[ti % PALETTE.len()];
                let text = RichText::new(format!("{ti} {}", tr.name)).color(c).strong();
                let text = if Some(ti) == selected { text.underline() } else { text };
                ui.add_sized([col_w, row_h], egui::Label::new(text).truncate());
            }
        });
        ui.separator();

        let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if self.scroll_to_cursor {
            area = area.vertical_scroll_offset((self.row as f32 * row_h - ui.available_height() * 0.4).max(0.0));
            self.scroll_to_cursor = false;
        } else if let Some(r) = self.scroll_to_row.take() {
            area = area.vertical_scroll_offset((r as f32 * row_h - ui.available_height() * 0.1).max(0.0));
        }
        let follow = self.follow_play;
        let mut lost_play_row = false;
        area.show_rows(ui, row_h, total_rows, |ui, range| {
            lost_play_row = follow && !range.contains(&play_row);
            for r in range {
                let tick = r as Tick * step_ticks;
                let (bar, beat) = song.bar_beat(tick);
                let is_bar = tick.is_multiple_of(tpb);
                let is_beat = tick.is_multiple_of(score::PPQ as Tick);
                let is_play = r == play_row;
                ui.horizontal(|ui| {
                    let pos = if is_beat { format!("{bar:03}:{:02}", beat as u32) } else { format!("    .{:02}", ((beat.fract()) * 100.0).round() as u32) };
                    let pos_text = RichText::new(pos).monospace().color(if is_bar { Color32::from_gray(230) } else if is_beat { Color32::from_gray(170) } else { Color32::from_gray(110) });
                    let pos_text = if is_play { pos_text.background_color(Color32::from_rgb(120, 40, 40)) } else { pos_text };
                    ui.add_sized([70.0, row_h], egui::Label::new(pos_text));
                    for ti in 0..ncols {
                        let tr = &song.tracks[ti];
                        // notes starting in this cell
                        let lo = tr.notes.partition_point(|n| n.start < tick);
                        let hi = tr.notes.partition_point(|n| n.start < tick + step_ticks);
                        let text = match hi - lo {
                            0 => "···".to_string(),
                            1 => {
                                let n = &tr.notes[lo];
                                let name = if tr.is_percussion() { score::notes::drum_name(n.pitch).map(str::to_string).unwrap_or_else(|| score::notes::note_name(n.pitch)) } else { score::notes::note_name(n.pitch) };
                                format!("{name:<6} {:>3}", n.vel)
                            }
                            k => {
                                let n = &tr.notes[lo];
                                let name = if tr.is_percussion() { score::notes::drum_name(n.pitch).map(str::to_string).unwrap_or_else(|| score::notes::note_name(n.pitch)) } else { score::notes::note_name(n.pitch) };
                                format!("{name:<6}+{}", k - 1)
                            }
                        };
                        let c = PALETTE[ti % PALETTE.len()];
                        let mut rt = RichText::new(text).monospace().color(if hi > lo { c } else { Color32::from_gray(70) });
                        if self.row == r && self.col == ti {
                            rt = rt.background_color(Color32::from_rgb(60, 90, 140));
                        } else if is_play {
                            rt = rt.background_color(Color32::from_rgb(70, 30, 30));
                        } else if is_bar {
                            rt = rt.background_color(Color32::from_gray(38));
                        }
                        if ui.add_sized([col_w, row_h], egui::Label::new(rt).sense(egui::Sense::click())).clicked() {
                            action = GridAction::SetCursor(r, ti);
                        }
                    }
                });
            }
        });
        if lost_play_row && play_row < total_rows {
            self.scroll_to_row = Some(play_row);
            ui.ctx().request_repaint();
        }
        action
    }
}
