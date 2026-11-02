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
                self.seek_reveal(lo);
            }
        }
    }

    /// Swap track `ti`'s sound inside section `si` (`None`: the track's own
    /// sound again), as one undo step.
    pub fn set_section_sound(&mut self, si: usize, ti: usize, inst: Option<u32>) {
        let song = self.doc.song();
        let (Some(sec), Some(tr)) = (song.sections.get(si), song.tracks.get(ti)) else { return };
        let what = match inst.and_then(|id| song.instrument(id)) {
            Some(i) => format!("section {}: {} plays {}", sec.name, tr.name, i.name),
            None => format!("section {}: {} plays its own sound", sec.name, tr.name),
        };
        self.doc.edit(what.clone(), |s| {
            let pairs = &mut s.sections[si].instruments;
            pairs.retain(|(t, _)| *t as usize != ti);
            if let Some(id) = inst {
                pairs.push((ti as u32, id));
                pairs.sort();
            }
        });
        self.set_status(what);
    }

    pub fn apply_variation(&mut self, v: Variation, label: &str) {
        let Some(ti) = self.selected else {
            self.set_status("Select a track to vary");
            return;
        };
        let bars = self.section_bars().unwrap_or(self.assist.bars);
        let key = self.key();
        self.doc.edit(format!("{label} (track {ti}, bars {}-{})", bars.0, bars.1), |s| arrange::vary(s, ti, bars, v, key.as_ref()));
        self.set_status(format!("{label} applied to track {ti}, bars {}-{}", bars.0, bars.1));
    }

    pub fn add_counter_line(&mut self) {
        let Some(ti) = self.selected else { return };
        let Some(key) = self.key().or_else(|| self.assist.harmony.as_ref().map(|h| h.key)) else {
            self.set_status("Set or detect a key first");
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

/// One row per track: its sound inside section `si`, "(track default)" or
/// any of the song's sounds.
fn section_sounds_menu(ui: &mut egui::Ui, app: &mut App, si: usize) {
    let song = app.doc.song();
    let Some(sec) = song.sections.get(si) else { return };
    ui.label(RichText::new(format!("Sounds in section {} (bars {}-{})", sec.name, sec.start_bar, sec.end_bar)).small().weak());
    let insts: Vec<(u32, String)> = song.instruments.iter().map(|i| (i.id, i.name.clone())).collect();
    let rows: Vec<(usize, String, Option<u32>, String)> = song
        .tracks
        .iter()
        .enumerate()
        .map(|(ti, t)| {
            let own = song.instrument_for_track(t).map(|i| i.name.clone()).unwrap_or_else(|| if t.is_percussion() { "GM drums".into() } else { format!("GM {}", score::notes::gm_name(t.program)) });
            (ti, t.name.clone(), sec.instruments.iter().find(|(x, _)| *x as usize == ti).map(|(_, i)| *i), own)
        })
        .collect();
    let mut pick: Option<(usize, Option<u32>)> = None;
    egui::Grid::new(("sec_sounds", si)).num_columns(2).show(ui, |ui| {
        for (ti, name, cur, own) in &rows {
            ui.label(name);
            let shown = cur.and_then(|id| insts.iter().find(|(i, _)| *i == id)).map(|(_, n)| n.clone()).unwrap_or_else(|| format!("(track default: {own})"));
            egui::ComboBox::from_id_salt(("sec_sound", si, *ti)).selected_text(shown).width(180.0).show_ui(ui, |ui| {
                if ui.selectable_label(cur.is_none(), format!("(track default: {own})")).clicked() {
                    pick = Some((*ti, None));
                }
                for (id, n) in &insts {
                    if ui.selectable_label(*cur == Some(*id), n).clicked() {
                        pick = Some((*ti, Some(*id)));
                    }
                }
            });
            ui.end_row();
        }
    });
    if let Some((ti, inst)) = pick {
        app.set_section_sound(si, ti, inst);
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
            app.doc.edit(format!("add section {name}"), |s| s.sections.push(Section { name, start_bar: a, end_bar: b.max(a), repeat: 1, ..Default::default() }));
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
                    song.sections.push(Section { name: format!("{}'", s.name), start_bar: s.end_bar + 1, end_bar: s.end_bar + n, repeat: 1, ..s.clone() });
                    song.sort_all();
                });
            }
            let swaps = sections[i].instruments.len();
            ui.menu_button(if swaps > 0 { format!("Sounds ({swaps})…") } else { "Sounds…".to_string() }, |ui| section_sounds_menu(ui, app, i)).response.on_hover_text("Give tracks another sound inside this section");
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
