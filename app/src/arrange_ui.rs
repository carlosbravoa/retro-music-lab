//! Arrangement strip: sections as blocks under the toolbar. Click selects a
//! section (sets the assist bar range and the loop), buttons edit structure,
//! the Vary menu applies one-click variations to the selected track.

use crate::App;
use egui::{Color32, RichText};
use engine::arrange::{self, Variation, VARIATIONS};
use score::{Section, Track};

#[derive(Default)]
pub struct ArrangeState {
    pub selected: Option<usize>,
    pub rename: String,
    pub new_name: String,
}

impl App {
    fn section_bars(&self) -> Option<(u32, u32)> {
        let i = self.arr.selected?;
        self.doc.song().sections.get(i).map(|s| (s.start_bar, s.end_bar))
    }

    pub fn select_section(&mut self, i: usize) {
        self.arr.selected = Some(i);
        if let Some(s) = self.doc.song().sections.get(i) {
            self.assist.bars = (s.start_bar, s.end_bar);
            self.arr.rename = s.name.clone();
            let lo = self.doc.song().tick_of_bar(s.start_bar);
            let hi = self.doc.song().tick_of_bar(s.end_bar + 1);
            self.loop_custom = Some((lo, hi));
            self.looping = true;
            self.apply_loop();
            if !self.handle.status.is_playing() {
                self.handle.send(engine::Command::Seek(lo));
            }
        }
    }

    pub fn apply_variation(&mut self, v: Variation, label: &str) {
        let Some(ti) = self.selected else {
            self.status_line = "Select a track to vary".into();
            return;
        };
        let bars = self.section_bars().unwrap_or(self.assist.bars);
        let key = self.key();
        self.doc.edit(format!("{label} (track {ti}, bars {}-{})", bars.0, bars.1), |s| arrange::vary(s, ti, bars, v, key.as_ref()));
        self.status_line = format!("{label} applied to track {ti}, bars {}-{}", bars.0, bars.1);
    }

    pub fn add_counter_line(&mut self) {
        let Some(ti) = self.selected else { return };
        let Some(key) = self.key().or_else(|| self.assist.harmony.as_ref().map(|h| h.key)) else {
            self.status_line = "Set or detect a key first".into();
            return;
        };
        let bars = self.section_bars().unwrap_or(self.assist.bars);
        let notes = arrange::counter_line(self.doc.song(), ti, bars, &key);
        let src = self.doc.song().tracks[ti].clone();
        let n = self.doc.song().tracks.len();
        self.doc.edit("add counter-line track", |s| {
            let mut t = Track::new(format!("{} counter", src.name), (n % 15) as u8 + if n % 15 >= 9 { 1 } else { 0 }, src.program);
            t.instrument = src.instrument;
            t.notes = notes;
            s.tracks.push(t);
        });
        self.selected = Some(n);
    }
}

pub fn arrangement_strip(ui: &mut egui::Ui, app: &mut App) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Sections").strong());
        let sections: Vec<Section> = app.doc.song().sections.clone();
        let mut click: Option<usize> = None;
        for (i, s) in sections.iter().enumerate() {
            let sel = app.arr.selected == Some(i);
            let rep = if s.repeat > 1 { format!(" x{}", s.repeat) } else { String::new() };
            let text = RichText::new(format!("{} [{}-{}]{}", s.name, s.start_bar, s.end_bar, rep)).color(if sel { Color32::WHITE } else { Color32::from_rgb(170, 200, 255) });
            if ui.selectable_label(sel, text).clicked() {
                click = Some(i);
            }
        }
        if let Some(i) = click {
            if app.arr.selected == Some(i) {
                app.arr.selected = None;
                app.loop_custom = None;
                app.apply_loop();
            } else {
                app.select_section(i);
            }
        }
        ui.separator();
        // add a section from the assist bar range
        ui.add(egui::TextEdit::singleline(&mut app.arr.new_name).desired_width(50.0).hint_text("name"));
        if ui.button("+ section").on_hover_text("Add a section covering the Assist bar range").clicked() {
            let (a, b) = app.assist.bars;
            let name = if app.arr.new_name.trim().is_empty() { format!("S{}", sections.len() + 1) } else { app.arr.new_name.trim().to_string() };
            app.doc.edit(format!("add section {name}"), |s| s.sections.push(Section { name, start_bar: a, end_bar: b.max(a), repeat: 1 }));
            app.arr.new_name.clear();
        }
        if let Some(i) = app.arr.selected.filter(|i| *i < sections.len()) {
            ui.separator();
            let r = ui.add(egui::TextEdit::singleline(&mut app.arr.rename).desired_width(60.0));
            if r.lost_focus() && app.arr.rename != sections[i].name {
                let n = app.arr.rename.clone();
                app.doc.edit("rename section", |s| s.sections[i].name = n);
            }
            if ui.button("<").on_hover_text("Move section earlier").clicked() && i > 0 {
                let mut order: Vec<usize> = (0..sections.len()).collect();
                order.swap(i, i - 1);
                app.doc.edit("move section", |s| arrange::reorder_sections(s, &order));
                app.select_section(i - 1);
            }
            if ui.button(">").on_hover_text("Move section later").clicked() && i + 1 < sections.len() {
                let mut order: Vec<usize> = (0..sections.len()).collect();
                order.swap(i, i + 1);
                app.doc.edit("move section", |s| arrange::reorder_sections(s, &order));
                app.select_section(i + 1);
            }
            if ui.button("Dup").on_hover_text("Duplicate the section right after itself").clicked() {
                let s = sections[i].clone();
                app.doc.edit("duplicate section", |song| {
                    arrange::duplicate_bars(song, (s.start_bar, s.end_bar), s.end_bar + 1);
                    let n = s.end_bar - s.start_bar + 1;
                    song.sections.push(Section { name: format!("{}'", s.name), start_bar: s.end_bar + 1, end_bar: s.end_bar + n, repeat: 1 });
                    song.sort_all();
                });
            }
            let mut rep = sections[i].repeat;
            if ui.add(egui::DragValue::new(&mut rep).range(1..=8).prefix("x")).changed() {
                app.doc.edit("set repeat", |s| s.sections[i].repeat = rep);
            }
            if ui.button("Unroll").on_hover_text("Turn repeat counts into real copies").clicked() {
                app.doc.edit("unroll repeats", arrange::unroll_repeats);
            }
            if ui.button("Delete bars").on_hover_text("Remove the section and its bars").clicked() {
                let s = sections[i].clone();
                app.doc.edit("delete section", |song| arrange::delete_bars(song, (s.start_bar, s.end_bar)));
                app.arr.selected = None;
                app.loop_custom = None;
                app.apply_loop();
            }
            if ui.button("x").on_hover_text("Forget the section marker (keeps the music)").clicked() {
                app.doc.edit("remove section marker", |s| {
                    s.sections.remove(i);
                });
                app.arr.selected = None;
            }
        }
        ui.separator();
        ui.menu_button("Vary", |ui| {
            ui.label(RichText::new("selected track, section or Assist bars").weak().small());
            for (label, v) in VARIATIONS {
                if ui.button(label).clicked() {
                    app.apply_variation(v, label);
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Counter-line -> new track").clicked() {
                app.add_counter_line();
                ui.close();
            }
        });
    });
}
