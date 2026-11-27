//! Tracker-style pattern grid: rows are quantize steps, columns are tracks.
//! Piano keys write a note at the cursor and advance by Step rows; Delete
//! clears the cell, Ctrl+C / Ctrl+V copy the cell and paste at the cursor.
//! A `*` after the velocity marks a note with chip effects.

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
    /// The bpm being edited in a bar row's tempo menu.
    tempo_buf: f64,
    /// The signature being edited in a bar row's menu.
    time_buf: score::TimeSig,
    /// A tutorial step's guide notes no real note matches yet, and their
    /// track; set by the caller every frame. An empty cell where one starts
    /// shows it in the accent colour inside a dashed outline, and a click
    /// there adds exactly that note.
    pub guide: Option<(usize, Vec<score::Note>)>,
    /// Screen x range of the guide track's column (the tutorial window
    /// stays clear of it), and the guide cells drawn this frame.
    pub guide_span: Option<(f32, f32)>,
    pub guide_cells: Vec<(egui::Rect, score::Note)>,
}

impl Default for GridView {
    fn default() -> Self {
        GridView { row: 0, col: 0, step: 1, scroll_to_cursor: true, follow_play: false, scroll_to_row: None, tempo_buf: 120.0, time_buf: score::TimeSig::default(), guide: None, guide_span: None, guide_cells: Vec::new() }
    }
}

pub enum GridAction {
    None,
    SetCursor(usize, usize),
    /// Place or change (Some bpm) or remove (None) the tempo change at this tick.
    SetTempo { tick: Tick, bpm: Option<f64> },
    /// Set (Some) or remove (None) the time signature from written bar `bar` on.
    SetTimeSig { bar: u32, sig: Option<score::TimeSig> },
    /// A click on a guide note's cell (row, track): add exactly this note.
    AddGuide(usize, usize, score::Note),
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
        let play_row = (playhead / step_ticks) as usize;
        let ncols = song.tracks.len();
        let col_w = 90.0;

