//! The on-screen pads panel (View > Pads): a bank selector, a 4x4 grid laid
//! out like the numeric keypad, and the sound menu of each pad (the tab row
//! and the resizable panel are the dock's, `dock.rs`). The mouse
//! plays a pad while pressed; fingers are handled by `App::finger` through
//! [`App::pad_hits`] so several pads can sound at once. Right-click a pad,
//! or turn on Edit (the touch answer) and tap it, to assign a sound.

use crate::pads::{self, PadSound};
use crate::theme::{self, ACCENT, TEXT_DIM};
use crate::{App, HeldKey};
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use engine::theory::Key;

/// Gap between pads, in points.
const GAP: f32 = 4.0;

/// Default pad height in points: finger-sized on touch screens.
fn default_pad_h() -> f32 {
    if crate::platform::touch_first() { 64.0 } else { 44.0 }
}

/// Default grid height: the 4x4 grid and a little margin. The panel is
/// resizable; `pads_panel` fits the pads to whatever height it gets.
pub fn height() -> f32 {
    default_pad_h() * 4.0 + GAP * 3.0 + 2.0
}

/// Smallest grid height the panel can be dragged to.
pub const MIN_HEIGHT: f32 = 32.0 * 4.0 + GAP * 3.0 + 2.0;

pub fn pads_panel(ui: &mut egui::Ui, app: &mut App) {
    let touch = crate::platform::touch_first();
    // the grid takes exactly the height the panel was given (its top edge
    // resizes it): 2 pt above, nothing below, so the panel keeps its size
    let grid_h = (ui.available_height() - 2.0).max(MIN_HEIGHT - 2.0);
    let pad_h = ((grid_h - 3.0 * GAP) / 4.0).clamp(32.0, 96.0);
    let cramped = grid_h < 180.0;
    let row_gap = if cramped { 2.0 } else { ui.spacing().item_spacing.y };
    app.sync_sample_pads();
    // bank buttons, then octave, repeat and edit
    let rows = (app.pads.banks.len() + 3) as f32;
    let btn_h = if touch { ((grid_h - (rows - 1.0) * row_gap) / rows).clamp(18.0, 30.0) } else { 0.0 };
    ui.add_space(2.0);
    ui.horizontal_top(|ui| {
        // left: bank selector, octave, edit (six rows, squeezed when the panel is low)
        ui.vertical(|ui| {
            ui.set_width(if touch { 104.0 } else { 92.0 });
            ui.spacing_mut().item_spacing.y = row_gap;
            for i in 0..app.pads.banks.len() {
                let name = app.pads.banks[i].name.clone();
                if ui.add(egui::Button::selectable(app.pads.bank == i, name).min_size(Vec2::new(ui.available_width(), btn_h))).on_hover_text("Pad bank (NumLock cycles)").clicked() {
                    app.pads.pick(i);
                }
            }
            if app.pads.bank != pads::DRUMS {
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new("−").min_size(Vec2::new(btn_h, btn_h))).on_hover_text("Octave down (PageDown)").clicked() {
                        app.shift_octave(-1);
                    }
                    ui.label(RichText::new(format!("oct {:+}", app.keymap.octave)).small().color(TEXT_DIM));
                    if ui.add(egui::Button::new("+").min_size(Vec2::new(btn_h, btn_h))).on_hover_text("Octave up (PageUp)").clicked() {
                        app.shift_octave(1);
                    }
                });
            }
            let rep_tip = if touch { "Held pads retrigger on every grid step, in time with the song" } else { "Held pads retrigger on every grid step, in time with the song (or hold Shift with a pad)" };
            if ui.add(egui::Button::selectable(app.uist.pads_repeat, "⟳ Repeat").min_size(Vec2::new(0.0, btn_h))).on_hover_text(rep_tip).clicked() {
                app.uist.pads_repeat = !app.uist.pads_repeat;
            }
            let edit_tip = if touch { "Tap a pad to choose its sound" } else { "Click a pad to choose its sound (or right-click it any time)" };
            if ui.add(egui::Button::selectable(app.uist.pads_edit, "✎ Edit").min_size(Vec2::new(0.0, btn_h))).on_hover_text(edit_tip).clicked() {
                app.uist.pads_edit = !app.uist.pads_edit;
            }
        });
        ui.add_space(6.0);

        // the grid
        let pad_w = ((ui.available_width() - 260.0 - 3.0 * GAP) / 4.0).clamp(64.0, if touch { 150.0 } else { 120.0 });
        let size = Vec2::new(pad_w * 4.0 + GAP * 3.0, pad_h * 4.0 + GAP * 3.0);
        let (grid, _) = ui.allocate_exact_size(size, Sense::hover());
        let key = app.key();
        let base = app.pad_base();
        let touching = app.last_touch.map(|t| t.elapsed() < std::time::Duration::from_millis(500)).unwrap_or(false);
        let primary_down = ui.input(|i| i.pointer.primary_down());
        // the pad whose sound menu to show: one just clicked, else one already open
        let mut clicked: Option<(usize, egui::Response)> = None;
        let mut open: Option<(usize, egui::Response)> = None;
        for i in 0..16 {
            let (row, col) = (i / 4, i % 4);
            let min = grid.min + Vec2::new(col as f32 * (pad_w + GAP), row as f32 * (pad_h + GAP));
            let r = Rect::from_min_size(min, Vec2::new(pad_w, pad_h));
            // only what shows: a squeezed panel scrolls, and a finger on a
            // pad scrolled out of view must not play it
            let shown = r.intersect(ui.clip_rect());
            if shown.is_positive() {
                app.pad_hits.push((i as u8, shown));
            }
            let resp = ui.interact(r, ui.id().with(("pad", i)), Sense::click_and_drag());
            // mouse: sound while pressed (a finger is played by App::finger; SDL also
            // reports it as a mouse press, skip that one)
            if !app.uist.pads_edit && !touching && primary_down && resp.is_pointer_button_down_on() && app.uist.pad_mouse.is_none() {
                app.uist.pad_mouse = Some(i);
                if pads::is_modifier(i) {
                    if i == pads::ACCENT_PAD {
                        app.pads.accent = !app.pads.accent;
                    } else {
                        app.pads.soft = !app.pads.soft;
                    }
                } else {
                    app.pad_down(i, HeldKey::Pad(i as u8));
                }
            }
            draw_pad(ui, app, i, r, key.as_ref(), base);
            // edit mode: a click opens the menu; otherwise a right-click (not a
            // long press on touch, where holding a pad is playing it)
            let menu_click = if app.uist.pads_edit { resp.clicked() } else { !touch && resp.secondary_clicked() };
            if !pads::is_modifier(i) && (app.uist.pads_edit || !touch) {
                if menu_click {
                    clicked = Some((i, resp));
                } else if egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp)) {
                    open = Some((i, resp));
                }
            }
        }
        if let Some(i) = app.uist.pad_mouse {
            if !primary_down {
                app.uist.pad_mouse = None;
                if !pads::is_modifier(i) {
                    app.pad_up(i, HeldKey::Pad(i as u8));
                }
            }
        }
        if let Some((i, resp)) = clicked.or(open) {
            let popup = if app.uist.pads_edit { egui::Popup::menu(&resp) } else { egui::Popup::context_menu(&resp) };
            popup.show(|ui| assign_menu(ui, app, i, key.as_ref(), base));
        }

        // right: how to play them (dropped when the panel is low)
        ui.add_space(8.0);
        if pad_h < 40.0 {
            return;
        }
        ui.vertical(|ui| {
            let bank = app.pads.current().name.clone();
            ui.label(RichText::new(format!("{bank} pads")).strong());
            let tip = if touch {
                "Tap the pads; several at once work. Accent and Soft latch.\n⟳ Repeat retriggers held pads on the grid.\n✎ Edit, then tap a pad to change its sound."
            } else {
                "The numeric keypad plays the pads.\nNumLock: next bank · Shift+pad repeats\nHold + accent (127), − soft (55)\nRight-click a pad to change its sound"
            };
            ui.label(RichText::new(tip).small().color(TEXT_DIM));
            if app.pads.bank != pads::DRUMS {
                let k = key.map(|k| k.name()).unwrap_or_else(|| "C major (no song key)".into());
                ui.label(RichText::new(format!("In {k}")).small().color(TEXT_DIM));
            }
        });
    });
}

