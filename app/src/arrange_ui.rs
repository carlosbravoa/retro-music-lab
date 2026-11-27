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
    /// The play order entry last picked in the Order row (Play again adds after it).
    pub entry: Option<usize>,
    pub rename: String,
    pub new_name: String,
}

impl App {
    /// Play section `si` again: a new play order entry after entry `after`
    /// (or at the end). The first one creates the order from the sections
    /// as they stand, so what plays only changes by the new entry.
    pub fn play_again(&mut self, si: usize, after: Option<usize>) {
        let Some(name) = self.doc.song().sections.get(si).map(|s| s.name.clone()) else { return };
        let mut said = Vec::new();
        let mut at = 0;
        self.doc.edit(format!("play {name} again"), |s| {
            if s.play.is_empty() {
                said = arrange::order_from_sections(s);
            }
            // the section's name may have changed (a duplicate renamed)
            let name = s.sections.get(si).map(|x| x.name.clone()).unwrap_or_default();
            at = after.map(|a| (a + 1).min(s.play.len())).unwrap_or(s.play.len());
            s.play.insert(at, score::PlayEntry::new(name));
        });
        self.arr.entry = Some(at);
        self.apply_loop();
        let extra = if said.is_empty() { String::new() } else { format!(" (the order starts from the sections: {})", said.join(", ")) };
        self.set_status(format!("{name} plays again as entry {} of the order{extra}", at + 1));
    }

    /// "+ section": a section named by the name box (else S1, S2...)
    /// covering the Assist tab's bar range.
    pub fn add_section_from_bars(&mut self) {
        let (a, b) = self.assist.bars;
        let n = self.doc.song().sections.len();
        let name = if self.arr.new_name.trim().is_empty() { format!("S{}", n + 1) } else { self.arr.new_name.trim().to_string() };
        self.doc.edit(format!("add section {name}"), |s| s.sections.push(Section { name, start_bar: a, end_bar: b.max(a), repeat: 1, ..Default::default() }));
        self.arr.new_name.clear();
    }

    /// Change play order entry `i` with `f`, as one undo step (`label`).
    pub fn edit_entry(&mut self, label: &str, f: impl FnOnce(&mut Vec<score::PlayEntry>)) {
        self.doc.edit(label, |s| f(&mut s.play));
        if self.arr.entry.is_some_and(|e| e >= self.doc.song().play.len()) {
            self.arr.entry = None;
        }
        self.apply_loop();
    }

    /// Use the written order: the PLAY line goes, the song plays bar 1 to the end.
    pub fn use_written_order(&mut self) {
        self.doc.edit("use the written order", |s| s.play.clear());
        self.arr.entry = None;
        self.apply_loop();
        self.set_status("The song plays in the written order again (bar 1 to the end)");
    }

    /// Move the playhead to the start of play order entry `i`.
    pub fn seek_entry(&mut self, i: usize) {
        let map = self.repeats();
        if let Some(seg) = map.segments().iter().find(|s| s.played && s.entry == Some(i)) {
            self.handle.send(engine::Command::Seek(seg.at));
            // the roll's axis is played time: show this pass, not the first
            self.roll.scroll_x = (seg.at as f32 - score::PPQ as f32).max(0.0);
            self.roll.follow = true;
        }
    }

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
    sections_row(ui, app);
    if !app.doc.song().sections.is_empty() || !app.doc.song().play.is_empty() {
        order_row(ui, app);
    }
}

/// A change to the play order's entries, with its undo label.
type EntryEdit = Box<dyn FnOnce(&mut Vec<score::PlayEntry>)>;

