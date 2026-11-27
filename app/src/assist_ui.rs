//! Assist panel: drums + fill, accompaniment from a progression, timing
//! (quantize/humanize/strict) and the harmony helper.

use crate::App;
use engine::assist::{self, BarChord, ACCOMP_STYLES, DRUM_STYLES};
use engine::theory::Key;
use score::{Instrument, Note, Tick, Track};
use std::collections::HashSet;

pub struct Harmony {
    pub revision: u64,
    pub key: Key,
    pub chords: Vec<BarChord>,
    /// Out-of-key note indices per track.
    pub out_of_key: Vec<HashSet<usize>>,
}

pub struct AssistState {
    pub drum_style: String,
    pub bars: (u32, u32),
    pub fill_variant: u8,
    pub progression: String,
    pub bass_style: String,
    pub comp_style: String,
    pub strength: f32,
    pub swing: f32,
    pub human_ticks: u32,
    pub human_vel: u8,
    pub harmony: Option<Harmony>,
    pub show_harmony: bool,
    /// Detect key's answer when the song already has a key: offered, not
    /// written (Use / Keep in the Harmony row).
    pub key_offer: Option<String>,
}

impl Default for AssistState {
    fn default() -> Self {
        AssistState {
            drum_style: "rock".into(),
            bars: (1, 8),
            fill_variant: 0,
            progression: "Am F C G".into(),
            bass_style: "eighths".into(),
            comp_style: "arp16".into(),
            strength: 1.0,
            swing: 0.0,
            human_ticks: 12,
            human_vel: 8,
            harmony: None,
            show_harmony: true,
            key_offer: None,
        }
    }
}

impl App {
    /// Assist > Detect key: a song without a key gets the detected one; a
    /// song with a key keeps it, and the answer is offered (Use / Keep) when
    /// it differs, so a mode the user chose is never overwritten unasked.
    pub fn detect_key(&mut self) {
        let Some((k, conf)) = assist::detect_key(self.doc.song()) else {
            self.set_status("Detect key: no melodic notes to go by");
            return;
        };
        let name = k.name();
        match self.key() {
            None => {
                self.doc.edit("detect key", |s| s.key = Some(name.clone()));
                self.assist.key_offer = None;
                self.set_status(format!("Key: {name} (confidence {conf:.2})"));
            }
            Some(have) if have == k => {
                self.assist.key_offer = None;
                self.set_status(format!("Key: {name} (confidence {conf:.2}), as the song says"));
            }
            Some(have) => {
                self.set_status(format!("Detected {name} (confidence {conf:.2}); the song's {} is kept: Assist > Use to change it", have.name()));
                self.assist.key_offer = Some(name);
            }
        }
    }

    /// Recompute harmony info when the song changed.
    pub fn refresh_harmony(&mut self) {
        let rev = self.doc.revision;
        if self.assist.harmony.as_ref().map(|h| h.revision == rev).unwrap_or(false) {
            return;
        }
        let song = self.doc.song();
        let key = self.key().or_else(|| assist::detect_key(song).map(|(k, _)| k));
        self.assist.harmony = key.map(|key| Harmony {
            revision: rev,
            chords: assist::chords_per_bar(song, &key),
            out_of_key: song.tracks.iter().map(|t| if t.is_percussion() { HashSet::new() } else if song.has_section_keys() { assist::out_of_key_in(song, t).into_iter().collect() } else { assist::out_of_key(t, &key).into_iter().collect() }).collect(),
            key,
        });
    }

    fn template_params(&self, needle: &str) -> Option<Vec<(String, String)>> {
        let preset = self.doc.song().preset.clone();
        chips::presets::templates(&preset)
            .into_iter()
            .find(|(n, _)| n.to_lowercase().contains(needle))
            .map(|(_, p)| p.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect())
    }