        self.guide_span = None;
        self.guide_cells.clear();
        // header: step size, then per track its name and sound (click selects)
        ui.horizontal(|ui| {
            ui.add_sized([70.0, row_h * 2.0], egui::DragValue::new(&mut self.step).range(1..=32).prefix("Step ")).on_hover_text("Rows the cursor advances after a note is entered (also the note length)");
            for (ti, tr) in song.tracks.iter().enumerate() {
                let c = PALETTE[ti % PALETTE.len()];
                let text = RichText::new(format!("{ti} {}", tr.name)).color(c).strong();
                let text = if Some(ti) == selected { text.underline() } else { text };
                let sound = match song.instrument_for_track(tr) {
                    Some(i) => i.name.clone(),
                    None if tr.is_percussion() => "GM drum kit".to_string(),
                    None => format!("GM {}", score::notes::gm_name(tr.program)),
                };
                let inner = ui.allocate_ui_with_layout(egui::vec2(col_w, row_h * 2.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(col_w);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add(egui::Label::new(text).truncate());
                    ui.add(egui::Label::new(RichText::new(sound).small().color(Color32::from_gray(130))).truncate());
                });
                if self.guide.as_ref().is_some_and(|(g, _)| *g == ti) {
                    self.guide_span = Some((inner.response.rect.min.x, inner.response.rect.max.x));
                }
                let head = ui.interact(inner.response.rect, ui.id().with(("grid_head", ti)), egui::Sense::click());
                if head.on_hover_text("Select this track").clicked() {
                    action = GridAction::SetCursor(self.row, ti);
                }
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
                let is_bar = song.is_bar_line(tick);
                let is_beat = tick.is_multiple_of(score::PPQ as Tick);
                let is_play = r == play_row;
                ui.horizontal(|ui| {
                    let pos = if is_beat { format!("{bar:03}:{:02}", beat as u32) } else { format!("    .{:02}", ((beat.fract()) * 100.0).round() as u32) };
                    let pos_text = RichText::new(pos).monospace().color(if is_bar { Color32::from_gray(230) } else if is_beat { Color32::from_gray(170) } else { Color32::from_gray(110) });
                    let pos_text = if is_play { pos_text.background_color(Color32::from_rgb(120, 40, 40)) } else { pos_text };
                    // a tempo change in this row: orange, with the bpm on hover
                    let tempo = song.tempos.iter().skip(1).find(|t| t.tick >= tick && t.tick < tick + step_ticks);
                    let pos_text = if tempo.is_some() { pos_text.color(Color32::from_rgb(255, 170, 60)) } else { pos_text };
                    // a time signature change on this bar row: teal, with the signature on hover
                    let time = if is_bar { song.time_changes.iter().find(|c| c.bar == bar) } else { None };
                    let pos = if let Some(c) = time { format!("{bar:03} {}", c.sig) } else { String::new() };
                    let pos_text = match time {
                        Some(_) if is_play => RichText::new(pos).monospace().color(Color32::from_rgb(70, 200, 180)).background_color(Color32::from_rgb(120, 40, 40)),
                        Some(_) => RichText::new(pos).monospace().color(Color32::from_rgb(70, 200, 180)),
                        None => pos_text,
                    };
                    // bar rows: right-click (long press) for the tempo menu
                    let lr = ui.add_sized([70.0, row_h], egui::Label::new(pos_text).sense(if is_bar { egui::Sense::click() } else { egui::Sense::hover() }));
                    let lr = match tempo {
                        Some(t) => lr.on_hover_text(format!("{} bpm from here (right-click or long-press a bar row to change)", crate::roll::fmt_bpm(t.bpm))),
                        None => lr,
                    };
                    let lr = match time {
                        Some(c) => lr.on_hover_text(format!("{} from bar {bar} (right-click or long-press a bar row to change)", c.sig)),
                        None => lr,
                    };
                    if is_bar {
                        if lr.secondary_clicked() || lr.long_touched() {
                            self.tempo_buf = song.bpm_at(tick);
                            self.time_buf = song.sig_at(tick);
                        }
                        let (mut buf, mut tbuf) = (self.tempo_buf, self.time_buf);
                        let (mut pick, mut tpick) = (None, None);
                        lr.context_menu(|ui| {
                            pick = crate::roll::tempo_menu(ui, song, tick, &mut buf);
                            ui.separator();
                            tpick = crate::roll::time_menu(ui, song, tick, &mut tbuf);
                        });
                        self.tempo_buf = buf;
                        self.time_buf = tbuf;
                        if let Some(bpm) = pick {
                            action = GridAction::SetTempo { tick, bpm };
                        }
                        if let Some(sig) = tpick {
                            action = GridAction::SetTimeSig { bar, sig };
                        }
                    }
                    for ti in 0..ncols {
                        let tr = &song.tracks[ti];
                        // notes starting in this cell
                        let lo = tr.notes.partition_point(|n| n.start < tick);
                        let hi = tr.notes.partition_point(|n| n.start < tick + step_ticks);
                        let text = match hi - lo {
                            0 => "···".to_string(),
                            1 => {
                                let n = &tr.notes[lo];
                                let name = score::notes::note_text(n, tr.is_percussion(), score::notes::key_at(song, n.start).as_ref());
                                let fx = if n.effects.is_empty() { "" } else { "*" };
                                format!("{name:<6} {:>3}{fx}", n.vel)
                            }
                            k => {
                                let n = &tr.notes[lo];
                                let name = score::notes::note_text(n, tr.is_percussion(), score::notes::key_at(song, n.start).as_ref());
                                format!("{name:<6}+{}", k - 1)
                            }
                        };
                        let c = PALETTE[ti % PALETTE.len()];
                        // an empty cell where an open guide note starts
                        let guide = if hi == lo { self.guide.as_ref().filter(|(gt, _)| *gt == ti).and_then(|(_, g)| g.iter().find(|n| n.start >= tick && n.start < tick + step_ticks)) } else { None };
                        let text = match guide {
                            Some(g) => format!("{:<6} ···", score::notes::note_text(g, tr.is_percussion(), score::notes::key_at(song, g.start).as_ref())),
                            None => text,
                        };
                        let mut rt = RichText::new(text).monospace().color(if hi > lo { c } else if guide.is_some() { crate::theme::ACCENT } else { Color32::from_gray(70) });
                        if self.row == r && self.col == ti {
                            rt = rt.background_color(Color32::from_rgb(60, 90, 140));
                        } else if is_play {
                            rt = rt.background_color(Color32::from_rgb(70, 30, 30));
                        } else if is_bar {
                            rt = rt.background_color(Color32::from_gray(48));
                        } else if is_beat {
                            rt = rt.background_color(Color32::from_gray(38));
                        }
                        let cell = ui.add_sized([col_w, row_h], egui::Label::new(rt).sense(egui::Sense::click()));
                        if let Some(g) = guide {
                            self.guide_cells.push((cell.rect, g.clone()));
                            let rr = cell.rect.shrink(1.0);
                            let pts = [rr.left_top(), rr.right_top(), rr.right_bottom(), rr.left_bottom(), rr.left_top()];
                            ui.painter().extend(egui::Shape::dashed_line(&pts, egui::Stroke::new(1.5_f32, crate::theme::ACCENT), 4.0, 3.0));
                            if cell.on_hover_text("A guide note: click to add it").clicked() {
                                action = GridAction::AddGuide(r, ti, g.clone());
                            }
                        } else if cell.clicked() {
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
