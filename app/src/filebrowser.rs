//! In-app file browser, used where no native file dialog exists (Android).
//! One egui window: current folder, Up, folders and matching files, a name
//! field for saving, Open/Save and Cancel. Picking a file hands the path to the
//! same `App` methods the native dialogs use (`open`, `save_to`, ...).

use crate::App;
use egui::RichText;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FilePurpose {
    OpenSong,
    SaveSong,
    ExportMidi,
    /// File > Export > Audio: the name's extension picks the format.
    ExportAudio,
    /// File > Export > Stems: the name is a new folder for the stems.
    ExportStems,
    ExportNsf,
    LoadSf2,
    /// A WAV for a sample instrument (the Sample… buttons, File > Import sample).
    Sample(crate::samples_ui::SampleTarget),
}

impl FilePurpose {
    fn title(self) -> &'static str {
        match self {
            FilePurpose::OpenSong => "Open song",
            FilePurpose::SaveSong => "Save song as",
            FilePurpose::ExportMidi => "Export MIDI file",
            FilePurpose::ExportAudio => "Export audio",
            FilePurpose::ExportStems => "Export stems into a folder",
            FilePurpose::ExportNsf => "Export NSF (NES music)",
            FilePurpose::LoadSf2 => "Load SoundFont",
            FilePurpose::Sample(_) => "Import sample (WAV)",
        }
    }
    fn saves(self) -> bool {
        matches!(self, FilePurpose::SaveSong | FilePurpose::ExportMidi | FilePurpose::ExportAudio | FilePurpose::ExportStems | FilePurpose::ExportNsf)
    }
    fn extensions(self) -> &'static [&'static str] {
        match self {
            // the formats this build writes (the Android build: FLAC and WAV)
            FilePurpose::ExportAudio | FilePurpose::ExportStems => {
                if cfg!(target_os = "android") {
                    &["flac", "wav"]
                } else {
                    &["flac", "mp3", "ogg", "wav"]
                }
            }
            FilePurpose::OpenSong => &["score", "mid", "midi"],
            FilePurpose::SaveSong => &["score"],
            FilePurpose::ExportMidi => &["mid"],
            FilePurpose::ExportNsf => &["nsf"],
            FilePurpose::LoadSf2 => &["sf2"],
            FilePurpose::Sample(_) => &["wav"],
        }
    }
    fn default_ext(self) -> &'static str {
        self.extensions()[0]
    }
    /// The purpose writes audio: the window offers the formats as buttons.
    fn audio(self) -> bool {
        matches!(self, FilePurpose::ExportAudio | FilePurpose::ExportStems)
    }
}

pub struct FileBrowser {
    pub purpose: FilePurpose,
    pub dir: PathBuf,
    pub name: String,
    folders: Vec<String>,
    files: Vec<String>,
    error: Option<String>,
    /// Lowest folder the user may go up to (the app's documents root).
    root: PathBuf,
}

impl FileBrowser {
    pub fn new(purpose: FilePurpose, dir: PathBuf, name: String) -> FileBrowser {
        let mut b = FileBrowser { purpose, root: dir.clone(), dir, name, folders: vec![], files: vec![], error: None };
        b.refresh();
        b
    }

    fn refresh(&mut self) {
        self.folders.clear();
        self.files.clear();
        self.error = None;
        let _ = std::fs::create_dir_all(&self.dir);
        match std::fs::read_dir(&self.dir) {
            Ok(rd) => {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if name.starts_with('.') {
                        continue;
                    }
                    let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                    if is_dir {
                        self.folders.push(name);
                    } else if Path::new(&name).extension().map(|x| self.purpose.extensions().iter().any(|e| x.eq_ignore_ascii_case(e))).unwrap_or(false) {
                        self.files.push(name);
                    }
                }
                self.folders.sort_by_key(|a| a.to_lowercase());
                self.files.sort_by_key(|a| a.to_lowercase());
            }
            Err(e) => self.error = Some(format!("{}: {e}", self.dir.display())),
        }
    }

    fn can_go_up(&self) -> bool {
        self.dir != self.root && self.dir.parent().is_some()
    }
}