    /// Find a track by role (name match or percussion), else create it with a fitting sound.
    pub fn role_track(&mut self, role: &str, program: u8, template: &str) -> usize {
        let song = self.doc.song();
        let found = song.tracks.iter().position(|t| {
            if role == "drums" {
                t.is_percussion() || song.instrument_for_track(t).map(|i| i.get("kit").is_some()).unwrap_or(false)
            } else {
                t.name.to_lowercase().contains(role)
            }
        });
        if let Some(i) = found {
            return i;
        }
        let n = song.tracks.len();
        let inst_params = self.template_params(template);
        let existing = song.instruments.iter().find(|i| inst_params.as_ref().map(|p| p == &i.params).unwrap_or(false)).map(|i| i.id);
        let name = role.to_string();
        let mut cap = name.clone();
        if let Some(c) = cap.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        self.doc.edit(format!("add {role} track"), |s| {
            let mut t = Track::new(cap, if role == "drums" { 9 } else { (n % 15) as u8 + if n % 15 >= 9 { 1 } else { 0 } }, program);
            if let Some(id) = existing {
                t.instrument = Some(id);
            } else if let Some(p) = inst_params {
                let id = s.next_instrument_id();
                s.instruments.push(Instrument { id, name: name.clone(), params: p });
                t.instrument = Some(id);
            }
            // a General MIDI song's new track gets the little room new GM
            // songs start with; chip songs stay dry
            if s.preset == "gm" {
                engine::presets::starting_room(s, &mut t);
            }
            s.tracks.push(t);
        });
        n
    }

    pub fn replace_range(&mut self, track: usize, bars: (u32, u32), notes: Vec<Note>, label: &str) {
        let song = self.doc.song();
        let lo = song.tick_of_bar(bars.0.max(1));
        let hi = song.tick_of_bar(bars.1.max(bars.0) + 1);
        self.doc.edit(label.to_string(), |s| {
            let t = &mut s.tracks[track];
            t.notes.retain(|n| n.start < lo || n.start >= hi);
            t.notes.extend(notes);
        });
    }

    pub fn write_drums(&mut self) {
        let Some(notes) = assist::drum_pattern(self.doc.song(), &self.assist.drum_style, self.assist.bars) else { return };
        let ti = self.role_track("drums", 0, "kit");
        let style = self.assist.drum_style.clone();
        self.replace_range(ti, self.assist.bars, notes, &format!("drums: {style}"));
        self.selected = Some(ti);
        // bars outside 4/4, 3/4 and 6/8 take the 4/4 pattern cut or run on
        let fit = assist::drum_fit_note(self.doc.song(), self.assist.bars).map(|n| format!(" ({n})")).unwrap_or_default();
        self.set_status(format!("Wrote {} drums into bars {}-{}{fit}", style, self.assist.bars.0, self.assist.bars.1));
    }

    /// One-bar fill before the next section (or in the current bar).
    pub fn fill_in(&mut self) {
        let song = self.doc.song();
        let (cur_bar, _) = song.bar_beat(self.play_pos());
        let bar = song.sections.iter().filter(|s| s.start_bar > cur_bar).map(|s| s.start_bar - 1).min().filter(|b| *b >= cur_bar).unwrap_or(cur_bar);
        let bar = bar.max(1);
        let notes = assist::drum_fill(song, &self.assist.drum_style, bar, self.assist.fill_variant);
        let ti = self.role_track("drums", 0, "kit");
        self.replace_range(ti, (bar, bar), notes, &format!("fill in bar {bar}"));
        self.selected = Some(ti);
        self.set_status(format!("Fill (variant {}) written in bar {bar}", self.assist.fill_variant + 1));
        self.assist.fill_variant = (self.assist.fill_variant + 1) % 3;
    }

    pub fn generate_accompaniment(&mut self) {
        let key = self.key();
        let prog = match assist::parse_progression(&self.assist.progression, key.as_ref(), self.doc.song(), self.assist.bars) {
            Ok(p) => p,
            Err(e) => {
                self.set_status(format!("Progression: {e}"));
                return;
            }
        };
        let acc = assist::accompany(&prog, &self.assist.bass_style, &self.assist.comp_style);
        let bt = self.role_track("bass", 38, "bass");
        let ct = self.role_track("comp", 81, if self.assist.comp_style == "pad" { "pad" } else { "arp" });
        self.replace_range(bt, self.assist.bars, acc.bass, "accompaniment: bass");
        self.replace_range(ct, self.assist.bars, acc.comp, "accompaniment: comp");
        self.set_status(format!("Accompaniment for '{}' in bars {}-{}", self.assist.progression, self.assist.bars.0, self.assist.bars.1));
    }

