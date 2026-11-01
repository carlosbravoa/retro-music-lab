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

/// A resizable bottom panel with a collapsible header. `open` false shows
/// only the header; `show` false hides the section (the caller's View menu
/// brings it back). `default_h` and `min_h` are body heights. `contents` is
/// called with [`Part::Header`] on the header line and [`Part::Body`] for
/// the body of an open section.
#[allow(clippy::too_many_arguments)]
pub fn section(ctx: &egui::Context, id: &str, title: &str, open: &mut bool, show: &mut bool, default_h: f32, min_h: f32, mut contents: impl FnMut(&mut egui::Ui, Part)) {
    if !*show {
        return;
    }
    let style = ctx.style();
    // header row, the spacing under it and the panel frame's margins
    let chrome = header_height() + style.spacing.item_spacing.y + egui::Frame::side_top_panel(&style).total_margin().sum().y;
    if *open {
        let min = min_h + chrome;
        let max = (ctx.content_rect().height() * 0.6).max(min);
        egui::TopBottomPanel::bottom(egui::Id::new(id)).resizable(true).default_height(default_h + chrome).height_range(min..=max).show(ctx, |ui| {
            header(ui, id, title, open, show, &mut contents);
            contents(ui, Part::Body);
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