fn draw_pad(ui: &egui::Ui, app: &App, i: usize, r: Rect, key: Option<&Key>, base: u8) {
    let p = ui.painter();
    let modifier = pads::is_modifier(i);
    let lit = app.pad_lit(i);
    let sound = app.pads.sound(i);
    // a pad that plays nothing on the track it would play on is drawn dim
    let target = app.pad_track(i);
    let perc = app.track_is_percussion(target);
    // lit in the colour of the track it plays on
    let color = theme::track_color(target);
    let silent = match sound {
        PadSound::Drum(_) => !perc,
        PadSound::Degree(_) | PadSound::Chord(_) => perc,
        PadSound::Note(_) => false,
        PadSound::Sample(id) => app.doc.song().tracks.iter().all(|t| t.instrument != Some(id)),
        PadSound::Empty => !modifier,
    };
    let fill = if lit && modifier {
        theme::faint(ACCENT, 110)
    } else if lit {
        color
    } else if modifier {
        theme::PANEL
    } else if silent {
        theme::BG
    } else {
        theme::PANEL_2
    };
    let rounding = CornerRadius::same(6);
    p.rect_filled(r, rounding, fill);
    let stroke = if modifier { Stroke::new(1.0_f32, theme::faint(ACCENT, if lit { 220 } else { 90 })) } else { Stroke::new(1.0_f32, theme::BORDER) };
    p.rect_stroke(r, rounding, stroke, egui::StrokeKind::Inside);
    let text_col = if lit && !modifier { Color32::BLACK } else if silent { Color32::from_gray(90) } else { theme::TEXT };
    p.text(r.min + Vec2::new(5.0, 3.0), Align2::LEFT_TOP, pads::PAD_KEYS[i], FontId::monospace(9.0), if lit && !modifier { Color32::from_gray(30) } else { TEXT_DIM });
    let (main, sub) = match sound {
        PadSound::Sample(id) => (app.doc.song().instrument(id).map(|s| s.name.clone()).unwrap_or_else(|| format!("sound {id}")), if silent { "no track".into() } else { "sample".into() }),
        _ => app.pads.label(i, key, base),
    };
    let big = r.height() > 50.0;
    let font = FontId::proportional(if big { 15.0 } else { 13.0 });
    // shrink long names (drums) to the pad width
    let galley = p.layout_no_wrap(main.clone(), font.clone(), text_col);
    let font = if galley.size().x > r.width() - 8.0 { FontId::proportional(if big { 12.0 } else { 11.0 }) } else { font };
    let centre = if sub.is_empty() { r.center() } else { r.center() - Vec2::new(0.0, 5.0) };
    p.text(centre, Align2::CENTER_CENTER, main, font, text_col);
    if !sub.is_empty() {
        p.text(Pos2::new(r.center().x, r.max.y - if big { 12.0 } else { 9.0 }), Align2::CENTER_CENTER, sub, FontId::proportional(9.0), if lit && !modifier { Color32::from_gray(40) } else { TEXT_DIM });
    }
}