    fn with_target_notes(&mut self, label: &str, f: impl FnOnce(&mut Vec<Note>)) {
        let Some(ti) = self.selected else {
            self.set_status("Select a track first");
            return;
        };
        let sel = self.roll.selection.clone();
        self.doc.edit(label.to_string(), |s| {
            let t = &mut s.tracks[ti];
            if sel.is_empty() {
                f(&mut t.notes);
            } else {
                let mut chosen: Vec<Note> = Vec::new();
                let mut i = 0;
                t.notes.retain(|n| {
                    let hit = sel.contains(&i);
                    i += 1;
                    if hit {
                        chosen.push(n.clone());
                    }
                    !hit
                });
                f(&mut chosen);
                t.notes.extend(chosen);
            }
        });
        self.roll.selection.clear();
    }

    pub fn quantize_target(&mut self) {
        let grid = self.quant.ticks();
        let (st, sw) = (self.assist.strength, self.assist.swing);
        self.with_target_notes("quantize", |n| assist::quantize(n, grid, st, sw));
    }

    pub fn humanize_target(&mut self) {
        let (t, v) = (self.assist.human_ticks as Tick, self.assist.human_vel);
        let seed = self.doc.revision;
        self.with_target_notes("humanize", |n| assist::humanize(n, t, v, seed));
    }

    pub fn strict_target(&mut self) {
        let grid = self.quant.ticks();
        self.with_target_notes("strict chiptune", |n| assist::strictify(n, grid));
    }

    pub fn snap_strong_beats(&mut self) {
        let Some(ti) = self.selected else { return };
        let Some(h) = self.assist.harmony.as_ref() else { return };
        let clashes = assist::strong_beat_clashes(self.doc.song(), &self.doc.song().tracks[ti], &h.chords);
        if clashes.is_empty() {
            self.set_status("No strong-beat clashes on this track");
            return;
        }
        let n = clashes.len();
        self.doc.edit(format!("snap {n} notes to chord tones"), |s| {
            for (i, p) in clashes {
                s.tracks[ti].notes[i].pitch = p;
            }
        });
        self.set_status(format!("Moved {n} strong-beat notes to chord tones"));
    }
}

