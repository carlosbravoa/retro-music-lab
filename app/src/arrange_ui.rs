//! Arrangement strip: sections as blocks under the toolbar. Click selects a
//! section (sets the assist bar range and the loop), buttons edit structure,
//! the Vary menu applies one-click variations to the selected track.

use crate::App;
use egui::{Color32, RichText};
use engine::arrange::{self, Variation, VARIATIONS};
use engine::theory::{Key, Mode};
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

    /// Play section `si` `semis` semitones higher without changing its notes
    /// (`transpose=`); repeated changes within a second are one undo step.
    pub fn set_section_transpose(&mut self, si: usize, semis: i8) {
        if self.doc.song().sections.get(si).map(|s| s.transpose == semis).unwrap_or(true) {
            return;
        }
        self.doc.edit_coalesced("section transpose", |s| s.sections[si].transpose = semis.clamp(-48, 48));
    }

    /// Rewrite the melodic notes starting in section `si` with `f` (pitch
    /// in, pitch out) as one undo step; drum tracks are left alone.
    fn rewrite_section_pitches(&mut self, si: usize, label: String, f: impl Fn(u8) -> u8) -> usize {
        let song = self.doc.song();
        let Some(sec) = song.sections.get(si) else { return 0 };
        let (lo, hi) = (song.tick_of_bar(sec.start_bar), song.tick_of_bar(sec.end_bar + 1));
        let melodic: Vec<usize> = (0..song.tracks.len()).filter(|t| !song.track_is_drums(*t)).collect();
        let count = melodic.iter().map(|t| song.tracks[*t].notes.iter().filter(|n| n.start >= lo && n.start < hi).count()).sum();
        if count == 0 {
            self.set_status("No melodic notes in this section");
            return 0;
        }
        self.doc.edit(label, |s| {
            for t in melodic {
                for n in s.tracks[t].notes.iter_mut().filter(|n| n.start >= lo && n.start < hi) {
                    n.pitch = f(n.pitch);
                }
            }
        });
        count
    }

    /// Shift the melodic notes of section `si` by `semis` semitones (the notes change).
    pub fn transpose_section_notes(&mut self, si: usize, semis: i32) {
        let Some(name) = self.doc.song().sections.get(si).map(|s| s.name.clone()) else { return };
        let n = self.rewrite_section_pitches(si, format!("transpose {name} {semis:+}"), |p| (p as i32 + semis).clamp(0, 127) as u8);
        if n > 0 {
            self.set_status(format!("Section {name}: {n} notes moved {semis:+} semitones"));
        }
    }

    /// Move the melodic notes of section `si` from the song key to `to`,
    /// degree for degree (`Key::modulate`).
    /// The section is then in `to`: its `key=` is set when `to` differs
    /// from the song key (and removed when it is the song key).
    pub fn modulate_section(&mut self, si: usize, to: Key) {
        let Some(sec) = self.doc.song().sections.get(si).cloned() else { return };
        let name = sec.name.clone();
        let at = self.doc.song().tick_of_bar(sec.start_bar);
        let Some(from) = self.key_at(at).or_else(|| engine::assist::detect_key(self.doc.song()).map(|(k, _)| k)) else {
            self.set_status("Set the song key first (transport bar), so the notes can move degree for degree");
            return;
        };
        let n = self.rewrite_section_pitches(si, format!("modulate {name} to {}", to.name()), |p| from.modulate(p, &to));
        if n > 0 {
            let key = (Some(to) != self.key()).then(|| to.name());
            if sec.key != key {
                // the same undo step as the notes
                self.doc.edit_merge(&format!("modulate {name} to {}", to.name()), |s| s.sections[si].key = key.clone());
            }
            self.set_status(format!("Section {name}: {n} notes moved from {} to {}", from.name(), to.name()));
        }
    }

    pub fn apply_variation(&mut self, v: Variation, label: &str) {
        let Some(ti) = self.selected else {
            self.set_status("Select a track to vary");
            return;
        };
        let bars = self.section_bars().unwrap_or(self.assist.bars);
        // diatonic steps in the key of the range (its section's, else the song's)
        let key = self.key_at(self.doc.song().tick_of_bar(bars.0.max(1)));
        self.doc.edit(format!("{label} (track {ti}, bars {}-{})", bars.0, bars.1), |s| arrange::vary(s, ti, bars, v, key.as_ref()));
        self.set_status(format!("{label} applied to track {ti}, bars {}-{}", bars.0, bars.1));
    }

    pub fn add_counter_line(&mut self) {
        let Some(ti) = self.selected else { return };
        let bars = self.section_bars().unwrap_or(self.assist.bars);
        let Some(key) = self.key_at(self.doc.song().tick_of_bar(bars.0.max(1))).or_else(|| self.assist.harmony.as_ref().map(|h| h.key)) else {
            self.set_status("Set or detect a key first");
            return;
        };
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

/// Section `si`'s key menu: a playback transpose that leaves the notes
/// alone, and the destructive Modulate to key and ±1 / ±12 shifts.
fn section_key_menu(ui: &mut egui::Ui, app: &mut App, si: usize) {
    let Some(sec) = app.doc.song().sections.get(si).cloned() else { return };
    let h = if crate::platform::touch_first() { 30.0 } else { 0.0 };
    ui.label(RichText::new(format!("Section {} (bars {}-{}); drum tracks are never moved", sec.name, sec.start_bar, sec.end_bar)).small().weak());
    ui.label(RichText::new("Key of this section").strong()).on_hover_text("The key its written notes are in, for the checker, Snap key, the shading, the pads, chord mode and note names (before Play transposed)");
    let cur = sec.key.as_deref().and_then(Key::parse).or_else(|| if sec.key.is_none() { app.key() } else { None });
    if sec.key.is_none() {
        ui.label(RichText::new("same as the song").small().weak());
    }
    let mut typed = std::mem::take(&mut app.key_typed[1]);
    let pick = crate::key_ui::key_picker(ui, "sec_menu", cur, sec.key.is_some().then_some("Same as the song"), &mut typed);
    app.key_typed[1] = typed;
    if let Some(p) = pick {
        app.apply_key_pick(Some(si), p);
    }
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Play transposed");
        let mut t = sec.transpose;
        if ui.add(egui::Button::new("−").min_size(egui::Vec2::new(h, h))).clicked() {
            t = (t - 1).max(-48);
        }
        ui.add(egui::DragValue::new(&mut t).range(-24..=24).speed(0.1).custom_formatter(|v, _| format!("{:+}", v as i32)));
        if ui.add(egui::Button::new("+").min_size(egui::Vec2::new(h, h))).clicked() {
            t = (t + 1).min(48);
        }
        if t != sec.transpose {
            app.set_section_transpose(si, t);
        }
    })
    .response
    .on_hover_text("Semitones added at playback; the written notes stay as they are (the roll shows a badge in the bar header)");
    ui.separator();
    ui.label(RichText::new("Rewrite the notes").small().weak());
    let from_key = app.key_at(app.doc.song().tick_of_bar(sec.start_bar));
    let from = from_key.map(|k| k.name()).unwrap_or_else(|| "the song key".into());
    // major and minor, and the section's own scale when it is another
    let mut modes = vec![Mode::Major, Mode::Minor];
    if let Some(m) = from_key.map(|k| k.mode).filter(|m| !modes.contains(m)) {
        modes.insert(0, m);
    }
    ui.menu_button(format!("Modulate from {from} to…"), |ui| {
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for mode in modes {
                for tonic in 0..12u8 {
                    let k = Key { tonic, mode };
                    if ui.add(egui::Button::new(k.name()).min_size(egui::Vec2::new(0.0, h))).clicked() {
                        app.modulate_section(si, k);
                        ui.close();
                    }
                }
            }
        });
    });
    ui.horizontal(|ui| {
        for semis in [-12, -1, 1, 12] {
            if ui.add(egui::Button::new(format!("{semis:+}")).min_size(egui::Vec2::new(h.max(34.0), h))).on_hover_text(format!("Move the section's melodic notes {semis:+} semitones")).clicked() {
                app.transpose_section_notes(si, semis);
            }
        }
    });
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
            // a key of its own shows on the chip
            let key = s.key.as_ref().map(|k| format!(" · {k}")).unwrap_or_default();
            let text = RichText::new(format!("{} [{}-{}]{}{}", s.name, s.start_bar, s.end_bar, rep, key)).color(if sel { Color32::WHITE } else { Color32::from_rgb(170, 200, 255) });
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
            let tr = sections[i].transpose;
            ui.menu_button(if tr != 0 { format!("Key {tr:+}…") } else { "Key…".to_string() }, |ui| section_key_menu(ui, app, i)).response.on_hover_text("The section's own key, play it transposed, or rewrite its notes in another key");
            let swaps = sections[i].instruments.len();
            ui.menu_button(if swaps > 0 { format!("Sounds ({swaps})…") } else { "Sounds…".to_string() }, |ui| section_sounds_menu(ui, app, i)).response.on_hover_text("Give tracks another sound inside this section");
            let mut rep = sections[i].repeat;
            if ui.add(egui::DragValue::new(&mut rep).range(1..=8).prefix("x")).on_hover_text("Play the section this many times; the roll shows the later passes as ghosted copies (edit the first)").changed() {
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
