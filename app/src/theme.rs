//! Look and feel: fonts loaded from the system (Ubuntu / DejaVu / Noto with
//! fallbacks), a dark theme with one accent, and the shared colour vocabulary.

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Visuals};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(22, 23, 28);
pub const PANEL: Color32 = Color32::from_rgb(30, 32, 38);
pub const PANEL_2: Color32 = Color32::from_rgb(38, 40, 48);
pub const BORDER: Color32 = Color32::from_rgb(52, 55, 66);
pub const TEXT: Color32 = Color32::from_rgb(222, 224, 230);
pub const TEXT_DIM: Color32 = Color32::from_rgb(140, 144, 156);
pub const ACCENT: Color32 = Color32::from_rgb(255, 170, 60);
pub const ACCENT_2: Color32 = Color32::from_rgb(90, 170, 255);
pub const REC: Color32 = Color32::from_rgb(255, 80, 80);
pub const OK: Color32 = Color32::from_rgb(110, 210, 130);
pub const WARN: Color32 = Color32::from_rgb(255, 120, 80);

/// Track colours, by track index.
pub const TRACK_COLORS: [Color32; 8] = [
    Color32::from_rgb(90, 170, 255),
    Color32::from_rgb(255, 150, 70),
    Color32::from_rgb(120, 220, 120),
    Color32::from_rgb(230, 110, 230),
    Color32::from_rgb(255, 220, 80),
    Color32::from_rgb(90, 220, 220),
    Color32::from_rgb(255, 120, 140),
    Color32::from_rgb(180, 160, 255),
];

pub fn track_color(i: usize) -> Color32 {
    TRACK_COLORS[i % TRACK_COLORS.len()]
}

pub fn faint(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

/// Read the first readable file, also looking under `$SNAP` when packaged and
/// in `$CHIPSMITH_FONTS` (the Android host unpacks bundled fonts there).
fn first_existing(paths: &[&str]) -> Option<Vec<u8>> {
    let snap = std::env::var("SNAP").ok();
    let bundled = std::env::var("CHIPSMITH_FONTS").ok();
    paths.iter().find_map(|p| {
        if let Some(d) = &bundled {
            if let Some(name) = std::path::Path::new(p).file_name() {
                if let Ok(b) = std::fs::read(std::path::Path::new(d).join(name)) {
                    return Some(b);
                }
            }
        }
        if let Some(s) = &snap {
            if let Ok(b) = std::fs::read(format!("{s}{p}")) {
                return Some(b);
            }
        }
        std::fs::read(p).ok()
    })
}

pub fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let sans = first_existing(&[
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    ]);
    let mono = first_existing(&[
        "/usr/share/fonts/truetype/ubuntu/UbuntuMono-R.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
    ]);
    // DejaVu has the transport and arrow glyphs (▶ ■ ● ⏮ ▾ ✕)
    let symbols = first_existing(&["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"]);
    if let Some(b) = sans {
        fonts.font_data.insert("sans".into(), Arc::new(FontData::from_owned(b)));
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "sans".into());
    }
    if let Some(b) = mono {
        fonts.font_data.insert("mono".into(), Arc::new(FontData::from_owned(b)));
        fonts.families.get_mut(&FontFamily::Monospace).unwrap().insert(0, "mono".into());
    }
    if let Some(b) = symbols {
        fonts.font_data.insert("symbols".into(), Arc::new(FontData::from_owned(b)));
        for fam in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.get_mut(&fam).unwrap().push("symbols".into());
        }
    }
    fonts
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    let mut v = Visuals::dark();
    v.override_text_color = Some(TEXT);
    v.panel_fill = PANEL;
    v.window_fill = PANEL_2;
    v.extreme_bg_color = BG;
    v.faint_bg_color = PANEL_2;
    v.code_bg_color = BG;
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.selection.bg_fill = faint(ACCENT, 90);
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    v.hyperlink_color = ACCENT_2;
    v.widgets.noninteractive.bg_fill = PANEL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_DIM);
    v.widgets.inactive.bg_fill = PANEL_2;
    v.widgets.inactive.weak_bg_fill = PANEL_2;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.inactive.corner_radius = CornerRadius::same(5);
    v.widgets.hovered.bg_fill = Color32::from_rgb(52, 56, 68);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(52, 56, 68);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, faint(ACCENT, 160));
    v.widgets.hovered.corner_radius = CornerRadius::same(5);
    v.widgets.active.bg_fill = faint(ACCENT, 120);
    v.widgets.active.weak_bg_fill = faint(ACCENT, 120);
    v.widgets.active.corner_radius = CornerRadius::same(5);
    v.widgets.open.bg_fill = PANEL_2;
    v.widgets.open.weak_bg_fill = PANEL_2;
    v.slider_trailing_fill = true;
    ctx.set_visuals(v);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.slider_width = 140.0;
    style.spacing.interact_size.y = 22.0;
    if crate::platform::touch_first() {
        // finger-sized controls: taller rows, wider scrollbars, no hover-only cues
        style.spacing.interact_size.y = 30.0;
        style.spacing.button_padding = egui::vec2(10.0, 7.0);
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.slider_width = 170.0;
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        style.spacing.scroll.bar_width = 12.0;
        style.spacing.scroll.handle_min_length = 36.0;
        style.spacing.combo_height = 320.0;
        style.spacing.menu_width = 220.0;
        style.interaction.resize_grab_radius_side = 12.0;
    }
    use egui::{FontId, TextStyle};
    style.text_styles.insert(TextStyle::Heading, FontId::proportional(16.0));
    style.text_styles.insert(TextStyle::Body, FontId::proportional(13.5));
    style.text_styles.insert(TextStyle::Button, FontId::proportional(13.5));
    style.text_styles.insert(TextStyle::Small, FontId::proportional(11.0));
    style.text_styles.insert(TextStyle::Monospace, FontId::monospace(13.0));
    ctx.set_style(style);
}

/// A section title inside a panel.
pub fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(title.to_uppercase()).small().color(TEXT_DIM).strong());
}

/// Compute the UI scale: Wayland/macOS style (drawable > window) or DPI. On
/// Android one point is one dp (densityDpi / 160): a 10" 2560x1600 tablet then
/// gets the desktop's 1280x800-point layout. View > UI scale adjusts it.
pub fn detect_scale(window: &sdl2::video::Window) -> f32 {
    if crate::platform::ANDROID {
        if let Ok((ddpi, _, _)) = window.subsystem().display_dpi(0) {
            if ddpi > 60.0 {
                return (ddpi / 160.0 * 4.0).round() / 4.0;
            }
        }
        return 2.0;
    }
    let (w, _) = window.size();
    let (dw, _) = window.drawable_size();
    let ratio = if w > 0 { dw as f32 / w as f32 } else { 1.0 };
    if ratio > 1.05 {
        return ratio;
    }
    if let Ok((dpi, _, _)) = window.subsystem().display_dpi(0) {
        if dpi > 120.0 {
            return (dpi / 96.0 * 4.0).round() / 4.0;
        }
    }
    1.0
}
