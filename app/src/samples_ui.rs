//! Samples in the app: importing a WAV (the Sample… buttons, File > Import
//! sample, a file dropped on the window), the sampler and NES DMC controls
//! of the instrument editor, and the song's sample instruments as pad sounds.
//!
//! An imported file is referenced by its absolute path until the song is
//! saved; `Document::save_as` then copies it into `<song>.samples/` beside
//! the score. Decoding happens when the next playable is built (main thread).

use crate::theme::TEXT_DIM;
use crate::App;
use egui::RichText;
use score::{Instrument, Song};
use std::path::{Path, PathBuf};

/// Where an imported WAV goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SampleTarget {
    /// Replace the sample of this instrument (None: a new sample instrument).
    pub inst: Option<u32>,
    /// For a `kit=sample` instrument: the drum key whose file it becomes.
    pub key: Option<u8>,
    /// A new instrument plays on this track (None: on a new track).
    pub track: Option<usize>,
}

/// Instruments that play one WAV (`sample=`, sampler or NES DMC), in song
/// order: what sample pads and the Samples bank offer.
pub fn sample_instruments(song: &Song) -> Vec<&Instrument> {
    song.instruments.iter().filter(|i| i.get("sample").is_some() && i.get("kit") != Some("sample")).collect()
}

/// The key a sample instrument plays at its own speed (`root=`, default C4).
pub fn sample_root(song: &Song, id: u32) -> u8 {
    song.instrument(id).and_then(|i| i.get("root")).and_then(|r| r.parse::<u8>().ok().filter(|n| *n <= 127).or_else(|| score::notes::name_to_midi(r))).unwrap_or(60)
}

/// File name shown for a sample path.
fn short(path: &str) -> String {
    Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string())
}

/// An instrument name from a file name: `Kick 01.wav` -> `kick 01`.
fn name_for(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().to_lowercase()).filter(|s| !s.is_empty()).unwrap_or_else(|| "sample".into())
}

impl App {
    /// Pick a WAV for `target`: the native dialog on the desktop, the
    /// in-app browser (filtered to `.wav`) on Android.
    pub fn sample_dialog(&mut self, target: SampleTarget) {
        #[cfg(not(target_os = "android"))]
        {
            let mut d = rfd::FileDialog::new().add_filter("WAV audio", &["wav", "WAV"]).add_filter("All files", &["*"]);
            if let Some(p) = self.doc.path.as_ref().and_then(|p| p.parent()) {
                d = d.set_directory(p);
            }
            if let Some(p) = d.pick_file() {
                self.import_sample(p, target);
            }
        }
        #[cfg(target_os = "android")]
        self.browse(crate::filebrowser::FilePurpose::Sample(target));
    }

    /// Use the WAV at `path` as `target` says, as one undo step. The file is
    /// checked first; a file that does not decode changes nothing.
    pub fn import_sample(&mut self, path: PathBuf, target: SampleTarget) {
        if let Err(e) = chips::sample::probe_wav(&path) {
            self.set_status(format!("Not imported: {e}"));
            return;
        }
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        let value = path.display().to_string();
        let name = name_for(&path);
        let file = short(&value);
        match target.inst.filter(|id| self.doc.song().instrument(*id).is_some()) {
            Some(id) => {
                let key = match target.key {
                    Some(k) => score::notes::drum_name(k).map(str::to_string).unwrap_or_else(|| format!("n{k}")),
                    None => "sample".to_string(),
                };
                self.doc.edit(format!("sample {file}"), |s| {
                    if let Some(i) = s.instruments.iter_mut().find(|i| i.id == id) {
                        score::set_attr(&mut i.params, &key, value.clone());
                    }
                });
                self.set_status(format!("{file} is now the {} sample", if target.key.is_some() { key.as_str() } else { "instrument's" }));
            }
            None => {
                let id = self.doc.song().next_instrument_id();
                let inst = Instrument { id, name: name.clone(), params: vec![("sample".into(), value.clone()), ("root".into(), "C4".into())] };
                let n = self.doc.song().tracks.len();
                let track = target.track.filter(|t| *t < n);
                self.doc.edit(format!("import sample {name}"), |s| {
                    s.instruments.push(inst);
                    match track {
                        Some(t) => s.tracks[t].instrument = Some(id),
                        None => {
                            let ch = (n % 15) as u8 + if n % 15 >= 9 { 1 } else { 0 };
                            let mut t = score::Track::new(name.clone(), ch, 0);
                            t.instrument = Some(id);
                            s.tracks.push(t);
                        }
                    }
                });
                self.selected = Some(track.unwrap_or(n));
                self.tracks_ui.scroll_to_selected = true;
                self.set_status(format!("Imported {file} as sound \"{name}\"; it is copied beside the song when you save"));
            }
        }
        self.doc.reload_missing_samples();
    }

