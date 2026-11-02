//! Bottom accordion sections (the pads, the channel view): a header line
//! that collapses the section to itself when clicked anywhere, a `✕` that
//! hides it, and a panel whose top edge drags to resize it. On a touch
//! screen the header is a finger-sized row.

use crate::theme::TEXT_DIM;
use egui::{Rect, RichText, Sense, Vec2};

/// Which part of a section the content closure is asked to draw.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    /// Extra widgets on the header line, after the title (keep them within
    /// the header height; they take clicks before the row does).
    Header,
    /// The section body; it gets exactly the height the panel was given.
    Body,
}

/// Height of a section header: one interact row, so the content height is
/// the same every frame (an egui panel takes the height of its content, so
/// any excess would make it grow).
pub fn header_height() -> f32 {
    if crate::platform::touch_first() { 40.0 } else { 22.0 }
}

/// Share of the central area (below the transport, above the piano) the
/// open dock sections may take together; the roll or grid keeps the rest.
pub const MAX_SHARE: f32 = 0.65;

/// How tall a section wants to be, as outer heights (header and frame
/// included), for [`plan`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Want {
    /// What it would take now (its dragged size, or its content).
    pub height: f32,
    /// The smallest it can be without scrolling.
    pub min: f32,
    /// The smallest it may be squeezed to, scrolling (a header and a sliver).
    pub floor: f32,
}

/// Fit the sections into `budget` points: when they want more, they shrink
/// from the bottom one (first in `wants`) up, first down to their `min`,
/// then, if that is still too much, down to their `floor` (scrolling). The
/// result is each section's outer height, in the same order.
pub fn plan(wants: &[Want], budget: f32) -> Vec<f32> {
    let mut h: Vec<f32> = wants.iter().map(|w| w.height.max(w.floor)).collect();
    let mut excess = h.iter().sum::<f32>() - budget;
    for pass in 0..2 {
        for (i, w) in wants.iter().enumerate() {
            if excess <= 0.0 {
                return h;
            }
            let low = if pass == 0 { w.min.max(w.floor) } else { w.floor };
            let cut = (h[i] - low).clamp(0.0, excess);
            h[i] -= cut;
            excess -= cut;
        }
    }
    h
}

/// Outer height of everything around a section's body: the header row, the
/// spacing under it and the panel frame's margins.
pub fn chrome(ctx: &egui::Context) -> f32 {
    let style = ctx.style();
    header_height() + style.spacing.item_spacing.y + egui::Frame::side_top_panel(&style).total_margin().sum().y
}

/// Outer height of a collapsed section.
pub fn closed_height(ctx: &egui::Context) -> f32 {
    chrome(ctx) - ctx.style().spacing.item_spacing.y
}

/// What a section's own size is: its body's default and smallest heights,
/// the outer height [`plan`] allows it, and, for a section that sizes to its
/// content, the content's height (then it is not resizable).
#[derive(Clone, Copy, Debug)]
pub struct Size {
    pub default_h: f32,
    pub min_h: f32,
    pub max_outer: f32,
    pub fit_body: Option<f32>,
}

impl Size {
    /// The [`Want`] of this section for [`plan`]; `open` false: its header.
    pub fn want(&self, ctx: &egui::Context, id: &str, open: bool) -> Want {
        let c = chrome(ctx);
        if !open {
            let h = closed_height(ctx);
            return Want { height: h, min: h, floor: h };
        }
        let height = match self.fit_body {
            Some(b) => (b + c).min(self.max_outer),
            None => egui::containers::panel::PanelState::load(ctx, egui::Id::new(id)).map(|s| s.rect.height()).unwrap_or(self.default_h + c).min(self.max_outer),
        };
        let min = (self.min_h + c).min(height);
        Want { height, min, floor: c + 24.0 }
    }
}

