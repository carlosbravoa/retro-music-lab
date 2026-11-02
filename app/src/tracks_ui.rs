//! Track list: colour, name (click to rename), instrument, M/S, volume.

use crate::theme::{self, track_color, TEXT_DIM};
use crate::App;
use egui::{Color32, CornerRadius, RichText, Sense, Stroke, Vec2};

#[derive(Default)]
pub struct TracksState {
    pub renaming: Option<usize>,
    pub rename_buf: String,
    /// Scroll the selected track into view on the next frame (set by Add track).
    pub scroll_to_selected: bool,
}

pub fn track_list(ui: &mut egui::Ui, app: &mut App) {
    let n = app.doc.song().tracks.len();
    let mut select: Option<usize> = None;
    let mut toggle_mute: Option<usize> = None;
    let mut toggle_solo: Option<usize> = None;
    let mut set_vol: Option<(usize, f32)> = None;
    let mut set_pan: Option<(usize, f32)> = None;
    let mut rename_commit: Option<(usize, String)> = None;
    let mut remove: Option<usize> = None;
    let mut move_track: Option<(usize, i32)> = None;
    let mut sound_pick: Option<(usize, Option<u32>)> = None;
    let mut open_sound: Option<usize> = None;

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for i in 0..n {
            let song = app.doc.song();
            let tr = &song.tracks[i];
            let selected = app.selected == Some(i);
            let muted = matches!(score::attr(&tr.attrs, "mute"), Some("1"));
            let solo = matches!(score::attr(&tr.attrs, "solo"), Some("1"));
            let vol = engine::track_gain(tr) * 100.0;
            let pan = engine::track_pan(tr) * 100.0;
            let pannable = song.instrument_for_track(tr).map(|i| i.chip().is_none()).unwrap_or(true);
            let inst = match song.instrument_for_track(tr) {
                Some(ins) => format!("{} · {}", ins.name, ins.chip().map(chips::presets::chip_display_name).unwrap_or(if ins.get("midi").is_some() { "MIDI out" } else { "SoundFont" })),
                None if tr.is_percussion() => "GM drums".to_string(),
                None => format!("GM · {}", score::notes::gm_name(tr.program)),
            };
            let name = tr.name.clone();
            let notes = tr.notes.len();
            let color = track_color(i);

            let frame = egui::Frame::new().fill(if selected { theme::faint(color, 28) } else { Color32::TRANSPARENT }).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(6, 4));
            // The row's own click target (select, context menu) is registered
            // before its content, so the buttons and the sound menu inside stay
            // on top of it; egui gives a click to the last widget under the
            // pointer, which with a target added after the content was the row.
            let row_id = ui.id().with(("track_row", i));
            ui.interact(egui::Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), 0.0)), row_id, Sense::click());
            let resp = frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    // colour swatch
                    let (r, p) = ui.allocate_painter(Vec2::new(6.0, 34.0), Sense::hover());
                    p.rect_filled(r.rect, CornerRadius::same(3), color);
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            if app.tracks_ui.renaming == Some(i) {
                                let r = ui.add(egui::TextEdit::singleline(&mut app.tracks_ui.rename_buf).desired_width(110.0));
                                if r.lost_focus() {
                                    rename_commit = Some((i, app.tracks_ui.rename_buf.clone()));
                                }
                                r.request_focus();
                            } else {
                                let lbl = ui.add(egui::Label::new(RichText::new(&name).strong().color(if muted { TEXT_DIM } else { theme::TEXT })).sense(Sense::click()));
                                if lbl.double_clicked() {
                                    app.tracks_ui.renaming = Some(i);
                                    app.tracks_ui.rename_buf = name.clone();
                                } else if lbl.clicked() {
                                    select = Some(i);
                                }
                                lbl.on_hover_text("Double-click to rename");
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let s = ui.add(egui::Button::new(RichText::new("S").small().color(if solo { Color32::BLACK } else { TEXT_DIM })).fill(if solo { theme::ACCENT } else { theme::PANEL_2 }).min_size(Vec2::new(20.0, 18.0)));
                                if s.on_hover_text("Solo").clicked() {
                                    toggle_solo = Some(i);
                                }
                                let m = ui.add(egui::Button::new(RichText::new("M").small().color(if muted { Color32::BLACK } else { TEXT_DIM })).fill(if muted { theme::WARN } else { theme::PANEL_2 }).min_size(Vec2::new(20.0, 18.0)));
                                if m.on_hover_text("Mute").clicked() {
                                    toggle_mute = Some(i);
                                }
                            });
                        });
                        ui.horizontal(|ui| {
                            // the sound line is a menu: another sound of the song, or the Sound tab
                            let r = ui.add(egui::Button::new(RichText::new(format!("{inst} · {notes} ▾")).small().color(TEXT_DIM)).frame(false)).on_hover_text("Change this track's sound");
                            egui::Popup::menu(&r).show(|ui| {
                                ui.label(RichText::new("Sound of this track").small().weak());
                                let song = app.doc.song();
                                let current = song.tracks[i].instrument;
                                for ins in &song.instruments {
                                    let text = format!("{}  ·  {}", ins.name, ins.chip().map(chips::presets::chip_display_name).unwrap_or(if ins.get("midi").is_some() { "MIDI out" } else { "SoundFont" }));
                                    if ui.selectable_label(current == Some(ins.id), text).clicked() {
                                        sound_pick = Some((i, Some(ins.id)));
                                        ui.close();
                                    }
                                }
                                if ui.selectable_label(current.is_none(), "General MIDI (track program)").clicked() {
                                    sound_pick = Some((i, None));
                                    ui.close();
                                }
                                ui.separator();
                                if ui.button("New sound, or edit this one…").on_hover_text("Opens the Sound tab for this track").clicked() {
                                    open_sound = Some(i);
                                    ui.close();
                                }
                            });
                        });
                        ui.horizontal(|ui| {
                            let mut v = vol;
                            ui.spacing_mut().slider_width = if pannable { 90.0 } else { 150.0 };
                            let slider = ui.add(egui::Slider::new(&mut v, 0.0..=150.0).show_value(false).trailing_fill(true));
                            if slider.changed() {
                                set_vol = Some((i, v));
                            }
                            slider.on_hover_text(format!("Volume {vol:.0} %"));
                            if pannable {
                                let mut p = pan;
                                ui.spacing_mut().slider_width = 50.0;
                                let ps = ui.add(egui::Slider::new(&mut p, -100.0..=100.0).show_value(false));
                                if ps.changed() {
                                    set_pan = Some((i, p));
                                }
                                ps.on_hover_text(format!("Pan {pan:+.0} (GM / MIDI tracks)"));
                            }
                        });
                    });
                });
            });
            if selected && app.tracks_ui.scroll_to_selected {
                app.tracks_ui.scroll_to_selected = false;
                resp.response.scroll_to_me(Some(egui::Align::Center));
            }
            let r = ui.interact(resp.response.rect, row_id, Sense::click());
            if r.clicked() && app.tracks_ui.renaming != Some(i) {
                select = Some(i);
            }
            r.context_menu(|ui| {
                if ui.button("Rename").clicked() {
                    app.tracks_ui.renaming = Some(i);
                    app.tracks_ui.rename_buf = name.clone();
                    ui.close();
                }
                if ui.button("Change sound…").clicked() {
                    open_sound = Some(i);
                    ui.close();
                }
                ui.menu_button("Echo…", |ui| crate::song_build::echo_controls(ui, app, i));
                if score::expand::Echo::of(&app.doc.song().tracks[i]).is_some() && ui.button("Freeze echo to notes").clicked() {
                    app.freeze_echo(i);
                    ui.close();
                }
                if ui.button("Move up").clicked() {
                    move_track = Some((i, -1));
                    ui.close();
                }
                if ui.button("Move down").clicked() {
                    move_track = Some((i, 1));
                    ui.close();
                }
                ui.separator();
                if ui.button(RichText::new("Delete track").color(theme::REC)).clicked() {
                    remove = Some(i);
                    ui.close();
                }
            });
            if selected {
                let rect = resp.response.rect;
                ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0_f32, theme::faint(color, 120)), egui::StrokeKind::Inside);
            }
        }
        ui.add_space(4.0);
        if ui.button("+ Add track").clicked() {
            app.add_track();
        }
    });

    if let Some((i, p)) = sound_pick {
        app.doc.edit("set track sound", |s| s.tracks[i].instrument = p);
        select = Some(i);
    }
    if let Some(i) = open_sound {
        select = Some(i);
        app.uist.tab = Some(crate::ui::RightTab::Sound);
    }
    if let Some(i) = select {
        app.selected = Some(i);
        app.grid.col = i;
        app.roll.selection.clear();
    }
    if let Some((i, name)) = rename_commit {
        app.tracks_ui.renaming = None;
        let name = name.trim().to_string();
        if !name.is_empty() && name != app.doc.song().tracks[i].name {
            app.doc.edit("rename track", |s| s.tracks[i].name = name);
        }
    }
    if let Some(i) = toggle_mute {
        let on = !matches!(score::attr(&app.doc.song().tracks[i].attrs, "mute"), Some("1"));
        app.doc.edit(if on { "mute" } else { "unmute" }, |s| {
            if on {
                score::set_attr(&mut s.tracks[i].attrs, "mute", "1");
            } else {
                s.tracks[i].attrs.retain(|(k, _)| k != "mute");
            }
        });
        app.sync_mutes();
    }
    if let Some(i) = toggle_solo {
        let on = !matches!(score::attr(&app.doc.song().tracks[i].attrs, "solo"), Some("1"));
        app.doc.edit(if on { "solo" } else { "unsolo" }, |s| {
            if on {
                score::set_attr(&mut s.tracks[i].attrs, "solo", "1");
            } else {
                s.tracks[i].attrs.retain(|(k, _)| k != "solo");
            }
        });
        app.sync_mutes();
    }
    if let Some((i, v)) = set_vol {
        app.doc.edit_coalesced("track volume", |s| {
            if (v - 100.0).abs() < 0.5 {
                s.tracks[i].attrs.retain(|(k, _)| k != "vol");
            } else {
                score::set_attr(&mut s.tracks[i].attrs, "vol", format!("{v:.0}"));
            }
        });
    }
    if let Some((i, v)) = set_pan {
        app.doc.edit_coalesced("track pan", |s| {
            if v.abs() < 1.0 {
                s.tracks[i].attrs.retain(|(k, _)| k != "pan");
            } else {
                score::set_attr(&mut s.tracks[i].attrs, "pan", format!("{v:.0}"));
            }
        });
    }
    if let Some((i, d)) = move_track {
        let j = i as i32 + d;
        if j >= 0 && (j as usize) < n {
            let j = j as usize;
            app.doc.edit("move track", |s| s.tracks.swap(i, j));
            app.selected = Some(j);
        }
    }
    if let Some(i) = remove {
        app.doc.edit("delete track", |s| {
            s.tracks.remove(i);
        });
        app.selected = if app.doc.song().tracks.is_empty() { None } else { Some(i.min(app.doc.song().tracks.len() - 1)) };
    }
}