    /// A file dropped on the window (desktop): a WAV becomes a new sample
    /// instrument on a new track; a song opens.
    pub fn dropped_file(&mut self, path: PathBuf) {
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        match ext.as_str() {
            "wav" => self.import_sample(path, SampleTarget::default()),
            "score" | "mid" | "midi" => self.open(path),
            _ => self.set_status(format!("Drop a .wav to import it as a sample, or a .score / .mid to open it ({} is neither)", path.display())),
        }
    }
}

/// The sample row: file name and a Sample… button that replaces it.
fn sample_row(ui: &mut egui::Ui, app: &mut App, inst: &Instrument, label: &str, path: Option<&str>, key: Option<u8>) {
    let touch = crate::platform::touch_first();
    ui.horizontal(|ui| {
        ui.label(label);
        let shown = path.map(short).unwrap_or_else(|| "(none)".into());
        let missing = path.map(|p| chips::sample::probe_wav(&score::resolve_sample_path(app.doc.sample_base().as_deref(), p)).is_err()).unwrap_or(false);
        let text = RichText::new(&shown).monospace();
        let r = ui.label(if missing { text.color(crate::theme::REC) } else { text });
        if let Some(p) = path {
            r.on_hover_text(if missing { format!("{p}: missing or unreadable, plays silence") } else { p.to_string() });
        }
        let h = if touch { 28.0 } else { 0.0 };
        if ui.add(egui::Button::new("Sample…").min_size(egui::vec2(0.0, h))).on_hover_text("Pick a WAV file (copied beside the song when you save)").clicked() {
            app.sample_dialog(SampleTarget { inst: Some(inst.id), key, track: None });
        }
    });
}

/// Controls of a sampler instrument, or of an NES DMC one (`dmc`): the
/// sample (or the kit's per-key samples), root, loop, gain or DPCM rate.
pub fn sample_controls(ui: &mut egui::Ui, app: &mut App, inst: &Instrument, dmc: bool) {
    let id = inst.id;
    let kit = inst.get("kit") == Some("sample");
    let mut as_kit = kit;
    if ui.checkbox(&mut as_kit, "Kit of samples (one WAV per drum key)").changed() {
        app.set_inst_param(id, "kit", as_kit.then(|| "sample".to_string()));
    }
    if kit {
        let refs: Vec<(u8, String)> = inst.sample_refs().into_iter().filter_map(|(k, p)| Some((k?, p.to_string()))).collect();
        for (k, p) in &refs {
            ui.horizontal(|ui| {
                let name = score::notes::drum_name(*k).unwrap_or("?");
                sample_row(ui, app, inst, &format!("{name:<7}"), Some(p), Some(*k));
                if dmc {
                    let rk = format!("{name}_rate");
                    let cur = inst.get(&rk).or(inst.get("rate")).and_then(|r| r.parse::<u8>().ok()).unwrap_or(15);
                    if let Some(r) = rate_combo(ui, &format!("rate{id}_{k}"), cur) {
                        app.set_inst_param(id, &rk, Some(r.to_string()));
                    }
                }
                let h = if crate::platform::touch_first() { 28.0 } else { 0.0 };
                if ui.add(egui::Button::new("x").min_size(egui::vec2(h, h))).on_hover_text("Remove this drum").clicked() {
                    app.set_inst_param(id, name, None);
                }
            });
        }
        ui.menu_button("+ Drum…", |ui| {
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                for (d, name) in score::notes::DRUM_NAMES {
                    if refs.iter().any(|(k, _)| k == d) {
                        continue;
                    }
                    if ui.button(format!("{d}  {name}")).clicked() {
                        app.sample_dialog(SampleTarget { inst: Some(id), key: Some(*d), track: None });
                        ui.close();
                    }
                }
            });
        });
        if refs.is_empty() {
            ui.label(RichText::new("Add a drum, then pick its WAV. Each plays once at its own speed.").small().color(TEXT_DIM));
        }
    } else {
        sample_row(ui, app, inst, "Sample", inst.get("sample"), None);
        let root = sample_root(app.doc.song(), id);
        let mut r = root as i32;
        ui.horizontal(|ui| {
            ui.label("Root");
            ui.add(egui::DragValue::new(&mut r).range(0..=127).custom_formatter(|v, _| score::notes::note_name(v as u8)).speed(0.2)).on_hover_text("The key at which the sample plays at its own speed");
        });
        if r as u8 != root {
            app.set_inst_param(id, "root", Some(score::notes::note_name(r as u8)));
        }
        let looping = inst.get("loop").map(|l| l != "0").unwrap_or(false);
        let mut on = looping;
        ui.horizontal(|ui| {
            if ui.checkbox(&mut on, "Loop while held").changed() {
                app.set_inst_param(id, "loop", on.then(|| "1".to_string()));
            }
            if let Some(l) = inst.get("loop").filter(|l| l.contains('-')) {
                ui.label(RichText::new(format!("frames {l}")).small().color(TEXT_DIM));
            }
        });
    }
    if dmc {
        if inst.get("voice") == Some("dpcm") {
            let cur = inst.get("rate").and_then(|r| r.parse::<u8>().ok()).unwrap_or(15);
            ui.horizontal(|ui| {
                ui.label(if kit { "Default rate" } else { "Rate" });
                if let Some(r) = rate_combo(ui, &format!("rate{id}"), cur) {
                    app.set_inst_param(id, "rate", Some(r.to_string()));
                }
            });
            ui.label(RichText::new("1-bit delta at a hardware rate. Lower rates sound grittier and leave room for pitching up.").small().color(TEXT_DIM));
        } else {
            ui.label(RichText::new("7-bit PCM at the file's own rate, as games wrote it to $4011.").small().color(TEXT_DIM));
        }
    } else {
        let gain = inst.get("gain").and_then(|g| g.parse::<f32>().ok()).unwrap_or(100.0);
        let mut g = gain;
        if ui.add(egui::Slider::new(&mut g, 0.0..=200.0).text("gain").suffix(" %")).changed() {
            app.set_inst_param(id, "gain", Some(format!("{g:.0}")));
        }
    }
}