/// The Order row: one chip per play order entry in play order, each with
/// its menu (transpose, times, move, remove), dragged to reorder on the
/// desktop; or the note that the song plays as written.
fn order_row(ui: &mut egui::Ui, app: &mut App) {
    let h = if crate::platform::touch_first() { 28.0 } else { 0.0 };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Order").strong()).on_hover_text("The order the sections play in (## PLAY). Select a section and Play again to add it; each entry's menu transposes, repeats, moves or removes it");
        let song = app.doc.song();
        let play = song.play.clone();
        if play.is_empty() {
            ui.label(RichText::new("as written: bar 1 to the end").weak());
            return;
        }
        let known: Vec<bool> = play.iter().map(|e| song.sections.iter().any(|s| s.name == e.name)).collect();
        let mut action: Option<(String, EntryEdit)> = None;
        let mut picked: Option<usize> = None;
        let mut seek: Option<usize> = None;
        let n = play.len();
        for (i, e) in play.iter().enumerate() {
            let sel = app.arr.entry == Some(i);
            let text = score::write::play_entry_text(e);
            let rich = if known[i] { RichText::new(text) } else { RichText::new(format!("{text} ?")).color(Color32::from_rgb(255, 120, 80)) };
            let resp = ui.add(egui::Button::selectable(sel, rich).min_size(egui::Vec2::new(0.0, h)).sense(egui::Sense::click_and_drag()));
            let resp = if known[i] { resp } else { resp.on_hover_text(format!("No section is called {}: this entry is skipped", e.name)) };
            // drag a chip onto another to move it there (desktop)
            if resp.drag_started() {
                resp.dnd_set_drag_payload(i);
            }
            if let Some(from) = resp.dnd_release_payload::<usize>() {
                let (from, to) = (*from, i);
                if from != to {
                    action = Some((format!("move entry {} to {}", from + 1, to + 1), Box::new(move |p: &mut Vec<score::PlayEntry>| {
                        let x = p.remove(from);
                        p.insert(to.min(p.len()), x);
                    })));
                }
            }
            if resp.clicked() {
                picked = Some(i);
            }
            egui::Popup::menu(&resp).show(|ui| {
                ui.label(RichText::new(format!("Entry {} of {n}: {}", i + 1, e.name)).small().weak());
                ui.horizontal(|ui| {
                    ui.label("Transpose");
                    for d in [-12, -1, 1, 12] {
                        if ui.add(egui::Button::new(format!("{d:+}")).min_size(egui::Vec2::new(h.max(30.0), h))).clicked() {
                            let t = (e.transpose as i32 + d).clamp(-48, 48) as i8;
                            action = Some((format!("entry {} transpose {t:+}", i + 1), Box::new(move |p: &mut Vec<score::PlayEntry>| p[i].transpose = t)));
                        }
                    }
                    let mut t = e.transpose as i32;
                    if ui.add(egui::DragValue::new(&mut t).range(-48..=48).speed(0.1).custom_formatter(|v, _| format!("{:+}", v as i32))).changed() {
                        action = Some((format!("entry {} transpose {t:+}", i + 1), Box::new(move |p: &mut Vec<score::PlayEntry>| p[i].transpose = t as i8)));
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Times");
                    if ui.add(egui::Button::new("−").min_size(egui::Vec2::new(h.max(30.0), h))).clicked() && e.times > 1 {
                        let t = e.times - 1;
                        action = Some((format!("entry {} x{t}", i + 1), Box::new(move |p: &mut Vec<score::PlayEntry>| p[i].times = t)));
                    }
                    ui.label(format!("x{}", e.times));
                    if ui.add(egui::Button::new("+").min_size(egui::Vec2::new(h.max(30.0), h))).clicked() && e.times < score::PlayEntry::MAX_TIMES {
                        let t = e.times + 1;
                        action = Some((format!("entry {} x{t}", i + 1), Box::new(move |p: &mut Vec<score::PlayEntry>| p[i].times = t)));
                    }
                });
                ui.horizontal(|ui| {
                    if ui.add_enabled(i > 0, egui::Button::new("◂ Move left").min_size(egui::Vec2::new(0.0, h))).clicked() {
                        action = Some((format!("move entry {} left", i + 1), Box::new(move |p: &mut Vec<score::PlayEntry>| p.swap(i, i - 1))));
                    }
                    if ui.add_enabled(i + 1 < n, egui::Button::new("Move right ▸").min_size(egui::Vec2::new(0.0, h))).clicked() {
                        action = Some((format!("move entry {} right", i + 1), Box::new(move |p: &mut Vec<score::PlayEntry>| p.swap(i, i + 1))));
                    }
                });
                if known[i] && ui.add(egui::Button::new("Play from here").min_size(egui::Vec2::new(0.0, h))).clicked() {
                    seek = Some(i);
                    ui.close();
                }
                if ui.add(egui::Button::new("Remove").min_size(egui::Vec2::new(0.0, h))).clicked() {
                    action = Some((format!("remove entry {}", i + 1), Box::new(move |p: &mut Vec<score::PlayEntry>| {
                        p.remove(i);
                    })));
                    ui.close();
                }
            });
        }
        ui.separator();
        if ui.add(egui::Button::new("Use the written order").min_size(egui::Vec2::new(0.0, h))).on_hover_text("Remove the play order: the song plays bar 1 to the end again (the sections and notes stay)").clicked() {
            app.use_written_order();
        }
        if let Some(i) = picked {
            app.arr.entry = Some(i);
        }
        if let Some((label, f)) = action {
            app.edit_entry(&label, f);
        }
        if let Some(i) = seek {
            app.seek_entry(i);
        }
    });
}

