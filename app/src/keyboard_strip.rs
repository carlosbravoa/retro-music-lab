//! On-screen piano showing the PC key map, held keys and the scale.
//!
//! The keys scroll: [`StripState::scroll`] is the leftmost visible white key
//! (fractional while two fingers pan). With `big_keys` (the default on touch
//! screens) two octaves of finger-sized keys are shown with an octave button
//! at each end; otherwise four octaves with the PC key letters. Touch handling
//! (play, pan, buttons) is in `App::finger` in the main loop.

use crate::theme::{self, ACCENT, TEXT_DIM};
use crate::App;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use egui_sdl2_gl::sdl2::keyboard::Scancode;
use std::collections::{HashMap, HashSet};

/// Width of the octave buttons at both ends of the big strip, in points.
const NAV_W: f32 = 48.0;
/// White keys across the strip: two octaves with big keys, four otherwise.
const VISIBLE_BIG: f32 = 15.0;
const VISIBLE_SMALL: f32 = 29.0;
/// White keys in the MIDI range (C-1 .. G9).
pub const WHITES: f32 = 75.0;

/// Width of the wheels (mod slider and bend ribbon) left of the keys.
pub const WHEELS_W: f32 = 180.0;
const MOD_W: f32 = 44.0;

/// The on-screen pitch bend ribbon and mod wheel (View > Wheels): their
/// values, where they were drawn, and the fingers or mouse on them. The
/// ribbon springs back to the centre when let go; the mod wheel stays.
pub struct Wheels {
    /// -1..1 of the bend range.
    pub bend: f32,
    /// 0..1.
    pub modulation: f32,
    /// Channel pressure from a MIDI controller, 0..1: the mod depth sent is
    /// the larger of this and the wheel.
    pub pressure: f32,
    /// Bend ribbon and mod slider as drawn this frame (empty when hidden).
    pub hits: [Rect; 2],
    /// Fingers on a wheel -> which (0 bend, 1 mod).
    pub fingers: HashMap<i64, usize>,
    /// The mouse is dragging this wheel.
    pub mouse: Option<usize>,
}

impl Default for Wheels {
    fn default() -> Self {
        Wheels { bend: 0.0, modulation: 0.0, pressure: 0.0, hits: [Rect::NOTHING; 2], fingers: HashMap::new(), mouse: None }
    }
}

impl Wheels {
    /// The value wheel `which` takes at `pos` (bend -1..1 across the ribbon,
    /// mod 0..1 from the bottom up).
    pub fn value_at(&self, which: usize, pos: Pos2) -> f32 {
        let r = self.hits[which];
        if which == 0 {
            ((pos.x - r.center().x) / (r.width() / 2.0 - 6.0).max(1.0)).clamp(-1.0, 1.0)
        } else {
            ((r.max.y - 6.0 - pos.y) / (r.height() - 12.0).max(1.0)).clamp(0.0, 1.0)
        }
    }
}

/// Where the strip was drawn this frame, its scroll position and the fingers
/// on it, for the touch handling in the main loop.
pub struct StripState {
    /// The whole strip, octave buttons included.
    pub rect: Rect,
    /// Octave down / up buttons (empty rects when the strip is small).
    pub nav: [Rect; 2],
    /// Leftmost visible white key (0 = C-1); None until first drawn, and
    /// reset when the track switches between drums and melodic.
    pub scroll: Option<f32>,
    /// White keys that fit across the strip, as last drawn.
    pub visible: f32,
    /// Width of one white key in points, as last drawn.
    pub key_w: f32,
    /// Whether the strip was last drawn for a drum track.
    pub perc_last: Option<bool>,
    /// Fingers that landed on the keys: (x where it landed, x now).
    pub fingers: HashMap<i64, (f32, f32)>,
    /// Fingers that landed on an octave button (they never play).
    pub nav_fingers: HashSet<i64>,
    /// A two-finger pan in progress.
    pub swipe: Option<Swipe>,
}

pub struct Swipe {
    pub ids: Vec<i64>,
    /// Mean finger x when the pan started, and the scroll at that moment.
    pub anchor: f32,
    pub scroll0: f32,
}