/// The 16 DPCM rates as a combo box: `15  33.1 kHz`.
fn rate_combo(ui: &mut egui::Ui, salt: &str, cur: u8) -> Option<u8> {
    let mut pick = None;
    let label = |r: u8| format!("{r}  {:.1} kHz", chips::sample::dpcm_rate_hz(r) / 1000.0);
    egui::ComboBox::from_id_salt(salt).selected_text(label(cur)).width(96.0).show_ui(ui, |ui| {
        for r in (0..16u8).rev() {
            if ui.selectable_label(r == cur, label(r)).clicked() {
                pick = Some(r);
            }
        }
    });
    pick
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let (_eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.load_song(engine::presets::new_song("nes"), None, String::new());
        app
    }

    fn wav(dir: &Path, name: &str) -> PathBuf {
        let data: Vec<u8> = (0..200i16).flat_map(|i| (i * 100).to_le_bytes()).collect();
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&22050u32.to_le_bytes());
        b.extend_from_slice(&44100u32.to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(data.len() as u32).to_le_bytes());
        b.extend_from_slice(&data);
        let p = dir.join(name);
        std::fs::write(&p, b).unwrap();
        p
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("retromusiclab-samples-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn import_makes_a_sound_and_a_track_and_saving_copies_the_file() {
        let dir = scratch("import");
        let src = wav(&dir, "Kick 01.wav");
        let mut a = app();
        let tracks = a.doc.song().tracks.len();
        a.dropped_file(src.clone());
        let song = a.doc.song();
        assert_eq!(song.tracks.len(), tracks + 1, "a new track");
        let inst = song.instruments.last().unwrap();
        assert_eq!(inst.name, "kick 01");
        assert_eq!(inst.chip(), Some("sampler"));
        assert_eq!(song.tracks.last().unwrap().instrument, Some(inst.id));
        assert_eq!(a.selected, Some(tracks));
        let id = inst.id;
        assert_eq!(sample_instruments(song).len(), 1);
        // the playable carries the decoded sample
        let p = a.doc.playable();
        assert!(p.defs.iter().find(|d| d.id == id).unwrap().sample.as_ref().unwrap().data.is_some());
        // saving copies it beside the score
        let out = dir.join("songs");
        std::fs::create_dir_all(&out).unwrap();
        a.save_to(out.join("tune.score"));
        assert!(out.join("tune.samples/Kick 01.wav").is_file());
        assert_eq!(a.doc.song().instrument(id).unwrap().get("sample"), Some("tune.samples/Kick 01.wav"));
        let text = std::fs::read_to_string(out.join("tune.score")).unwrap();
        assert!(text.contains("sample=\"tune.samples/Kick 01.wav\""), "{text}");
        let back = score::parse_score(&text).unwrap();
        assert_eq!(back.instrument(id).unwrap().get("sample"), Some("tune.samples/Kick 01.wav"));
        // a kit key and a replacement go into the named instrument
        let snare = wav(&dir, "snare.wav");
        a.import_sample(snare.clone(), SampleTarget { inst: Some(id), key: Some(38), track: None });
        assert!(a.doc.song().instrument(id).unwrap().get("Snare").is_some());
        // a file that is not a WAV changes nothing
        std::fs::write(dir.join("bad.wav"), b"nope").unwrap();
        let before = a.doc.song().clone();
        a.import_sample(dir.join("bad.wav"), SampleTarget::default());
        assert_eq!(*a.doc.song(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