pub fn assist_panel(ui: &mut egui::Ui, app: &mut App) {
    ui.heading("Assist");
    let max_bar = app.doc.song().length_bars().max(8);
    ui.horizontal(|ui| {
        ui.label("Bars");
        ui.add(egui::DragValue::new(&mut app.assist.bars.0).range(1..=max_bar + 16));
        ui.label("to");
        ui.add(egui::DragValue::new(&mut app.assist.bars.1).range(1..=max_bar + 16));
        if ui.small_button("song").clicked() {
            app.assist.bars = (1, max_bar);
        }
    });
    if app.assist.bars.1 < app.assist.bars.0 {
        app.assist.bars.1 = app.assist.bars.0;
    }

    ui.separator();
    ui.label(egui::RichText::new("Drums").strong());
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("drum_style").selected_text(app.assist.drum_style.clone()).show_ui(ui, |ui| {
            for s in DRUM_STYLES {
                ui.selectable_value(&mut app.assist.drum_style, s.to_string(), s);
            }
        });
        if ui.button("Write pattern").on_hover_text("Replaces drums in the bar range on the drum track (created if missing)").clicked() {
            app.write_drums();
        }
        if ui.button("Fill in").on_hover_text("One-bar fill before the next section (or in the current bar); cycles 3 variants").clicked() {
            app.fill_in();
        }
    });

    ui.separator();
    ui.label(egui::RichText::new("Accompaniment").strong());
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut app.assist.progression).desired_width(170.0).hint_text("Am F C G  or  i VI III VII  or  Am | F G"));
        let minor = app.key_here().map(|k| k.mode.is_minor()).unwrap_or(true);
        let choices: &[(&str, &str)] = if minor {
            &[("Classic minor", "i VI III VII"), ("Dark pop", "i VII VI VII"), ("Epic", "i VI iv V"), ("Andalusian", "i VII VI V"), ("Minor blues", "i | i | i | i | iv | iv | i | i | V | iv | i | V"), ("Dorian vamp", "i IV i IV")]
        } else {
            &[("Pop (I V vi IV)", "I V vi IV"), ("50s (I vi IV V)", "I vi IV V"), ("Canon", "I V vi iii IV I IV V"), ("Jazz turnaround", "ii V I I"), ("Blues", "I | I | I | I | IV | IV | I | I | V | IV | I | V"), ("Anthem", "vi IV I V")]
        };
        ui.menu_button("Ideas", |ui| {
            for (name, prog) in choices {
                if ui.button(format!("{name}:  {prog}")).clicked() {
                    app.assist.progression = prog.to_string();
                    ui.close();
                }
            }
        });
    });
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("bass_style").selected_text(format!("bass: {}", app.assist.bass_style)).show_ui(ui, |ui| {
            for s in &ACCOMP_STYLES[..3] {
                ui.selectable_value(&mut app.assist.bass_style, s.to_string(), *s);
            }
        });
        egui::ComboBox::from_id_salt("comp_style").selected_text(format!("comp: {}", app.assist.comp_style)).show_ui(ui, |ui| {
            for s in &ACCOMP_STYLES[3..] {
                ui.selectable_value(&mut app.assist.comp_style, s.to_string(), *s);
            }
        });
    });
    if ui.button("Generate bass + comp").on_hover_text("Writes Bass and Comp tracks for the bar range (created if missing)").clicked() {
        app.generate_accompaniment();
    }

    ui.separator();
    ui.label(egui::RichText::new("Timing").strong());
    ui.add(egui::Slider::new(&mut app.assist.strength, 0.0..=1.0).text("quantize strength"));
    ui.add(egui::Slider::new(&mut app.assist.swing, 0.0..=100.0).text("swing %"));
    ui.horizontal(|ui| {
        if ui.button("Quantize").on_hover_text("Selected notes, or the whole selected track, to the toolbar grid").clicked() {
            app.quantize_target();
        }
        if ui.button("Humanize").clicked() {
            app.humanize_target();
        }
        if ui.button("Strict").on_hover_text("Full quantize, 4 velocity levels, no doubled notes").clicked() {
            app.strict_target();
        }
    });
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut app.assist.human_ticks).range(0..=120).prefix("±ticks "));
        ui.add(egui::DragValue::new(&mut app.assist.human_vel).range(0..=40).prefix("±vel "));
    });

    ui.separator();
    ui.label(egui::RichText::new("Harmony").strong());
    app.refresh_harmony();
    ui.horizontal(|ui| {
        if ui.button("Detect key").on_hover_text("Names the key from the notes (major or minor). A key the song already has is kept until you choose Use").clicked() {
            app.detect_key();
        }
        ui.checkbox(&mut app.assist.show_harmony, "show chords");
        if ui.button("Snap strong beats").on_hover_text("Move notes on beats 1 and 3 of the selected track to the nearest chord tone").clicked() {
            app.snap_strong_beats();
        }
    });
    if let Some(offer) = app.assist.key_offer.clone() {
        ui.horizontal_wrapped(|ui| {
            let have = app.doc.song().key.clone().unwrap_or_default();
            ui.label(format!("Detected {offer}; the song says {have}."));
            if ui.button(format!("Use {offer}")).clicked() {
                app.doc.edit("detect key", |s| s.key = Some(offer.clone()));
                app.assist.key_offer = None;
                app.set_status(format!("Key: {offer}"));
            }
            if ui.button(format!("Keep {have}")).clicked() {
                app.assist.key_offer = None;
            }
        });
    }
    if let Some(h) = &app.assist.harmony {
        let (bar, _) = app.doc.song().bar_beat(app.play_pos());
        let cur = h.chords.iter().find(|c| c.bar == bar);
        let next: Vec<String> = cur.map(|c| h.key.suggest_next(60 + c.chord.root).iter().map(|r| h.key.roman(*r)).collect()).unwrap_or_default();
        ui.label(format!(
            "{}  ·  bar {bar}: {}  ·  next: {}",
            h.key.name(),
            cur.map(|c| format!("{} ({})", c.chord.name, c.roman)).unwrap_or_else(|| "-".into()),
            if next.is_empty() { "-".to_string() } else { next.join(" ") }
        ));
        if let Some(ti) = app.selected {
            if let Some(set) = h.out_of_key.get(ti) {
                if !set.is_empty() {
                    ui.label(egui::RichText::new(format!("{} out-of-key notes on this track (outlined red)", set.len())).color(egui::Color32::from_rgb(255, 120, 80)));
                }
            }
        }
        let line: Vec<String> = h.chords.iter().take(16).map(|c| format!("{}:{}", c.bar, c.chord.name)).collect();
        ui.label(egui::RichText::new(line.join("  ")).small().weak());
    }
}