impl App {
    /// Open the browser for `purpose`, starting in the folder of the current
    /// song (inside the documents root) or the documents root itself.
    pub fn browse(&mut self, purpose: FilePurpose) {
        let root = crate::platform::documents_dir().unwrap_or_else(|| PathBuf::from("."));
        let dir = self
            .doc
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .filter(|d| d.starts_with(&root))
            .map(Path::to_path_buf)
            .unwrap_or_else(|| root.clone());
        let stem = self.doc.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "song".into());
        let name = match purpose {
            FilePurpose::ExportAudio => format!("{stem}.{}", self.settings.audio_format.ext()),
            FilePurpose::ExportStems => format!("{stem} stems"),
            p if p.saves() => format!("{stem}.{}", p.default_ext()),
            _ => String::new(),
        };
        self.browser = Some(FileBrowser::new(purpose, dir, name));
    }

    /// Draw the browser window (if open) and dispatch the picked path.
    pub fn file_browser_window(&mut self, ctx: &egui::Context) {
        let Some(mut b) = self.browser.take() else { return };
        let mut picked: Option<PathBuf> = None;
        let mut close = false;
        let mut go: Option<PathBuf> = None;
        let mut open = true;
        let mut fmt = self.settings.audio_format;
        egui::Window::new(b.purpose.title())
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(540.0)
            // high on the screen: the soft keyboard covers the lower half
            .anchor(egui::Align2::CENTER_TOP, [0.0, 36.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.add_enabled(b.can_go_up(), egui::Button::new("Up")).clicked() {
                        go = b.dir.parent().map(Path::to_path_buf);
                    }
                    let shown = b.dir.strip_prefix(&b.root).map(|r| if r.as_os_str().is_empty() { "Retro Music Lab".to_string() } else { format!("Retro Music Lab/{}", r.display()) }).unwrap_or_else(|_| b.dir.display().to_string());
                    ui.label(RichText::new(shown).monospace().color(crate::theme::TEXT_DIM));
                });
                if let Some(e) = &b.error {
                    ui.colored_label(crate::theme::REC, e);
                }
                // the name field sits above the list so it stays visible with
                // the soft keyboard up
                if b.purpose.audio() {
                    // the formats as buttons, so a finger need not type the extension
                    ui.horizontal(|ui| {
                        ui.label(if b.purpose == FilePurpose::ExportStems { "Stems as" } else { "Format" });
                        for f in crate::encode::AudioFormat::available_list() {
                            if ui.add(egui::Button::selectable(fmt == f, f.name()).min_size(egui::vec2(64.0, 30.0))).clicked() {
                                fmt = f;
                                if b.purpose == FilePurpose::ExportAudio {
                                    let stem = Path::new(b.name.trim()).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "song".into());
                                    b.name = format!("{stem}.{}", f.ext());
                                }
                            }
                        }
                    });
                }
                if b.purpose.saves() {
                    ui.horizontal(|ui| {
                        ui.label(if b.purpose == FilePurpose::ExportStems { "Folder" } else { "Name" });
                        let r = ui.add(egui::TextEdit::singleline(&mut b.name).desired_width(ui.available_width() - 8.0));
                        if (r.lost_focus() || r.has_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !b.name.trim().is_empty() {
                            picked = Some(b.dir.join(b.name.trim()));
                        }
                    });
                }
                ui.separator();
                // a fixed list height: sizing it from the window's own height
                // would grow the window every frame
                let list_h = (ctx.content_rect().height() * 0.45).clamp(160.0, 420.0);
                egui::ScrollArea::vertical().max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
                    for f in &b.folders {
                        if ui.add(egui::Button::new(format!("▸ {f}")).frame(false).min_size(egui::vec2(ui.available_width(), 28.0))).clicked() {
                            go = Some(b.dir.join(f));
                        }
                    }
                    for f in &b.files {
                        let sel = b.name == *f;
                        let r = ui.add(egui::Button::selectable(sel, f).min_size(egui::vec2(ui.available_width(), 28.0)));
                        if r.clicked() {
                            b.name = f.clone();
                            if !b.purpose.saves() {
                                picked = Some(b.dir.join(f));
                            }
                        }
                        if r.double_clicked() {
                            picked = Some(b.dir.join(f));
                        }
                    }
                    if b.folders.is_empty() && b.files.is_empty() {
                        ui.label(RichText::new(format!("No {} files here. Copy files into Android/data/com.cbravo.retromusiclab/files/ with a file manager or adb.", b.purpose.extensions().join("/"))).small().color(crate::theme::TEXT_DIM));
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    let label = if b.purpose.saves() { "Save" } else { "Open" };
                    let ok = !b.name.trim().is_empty();
                    if ui.add_enabled(ok, egui::Button::new(label).min_size(egui::vec2(90.0, 30.0))).clicked() {
                        picked = Some(b.dir.join(b.name.trim()));
                    }
                    if ui.add(egui::Button::new("Cancel").min_size(egui::vec2(90.0, 30.0))).clicked() {
                        close = true;
                    }
                    if b.purpose.saves() && ui.button("New folder").clicked() {
                        let mut n = 1;
                        let mut p = b.dir.join("folder");
                        while p.exists() {
                            n += 1;
                            p = b.dir.join(format!("folder {n}"));
                        }
                        let _ = std::fs::create_dir_all(&p);
                        go = Some(b.dir.clone());
                    }
                });
            });
        if let Some(d) = go {
            b.dir = d;
            b.refresh();
        }
        if fmt != self.settings.audio_format {
            self.settings.audio_format = fmt;
            self.save_settings();
        }
        if let Some(mut p) = picked {
            if b.purpose.saves() && !b.purpose.audio() && p.extension().is_none() {
                p.set_extension(b.purpose.default_ext());
            }
            match b.purpose {
                FilePurpose::OpenSong => self.open(p),
                FilePurpose::SaveSong => self.save_to(p),
                FilePurpose::ExportMidi => self.export_midi_to(p),
                FilePurpose::ExportAudio => self.export_audio_to(p),
                FilePurpose::ExportStems => self.export_stems_to(p),
                FilePurpose::ExportNsf => self.export_nsf_to(p),
                FilePurpose::LoadSf2 => self.set_soundfont(p),
                FilePurpose::Sample(t) => self.import_sample(p, t),
            }
            return;
        }
        if !close && open {
            self.browser = Some(b);
        }
    }
}