/// A resizable bottom panel with a collapsible header. `open` false shows
/// only the header; `show` false hides the section (the caller's View menu
/// brings it back). `size` gives the body heights and the cap from [`plan`];
/// a body squeezed below its smallest height scrolls. `contents` is called
/// with [`Part::Header`] on the header line and [`Part::Body`] for the body
/// of an open section.
pub fn section(ctx: &egui::Context, id: &str, title: &str, open: &mut bool, show: &mut bool, size: Size, mut contents: impl FnMut(&mut egui::Ui, Part)) {
    if !*show {
        return;
    }
    let style = ctx.style();
    let chrome = chrome(ctx);
    if *open {
        let max = size.max_outer.min((ctx.content_rect().height() * 0.6).max(size.min_h + chrome)).max(chrome + 8.0);
        let panel = egui::TopBottomPanel::bottom(egui::Id::new(id));
        let panel = match size.fit_body {
            Some(b) => panel.resizable(false).exact_height((b + chrome).min(max)),
            None => panel.resizable(true).default_height((size.default_h + chrome).min(max)).height_range((size.min_h + chrome).min(max)..=max),
        };
        panel.show(ctx, |ui| {
            header(ui, id, title, open, show, &mut contents);
            if size.fit_body.is_none() && ui.available_height() + 0.5 < size.min_h {
                // squeezed below its smallest size: draw it at that size and scroll
                egui::ScrollArea::vertical().id_salt((id, "squeezed")).auto_shrink([false, false]).show(ui, |ui| {
                    let w = ui.available_width();
                    ui.allocate_ui(Vec2::new(w, size.min_h), |ui| {
                        ui.set_min_height(size.min_h);
                        ui.set_max_height(size.min_h);
                        contents(ui, Part::Body);
                    });
                });
            } else {
                contents(ui, Part::Body);
            }
        });
    } else {
        egui::TopBottomPanel::bottom(egui::Id::new(format!("{id}_closed"))).resizable(false).exact_height(chrome - style.spacing.item_spacing.y).show(ctx, |ui| {
            header(ui, id, title, open, show, &mut contents);
        });
    }
}

/// The header line: chevron, title, the caller's header widgets, `✕`. The
/// whole line toggles `open`; its click target is registered before the
/// widgets on it so they stay on top (egui gives a click to the last widget
/// under the pointer).
fn header(ui: &mut egui::Ui, id: &str, title: &str, open: &mut bool, show: &mut bool, contents: &mut impl FnMut(&mut egui::Ui, Part)) {
    let h = header_height();
    let touch = crate::platform::touch_first();
    let rect = Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), h));
    let row = ui.interact(rect, ui.id().with((id, "dock_header")), Sense::click());
    ui.allocate_ui_with_layout(rect.size(), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_size(rect.size());
        ui.spacing_mut().button_padding.y = 1.0;
        ui.add(egui::Label::new(RichText::new(if *open { "▾" } else { "▸" }).size(if touch { 16.0 } else { 13.0 })).selectable(false));
        ui.add(egui::Label::new(RichText::new(title).strong()).selectable(false));
        contents(ui, Part::Header);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let x = egui::Button::new(RichText::new("✕").size(if touch { 15.0 } else { 11.0 }).color(TEXT_DIM)).frame(false).min_size(Vec2::new(h, h));
            if ui.add(x).on_hover_text(format!("Hide (View > {title} shows it again)")).clicked() {
                *show = false;
            }
        });
    });
    let tip = if *open { "Collapse to this line (drag the top edge to resize)".to_string() } else if touch { format!("Tap to open {title}") } else { format!("Open {title}") };
    if row.on_hover_text(tip).clicked() {
        *open = !*open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(height: f32, min: f32) -> Want {
        Want { height, min, floor: 50.0 }
    }

    #[test]
    fn sections_fit_untouched_when_there_is_room() {
        assert_eq!(plan(&[w(200.0, 150.0), w(140.0, 100.0)], 400.0), vec![200.0, 140.0]);
    }

    #[test]
    fn the_bottom_section_shrinks_first_then_the_next() {
        // 60 too many: the bottom one gives up to its min (50), the next 10
        assert_eq!(plan(&[w(200.0, 150.0), w(140.0, 100.0), w(80.0, 80.0)], 360.0), vec![150.0, 130.0, 80.0]);
        // still too many at every min: down to the floors (scrolling), bottom first
        assert_eq!(plan(&[w(200.0, 150.0), w(140.0, 100.0), w(80.0, 80.0)], 260.0), vec![80.0, 100.0, 80.0]);
        // nothing below the floors, even if that is more than the budget
        assert_eq!(plan(&[w(200.0, 150.0), w(140.0, 100.0)], 10.0), vec![50.0, 50.0]);
    }

    #[test]
    fn closed_sections_keep_their_header() {
        let closed = Want { height: 30.0, min: 30.0, floor: 30.0 };
        assert_eq!(plan(&[closed, w(300.0, 100.0)], 200.0), vec![30.0, 170.0]);
    }
}
