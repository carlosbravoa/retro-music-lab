//! The bottom dock above the piano: one panel with a tab row (Pads,
//! Channels, Check song, Mixer: each there when the View menu shows it) and the
//! active tab's body. Each tab keeps its own height: Pads and Channels are
//! resized by dragging the panel's top edge (egui keeps the height per tab,
//! under a panel id per tab), Check song sizes to its list. The chevron, the
//! active tab or the empty part of the row collapse the dock to its tab row;
//! any tab opens it again. On a touch screen the row is finger-sized.

use crate::theme::TEXT_DIM;
use crate::ui::UiState;
use crate::App;
use egui::{Rect, RichText, Sense, Vec2};

/// A tab of the dock, in the order of the tab row.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    #[default]
    Pads,
    Channels,
    Check,
    Mixer,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Pads, Tab::Channels, Tab::Check, Tab::Mixer];

    /// Name in the settings file (`dock_tab=`).
    pub fn id(self) -> &'static str {
        match self {
            Tab::Pads => "pads",
            Tab::Channels => "channels",
            Tab::Check => "check",
            Tab::Mixer => "mixer",
        }
    }

    pub fn from_id(s: &str) -> Option<Tab> {
        Tab::ALL.into_iter().find(|t| t.id() == s)
    }

    pub fn title(self) -> &'static str {
        match self {
            Tab::Pads => "Pads",
            Tab::Channels => "Channels",
            Tab::Check => "Check song",
            Tab::Mixer => "Mixer",
        }
    }

    fn tip(self) -> &'static str {
        match self {
            Tab::Pads => "16 pads for drums, scale notes or chords; the numeric keypad plays them",
            Tab::Channels => "The hardware channels of each chip and what plays on them",
            Tab::Check => "What the song checker finds, with a Go button to each place",
            Tab::Mixer => "Every track's level, volume, pan, reverb and chorus side by side, and the master level",
        }
    }
}

/// Which tabs exist (View menu), which one is active and whether the dock is
/// open. The rules live here so the state tests can drive them.
impl UiState {
    /// The tab is in the tab row (its View menu entry is on).
    pub fn tab_shown(&self, t: Tab) -> bool {
        match t {
            Tab::Pads => self.show_pads,
            Tab::Channels => self.show_channels,
            Tab::Check => self.show_check,
            Tab::Mixer => self.show_mixer,
        }
    }

    fn tab_shown_mut(&mut self, t: Tab) -> &mut bool {
        match t {
            Tab::Pads => &mut self.show_pads,
            Tab::Channels => &mut self.show_channels,
            Tab::Check => &mut self.show_check,
            Tab::Mixer => &mut self.show_mixer,
        }
    }

    /// The tabs in the row, in order.
    pub fn dock_tabs(&self) -> Vec<Tab> {
        Tab::ALL.into_iter().filter(|t| self.tab_shown(*t)).collect()
    }

    /// The tab's body is on screen.
    pub fn dock_showing(&self, t: Tab) -> bool {
        self.tab_shown(t) && self.dock_open && self.dock_tab == t
    }

    /// When the active tab is not in the row, the next one that is (in row
    /// order, wrapping round) becomes active.
    pub fn dock_fix(&mut self) {
        if self.tab_shown(self.dock_tab) {
            return;
        }
        let i = Tab::ALL.iter().position(|t| *t == self.dock_tab).unwrap_or(0);
        if let Some(t) = (1..Tab::ALL.len()).map(|k| Tab::ALL[(i + k) % Tab::ALL.len()]).find(|t| self.tab_shown(*t)) {
            self.dock_tab = t;
        }
    }

    /// A tap on a tab: the active tab of an open dock collapses it; any
    /// other tab, or any tab while collapsed, opens the dock on that tab.
    pub fn dock_click(&mut self, t: Tab) {
        if self.dock_open && self.dock_tab == t {
            self.dock_open = false;
        } else {
            self.dock_tab = t;
            self.dock_open = true;
        }
    }