impl Default for StripState {
    fn default() -> Self {
        StripState { rect: Rect::NOTHING, nav: [Rect::NOTHING; 2], scroll: None, visible: VISIBLE_SMALL, key_w: 40.0, perc_last: None, fingers: HashMap::new(), nav_fingers: HashSet::new(), swipe: None }
    }
}

impl StripState {
    pub fn max_scroll(&self) -> f32 {
        (WHITES - self.visible).max(0.0)
    }

    /// Set the scroll position, kept inside the keyboard.
    pub fn set_scroll(&mut self, v: f32) {
        self.scroll = Some(v.clamp(0.0, self.max_scroll()));
    }

    /// Scroll by `whites` white keys (7 = one octave).
    pub fn pan(&mut self, whites: f32) {
        if let Some(s) = self.scroll {
            self.set_scroll(s + whites);
        }
    }

    /// Settle on a whole white key (after a pan).
    pub fn snap(&mut self) {
        if let Some(s) = self.scroll {
            self.set_scroll(s.round());
        }
    }
}

/// Index of the white key at pitch `p`, or of the next one up for a black key.
pub fn white_index(p: u8) -> i32 {
    const UP: [i32; 12] = [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6];
    (p as i32 / 12) * 7 + UP[p as usize % 12]
}

/// Pitch of white key `i` (0 = C-1).
pub fn white_pitch(i: i32) -> u8 {
    const P: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
    ((i.div_euclid(7)) * 12 + P[i.rem_euclid(7) as usize]).clamp(0, 127) as u8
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
    let mut full = resp.rect;
    p.rect_filled(full, CornerRadius::ZERO, theme::BG);
    if app.uist.show_wheels && full.width() > WHEELS_W * 3.0 {
        let w = Rect::from_min_max(full.min, Pos2::new(full.min.x + WHEELS_W, full.max.y));
        full.min.x = w.max.x;
        draw_wheels(&p, w, app);
        wheels_mouse(&resp, app);
    } else {
        app.wheels.hits = [Rect::NOTHING; 2];
    }
    // keys area: between the octave buttons when they are shown
    let nav_w = if big { NAV_W } else { 0.0 };
    let r = Rect::from_min_max(Pos2::new(full.min.x + nav_w, full.min.y), Pos2::new(full.max.x - nav_w, full.max.y));
    let nav = [Rect::from_min_max(full.min, Pos2::new(r.min.x, full.max.y)), Rect::from_min_max(Pos2::new(r.max.x, full.min.y), full.max)];
    // Fingers are matched against these rects by the main loop (multi-touch
    // play); black keys go first so they win where they overlap the whites.
    app.key_hits.clear();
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
    // scroll: the Z row at the left with big keys, an octave below it otherwise;
    // re-centred when the track switches between drums and melodic
    let visible = if big { VISIBLE_BIG } else { VISIBLE_SMALL };
    app.strip.visible = visible;
    if app.strip.perc_last != Some(perc) {
        app.strip.perc_last = Some(perc);
        app.strip.scroll = None;
    }
    if app.strip.scroll.is_none() {
        app.strip.set_scroll(white_index((if big { base } else { base - 12 }).clamp(0, 127) as u8) as f32);
    }
    let scroll = app.strip.scroll.unwrap_or(0.0);
    let ww = r.width() / visible;
    app.strip.rect = full;
    app.strip.nav = if big { nav } else { [Rect::NOTHING; 2] };
    app.strip.key_w = ww;
    let first = scroll.floor() as i32;
    let last = (first + visible as i32 + 1).min(WHITES as i32 - 1);
    let lo = white_pitch(first);
    let hi = white_pitch(last);
    let key = app.key_here();
    let held: Vec<u8> = app.held.values().flatten().copied().collect();
    let bits = [app.handle.status.active_keys[0].load(std::sync::atomic::Ordering::Relaxed), app.handle.status.active_keys[1].load(std::sync::atomic::Ordering::Relaxed)];
    let playing = |k: u8| bits[(k / 64) as usize & 1] & (1u64 << (k % 64)) != 0;
    let labels: std::collections::HashMap<u8, &str> = LOWER.iter().enumerate().map(|(i, (_, l))| ((base + i as i32) as u8, *l)).chain(UPPER.iter().enumerate().map(|(i, (_, l))| ((base + 12 + i as i32) as u8, *l))).collect();
    // x of white key index i (fractional scroll pans the keys under the fingers)
    let wx = |i: i32| r.min.x + (i as f32 - scroll) * ww;

    // white keys
    let mut white_hits: Vec<(u8, Rect)> = Vec::new();
    for i in first..=last {
        let k = white_pitch(i);
        let x0 = wx(i);
        let cell = Rect::from_min_max(Pos2::new(x0, r.min.y), Pos2::new(x0 + ww, r.max.y)).intersect(r);
        if cell.width() <= 0.0 {
            continue;
        }
        let rect = Rect::from_min_max(Pos2::new(x0 + 1.0, r.min.y + 2.0), Pos2::new(x0 + ww - 1.0, r.max.y - 2.0)).intersect(r);
        white_hits.push((k, cell));
        let in_scale = perc || key.map(|kk| kk.in_scale(k)).unwrap_or(true);
        let fill = if held.contains(&k) { ACCENT } else if playing(k) { theme::faint(ACCENT, 150) } else if !mapped(k) { Color32::from_gray(120) } else if in_scale { Color32::from_gray(225) } else { Color32::from_gray(150) };
        p.rect_filled(rect, CornerRadius::same(if big { 6 } else { 3 }), fill);
        let cx = x0 + ww / 2.0;
        if big {
            if !perc {
                let c = if k.is_multiple_of(12) { Color32::from_gray(50) } else { Color32::from_gray(120) };
                p.text(Pos2::new(cx, rect.max.y - 14.0), Align2::CENTER_CENTER, score::notes::spell(k, app.doc.song().key.as_deref()), FontId::proportional(12.0), c);
            }
        } else if let Some(l) = labels.get(&k) {
            p.text(Pos2::new(cx, rect.max.y - 10.0), Align2::CENTER_CENTER, *l, FontId::monospace(10.0), Color32::from_gray(40));
        }
        if perc {
            if let Some(d) = drum_label(k).filter(|_| mapped(k)) {
                p.text(Pos2::new(cx, r.min.y + height * black_h + if big { 16.0 } else { 9.0 }), Align2::CENTER_CENTER, d, FontId::proportional(if big { 12.0 } else { 9.0 }), Color32::from_gray(60));
            }
        } else if k.is_multiple_of(12) && !big {
            p.text(Pos2::new(cx, rect.min.y + 8.0), Align2::CENTER_CENTER, score::notes::spell(k, app.doc.song().key.as_deref()), FontId::proportional(9.0), Color32::from_gray(90));
        }
    }
    // black keys
    for k in lo..=hi {
        if !is_black(k) {
            continue;
        }
        let x = wx(white_index(k)) - ww * 0.3;
        let rect = Rect::from_min_max(Pos2::new(x, r.min.y + 2.0), Pos2::new(x + ww * 0.6, r.min.y + height * black_h));
        if rect.max.x <= r.min.x || rect.min.x >= r.max.x {
            continue;
        }
        app.key_hits.push((k, rect.intersect(r)));
        let in_scale = perc || key.map(|kk| kk.in_scale(k)).unwrap_or(true);
        let fill = if held.contains(&k) { ACCENT } else if playing(k) { theme::faint(ACCENT, 170) } else if !mapped(k) { Color32::from_gray(60) } else if in_scale { Color32::from_gray(30) } else { Color32::from_gray(70) };
        let rect = rect.intersect(r);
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
        let can = [scroll > 0.5, scroll < app.strip.max_scroll() - 0.5];
        for (i, nr) in nav.iter().enumerate() {
            let inner = nr.shrink2(Vec2::new(5.0, 8.0));
            p.rect_filled(inner, CornerRadius::same(8), if can[i] { theme::PANEL_2 } else { theme::PANEL });
            let col = if can[i] { theme::TEXT } else { Color32::from_gray(80) };
            p.text(inner.center() - Vec2::new(0.0, 10.0), Align2::CENTER_CENTER, if i == 0 { "◀" } else { "▶" }, FontId::proportional(24.0), col);
            if can[i] {
                let target = (scroll + if i == 0 { -7.0 } else { 7.0 }).round().clamp(0.0, app.strip.max_scroll()) as i32;
                p.text(inner.center() + Vec2::new(0.0, 18.0), Align2::CENTER_CENTER, score::notes::spell(white_pitch(target), app.doc.song().key.as_deref()), FontId::proportional(12.0), TEXT_DIM);
            }
        }
    }

    // mouse play (a finger is handled by the main loop through key_hits, and
    // SDL also reports it as a mouse click: skip that one)
    let touching = app.last_touch.map(|t| t.elapsed() < std::time::Duration::from_millis(500)).unwrap_or(false);
    if (resp.clicked() || resp.drag_started()) && !touching && app.wheels.mouse.is_none() {
        if let Some(pos) = resp.interact_pointer_pos().filter(|p| full.contains(*p)) {
            if big && nav[0].contains(pos) {
                app.strip.pan(-7.0);
                return;
            }
            if big && nav[1].contains(pos) {
                app.strip.pan(7.0);
                return;
            }
            if let Some(k) = app.key_hits.iter().find(|(_, kr)| kr.contains(pos)).map(|(k, _)| *k) {
                let track = app.selected.unwrap_or(0) as u16;
                app.audition(track, k);
            }
        }
    }
}

