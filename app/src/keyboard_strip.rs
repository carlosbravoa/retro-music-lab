//! On-screen piano showing the PC key map, held keys and the scale.
//!
//! With `big_keys` (the default on touch screens) it shows two octaves of
//! finger-sized keys instead of four small ones, with an octave button at each
//! end; a two-finger sideways swipe on the keys scrolls octaves too (handled by
//! `finger_event` in the main loop through [`StripState`]).

use crate::theme::{self, ACCENT, TEXT_DIM};
use crate::App;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use egui_sdl2_gl::sdl2::keyboard::Scancode;
use std::collections::{HashMap, HashSet};

/// Width of the octave buttons at both ends of the big strip, in points.
const NAV_W: f32 = 48.0;

/// Where the strip was drawn this frame, and the fingers on it, for the touch
/// handling in the main loop.
pub struct StripState {
    /// The whole strip, octave buttons included.
    pub rect: Rect,
    /// Octave down / up buttons (empty rects when the strip is small).
    pub nav: [Rect; 2],
    /// Width of one octave of keys in points; a swipe of half that is one step.
    pub octave_w: f32,
    /// Fingers that landed on the keys: (x where it landed, x now).
    pub fingers: HashMap<i64, (f32, f32)>,
    /// Fingers that landed on an octave button (they never play).
    pub nav_fingers: HashSet<i64>,
    /// A two-finger swipe in progress.
    pub swipe: Option<Swipe>,
}

pub struct Swipe {
    pub ids: Vec<i64>,
    /// Mean finger x the last octave step was taken from.
    pub anchor: f32,
}

impl Default for StripState {
    fn default() -> Self {
        StripState { rect: Rect::NOTHING, nav: [Rect::NOTHING; 2], octave_w: 0.0, fingers: HashMap::new(), nav_fingers: HashSet::new(), swipe: None }
    }
}

const LOWER: [(Scancode, &str); 17] = [
    (Scancode::Z, "Z"), (Scancode::S, "S"), (Scancode::X, "X"), (Scancode::D, "D"), (Scancode::C, "C"), (Scancode::V, "V"), (Scancode::G, "G"), (Scancode::B, "B"), (Scancode::H, "H"), (Scancode::N, "N"), (Scancode::J, "J"), (Scancode::M, "M"), (Scancode::Comma, ","), (Scancode::L, "L"), (Scancode::Period, "."), (Scancode::Semicolon, ";"), (Scancode::Slash, "/"),
];
const UPPER: [(Scancode, &str); 20] = [
    (Scancode::Q, "Q"), (Scancode::Num2, "2"), (Scancode::W, "W"), (Scancode::Num3, "3"), (Scancode::E, "E"), (Scancode::R, "R"), (Scancode::Num5, "5"), (Scancode::T, "T"), (Scancode::Num6, "6"), (Scancode::Y, "Y"), (Scancode::Num7, "7"), (Scancode::U, "U"), (Scancode::I, "I"), (Scancode::Num9, "9"), (Scancode::O, "O"), (Scancode::Num0, "0"), (Scancode::P, "P"), (Scancode::LeftBracket, "["), (Scancode::Equals, "="), (Scancode::RightBracket, "]"),
];

fn is_black(p: u8) -> bool {
    matches!(p % 12, 1 | 3 | 6 | 8 | 10)
}

/// Short drum name that fits on a key.
fn drum_label(k: u8) -> Option<&'static str> {
    Some(match k {
        35 => "Kick2",
        36 => "Kick",
        37 => "Stick",
        38 => "Snare",
        39 => "Clap",
        40 => "Snr2",
        41 | 43 | 45 | 47 | 48 | 50 => "Tom",
        42 => "HH",
        44 => "HHp",
        46 => "OHH",
        49 => "Crash",
        51 => "Ride",
        56 => "Cowb",
        _ => return score::notes::drum_name(k),
    })
}

/// Strip height in points: taller on drum tracks to fit the drum names, and
/// finger-sized with big keys.
pub fn height(app: &App) -> f32 {
    match (app.uist.big_keys, app.selected_is_percussion()) {
        (true, true) => 140.0,
        (true, false) => 132.0,
        (false, true) => 72.0,
        (false, false) => 58.0,
    }
}

