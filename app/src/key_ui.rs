//! The key picker: a tonic menu and a scale menu (grouped: common, modes,
//! pentatonic and blues, none) with the scale's notes as text under them.
//! The transport's key control (the song key, and the key of the section
//! under the playhead) and a section's Key… menu use it.

use crate::App;
use egui::RichText;
use engine::theory::{Key, Mode};

/// What a picker changed.
#[derive(Debug, Clone, PartialEq)]
pub enum KeyPick {
    /// A key from the menus (written as `Key::name`).
    Set(Key),
    /// No key of its own: the song has no `key:`, a section follows the song.
    Clear,
    /// Typed text, kept as written (it may not be a key).
    Text(String),
}

/// The tonic names for `mode`, as its key would be written.
fn tonic_name(tonic: u8, mode: Mode) -> String {
    let n = Key { tonic, mode }.name();
    n.split_whitespace().next().unwrap_or("C").to_string()
}

/// Tonic and scale menus for `cur` (None: no key yet; picking a tonic then
/// gives its major, picking a scale its C), the notes as text, and
/// `clear_label` (e.g. "No key", "Same as the song") when given. `typed`
/// holds a text field's contents between frames.
pub fn key_picker(ui: &mut egui::Ui, salt: &str, cur: Option<Key>, clear_label: Option<&str>, typed: &mut String) -> Option<KeyPick> {
    let h = if crate::platform::touch_first() { 30.0 } else { 0.0 };
    let mut out = None;
    let base = cur.unwrap_or(Key { tonic: 0, mode: Mode::Major });
    ui.horizontal(|ui| {
        let tonic = if cur.is_some() { tonic_name(base.tonic, base.mode) } else { "Tonic".into() };
        ui.menu_button(format!("{tonic} ▾"), |ui| {
            egui::Grid::new(("key_tonics", salt)).num_columns(3).show(ui, |ui| {
                for t in 0..12u8 {
                    let sel = cur.is_some_and(|k| k.tonic == t);
                    if ui.add(egui::Button::selectable(sel, tonic_name(t, base.mode)).min_size(egui::Vec2::new(44.0, h))).clicked() {
                        out = Some(KeyPick::Set(Key { tonic: t, mode: base.mode }));
                        ui.close();
                    }
                    if t % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
        });
        let scale = if cur.is_some() { base.mode.name().to_string() } else { "Scale".into() };
        ui.menu_button(format!("{scale} ▾"), |ui| {
            for (group, modes) in Mode::GROUPS {
                ui.label(RichText::new(group).small().weak());
                for m in modes {
                    let sel = cur.is_some_and(|k| k.mode == *m);
                    if ui.add(egui::Button::selectable(sel, m.name()).min_size(egui::Vec2::new(0.0, h))).clicked() {
                        out = Some(KeyPick::Set(Key { tonic: base.tonic, mode: *m }));
                        ui.close();
                    }
                }
            }
        });
    });
    let notes = match cur {
        Some(k) if k.mode == Mode::Chromatic => format!("every note; {} names them", tonic_name(k.tonic, k.mode)),
        Some(k) => k.notes_text(),
        None => "no key: every note is in key".into(),
    };
    ui.label(RichText::new(notes).small().monospace());
    ui.horizontal(|ui| {
        let r = ui.add(egui::TextEdit::singleline(typed).desired_width(110.0).hint_text("or type: E blues"));
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !typed.trim().is_empty() {
            out = Some(KeyPick::Text(typed.trim().to_string()));
            typed.clear();
        }
        if let Some(l) = clear_label {
            if ui.add(egui::Button::new(l).min_size(egui::Vec2::new(0.0, h))).clicked() {
                out = Some(KeyPick::Clear);
            }
        }
    });
    out
}

impl App {
    /// Apply a picker's answer to the song key (`None`) or section `si`'s key.
    pub fn apply_key_pick(&mut self, section: Option<usize>, pick: KeyPick) {
        let text = match &pick {
            KeyPick::Set(k) => Some(k.name()),
            KeyPick::Text(t) => Some(t.clone()),
            KeyPick::Clear => None,
        };
        match section {
            None => {
                let t = text.clone();
                self.doc.edit("set key", |s| s.key = t);
                self.set_status(match &text {
                    Some(t) if Key::parse(t).is_some() => format!("Song key: {t}"),
                    Some(t) => format!("Key '{t}' is not a key the app knows (try 'A minor', 'D dorian', 'E blues'); kept as written, treated as no key"),
                    None => "No song key: every note is in key".to_string(),
                });
            }
            Some(si) => {
                let Some(name) = self.doc.song().sections.get(si).map(|s| s.name.clone()) else { return };
                // the song's own key is no key of its own
                let same = text.as_deref().and_then(Key::parse).is_some_and(|k| Some(k) == self.key());
                let t = if same { None } else { text.clone() };
                self.doc.edit(format!("key of section {name}"), |s| s.sections[si].key = t.clone());
                self.set_status(match &t {
                    Some(t) => format!("Section {name} is in {t}"),
                    None => format!("Section {name} follows the song key"),
                });
            }
        }
    }

    /// The transport's key control: the key at the playhead (marked ◆ when
    /// it is a section's), opening the song key's picker and, under the
    /// playhead's section, that section's.
    pub fn key_control(&mut self, ui: &mut egui::Ui) {
        let song = self.doc.song();
        let pos = self.play_pos();
        let sec_i = song.sections.iter().position(|s| {
            let b = song.bar_beat(pos).0;
            b >= s.start_bar && b <= s.end_bar
        });
        let sec_key = sec_i.and_then(|i| song.sections[i].key.clone());
        let (label, tip) = match (&sec_key, &song.key) {
            (Some(k), _) => (format!("{k} ◆"), format!("Key of section {} (the song is in {})", sec_i.map(|i| song.sections[i].name.as_str()).unwrap_or(""), song.key.as_deref().unwrap_or("no key"))),
            (None, Some(k)) => (k.clone(), "Song key: Snap key, the scale shading, the pads, chord mode and note names use it".to_string()),
            (None, None) => ("No key".to_string(), "The song has no key: pick one for Snap key, the scale shading and the pads".to_string()),
        };
        let parsed = Key::parse(&label.replace(" ◆", "")).is_some() || label == "No key";
        let text = if parsed { RichText::new(label) } else { RichText::new(label).weak() };
        let song_key = self.key();
        let sec_parsed = sec_key.as_deref().and_then(Key::parse);
        let sec_name = sec_i.map(|i| song.sections[i].name.clone());
        let [mut typed, mut t2] = std::mem::take(&mut self.key_typed);
        let mut pick: Option<(Option<usize>, KeyPick)> = None;
        ui.menu_button(text, |ui| {
            ui.label(RichText::new("Song key").strong());
            if let Some(p) = key_picker(ui, "song", song_key, Some("No key"), &mut typed) {
                pick = Some((None, p));
                ui.close();
            }
            if let (Some(si), Some(name)) = (sec_i, &sec_name) {
                ui.separator();
                ui.label(RichText::new(format!("Section {name}")).strong());
                if let Some(p) = key_picker(ui, "section", sec_parsed, Some("Same as the song"), &mut t2) {
                    pick = Some((Some(si), p));
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text(tip);
        self.key_typed = [typed, t2];
        if let Some((sec, p)) = pick {
            self.apply_key_pick(sec, p);
        }
    }
}
