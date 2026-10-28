//! Piano roll view: time on X (ticks), pitch on Y. Read-only in M0 except
//! clicking empty space to seek.

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use score::{Song, Tick, PPQ};

pub struct RollView {
    /// Pixels per beat (quarter note).
    pub px_per_beat: f32,
    pub row_h: f32,
    /// Leftmost visible tick and topmost visible pitch (as float for smooth scroll).
    pub scroll_x: f32,
    pub scroll_pitch: f32,
    pub follow: bool,
}

impl Default for RollView {
    fn default() -> Self {
        RollView { px_per_beat: 48.0, row_h: 10.0, scroll_x: 0.0, scroll_pitch: 84.0, follow: true }
    }
}

const KEY_W: f32 = 44.0;
const HEADER_H: f32 = 18.0;

pub enum RollAction {
    None,
    Seek(Tick),
}

fn is_black(p: u8) -> bool {
    matches!(p % 12, 1 | 3 | 6 | 8 | 10)
}

impl RollView {
    pub fn show(&mut self, ui: &mut egui::Ui, song: &Song, selected: Option<usize>, playhead: Tick, playing: bool) -> RollAction {
        let avail = ui.available_size();
        let (resp, painter) = ui.allocate_painter(avail, Sense::click_and_drag());
        let rect = resp.rect;
        let grid = Rect::from_min_max(Pos2::new(rect.min.x + KEY_W, rect.min.y + HEADER_H), rect.max);
        let mut action = RollAction::None;

        // input: scroll / zoom
        let (scroll, zoom, ctrl) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.ctrl));
        if resp.hovered() {
            if ctrl && scroll.y != 0.0 {
                self.px_per_beat = (self.px_per_beat * (1.0 + scroll.y * 0.01)).clamp(8.0, 400.0);
            } else {
                if scroll.x != 0.0 || (ui.input(|i| i.modifiers.shift) && scroll.y != 0.0) {
                    let dx = if scroll.x != 0.0 { scroll.x } else { scroll.y };
                    self.scroll_x = (self.scroll_x - dx / self.px_per_beat * PPQ as f32).max(0.0);
                    self.follow = false;
                } else if scroll.y != 0.0 {
                    self.scroll_pitch = (self.scroll_pitch + scroll.y / self.row_h).clamp(12.0, 127.0);
                }
            }
            if zoom != 1.0 {
                self.px_per_beat = (self.px_per_beat * zoom).clamp(8.0, 400.0);
            }
        }
        if resp.dragged() {
            let d = resp.drag_delta();
            self.scroll_x = (self.scroll_x - d.x / self.px_per_beat * PPQ as f32).max(0.0);
            self.scroll_pitch = (self.scroll_pitch + d.y / self.row_h).clamp(12.0, 127.0);
            if d.x != 0.0 {
                self.follow = false;
            }
        }

        let px_per_tick = self.px_per_beat / PPQ as f32;
        let visible_ticks = grid.width() / px_per_tick;
        if playing && self.follow {
            let ph = playhead as f32;
            if ph < self.scroll_x || ph > self.scroll_x + visible_ticks * 0.9 {
                self.scroll_x = (ph - visible_ticks * 0.1).max(0.0);
            }
        }
        let x_of = |tick: f32| grid.min.x + (tick - self.scroll_x) * px_per_tick;
        let y_of = |pitch: f32| grid.min.y + (self.scroll_pitch - pitch) * self.row_h;

        painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_gray(24));

        // pitch rows
        let rows = (grid.height() / self.row_h).ceil() as i32 + 1;
        let top_pitch = self.scroll_pitch.floor() as i32;
        for r in 0..rows {
            let p = top_pitch - r;
            if !(0..=127).contains(&p) {
                continue;
            }
            let y = y_of(p as f32 + 1.0);
            let row = Rect::from_min_size(Pos2::new(grid.min.x, y), Vec2::new(grid.width(), self.row_h));
            let shade = if is_black(p as u8) { Color32::from_gray(30) } else { Color32::from_gray(38) };
            painter.rect_filled(row.intersect(grid), CornerRadius::ZERO, shade);
            // key label column
            let key = Rect::from_min_size(Pos2::new(rect.min.x, y), Vec2::new(KEY_W - 2.0, self.row_h - 1.0));
            let kc = if is_black(p as u8) { Color32::from_gray(40) } else { Color32::from_gray(200) };
            painter.rect_filled(key, CornerRadius::ZERO, kc);
            if p % 12 == 0 && self.row_h >= 8.0 {
                painter.text(Pos2::new(rect.min.x + 3.0, y + self.row_h * 0.5), Align2::LEFT_CENTER, score::notes::note_name(p as u8), FontId::monospace(9.0), Color32::from_gray(20));
            }
        }

        // bar/beat lines + header
        let tpb = song.ticks_per_bar() as f32;
        let first_bar = (self.scroll_x / tpb).floor() as i64;
        let last_bar = ((self.scroll_x + visible_ticks) / tpb).ceil() as i64;
        let beats_per_bar = song.time_sig.quarters_per_bar() as i64;
        for b in first_bar..=last_bar {
            let bt = b as f32 * tpb;
            let x = x_of(bt);
            if x >= grid.min.x && x <= grid.max.x {
                painter.line_segment([Pos2::new(x, grid.min.y), Pos2::new(x, grid.max.y)], Stroke::new(1.0_f32, Color32::from_gray(90)));
                painter.text(Pos2::new(x + 3.0, rect.min.y + 2.0), Align2::LEFT_TOP, format!("{}", b + 1), FontId::monospace(11.0), Color32::from_gray(180));
            }
            if self.px_per_beat >= 16.0 {
                for q in 1..beats_per_bar {
                    let x = x_of(bt + q as f32 * PPQ as f32);
                    if x >= grid.min.x && x <= grid.max.x {
                        painter.line_segment([Pos2::new(x, grid.min.y), Pos2::new(x, grid.max.y)], Stroke::new(1.0_f32, Color32::from_gray(52)));
                    }
                }
            }
        }
        // sections
        for s in &song.sections {
            let x0 = x_of(song.tick_of_bar(s.start_bar) as f32);
            let x1 = x_of(song.tick_of_bar(s.end_bar + 1) as f32);
            let r = Rect::from_min_max(Pos2::new(x0.max(grid.min.x), rect.min.y), Pos2::new(x1.min(grid.max.x), rect.min.y + HEADER_H));
            if r.width() > 0.0 {
                painter.rect_filled(r, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(80, 120, 200, 60));
                painter.text(Pos2::new(r.min.x + 24.0, r.min.y + 2.0), Align2::LEFT_TOP, &s.name, FontId::proportional(11.0), Color32::from_gray(220));
            }
        }

        // notes: unselected tracks faint first, selected on top
        let vis_lo = self.scroll_x - PPQ as f32 * 64.0;
        let vis_hi = self.scroll_x + visible_ticks;
        let draw_track = |ti: usize, color: Color32| {
            let tr = &song.tracks[ti];
            for n in &tr.notes {
                let s = n.start as f32;
                if s > vis_hi || (n.end() as f32) < vis_lo {
                    continue;
                }
                let x0 = x_of(s);
                let x1 = x_of(n.end() as f32).max(x0 + 2.0);
                let y = y_of(n.pitch as f32 + 1.0);
                let r = Rect::from_min_max(Pos2::new(x0, y + 1.0), Pos2::new(x1 - 1.0, y + self.row_h - 1.0));
                let r = r.intersect(grid);
                if r.is_positive() {
                    painter.rect_filled(r, CornerRadius::same(1), color);
                }
            }
        };
        let palette = [
            Color32::from_rgb(90, 160, 255),
            Color32::from_rgb(255, 150, 70),
            Color32::from_rgb(120, 220, 120),
            Color32::from_rgb(230, 110, 230),
            Color32::from_rgb(255, 220, 80),
            Color32::from_rgb(90, 220, 220),
        ];
        for ti in 0..song.tracks.len() {
            if Some(ti) != selected {
                let c = palette[ti % palette.len()];
                draw_track(ti, Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 60));
            }
        }
        if let Some(ti) = selected.filter(|t| *t < song.tracks.len()) {
            draw_track(ti, palette[ti % palette.len()]);
        }

        // playhead
        let px = x_of(playhead as f32);
        if px >= grid.min.x && px <= grid.max.x {
            painter.line_segment([Pos2::new(px, rect.min.y), Pos2::new(px, grid.max.y)], Stroke::new(2.0_f32, Color32::from_rgb(255, 80, 80)));
        }

        if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                if pos.x >= grid.min.x {
                    let tick = ((pos.x - grid.min.x) / px_per_tick + self.scroll_x).max(0.0) as Tick;
                    // snap to beat
                    let snapped = (tick + PPQ as Tick / 2) / PPQ as Tick * PPQ as Tick;
                    action = RollAction::Seek(snapped);
                }
            }
        }
        action
    }
}