pub fn keyboard_strip(ui: &mut egui::Ui, app: &mut App) {
    // On a drum track the keys are drums: the Z row starts at the kick, each key
    // shows its drum, and keys the kit has no sound for are greyed out.
    let perc = app.selected_is_percussion();
    let big = app.uist.big_keys;
    let height = height(app);
    let black_h = if perc { 0.5 } else { 0.58 };
    let (resp, p) = ui.allocate_painter(Vec2::new(ui.available_width(), height), Sense::click_and_drag());
    let full = resp.rect;
    // keys area: between the octave buttons when they are shown
    let nav_w = if big { NAV_W } else { 0.0 };
    let r = Rect::from_min_max(Pos2::new(full.min.x + nav_w, full.min.y), Pos2::new(full.max.x - nav_w, full.max.y));
    let nav = [Rect::from_min_max(full.min, Pos2::new(r.min.x, full.max.y)), Rect::from_min_max(Pos2::new(r.max.x, full.min.y), full.max)];
    // Fingers are matched against these rects by the main loop (multi-touch
    // play); black keys go first so they win where they overlap the whites.
    app.key_hits.clear();
    p.rect_filled(full, CornerRadius::ZERO, theme::BG);
    let kit = perc
        .then(|| {
            let song = app.doc.song();
            let t = song.tracks.get(app.selected?)?;
            let inst = song.instrument_for_track(t)?;
            chips::presets::kit(inst.get("chip")?, inst.get("kit")?)
        })
        .flatten();
    let mapped = |k: u8| -> bool {
        if !perc {
            true
        } else if let Some(kit) = &kit {
            kit.sound(k).is_some()
        } else {
            score::notes::drum_name(k).is_some()
        }
    };
    let base = app.keymap.base(perc); // lowest note of the Z row
    // small: an octave below the Z row to two above (four octaves); big: the
    // Z and Q rows (two octaves) so a key is wide enough for a finger
    let lo = (if big { base } else { base - 12 }).clamp(0, 127) as u8;
    let hi = (if big { base + 24 } else { base + 36 }).clamp(0, 127) as u8;
    let whites: Vec<u8> = (lo..=hi).filter(|k| !is_black(*k)).collect();
    let ww = (r.width() / whites.len() as f32).max(8.0);
    app.strip.rect = full;
    app.strip.nav = if big { nav } else { [Rect::NOTHING; 2] };
    app.strip.octave_w = ww * 7.0;
    let key = app.key();
    let held: Vec<u8> = app.held.values().flatten().copied().collect();
    let bits = [app.handle.status.active_keys[0].load(std::sync::atomic::Ordering::Relaxed), app.handle.status.active_keys[1].load(std::sync::atomic::Ordering::Relaxed)];
    let playing = |k: u8| bits[(k / 64) as usize & 1] & (1u64 << (k % 64)) != 0;
    let labels: std::collections::HashMap<u8, &str> = LOWER.iter().enumerate().map(|(i, (_, l))| ((base + i as i32) as u8, *l)).chain(UPPER.iter().enumerate().map(|(i, (_, l))| ((base + 12 + i as i32) as u8, *l))).collect();
    let x_of = |k: u8| r.min.x + whites.iter().position(|w| *w >= k).unwrap_or(whites.len()) as f32 * ww;

    // white keys
    let mut white_hits: Vec<(u8, Rect)> = Vec::with_capacity(whites.len());
    for (i, k) in whites.iter().enumerate() {
        let x0 = r.min.x + i as f32 * ww;
        let rect = Rect::from_min_max(Pos2::new(x0 + 1.0, r.min.y + 2.0), Pos2::new(x0 + ww - 1.0, r.max.y - 2.0));
        white_hits.push((*k, Rect::from_min_max(Pos2::new(x0, r.min.y), Pos2::new(x0 + ww, r.max.y))));
        let in_scale = perc || key.map(|kk| kk.in_scale(*k)).unwrap_or(true);
        let fill = if held.contains(k) { ACCENT } else if playing(*k) { theme::faint(ACCENT, 150) } else if !mapped(*k) { Color32::from_gray(120) } else if in_scale { Color32::from_gray(225) } else { Color32::from_gray(150) };
        p.rect_filled(rect, CornerRadius::same(if big { 6 } else { 3 }), fill);
        if big {
            if !perc {
                let c = if k % 12 == 0 { Color32::from_gray(50) } else { Color32::from_gray(120) };
                p.text(Pos2::new(rect.center().x, rect.max.y - 14.0), Align2::CENTER_CENTER, score::notes::note_name(*k), FontId::proportional(12.0), c);
            }
        } else if let Some(l) = labels.get(k) {
            p.text(Pos2::new(rect.center().x, rect.max.y - 10.0), Align2::CENTER_CENTER, *l, FontId::monospace(10.0), Color32::from_gray(40));
        }
        if perc {
            if let Some(d) = drum_label(*k).filter(|_| mapped(*k)) {
                p.text(Pos2::new(rect.center().x, r.min.y + height * black_h + if big { 16.0 } else { 9.0 }), Align2::CENTER_CENTER, d, FontId::proportional(if big { 12.0 } else { 9.0 }), Color32::from_gray(60));
            }
        } else if k % 12 == 0 && !big {
            p.text(Pos2::new(rect.center().x, rect.min.y + 8.0), Align2::CENTER_CENTER, score::notes::note_name(*k), FontId::proportional(9.0), Color32::from_gray(90));
        }
    }
    // black keys
    for k in lo..=hi {
        if !is_black(k) {
            continue;
        }
        let x = x_of(k) - ww * 0.3;
        let rect = Rect::from_min_max(Pos2::new(x, r.min.y + 2.0), Pos2::new(x + ww * 0.6, r.min.y + height * black_h));
        app.key_hits.push((k, rect));
        let in_scale = perc || key.map(|kk| kk.in_scale(k)).unwrap_or(true);
        let fill = if held.contains(&k) { ACCENT } else if playing(k) { theme::faint(ACCENT, 170) } else if !mapped(k) { Color32::from_gray(60) } else if in_scale { Color32::from_gray(30) } else { Color32::from_gray(70) };
        p.rect_filled(rect, CornerRadius::same(if big { 5 } else { 2 }), fill);
        p.rect_stroke(rect, CornerRadius::same(if big { 5 } else { 2 }), Stroke::new(1.0_f32, Color32::from_gray(15)), egui::StrokeKind::Inside);
        if let Some(l) = labels.get(&k).filter(|_| !big) {
            p.text(Pos2::new(rect.center().x, rect.max.y - 7.0), Align2::CENTER_CENTER, *l, FontId::monospace(9.0), Color32::from_gray(200));
        }
        if perc {
            if let Some(d) = drum_label(k).filter(|_| mapped(k)) {
                p.text(Pos2::new(rect.center().x, rect.min.y + if big { 14.0 } else { 8.0 }), Align2::CENTER_CENTER, d, FontId::proportional(if big { 11.0 } else { 8.0 }), Color32::from_gray(210));
            }
        }
    }
    app.key_hits.extend(white_hits);

    // octave buttons (big strip): arrow plus the note the keys would start at
    if big {
        let can = [app.keymap.octave > -4, app.keymap.octave < 4];
        for (i, nr) in nav.iter().enumerate() {
            let inner = nr.shrink2(Vec2::new(5.0, 8.0));
            p.rect_filled(inner, CornerRadius::same(8), if can[i] { theme::PANEL_2 } else { theme::PANEL });
            let col = if can[i] { theme::TEXT } else { Color32::from_gray(80) };
            p.text(inner.center() - Vec2::new(0.0, 10.0), Align2::CENTER_CENTER, if i == 0 { "◀" } else { "▶" }, FontId::proportional(24.0), col);
            if can[i] {
                let target = (lo as i32 + if i == 0 { -12 } else { 12 }).clamp(0, 127) as u8;
                p.text(inner.center() + Vec2::new(0.0, 18.0), Align2::CENTER_CENTER, score::notes::note_name(target), FontId::proportional(12.0), TEXT_DIM);
            }
        }
    }
    // mouse play (a finger is handled by the main loop through key_hits, and
    // SDL also reports it as a mouse click: skip that one)
    let touching = app.last_touch.map(|t| t.elapsed() < std::time::Duration::from_millis(500)).unwrap_or(false);
    if (resp.clicked() || resp.drag_started()) && !touching {
        if let Some(pos) = resp.interact_pointer_pos() {
            if big && nav[0].contains(pos) {
                app.shift_octave(-1);
                return;
            }
            if big && nav[1].contains(pos) {
                app.shift_octave(1);
                return;
            }
            let mut hit: Option<u8> = None;
            for k in lo..=hi {
                if is_black(k) {
                    let x = x_of(k) - ww * 0.3;
                    if pos.x >= x && pos.x <= x + ww * 0.6 && pos.y <= r.min.y + height * black_h {
                        hit = Some(k);
                    }
                }
            }
            if hit.is_none() {
                let i = ((pos.x - r.min.x) / ww).floor() as usize;
                hit = whites.get(i).copied();
            }
            if let Some(k) = hit {
                let track = app.selected.unwrap_or(0) as u16;
                app.audition(track, k);
            }
        }
    }
    let _ = TEXT_DIM;
}
