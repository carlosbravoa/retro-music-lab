//! Right-hand instrument panel: which sound a track uses, the song's
//! instruments, templates to add, a parameter editor and the chip voice meter.

use chips::presets::{chip_display_name, templates, CHIPS};
use egui::{Color32, RichText};
use engine::{Document, Status};
use score::{Instrument, Track};
use std::sync::atomic::Ordering;

#[derive(Default)]
pub struct PanelState {
    /// Instrument whose parameters are being edited.
    pub editing: Option<u32>,
    /// Scratch copy of the edited instrument (id, name, params) so typing does
    /// not create an undo step per keystroke; committed on focus loss.
    scratch: Option<(u32, String, Vec<(String, String)>)>,
    new_key: String,
    new_val: String,
}

impl PanelState {
    fn sync_scratch(&mut self, doc: &Document) {
        let Some(id) = self.editing else {
            self.scratch = None;
            return;
        };
        let fresh = doc.song().instrument(id).map(|i| (i.id, i.name.clone(), i.params.clone()));
        match (&self.scratch, fresh) {
            (_, None) => {
                self.scratch = None;
                self.editing = None;
            }
            (Some((sid, ..)), Some(f)) if *sid == id => {
                // keep the scratch while editing; refresh if the song changed underneath (undo)
                if doc.revision != self.seen_revision() {
                    self.scratch = Some(f);
                }
            }
            (_, Some(f)) => self.scratch = Some(f),
        }
    }

    fn seen_revision(&self) -> u64 {
        u64::MAX
    }
}

pub enum PanelAction {
    None,
    OpenMidi(String),
    CloseMidi,
}