/// The `plays:` menu on the pads header: Auto, or one track for every pad.
pub fn target_menu(ui: &mut egui::Ui, app: &mut App) {
    let song = app.doc.song();
    let current = match app.pads.target {
        pads::PadTarget::Auto => "Auto".to_string(),
        pads::PadTarget::Track(n) => song.tracks.get(n).map(|t| t.name.clone()).unwrap_or_else(|| "Auto".into()),
    };
    let names: Vec<String> = song.tracks.iter().map(|t| t.name.clone()).collect();
    let mut pick = None;
    ui.add(egui::Label::new(RichText::new("plays:").small().color(TEXT_DIM)).selectable(false));
    egui::ComboBox::from_id_salt("pads_target").selected_text(RichText::new(current).small()).width(110.0).show_ui(ui, |ui| {
        if ui.selectable_label(app.pads.target == pads::PadTarget::Auto, "Auto").on_hover_text(AUTO_TIP).clicked() {
            pick = Some(pads::PadTarget::Auto);
        }
        for (i, n) in names.iter().enumerate() {
            if ui.selectable_label(app.pads.target == pads::PadTarget::Track(i), n).clicked() {
                pick = Some(pads::PadTarget::Track(i));
            }
        }
    }).response.on_hover_text(AUTO_TIP);
    if let Some(t) = pick {
        app.pads.target = t;
    }
}