    /// The tab appears (View menu turned it on): it opens, active.
    pub fn dock_show(&mut self, t: Tab) {
        *self.tab_shown_mut(t) = true;
        self.dock_tab = t;
        self.dock_open = true;
    }

    /// The View menu turns a tab on (it opens, active) or off (the next
    /// tab becomes active).
    pub fn dock_set_shown(&mut self, t: Tab, on: bool) {
        if on {
            self.dock_show(t);
        } else {
            *self.tab_shown_mut(t) = false;
            self.dock_fix();
        }
    }

    /// `✕`: the active tab leaves the row (View brings it back), the next
    /// one becomes active; with the last tab gone the dock is gone.
    pub fn dock_hide(&mut self) {
        *self.tab_shown_mut(self.dock_tab) = false;
        self.dock_fix();
    }

    /// The status bar verdict: shows Check song open (turning it on in View
    /// if it was off), or, when it is already showing, collapses the dock.
    pub fn verdict_click(&mut self) {
        if self.dock_showing(Tab::Check) {
            self.dock_open = false;
        } else {
            self.dock_show(Tab::Check);
        }
    }
}

/// Height of the tab row: one interact row, so the content height is the
/// same every frame (an egui panel takes the height of its content, so any
/// excess would make it grow).
pub fn header_height() -> f32 {
    if crate::platform::touch_first() { 40.0 } else { 22.0 }
}

/// Share of the central area (below the transport, above the piano) the
/// open dock may take; the roll or grid keeps the rest.
pub const MAX_SHARE: f32 = 0.65;

/// The smallest body a tab is squeezed to (it scrolls below its own minimum).
pub const FLOOR: f32 = 24.0;

/// Outer height of everything around a tab's body: the tab row, the spacing
/// under it and the panel frame's margins.
pub fn chrome(ctx: &egui::Context) -> f32 {
    let style = ctx.style();
    header_height() + style.spacing.item_spacing.y + egui::Frame::side_top_panel(&style).total_margin().sum().y
}

/// Outer height of the collapsed dock (the tab row alone).
pub fn closed_height(ctx: &egui::Context) -> f32 {
    chrome(ctx) - ctx.style().spacing.item_spacing.y
}

/// Outer height range of a resizable tab whose body wants at least `min_body`,
/// when the dock may take `budget` points: the top edge drags between the
/// two. Only the budget (the window) limits it: a tab is never squeezed by
/// the other tabs. Below its minimum the body scrolls ([`squeezed`]), and it
/// never gets less than [`FLOOR`].
pub fn outer_range(min_body: f32, chrome: f32, budget: f32) -> (f32, f32) {
    let max = budget.max(chrome + FLOOR);
    ((min_body + chrome).min(max), max)
}

/// Outer height of a tab that sizes to its content (`body`), within `budget`.
pub fn fit_outer(body: f32, chrome: f32, budget: f32) -> f32 {
    (body + chrome).min(budget.max(chrome + FLOOR))
}

/// The body got less than its smallest height: draw it at that height and scroll.
pub fn squeezed(available: f32, min_body: f32) -> bool {
    available + 0.5 < min_body
}

/// Default and smallest body height of a resizable tab.
fn body_size(t: Tab) -> (f32, f32) {
    match t {
        Tab::Pads => (crate::pads_ui::height(), crate::pads_ui::MIN_HEIGHT),
        Tab::Channels => (crate::channels_ui::HEIGHT, crate::channels_ui::MIN_HEIGHT),
        Tab::Check => (crate::check_ui::HEIGHT, crate::check_ui::MIN_HEIGHT),
        Tab::Mixer => (crate::mixer_ui::HEIGHT, crate::mixer_ui::min_height()),
    }
}

