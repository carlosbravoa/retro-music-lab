//! On-screen piano showing the PC key map, held keys and the scale.

use crate::theme::{self, ACCENT, TEXT_DIM};
use crate::App;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use egui_sdl2_gl::sdl2::keyboard::Scancode;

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

/// Strip height in points: taller on drum tracks to fit the drum names.
pub fn height(app: &App) -> f32 {
    if app.selected_is_percussion() { 72.0 } else { 58.0 }
}

pub fn keyboard_strip(ui: &mut egui::Ui, app: &mut App) {
    // On a drum track the keys are drums: the Z row starts at the kick, each key
    // shows its drum, and keys the kit has no sound for are greyed out.
    let perc = app.selected_is_percussion();
    let height = height(app);
    let black_h = if perc { 0.5 } else { 0.58 };
    let (resp, p) = ui.allocate_painter(Vec2::new(ui.available_width(), height), Sense::click_and_drag());
    let r = resp.rect;
    // Fingers are matched against these rects by the main loop (multi-touch
    // play); black keys go first so they win where they overlap the whites.
    app.key_hits.clear();
    p.rect_filled(r, CornerRadius::ZERO, theme::BG);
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
    let lo = (base - 12).max(0) as u8;
    let hi = (base + 36).min(127) as u8;
    let whites: Vec<u8> = (lo..=hi).filter(|k| !is_black(*k)).collect();
    let ww = (r.width() / whites.len() as f32).max(8.0);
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
        p.rect_filled(rect, CornerRadius::same(3), fill);
        if let Some(l) = labels.get(k) {
            p.text(Pos2::new(rect.center().x, rect.max.y - 10.0), Align2::CENTER_CENTER, *l, FontId::monospace(10.0), Color32::from_gray(40));
        }
        if perc {
            if let Some(d) = drum_label(*k).filter(|_| mapped(*k)) {
                p.text(Pos2::new(rect.center().x, r.min.y + height * black_h + 9.0), Align2::CENTER_CENTER, d, FontId::proportional(9.0), Color32::from_gray(60));
            }
        } else if k % 12 == 0 {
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
        p.rect_filled(rect, CornerRadius::same(2), fill);
        p.rect_stroke(rect, CornerRadius::same(2), Stroke::new(1.0_f32, Color32::from_gray(15)), egui::StrokeKind::Inside);
        if let Some(l) = labels.get(&k) {
            p.text(Pos2::new(rect.center().x, rect.max.y - 7.0), Align2::CENTER_CENTER, *l, FontId::monospace(9.0), Color32::from_gray(200));
        }
        if perc {
            if let Some(d) = drum_label(k).filter(|_| mapped(k)) {
                p.text(Pos2::new(rect.center().x, rect.min.y + 8.0), Align2::CENTER_CENTER, d, FontId::proportional(8.0), Color32::from_gray(210));
            }
        }
    }
    app.key_hits.extend(white_hits);
    // mouse play (a finger is handled by the main loop through key_hits, and
    // SDL also reports it as a mouse click: skip that one)
    let touching = app.last_touch.map(|t| t.elapsed() < std::time::Duration::from_millis(500)).unwrap_or(false);
    if (resp.clicked() || resp.drag_started()) && !touching {
        if let Some(pos) = resp.interact_pointer_pos() {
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