pub fn instrument_panel(ui: &mut egui::Ui, st: &mut PanelState, doc: &mut Document, selected: Option<usize>, status: &Status, midi_ports: &[String], midi_open: Option<&str>) -> PanelAction {
    let mut action = PanelAction::None;
    ui.heading("Sound");
    let song = doc.song();
    let track: Option<&Track> = selected.and_then(|i| song.tracks.get(i));

    // --- selected track's sound
    if let (Some(ti), Some(tr)) = (selected, track) {
        let current = tr.instrument;
        let label = match current.and_then(|id| song.instrument(id)) {
            Some(i) => format!("{} ({})", i.name, i.chip().map(chip_display_name).unwrap_or(if i.get("midi").is_some() { "MIDI out" } else { "SoundFont" })),
            None if tr.is_percussion() => "GM drum kit".to_string(),
            None => format!("GM {}", score::notes::gm_name(tr.program)),
        };
        let mut pick: Option<Option<u32>> = None;
        ui.horizontal(|ui| {
            ui.label(format!("Track {ti}:"));
            egui::ComboBox::from_id_salt("track_sound").selected_text(label).show_ui(ui, |ui| {
                if ui.selectable_label(current.is_none(), "General MIDI").clicked() {
                    pick = Some(None);
                }
                for i in &song.instruments {
                    if ui.selectable_label(current == Some(i.id), format!("{}  ·  {}", i.name, i.chip().map(chip_display_name).unwrap_or("SoundFont"))).clicked() {
                        pick = Some(Some(i.id));
                    }
                }
            });
        });
        if current.is_none() && !tr.is_percussion() {
            let mut prog = tr.program;
            ui.horizontal(|ui| {
                ui.label("Program:");
                egui::ComboBox::from_id_salt("gm_prog").selected_text(score::notes::gm_name(prog)).show_ui(ui, |ui| {
                    for p in 0..128u8 {
                        ui.selectable_value(&mut prog, p, format!("{p:3} {}", score::notes::gm_name(p)));
                    }
                });
            });
            if prog != tr.program {
                doc.edit("set program", |s| s.tracks[ti].program = prog);
            }
        }
        if let Some(p) = pick {
            doc.edit("set track sound", |s| s.tracks[ti].instrument = p);
            st.editing = p;
        }
    } else {
        ui.label("Select a track to choose its sound.");
    }

    ui.separator();
    ui.horizontal(|ui| {
        ui.heading("Instruments");
        ui.menu_button("Add", |ui| {
            ui.menu_button("General MIDI (SoundFont)", |ui| {
                for (name, program) in [("Square lead", 80), ("Saw lead", 81), ("Synth bass", 38), ("Strings", 48), ("Piano", 0), ("Drum kit", 255)] {
                    if ui.button(name).clicked() {
                        let id = doc.song().next_instrument_id();
                        let params: Vec<(String, String)> = if program == 255 {
                            vec![("sf2".into(), "gm".into()), ("bank".into(), "128".into()), ("program".into(), "0".into())]
                        } else {
                            vec![("sf2".into(), "gm".into()), ("program".into(), program.to_string())]
                        };
                        let inst = Instrument { id, name: name.to_lowercase(), params };
                        doc.edit(format!("add instrument {name}"), |s| {
                            s.instruments.push(inst);
                            if let Some(ti) = selected {
                                if let Some(t) = s.tracks.get_mut(ti) {
                                    t.instrument = Some(id);
                                }
                            }
                        });
                        st.editing = Some(id);
                        ui.close();
                    }
                }
            });
            if ui.button("MIDI out (hardware synth)").on_hover_text("Sends this track to the MIDI output port; channel/program from the params").clicked() {
                let id = doc.song().next_instrument_id();
                let ch = selected.and_then(|i| doc.song().tracks.get(i)).map(|t| t.channel).unwrap_or(0);
                let prog = selected.and_then(|i| doc.song().tracks.get(i)).map(|t| t.program).unwrap_or(80);
                let inst = Instrument { id, name: "midi out".into(), params: vec![("midi".into(), "out".into()), ("channel".into(), ch.to_string()), ("program".into(), prog.to_string())] };
                doc.edit("add MIDI out instrument", |s| {
                    s.instruments.push(inst);
                    if let Some(ti) = selected {
                        if let Some(t) = s.tracks.get_mut(ti) {
                            t.instrument = Some(id);
                        }
                    }
                });
                st.editing = Some(id);
                ui.close();
            }
            for chip in CHIPS {
                ui.menu_button(chip_display_name(chip), |ui| {
                    for (name, params) in templates(chip) {
                        if ui.button(name).clicked() {
                            let id = doc.song().next_instrument_id();
                            let inst = Instrument { id, name: name.to_lowercase(), params: params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() };
                            doc.edit(format!("add instrument {name}"), |s| {
                                s.instruments.push(inst);
                                if let Some(ti) = selected {
                                    if let Some(t) = s.tracks.get_mut(ti) {
                                        t.instrument = Some(id);
                                    }
                                }
                            });
                            st.editing = Some(id);
                            ui.close();
                        }
                    }
                });
            }
        });
    });
    let mut delete: Option<u32> = None;
    let mut edit: Option<u32> = None;
    for i in &doc.song().instruments {
        ui.horizontal(|ui| {
            let sel = st.editing == Some(i.id);
            if ui.selectable_label(sel, format!("{}  {}  ·  {}", i.id, i.name, i.chip().map(chip_display_name).unwrap_or("SoundFont"))).clicked() {
                edit = Some(i.id);
            }
            if ui.small_button("x").on_hover_text("Remove instrument").clicked() {
                delete = Some(i.id);
            }
        });
    }
    if let Some(id) = edit {
        st.editing = Some(id);
        st.scratch = None;
    }
    if let Some(id) = delete {
        doc.edit("remove instrument", |s| {
            s.instruments.retain(|i| i.id != id);
            for t in &mut s.tracks {
                if t.instrument == Some(id) {
                    t.instrument = None;
                }
            }
        });
        if st.editing == Some(id) {
            st.editing = None;
        }
    }

    // --- editor
    st.sync_scratch(doc);
    if let Some((id, name, params)) = st.scratch.as_mut() {
        ui.separator();
        ui.heading(format!("Edit instrument {id}"));
        let mut commit = false;
        ui.horizontal(|ui| {
            ui.label("Name:");
            let r = ui.text_edit_singleline(name);
            commit |= r.lost_focus();
        });
        let mut remove: Option<usize> = None;
        egui::Grid::new("inst_params").num_columns(3).striped(true).show(ui, |ui| {
            for (idx, (k, v)) in params.iter_mut().enumerate() {
                ui.label(RichText::new(k.as_str()).monospace());
                let r = ui.add(egui::TextEdit::singleline(v).desired_width(140.0));
                commit |= r.lost_focus();
                if ui.small_button("x").clicked() {
                    remove = Some(idx);
                }
                ui.end_row();
            }
        });
        if let Some(i) = remove {
            params.remove(i);
            commit = true;
        }
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut st.new_key).hint_text("key").desired_width(70.0));
            ui.add(egui::TextEdit::singleline(&mut st.new_val).hint_text("value").desired_width(100.0));
            if ui.button("+").clicked() && !st.new_key.trim().is_empty() {
                params.push((st.new_key.trim().to_string(), st.new_val.trim().to_string()));
                st.new_key.clear();
                st.new_val.clear();
                commit = true;
            }
        });
        ui.label(RichText::new("duty 12/25/50/75 · env a,d,s,r or lead/pluck/bass/organ/pad · vib rate/depth/delay · arp 0,4,7 · kit basic").small().weak());
        if commit {
            let (id, name, params) = (*id, name.clone(), params.clone());
            let changed = doc.song().instrument(id).map(|i| i.name != name || i.params != params).unwrap_or(false);
            if changed {
                doc.edit("edit instrument", |s| {
                    if let Some(i) = s.instruments.iter_mut().find(|i| i.id == id) {
                        i.name = name;
                        i.params = params;
                    }
                });
            }
        }
    }

    // --- output
    ui.separator();
    ui.heading("Output");
    ui.horizontal(|ui| {
        ui.label("MIDI out:");
        let current = midi_open.unwrap_or("none").to_string();
        egui::ComboBox::from_id_salt("midi_port").selected_text(current).show_ui(ui, |ui| {
            if ui.selectable_label(midi_open.is_none(), "none").clicked() {
                action = PanelAction::CloseMidi;
            }
            for p in midi_ports {
                if ui.selectable_label(midi_open == Some(p.as_str()), p).clicked() {
                    action = PanelAction::OpenMidi(p.clone());
                }
            }
        });
    });

    // --- voice meter
    ui.separator();
    ui.heading("Chips");
    let mut any = false;
    for (i, chip) in CHIPS.iter().enumerate() {
        let units = status.chip_units[i].load(Ordering::Relaxed);
        let voices = status.chip_voices[i].load(Ordering::Relaxed);
        if units == 0 {
            continue;
        }
        any = true;
        let text = format!("{}: {voices} voices · {units} unit{}", chip_display_name(chip), if units == 1 { "" } else { "s" });
        if units > 1 {
            ui.label(RichText::new(format!("{text}  (exceeds one real chip)")).color(Color32::from_rgb(255, 120, 80)));
        } else {
            ui.label(text);
        }
    }
    if !any {
        ui.label(RichText::new("no chip voices in use").weak());
    }
    action
}