const AUTO_TIP: &str = "Which track the pads play on. Auto: drum pads play on the drum track and scale or chord pads on a melodic one (the selected track when it fits), so the pads and the keyboard can play different tracks at once";

/// Sound menu of pad `i`: a drum, a scale degree or chord (an octave below,
/// in, or above the tonic's), or nothing; and reset of the whole bank.
fn assign_menu(ui: &mut egui::Ui, app: &mut App, i: usize, key: Option<&Key>, base: u8) {
    let k = key.copied().unwrap_or(Key { tonic: 0, mode: engine::theory::Mode::Major });
    let tonic = base + k.tonic;
    let n = k.mode.intervals().len() as i32;
    let bank = app.pads.current().name.clone();
    ui.label(RichText::new(format!("Pad {} ({bank})", pads::PAD_KEYS[i])).small().weak());
    let mut pick: Option<PadSound> = None;
    ui.menu_button("Drum", |ui| {
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (d, name) in score::notes::DRUM_NAMES {
                if ui.button(format!("{d}  {name}")).clicked() {
                    pick = Some(PadSound::Drum(*d));
                }
            }
        });
    });
    const NUMERALS: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
    ui.menu_button("Scale note", |ui| {
        for (label, oct) in [("octave up", 1), ("", 0), ("octave down", -1)] {
            ui.horizontal(|ui| {
                for d in 0..n {
                    let deg = d + oct * n;
                    let text = format!("{}{}", NUMERALS.get(d as usize).copied().unwrap_or("?"), match oct { 1 => "↑", -1 => "↓", _ => "" });
                    if ui.button(text).on_hover_text(score::notes::note_name(k.step(tonic, deg))).clicked() {
                        pick = Some(PadSound::Degree(deg));
                    }
                }
                if !label.is_empty() {
                    ui.label(RichText::new(label).small().weak());
                }
            });
        }
    });
    ui.menu_button("Chord", |ui| {
        for (label, oct) in [("octave up", 1), ("", 0), ("octave down", -1)] {
            ui.horizontal(|ui| {
                for d in 0..n {
                    let deg = d + oct * n;
                    let root = k.step(tonic, deg);
                    let text = format!("{}{}", k.roman(root), match oct { 1 => "↑", -1 => "↓", _ => "" });
                    if ui.button(text).on_hover_text(score::notes::note_name(root)).clicked() {
                        pick = Some(PadSound::Chord(deg));
                    }
                }
                if !label.is_empty() {
                    ui.label(RichText::new(label).small().weak());
                }
            });
        }
    });
    ui.menu_button("Note…", |ui| {
        // a fixed pitch, whatever the key: octaves 7 down to 1
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for oct in (1..=7).rev() {
                ui.horizontal(|ui| {
                    for pc in 0..12u8 {
                        let p = (oct + 1) * 12 + pc;
                        let name = score::notes::note_name(p);
                        let b = egui::Button::new(RichText::new(&name).small()).min_size(Vec2::new(30.0, if crate::platform::touch_first() { 28.0 } else { 0.0 }));
                        if ui.add(b).clicked() {
                            pick = Some(PadSound::Note(p));
                        }
                    }
                });
            }
        });
    });
    let samples: Vec<(u32, String)> = crate::samples_ui::sample_instruments(app.doc.song()).iter().map(|s| (s.id, s.name.clone())).collect();
    ui.menu_button("Sample", |ui| {
        if samples.is_empty() {
            ui.label(RichText::new("No sample sounds yet: File > Import sample…").small().weak());
        }
        for (id, name) in &samples {
            if ui.button(name).clicked() {
                pick = Some(PadSound::Sample(*id));
            }
        }
    });
    if ui.button("Empty").clicked() {
        pick = Some(PadSound::Empty);
    }
    ui.separator();
    if ui.button(format!("Reset {bank} bank")).clicked() {
        app.pads.reset_bank();
        app.set_status(format!("Pads: {bank} bank back to its built-in layout"));
        ui.close();
    }
    if let Some(s) = pick {
        app.pads.assign(i, s);
        ui.close();
    }
}