/// The mod slider (left) and the bend ribbon in `r`.
fn draw_wheels(p: &egui::Painter, r: Rect, app: &mut App) {
    let m = Rect::from_min_max(r.min + Vec2::new(4.0, 6.0), Pos2::new(r.min.x + MOD_W, r.max.y - 6.0));
    let b = Rect::from_min_max(Pos2::new(m.max.x + 6.0, r.min.y + 6.0), r.max - Vec2::new(6.0, 6.0));
    app.wheels.hits = [b, m];
    let label = |pos: Pos2, t: &str| p.text(pos, Align2::CENTER_TOP, t, FontId::proportional(11.0), TEXT_DIM);
    // mod: a level filling from the bottom
    p.rect_filled(m, CornerRadius::same(6), theme::PANEL);
    let lvl = app.wheels.modulation.max(app.wheels.pressure);
    if lvl > 0.0 {
        let top = m.max.y - (m.height() - 4.0) * lvl - 2.0;
        p.rect_filled(Rect::from_min_max(Pos2::new(m.min.x + 3.0, top), m.max - Vec2::new(3.0, 2.0)), CornerRadius::same(4), theme::faint(ACCENT, 200));
    }
    label(Pos2::new(m.center().x, m.min.y + 4.0), "Mod");
    // bend: a ribbon with a centre line and a thumb that springs back
    p.rect_filled(b, CornerRadius::same(6), theme::PANEL);
    p.line_segment([Pos2::new(b.center().x, b.min.y + 20.0), Pos2::new(b.center().x, b.max.y - 4.0)], Stroke::new(1.0_f32, Color32::from_gray(90)));
    let x = b.center().x + app.wheels.bend * (b.width() / 2.0 - 6.0);
    let thumb = Rect::from_center_size(Pos2::new(x, b.center().y + 8.0), Vec2::new(12.0, (b.height() - 32.0).max(8.0)));
    p.rect_filled(thumb, CornerRadius::same(4), if app.wheels.bend != 0.0 { ACCENT } else { Color32::from_gray(150) });
    label(Pos2::new(b.center().x, b.min.y + 4.0), "Bend");
}

/// Mouse on the wheels (fingers go through `App::finger`).
fn wheels_mouse(resp: &egui::Response, app: &mut App) {
    let touching = app.last_touch.map(|t| t.elapsed() < std::time::Duration::from_millis(500)).unwrap_or(false);
    if touching {
        return;
    }
    let Some(pos) = resp.interact_pointer_pos() else {
        if app.wheels.mouse.take() == Some(0) {
            app.set_bend(0.0);
        }
        return;
    };
    if resp.drag_started() || resp.clicked() || (resp.is_pointer_button_down_on() && app.wheels.mouse.is_none()) {
        app.wheels.mouse = app.wheels.hits.iter().position(|h| h.contains(pos));
    }
    if let Some(w) = app.wheels.mouse {
        let v = app.wheels.value_at(w, pos);
        if w == 0 {
            app.set_bend(v);
        } else {
            app.set_mod(v);
        }
        if !resp.is_pointer_button_down_on() || resp.drag_stopped() || resp.clicked() {
            app.wheels.mouse = None;
            if w == 0 {
                app.set_bend(0.0);
            }
        }
    }
}