fn sections_row(ui: &mut egui::Ui, app: &mut App) {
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
            app.add_section_from_bars();
        }
        if let Some(i) = app.arr.selected.filter(|i| *i < sections.len()) {
            ui.separator();
            let r = ui.add(egui::TextEdit::singleline(&mut app.arr.rename).desired_width(60.0));
            if r.lost_focus() && app.arr.rename != sections[i].name {
                let n = app.arr.rename.clone();
                // the play order follows the new name
                app.doc.edit("rename section", |s| arrange::rename_section(s, i, &n));
            }
            ui.label(RichText::new("bars").small().weak()).on_hover_text("< > move the section's written bars (the notes move); the Order row below changes only what plays when");
            if ui.button("<").on_hover_text("Move the section's bars earlier in the written song (the notes move)").clicked() && i > 0 {
                let mut order: Vec<usize> = (0..sections.len()).collect();
                order.swap(i, i - 1);
                app.doc.edit("move section", |s| arrange::reorder_sections(s, &order));
                app.select_section(i - 1);
            }
            if ui.button(">").on_hover_text("Move the section's bars later in the written song (the notes move)").clicked() && i + 1 < sections.len() {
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
            let after = app.arr.entry.filter(|e| *e < app.doc.song().play.len());
            let again_tip = match after {
                Some(e) => format!("Play this section again after entry {} of the order (the Order row below); the notes stay where they are written", e + 1),
                None => "Play this section again at the end of the order (the Order row below; the first one starts the order from the sections as they are); the notes stay where they are written".to_string(),
            };
            if ui.button("Play again").on_hover_text(again_tip).clicked() {
                app.play_again(i, after);
            }
            if ui.button("Unroll").on_hover_text("Write the song out as it plays: repeats and the play order become real bars").clicked() {
                app.doc.edit("unroll", arrange::unroll_repeats);
                app.arr.selected = None;
                app.arr.entry = None;
                app.loop_custom = None;
                app.apply_loop();
            }
            if ui.button("Delete bars").on_hover_text("Remove the section and its bars").clicked() {
                let s = sections[i].clone();
                app.doc.edit("delete section", |song| {
                    arrange::delete_bars(song, (s.start_bar, s.end_bar));
                    arrange::forget_section_in_order(song, &s.name);
                });
                app.arr.selected = None;
                app.loop_custom = None;
                app.apply_loop();
            }
            if ui.button("x").on_hover_text("Forget the section marker (keeps the music)").clicked() {
                app.doc.edit("remove section marker", |s| {
                    let gone = s.sections.remove(i);
                    arrange::forget_section_in_order(s, &gone.name);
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