/// The dock, as a bottom panel above the ones already shown (the piano).
pub fn dock_panel(ctx: &egui::Context, app: &mut App) {
    app.uist.dock_fix();
    let tabs = app.uist.dock_tabs();
    if tabs.is_empty() {
        return;
    }
    let chrome = chrome(ctx);
    let budget = ctx.available_rect().height() * MAX_SHARE;
    if !app.uist.dock_open {
        egui::TopBottomPanel::bottom("dock_closed").resizable(false).exact_height(closed_height(ctx)).show(ctx, |ui| {
            tab_row(ui, app, &tabs);
        });
        return;
    }
    let tab = app.uist.dock_tab;
    let (default_body, min_body) = body_size(tab);
    // in a short window the mixer opens at most 40 % of the area high, so
    // the roll keeps room (a short mixer turns compact; the top edge drags
    // it taller); a tall window gets the whole strips
    let area_h = ctx.available_rect().height();
    let default_body = if tab == Tab::Mixer && area_h < 560.0 { default_body.min(area_h * 0.4 - chrome).max(min_body) } else { default_body };
    let panel = egui::TopBottomPanel::bottom(egui::Id::new(("dock", tab.id())));
    let panel = if tab == Tab::Check {
        let body = app.uist.check_content_h.map(|h| h.clamp(crate::check_ui::MIN_HEIGHT, crate::check_ui::HEIGHT)).unwrap_or(crate::check_ui::HEIGHT);
        panel.resizable(false).exact_height(fit_outer(body, chrome, budget))
    } else {
        let (lo, hi) = outer_range(min_body, chrome, budget);
        panel.resizable(true).default_height((default_body + chrome).clamp(lo, hi)).height_range(lo..=hi)
    };
    if tab == Tab::Channels {
        app.poll_channels();
    }
    panel.show(ctx, |ui| {
        tab_row(ui, app, &tabs);
        let body = |ui: &mut egui::Ui, app: &mut App| match tab {
            // the pads scale to the height the panel gets
            Tab::Pads => crate::pads_ui::pads_panel(ui, app),
            Tab::Channels => crate::channels_ui::channels_panel(ui, app),
            Tab::Check => crate::check_ui::check_panel(ui, app),
            Tab::Mixer => crate::mixer_ui::mixer_panel(ui, app),
        };
        if tab != Tab::Check && squeezed(ui.available_height(), min_body) {
            // a small window: draw it at its smallest size and scroll
            egui::ScrollArea::vertical().id_salt(("dock_squeezed", tab.id())).auto_shrink([false, false]).show(ui, |ui| {
                let w = ui.available_width();
                ui.allocate_ui(Vec2::new(w, min_body), |ui| {
                    ui.set_min_height(min_body);
                    ui.set_max_height(min_body);
                    body(ui, app);
                });
            });
        } else {
            body(ui, app);
        }
    });
    // the channel levels move while anything sounds
    if tab == Tab::Channels && app.uist.dock_showing(Tab::Channels) && (app.handle.status.is_playing() || app.channels.iter().any(|v| v.note.is_some())) {
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }
    // the meters move while anything sounds or falls
    if tab == Tab::Mixer && app.uist.dock_showing(Tab::Mixer) && (app.handle.status.is_playing() || app.mixer.levels.iter().chain(app.mixer.out.iter()).any(|l| *l > 1e-4)) {
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
}

/// The tab row: chevron, the tabs, the header extras (the pads' target and
/// bank, the check verdict), `✕`. A click on the row's empty part collapses
/// or opens the dock; its click target is registered before the widgets on
/// it so they stay on top (egui gives a click to the last widget under the
/// pointer).
fn tab_row(ui: &mut egui::Ui, app: &mut App, tabs: &[Tab]) {
    let h = header_height();
    let touch = crate::platform::touch_first();
    let before = (app.uist.dock_tab, app.uist.dock_open, tabs.len());
    let (active, open) = (app.uist.dock_tab, app.uist.dock_open);
    let rect = Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), h));
    let row = ui.interact(rect, ui.id().with("dock_row"), Sense::click());
    ui.allocate_ui_with_layout(rect.size(), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_size(rect.size());
        ui.spacing_mut().button_padding.y = 1.0;
        let chevron = egui::Button::new(RichText::new(if open { "▾" } else { "▸" }).size(if touch { 16.0 } else { 13.0 })).frame(false).min_size(Vec2::new(if touch { h } else { 16.0 }, h));
        if ui.add(chevron).on_hover_text(if open { "Collapse the dock to its tab row" } else { "Open the dock" }).clicked() {
            app.uist.dock_open = !open;
        }
        for &t in tabs {
            let on = open && t == active;
            let b = egui::Button::selectable(on, RichText::new(t.title()).strong()).min_size(Vec2::new(if touch { 96.0 } else { 70.0 }, if touch { h - 4.0 } else { h - 2.0 }));
            let tip = if on { format!("{} (tap again to collapse the dock)", t.tip()) } else { t.tip().to_string() };
            if ui.add(b).on_hover_text(tip).clicked() {
                app.uist.dock_click(t);
            }
        }
        if active == Tab::Pads {
            ui.add_space(8.0);
            crate::pads_ui::target_menu(ui, app);
            if !open {
                // the open panel shows the bank buttons
                let bank = app.pads.current().name.clone();
                ui.add(egui::Label::new(RichText::new(format!("· {bank} bank")).color(TEXT_DIM)).selectable(false));
            }
        }
        if app.uist.show_check {
            let (text, color) = crate::check_ui::verdict(app.check_report());
            ui.add_space(8.0);
            ui.add(egui::Label::new(RichText::new(text).color(color)).selectable(false));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let x = egui::Button::new(RichText::new("✕").size(if touch { 15.0 } else { 11.0 }).color(TEXT_DIM)).frame(false).min_size(Vec2::new(h, h));
            let title = active.title();
            if ui.add(x).on_hover_text(format!("Hide {title} (View > {title} shows it again)")).clicked() {
                app.uist.dock_hide();
            }
        });
    });
    let tip = if open { "Collapse the dock to this row (drag its top edge to resize)".to_string() } else if touch { format!("Tap to open {}", active.title()) } else { format!("Open {}", active.title()) };
    if row.on_hover_text(tip).clicked() {
        app.uist.dock_open = !app.uist.dock_open;
    }
    if (app.uist.dock_tab, app.uist.dock_open, app.uist.dock_tabs().len()) != before {
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_gets_the_whole_budget_and_keeps_its_minimum_when_there_is_room() {
        // chrome 40, budget 400: drags between its min (100 + 40) and the budget
        assert_eq!(outer_range(100.0, 40.0, 400.0), (140.0, 400.0));
        assert_eq!(fit_outer(80.0, 40.0, 400.0), 120.0);
        assert!(!squeezed(100.0, 100.0));
    }

    #[test]
    fn a_small_window_squeezes_the_tab_which_then_scrolls() {
        // budget 100: the body gets 60 of its 100, so it scrolls
        let (lo, hi) = outer_range(100.0, 40.0, 100.0);
        assert_eq!((lo, hi), (100.0, 100.0));
        assert!(squeezed(hi - 40.0, 100.0));
        assert_eq!(fit_outer(80.0, 40.0, 100.0), 100.0);
        // never below the tab row and a sliver of body
        assert_eq!(outer_range(100.0, 40.0, 10.0), (40.0 + FLOOR, 40.0 + FLOOR));
        assert_eq!(fit_outer(80.0, 40.0, 10.0), 40.0 + FLOOR);
    }

    #[test]
    fn tab_ids_round_trip() {
        for t in Tab::ALL {
            assert_eq!(Tab::from_id(t.id()), Some(t));
        }
        assert_eq!(Tab::from_id("piano"), None);
    }
}
