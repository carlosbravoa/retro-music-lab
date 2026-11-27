//! Window layout: menu bar, transport, arrangement strip, track list, tabbed
//! side panel (Sound / Assist / Song), roll or grid, keyboard strip, status.

use crate::grid::GridAction;
use crate::roll::RollAction;
use crate::theme::{self, ACCENT, REC, TEXT_DIM};
use crate::{App, Quant, View};
use egui::{Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use engine::Command;
use score::{Instrument, Note, Tick};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RightTab {
    Sound,
    Assist,
    Song,
    /// App-wide things, not saved in the song: sound output, MIDI input,
    /// SoundFont, the agent server.
    Setup,
}

#[derive(Default)]
pub struct UiState {
    pub tab: Option<RightTab>,
    pub show_help: bool,
    pub show_keys: bool,
    pub show_scope: bool,
    /// Two octaves of finger-sized keys with octave buttons (touch screens).
    pub big_keys: bool,
    /// Tint the roll rows of the song key's scale.
    pub key_rows: bool,
    /// Show context hints in the status bar once the last message is old.
    pub hints: bool,
    /// Pads tab of the bottom dock (View > Pads).
    pub show_pads: bool,
    /// Channels tab of the bottom dock: every chip channel and what is on it
    /// (View > Channels).
    pub show_channels: bool,
    /// Mixer tab of the bottom dock: a strip per track (View > Mixer).
    pub show_mixer: bool,
    /// Pitch bend ribbon and mod wheel beside the piano (View > Wheels).
    pub show_wheels: bool,
    /// Check song tab of the bottom dock (View > Check song, or the status
    /// bar verdict).
    pub show_check: bool,
    /// The dock's active tab (one of those shown; see `dock.rs`).
    pub dock_tab: crate::dock::Tab,
    /// The dock shows its active tab's body; collapsed to its tab row when false.
    pub dock_open: bool,
    /// Height of the Check song list as last drawn (the panel sizes to it).
    pub check_content_h: Option<f32>,
    /// Widths of the transport bar's two groups as last drawn, to decide
    /// between one row and two.
    pub transport_w: [f32; 2],
    /// Pads edit mode: a tap or click on a pad opens its sound menu.
    pub pads_edit: bool,
    /// Pad held with the mouse.
    pub pad_mouse: Option<usize>,
    /// Note repeat for every pad (the touch answer to Shift+pad).
    pub pads_repeat: bool,
    pub template_dialog: Option<(String, bool)>,
    pub templates: Vec<(String, PathBuf)>,
    pub mcp_url: String,
    pub about: bool,
    /// Song tab tempo list: the change being dragged or typed (tick, bpm),
    /// committed as one undo step when the drag ends or the field loses focus.
    pub tempo_edit: Option<(Tick, f64)>,
    /// Song tab: the signature being edited in a time change's menu, and
    /// the pickup's beats in the Pickup… menu.
    pub time_buf: Option<score::TimeSig>,
    pub pickup_buf: Option<f64>,
}

#[cfg(not(target_os = "android"))]
fn song_filter() -> rfd::FileDialog {
    rfd::FileDialog::new().add_filter("Retro Music Lab song / MIDI", &["score", "mid", "midi"]).add_filter("All files", &["*"])
}

/// Whether the transport bar takes two rows: always on touch screens, and
/// whenever its two groups (widths as last drawn, 0 before the first frame)
/// do not fit side by side in `avail` points.
pub fn transport_two_rows(touch: bool, avail: f32, w1: f32, w2: f32, gap: f32) -> bool {
    // the separator between the groups, and room for a short meter
    touch || w1 + w2 + 3.0 * gap + 2.0 + 28.0 > avail
}

/// Menu label with its shortcut, which a touch screen has no use for.
fn sc(label: &str, key: &str) -> String {
    if crate::platform::touch_first() {
        label.to_string()
    } else {
        format!("{label:<18}{key}")
    }
}

/// Short chip name for the status bar.
fn chip_short_name(chip: &str) -> &'static str {
    match chip {
        "nes" => "NES",
        "gameboy" => "GB",
        "c64" => "SID",
        "atari" => "POKEY",
        _ => "GM",
    }
}

/// A dim small monospace label exactly `chars` characters wide, so a value
/// that changes length does not move what is laid out next to it.
fn fixed_label(ui: &mut egui::Ui, text: &str, chars: usize, align: egui::Align) -> egui::Response {
    let size = ui.style().text_styles.get(&egui::TextStyle::Small).map(|f| f.size).unwrap_or(10.0);
    let font = egui::FontId::monospace(size);
    let w = ui.fonts_mut(|f| f.glyph_width(&font, '0')) * chars as f32;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, ui.text_style_height(&egui::TextStyle::Small)), Sense::hover());
    let (pos, anchor) = if align == egui::Align::Max { (rect.right_center(), egui::Align2::RIGHT_CENTER) } else { (rect.left_center(), egui::Align2::LEFT_CENTER) };
    ui.painter().text(pos, anchor, text, font, TEXT_DIM);
    resp
}

impl App {
    /// Loop the bars spanned by the selected notes.
    pub fn loop_selection(&mut self) {
        let Some(ti) = self.selected else { return };
        let song = self.doc.song();
        let t = &song.tracks[ti];
        let sel: Vec<&Note> = self.roll.selection.iter().filter_map(|i| t.notes.get(*i)).collect();
        if sel.is_empty() {
            return;
        }
        let lo = song.bar_start(sel.iter().map(|n| n.start).min().unwrap());
        let end = sel.iter().map(|n| n.end()).max().unwrap().max(lo + 1);
        let hi = song.tick_of_bar(song.bar_at(end - 1) + 1);
        self.loop_custom = Some((lo, hi));
        self.looping = true;
        self.apply_loop();
        self.seek_src(lo);
        let (b0, _) = self.doc.song().bar_beat(lo);
        let (b1, _) = self.doc.song().bar_beat(hi - 1);
        self.set_status(format!("Looping bars {b0}-{b1}"));
    }

    pub fn tab(&self) -> RightTab {
        self.uist.tab.unwrap_or(RightTab::Sound)
    }

    pub fn add_track(&mut self) {
        let n = self.doc.song().tracks.len();
        let inst = self.selected.and_then(|i| self.doc.song().tracks.get(i)).and_then(|t| t.instrument).or_else(|| self.doc.song().instruments.first().map(|i| i.id));
        self.doc.edit("add track", |s| {
            let mut t = score::Track::new(format!("Track {}", n + 1), (n % 15) as u8 + if n % 15 >= 9 { 1 } else { 0 }, 80);
            t.instrument = inst;
            s.tracks.push(t);
        });
        self.selected = Some(n);
        self.tracks_ui.scroll_to_selected = true;
    }

    /// Push effective mute/solo state without resetting the audio snapshot.
    pub fn sync_mutes(&mut self) {
        let mutes = engine::effective_mutes(self.doc.song());
        for (i, m) in mutes.into_iter().enumerate() {
            self.handle.send(Command::SetMute(i as u16, m));
        }
        self.last_sent_revision = self.doc.revision;
    }

    // ------------------------------------------------------------ file dialogs
    // Native (rfd) on the desktop; the in-app browser (filebrowser.rs) on
    // Android. Both end in the `*_to(path)` methods below.

    pub fn open_dialog(&mut self) {
        #[cfg(not(target_os = "android"))]
        {
            let mut d = song_filter();
            if let Some(p) = self.doc.path.as_ref().and_then(|p| p.parent()) {
                d = d.set_directory(p);
            }
            if let Some(p) = d.pick_file() {
                self.open(p);
            }
        }
        #[cfg(target_os = "android")]
        self.browse(crate::filebrowser::FilePurpose::OpenSong);
    }

    pub fn save_as_dialog(&mut self) {
        #[cfg(not(target_os = "android"))]
        {
            let mut d = rfd::FileDialog::new().add_filter("Retro Music Lab song", &["score"]).set_file_name(self.doc.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "song.score".into()));
            if let Some(p) = self.doc.path.as_ref().and_then(|p| p.parent()) {
                d = d.set_directory(p);
            }
            if let Some(p) = d.save_file() {
                self.save_to(p);
            }
        }
        #[cfg(target_os = "android")]
        self.browse(crate::filebrowser::FilePurpose::SaveSong);
    }

    pub fn save_to(&mut self, p: PathBuf) {
        let p = if p.extension().is_none() { p.with_extension("score") } else { p };
        match self.doc.save_as(&p) {
            Ok(()) => {
                // the slot of the old path (or the untitled one) and of the new one
                self.drop_autosave();
                self.set_status(format!("Saved {}", p.display()));
                self.path_field = p.display().to_string();
                self.settings.push_recent(&p.display().to_string());
            }
            Err(e) => self.set_status(format!("Save failed: {e}")),
        }
    }

    #[cfg(not(target_os = "android"))]
    fn export_name(&self, ext: &str) -> String {
        self.doc.path.as_ref().and_then(|p| p.file_stem()).map(|n| format!("{}.{ext}", n.to_string_lossy())).unwrap_or_else(|| format!("song.{ext}"))
    }

    pub fn export_midi_dialog(&mut self) {
        #[cfg(not(target_os = "android"))]
        if let Some(p) = rfd::FileDialog::new().add_filter("Standard MIDI file", &["mid"]).set_file_name(self.export_name("mid")).save_file() {
            self.export_midi_to(p);
        }
        #[cfg(target_os = "android")]
        self.browse(crate::filebrowser::FilePurpose::ExportMidi);
    }

    pub fn export_midi_to(&mut self, p: PathBuf) {
        // the song as it plays: repeated sections written out
        match engine::export::export_midi(self.doc.song()).map_err(|e| e.to_string()).and_then(|b| std::fs::write(&p, b).map_err(|e| e.to_string())) {
            Ok(()) => {
                self.set_status(format!("Exported {}", p.display()));
                self.tut.exported = true;
            }
            Err(e) => self.set_status(format!("MIDI export failed: {e}")),
        }
    }

    pub fn export_nsf_dialog(&mut self) {
        #[cfg(not(target_os = "android"))]
        if let Some(p) = rfd::FileDialog::new().add_filter("NES Sound Format", &["nsf"]).set_file_name(self.export_name("nsf")).save_file() {
            self.export_nsf_to(p);
        }
        #[cfg(target_os = "android")]
        self.browse(crate::filebrowser::FilePurpose::ExportNsf);
    }

    /// Write the song's NES tracks to `p` as an NSF (see `engine::nsf`) on a
    /// worker thread; the status bar then says what was left out.
    pub fn export_nsf_to(&mut self, p: PathBuf) {
        if self.nsf_job.is_some() {
            self.set_status("An NSF export is already running");
            return;
        }
        let p = if p.extension().is_none() { p.with_extension("nsf") } else { p };
        let (song, score, out) = (self.doc.song().clone(), self.doc.path.clone(), p.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let res = engine::nsf::export(&song, score.as_deref()).and_then(|e| std::fs::write(&out, &e.nsf.bytes).map(|_| e).map_err(|err| err.to_string()));
            let _ = tx.send(res);
        });
        self.set_status(format!("Writing {} …", p.display()));
        self.nsf_job = Some((p, rx));
    }

    /// Called every frame: the result of a running NSF export.
    pub fn poll_nsf_export(&mut self, ctx: &egui::Context) {
        let Some((path, rx)) = &self.nsf_job else { return };
        let res = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("the export thread stopped".into()),
        };
        let path = path.clone();
        self.nsf_job = None;
        match res {
            Ok(e) => {
                self.set_status(crate::nsf_summary(&path, &e));
                self.tut.exported = true;
            }
            Err(e) => self.set_status(format!("NSF export failed: {e}")),
        }
    }

    /// What an audio export in `format` writes, from the Export menu's choices.
    pub fn export_settings(&self, format: crate::encode::AudioFormat) -> crate::render::ExportSettings {
        crate::render::ExportSettings { enc: crate::encode::EncodeOptions { format, bits: if self.settings.wav_bits == 24 { 24 } else { 16 }, quality: self.settings.export_quality }, normalize: self.settings.normalize_exports }
    }

    /// File > Export > Audio: a save dialog whose file name's extension
    /// picks the format (the last one used is the default).
    pub fn export_audio_dialog(&mut self) {
        #[cfg(not(target_os = "android"))]
        {
            let last = self.settings.audio_format;
            let mut d = rfd::FileDialog::new();
            // the last format's filter first, so the dialog starts on it
            for f in std::iter::once(last).chain(crate::encode::AudioFormat::available_list().into_iter().filter(|f| *f != last)) {
                d = d.add_filter(format!("{} audio", f.name()), &[f.ext()]);
            }
            if let Some(p) = d.set_file_name(self.export_name(last.ext())).save_file() {
                self.export_audio_to(p);
            }
        }
        #[cfg(target_os = "android")]
        self.browse(crate::filebrowser::FilePurpose::ExportAudio);
    }

    /// Start rendering the song to `p` on a worker thread, in the format its
    /// extension names (none: the last format used); the status bar shows
    /// the progress and then the length, peak and size ([`App::poll_export`]).
    pub fn export_audio_to(&mut self, mut p: PathBuf) {
        if self.export_job.is_some() {
            self.set_status("An audio export is already running");
            return;
        }
        if p.extension().is_none() {
            p.set_extension(self.settings.audio_format.ext());
        }
        let format = match crate::encode::AudioFormat::for_path(&p) {
            Ok(f) => f,
            Err(e) => {
                self.set_status(format!("Audio export: {e}"));
                return;
            }
        };
        if self.settings.audio_format != format {
            self.settings.audio_format = format;
            self.save_settings();
        }
        self.set_status(format!("Rendering {} …", p.display()));
        self.export_job = Some(crate::render::ExportJob::start(self.doc.song().clone(), crate::render::ExportTarget::File(p), self.doc.path.clone(), self.export_settings(format)));
    }

    /// File > Export > Stems: pick a folder; one file per playing track goes
    /// into it, in the last audio export's format.
    pub fn export_stems_dialog(&mut self) {
        #[cfg(not(target_os = "android"))]
        {
            let mut d = rfd::FileDialog::new().set_title(format!("Folder for the {} stems", self.settings.audio_format.name()));
            if let Some(dir) = self.doc.path.as_ref().and_then(|p| p.parent()) {
                d = d.set_directory(dir);
            }
            if let Some(dir) = d.pick_folder() {
                self.export_stems_to(dir);
            }
        }
        #[cfg(target_os = "android")]
        self.browse(crate::filebrowser::FilePurpose::ExportStems);
    }

    /// Start writing the stems into `dir` (created when missing).
    pub fn export_stems_to(&mut self, dir: PathBuf) {
        if self.export_job.is_some() {
            self.set_status("An audio export is already running");
            return;
        }
        let format = self.settings.audio_format;
        self.set_status(format!("Rendering stems into {} …", dir.display()));
        self.export_job = Some(crate::render::ExportJob::start(self.doc.song().clone(), crate::render::ExportTarget::Stems(dir), self.doc.path.clone(), self.export_settings(format)));
    }

    /// Called every frame: progress of a running audio export, then its result.
    pub fn poll_export(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.export_job else { return };
        match job.poll() {
            None => {
                let msg = format!("Rendering {}: {}%", job.name(), job.percent());
                if self.status_line != msg {
                    self.set_status(msg);
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            Some(res) => {
                let target = job.target.clone();
                self.export_job = None;
                match res {
                    Ok(done) => {
                        self.set_status(done.summary(&target));
                        self.tut.exported = true;
                    }
                    Err(e) => self.set_status(format!("Audio export failed: {e}")),
                }
            }
        }
    }

    pub fn load_soundfont_dialog(&mut self) {
        #[cfg(not(target_os = "android"))]
        if let Some(p) = rfd::FileDialog::new().add_filter("SoundFont", &["sf2"]).pick_file() {
            self.set_soundfont(p);
        }
        #[cfg(target_os = "android")]
        self.browse(crate::filebrowser::FilePurpose::LoadSf2);
    }

    pub fn set_soundfont(&mut self, p: PathBuf) {
        self.settings.soundfont = p.display().to_string();
        self.settings.save();
        self.load_soundfont(p);
        self.set_status("Loading SoundFont…");
    }

    pub fn ui(&mut self, ctx: &egui::Context) {
        if let Some(text) = self.clipboard_out.take() {
            ctx.copy_text(text);
        }
        self.poll_midi_devices();
        self.poll_midi_in();
        self.poll_soundfont();
        self.poll_pads();
        self.poll_audition();
        self.poll_autosave();
        self.update_recovery();
        self.poll_export(ctx);
        self.poll_nsf_export(ctx);
        self.poll_tutorial();
        // the loop as the transport plays it (played ticks)
        self.roll.loop_range = if self.looping { self.loop_sent } else { None };
        let playing = self.handle.status.is_playing();
        // the transport counts played ticks; views edit written ones
        let played = self.handle.status.position();
        let repeats = self.repeats();
        let pos = repeats.to_source(played).0;

        // Safe area (Android cutout / system bars): spacer panels claimed first.
        let ins = crate::platform::insets();
        if ins.iter().any(|v| *v > 0) {
            let ppp = ctx.pixels_per_point();
            let bg = egui::Frame::NONE.fill(theme::BG);
            if ins[1] > 0 {
                egui::TopBottomPanel::top("inset_top").frame(bg).exact_height(ins[1] as f32 / ppp).show(ctx, |_| {});
            }
            if ins[3] > 0 {
                egui::TopBottomPanel::bottom("inset_bottom").frame(bg).exact_height(ins[3] as f32 / ppp).show(ctx, |_| {});
            }
            if ins[0] > 0 {
                egui::SidePanel::left("inset_left").frame(bg).exact_width(ins[0] as f32 / ppp).resizable(false).show(ctx, |_| {});
            }
            if ins[2] > 0 {
                egui::SidePanel::right("inset_right").frame(bg).exact_width(ins[2] as f32 / ppp).resizable(false).show(ctx, |_| {});
            }
        }

        // ---------------------------------------------------------- menu bar
        egui::TopBottomPanel::top("menu").show(ctx, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    ui.menu_button("New", |ui| {
                        if ui.button("🎹 Start jamming").on_hover_text("A looping NES beat you can play over right away").clicked() {
                            self.start_jamming();
                            ui.close();
                        }
                        ui.separator();
                        for chip in ["gm", "nes", "gameboy", "c64", "atari"] {
                            if ui.button(chips::presets::chip_display_name(chip)).clicked() {
                                let song = engine::presets::start_song(chip);
                                self.load_song(song, None, format!("New {} song", chips::presets::chip_display_name(chip)));
                                ui.close();
                            }
                        }
                        ui.separator();
                        ui.label(RichText::new("Demos").small().color(TEXT_DIM));
                        for chip in ["gm", "nes", "gameboy", "c64", "atari"] {
                            if ui.button(format!("Demo: {}", chips::presets::chip_display_name(chip))).clicked() {
                                self.load_song(engine::presets::demo_song(chip), None, format!("Demo song for {}", chips::presets::chip_display_name(chip)));
                                ui.close();
                            }
                        }
                    });
                    ui.menu_button("New from template", |ui| {
                        if self.uist.templates.is_empty() {
                            self.uist.templates = crate::library::list_templates();
                        }
                        if self.uist.templates.is_empty() {
                            ui.label(RichText::new("no templates yet (File > Save as template)").small().color(TEXT_DIM));
                        }
                        let list = self.uist.templates.clone();
                        for (name, path) in list {
                            if ui.button(&name).clicked() {
                                match crate::library::load_template(&path) {
                                    Ok(song) => self.load_song(song, None, format!("New song from template {name}")),
                                    Err(e) => self.set_status(format!("Template failed: {e}")),
                                }
                                ui.close();
                            }
                        }
                    });
                    ui.separator();
                    if ui.button("Open…").clicked() {
                        ui.close();
                        self.open_dialog();
                    }
                    ui.menu_button("Open recent", |ui| {
                        let recent = self.settings.recent.clone();
                        let unsaved = self.leftover_slots();
                        if recent.is_empty() && unsaved.is_empty() {
                            ui.label(RichText::new("empty").small().color(TEXT_DIM));
                        }
                        for r in recent {
                            if ui.button(&r).clicked() {
                                self.open(PathBuf::from(&r));
                                ui.close();
                            }
                        }
                        if !unsaved.is_empty() {
                            ui.separator();
                            for s in unsaved {
                                if ui.button(s.label()).on_hover_text("Autosaved changes that were never saved; opens them (Save keeps them)").clicked() {
                                    self.open_slot(&s);
                                    ui.close();
                                }
                            }
                        }
                    });
                    if ui.button(sc("Save", "Ctrl+S")).clicked() {
                        ui.close();
                        if self.doc.path.is_some() {
                            self.save();
                        } else {
                            self.save_as_dialog();
                        }
                    }
                    if ui.button("Save as…").clicked() {
                        ui.close();
                        self.save_as_dialog();
                    }
                    if ui.add_enabled(self.doc.dirty && self.doc.path.is_some(), egui::Button::new("Revert to saved")).on_hover_text("Drop the unsaved changes and reload the file").clicked() {
                        ui.close();
                        self.revert_to_saved();
                    }
                    if ui.button("Save as template…").on_hover_text("Keep the instruments and track layout for new songs").clicked() {
                        ui.close();
                        self.uist.template_dialog = Some((self.doc.song().title.clone(), false));
                    }
                    ui.separator();
                    ui.menu_button("Export", |ui| {
                        if ui.button("MIDI file…").clicked() {
                            ui.close();
                            self.export_midi_dialog();
                        }
                        let idle = self.export_job.is_none();
                        let formats = crate::encode::AudioFormat::available_list().iter().map(|f| f.name()).collect::<Vec<_>>().join(", ");
                        if ui.add_enabled(idle, egui::Button::new("Audio…")).on_hover_text(format!("Render the whole song to an audio file: {formats}. The file name's extension picks the format (the last one used is the default); in the background, the status bar shows the progress")).clicked() {
                            ui.close();
                            self.export_audio_dialog();
                        }
                        let fmt = self.settings.audio_format;
                        if ui.add_enabled(idle, egui::Button::new(format!("Stems ({})…", fmt.name()))).on_hover_text("One file per track in a folder you pick (NN Track name), each the song with that track soloed, all the same length so they line up at zero; muted tracks are skipped. The format is the last audio export's").clicked() {
                            ui.close();
                            self.export_stems_dialog();
                        }
                        let mut norm = self.settings.normalize_exports;
                        if ui.checkbox(&mut norm, "Normalise audio exports").on_hover_text("Scale an audio export so its loudest moment is at -1 dBFS (the status line says by how much; stems all get the full mix's gain); off: the mix as it plays").changed() {
                            self.settings.normalize_exports = norm;
                            self.save_settings();
                        }
                        ui.menu_button(format!("WAV bit depth: {}", self.settings.wav_bits), |ui| {
                            for bits in [16u16, 24] {
                                if ui.radio(self.settings.wav_bits == bits, format!("{bits}-bit")).on_hover_text("For WAV and FLAC exports; 24-bit keeps quiet fades finer (MP3 and OGG have no bit depth)").clicked() {
                                    self.settings.wav_bits = bits;
                                    self.save_settings();
                                    ui.close();
                                }
                            }
                        });
                        if crate::encode::AudioFormat::available_list().iter().any(|f| f.lossy()) {
                            ui.menu_button(format!("Quality: {}", self.settings.export_quality.label()), |ui| {
                                for q in crate::encode::Quality::ALL {
                                    if ui.radio(self.settings.export_quality == q, q.label()).on_hover_text(q.hint()).clicked() {
                                        self.settings.export_quality = q;
                                        self.save_settings();
                                        ui.close();
                                    }
                                }
                            });
                        }
                        ui.separator();
                        if ui.add_enabled(self.nsf_job.is_none(), egui::Button::new("NSF (NES music)…")).on_hover_text("The NES tracks as an NSF file for NES players and real hardware (General MIDI and other chips are left out; the status bar says what)").clicked() {
                            ui.close();
                            self.export_nsf_dialog();
                        }
                    });
                    if ui.button("Import sample…").on_hover_text("A WAV file becomes a new sound on a new track (desktop: or drop it on the window)").clicked() {
                        ui.close();
                        self.sample_dialog(crate::samples_ui::SampleTarget::default());
                    }
                    if ui.button("Load SoundFont…").clicked() {
                        ui.close();
                        self.load_soundfont_dialog();
                    }
                    ui.separator();
                    if ui.button("Quit").clicked() {
                        self.quit = true;
                    }
                });
                ui.menu_button("Edit", |ui| {
                    let undo_label = self.doc.undo_labels().next().map(|l| sc(&format!("Undo {l}"), "Ctrl+Z")).unwrap_or_else(|| "Undo".into());
                    if ui.add_enabled(self.doc.can_undo(), egui::Button::new(undo_label)).clicked() {
                        self.undo_steps(1);
                        ui.close();
                    }
                    let redo_label = self.doc.redo_labels().next().map(|l| sc(&format!("Redo {l}"), "Ctrl+Y")).unwrap_or_else(|| sc("Redo", "Ctrl+Y"));
                    if ui.add_enabled(self.doc.can_redo(), egui::Button::new(redo_label)).clicked() {
                        self.redo_steps(1);
                        ui.close();
                    }
                    ui.add_enabled_ui(self.doc.can_undo() || self.doc.can_redo(), |ui| {
                        ui.menu_button("History", |ui| {
                            let undos: Vec<String> = self.doc.undo_labels().take(20).map(str::to_string).collect();
                            let redos: Vec<String> = self.doc.redo_labels().take(10).map(str::to_string).collect();
                            if undos.is_empty() {
                                ui.label(RichText::new("nothing to undo").small().color(TEXT_DIM));
                            }
                            for (k, l) in undos.iter().enumerate() {
                                if ui.button(format!("↶ {l}")).on_hover_text(format!("Undo {} step{}", k + 1, if k == 0 { "" } else { "s" })).clicked() {
                                    self.undo_steps(k + 1);
                                    ui.close();
                                }
                            }
                            ui.separator();
                            if redos.is_empty() {
                                ui.label(RichText::new("nothing to redo").small().color(TEXT_DIM));
                            }
                            for (k, l) in redos.iter().enumerate() {
                                if ui.button(format!("↷ {l}")).on_hover_text(format!("Redo {} step{}", k + 1, if k == 0 { "" } else { "s" })).clicked() {
                                    self.redo_steps(k + 1);
                                    ui.close();
                                }
                            }
                        });
                    });
                    ui.separator();
                    let can_copy = self.can_copy();
                    let can_paste = self.clip.is_some() && self.selected.is_some();
                    if ui.add_enabled(can_copy, egui::Button::new(sc("Cut", "Ctrl+X"))).clicked() {
                        self.cut_selection();
                        ui.close();
                    }
                    if ui.add_enabled(can_copy, egui::Button::new(sc("Copy", "Ctrl+C"))).clicked() {
                        self.copy_selection();
                        ui.close();
                    }
                    if ui.add_enabled(can_paste, egui::Button::new(sc("Paste", "Ctrl+V"))).on_hover_text("At the start of the playhead's bar (grid: at the cursor)").clicked() {
                        if self.view == View::Grid {
                            self.paste_in_grid();
                        } else {
                            self.paste(None);
                        }
                        ui.close();
                    }
                    if ui.add_enabled(can_paste, egui::Button::new(sc("Paste at end", "Ctrl+Shift+V"))).on_hover_text("After the last note of the selected track").clicked() {
                        self.paste_at_end();
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(sc("Select all notes", "Ctrl+A")).clicked() {
                        self.select_all();
                        ui.close();
                    }
                    if ui.button(sc("Delete selection", "Del")).clicked() {
                        self.delete_selection();
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Quantize selection").clicked() {
                        self.quantize_target();
                        ui.close();
                    }
                    if ui.button("Humanize selection").clicked() {
                        self.humanize_target();
                        ui.close();
                    }
                    if ui.button("Strict chiptune").clicked() {
                        self.strict_target();
                        ui.close();
                    }
                });
                ui.menu_button("View", |ui| {
                    if ui.radio(self.view == View::Roll, sc("Piano roll", "Tab")).clicked() {
                        self.view = View::Roll;
                    }
                    if ui.radio(self.view == View::Grid, sc("Pattern grid", "Tab")).clicked() {
                        self.view = View::Grid;
                        self.grid.scroll_to_cursor = true;
                    }
                    ui.separator();
                    ui.checkbox(&mut self.uist.show_keys, "Keyboard strip");
                    // the dock's tabs: turning one on shows it open
                    use crate::dock::Tab;
                    for (t, tip) in [
                        (Tab::Pads, "A tab of the dock above the piano: 16 pads for drums, scale notes or chords; the numeric keypad plays them"),
                        (Tab::Channels, "A tab of the dock above the piano: the hardware channels of each chip and what plays on them"),
                        (Tab::Check, "A tab of the dock above the piano: what the song checker finds, with a Go button to each place (the status bar shows the verdict)"),
                        (Tab::Mixer, "A tab of the dock above the piano: a strip per track with its meter, volume, pan, reverb and chorus sends, mute and solo, and the master level"),
                    ] {
                        let mut on = self.uist.tab_shown(t);
                        if ui.checkbox(&mut on, t.title()).on_hover_text(tip).changed() {
                            self.uist.dock_set_shown(t, on);
                        }
                    }
                    ui.checkbox(&mut self.uist.big_keys, "Big piano keys (touch)");
                    ui.checkbox(&mut self.uist.show_wheels, "Wheels").on_hover_text("A pitch bend ribbon (springs back) and a mod wheel (vibrato) left of the piano; a MIDI keyboard's wheels move them too");
                    ui.checkbox(&mut self.uist.show_scope, "Oscilloscope");
                    ui.checkbox(&mut self.uist.hints, "Hints").on_hover_text("When the last message is a few seconds old, the status bar suggests what to do next");
                    ui.checkbox(&mut self.roll.show_ghosts, "Ghost notes").on_hover_text("The other tracks' notes, faint, behind the selected track's (drum tracks only with drums)");
                    ui.checkbox(&mut self.roll.show_volume, "Volume lane").on_hover_text("Volume automation of the selected track, under the velocity lane (also the Vol button there)");
                    ui.checkbox(&mut self.roll.show_pan, "Pan lane").on_hover_text("Pan automation of the selected track, left to right: every track follows it, chip tracks unless the song is strict (also the Pan button by the velocity lane)");
                    ui.checkbox(&mut self.uist.key_rows, "Shade scale rows").on_hover_text("Tint the roll rows of the notes in the song key; the tonic is a little stronger");
                    if ui.checkbox(&mut self.roll.follow_pref, "Follow playhead").changed() {
                        self.roll.follow = self.roll.follow_pref;
                    }
                    ui.separator();
                    if ui.button(sc("Zoom in", "Ctrl+wheel")).clicked() {
                        self.roll.px_per_beat = (self.roll.px_per_beat * 1.25).min(400.0);
                    }
                    if ui.button("Zoom out").clicked() {
                        self.roll.px_per_beat = (self.roll.px_per_beat / 1.25).max(8.0);
                    }
                    let mid = self.roll.view_height() * 0.5;
                    if ui.button(sc("Zoom rows in", "Ctrl+Shift+wheel")).on_hover_text("Taller piano roll rows (also Alt+wheel; pinch on a touch screen)").clicked() {
                        self.roll.zoom_rows(1.25, mid);
                    }
                    if ui.button("Zoom rows out").clicked() {
                        self.roll.zoom_rows(0.8, mid);
                    }
                    if ui.button("Fit song").clicked() {
                        self.roll.scroll_x = 0.0;
                        self.roll.px_per_beat = 48.0;
                    }
                    ui.separator();
                    if ui.button(sc(&format!("UI scale +   ({}x)", self.ui_scale), "Ctrl+=")).clicked() {
                        self.set_scale(self.ui_scale + 0.25);
                    }
                    if ui.button(sc("UI scale -", "Ctrl+-")).clicked() {
                        self.set_scale(self.ui_scale - 0.25);
                    }
                    if ui.button(sc("UI scale auto", "Ctrl+0")).clicked() {
                        self.set_scale(self.auto_scale);
                    }
                });
                ui.menu_button("Help", |ui| {
                    ui.menu_button("Tutorials", |ui| self.tutorial_menu(ui));
                    if ui.button(sc("Keyboard shortcuts", "F1")).clicked() {
                        self.uist.show_help = !self.uist.show_help;
                        ui.close();
                    }
                    if ui.button("About Retro Music Lab").clicked() {
                        self.uist.about = true;
                        ui.close();
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let title = if self.doc.song().title.is_empty() { "untitled".to_string() } else { self.doc.song().title.clone() };
                    let dirty = if self.doc.dirty { " •" } else { "" };
                    ui.label(RichText::new(format!("{title}{dirty}")).color(TEXT_DIM));
                });
            });
        });

        // ---------------------------------------------------------- welcome
        if self.doc.song().tracks.is_empty() {
            egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
                ui.label(RichText::new(&self.status_line).color(TEXT_DIM));
            });
            egui::CentralPanel::default().show(ctx, |ui| self.welcome(ui));
            self.tutorial_window(ctx);
            self.file_browser_window(ctx);
            self.help_window(ctx);
            return;
        }

        // ---------------------------------------------------------- transport
        egui::TopBottomPanel::top("transport").show(ctx, |ui| {
            ui.add_space(2.0);
            // One row when it fits (the desktop at 1280 wide); otherwise, and
            // always on touch screens, two deliberate rows: transport and
            // position, then the input tools and views. Each row still wraps
            // as a last resort, so nothing is ever clipped.
            let gap = ui.spacing().item_spacing.x;
            let [w1, w2] = self.uist.transport_w;
            let two_rows = transport_two_rows(crate::platform::touch_first(), ui.available_width(), w1, w2, gap);
            if two_rows {
                let r1 = ui.horizontal_wrapped(|ui| ui.scope(|ui| self.transport_row(ui, playing, pos, played, &repeats)).response.rect.width()).inner;
                let r2 = ui.horizontal_wrapped(|ui| {
                    let w = ui.scope(|ui| self.tools_row(ui)).response.rect.width();
                    self.transport_meter(ui);
                    w
                });
                self.uist.transport_w = [r1, r2.inner];
            } else {
                ui.horizontal(|ui| {
                    let r1 = ui.scope(|ui| self.transport_row(ui, playing, pos, played, &repeats)).response.rect.width();
                    ui.separator();
                    let r2 = ui.scope(|ui| self.tools_row(ui)).response.rect.width();
                    self.uist.transport_w = [r1, r2];
                    self.transport_meter(ui);
                });
            }
            ui.add_space(2.0);
        });

        egui::TopBottomPanel::top("arrangement").show(ctx, |ui| {
            crate::arrange_ui::arrangement_strip(ui, self);
        });

        // ---------------------------------------------------------- bottom
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            // right side first so the message on the left truncates instead
            // of running under the meters on a narrow screen
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Fixed-width fields (right to left: the last chip first), so a
                    // load going from 9 % to 10 % or a voice count changing does
                    // not shift the controls to their left. A chip the song uses
                    // keeps its field while it is silent.
                    let st = &self.handle.status;
                    let song = self.doc.song();
                    for (i, chip) in chips::presets::CHIPS.iter().enumerate().rev() {
                        let u = st.chip_units[i].load(Ordering::Relaxed);
                        if u > 0 || song.instruments.iter().any(|ins| ins.chip() == Some(chip)) {
                            let v = st.chip_voices[i].load(Ordering::Relaxed);
                            let units = if u > 1 { format!(" x{u}") } else { String::new() };
                            fixed_label(ui, &format!("{:<5}{v:>2}v{units:<4}", chip_short_name(chip)), 12, egui::Align::Min).on_hover_text(format!("{}: {v} voices sounding on {u} chip{}", chips::presets::chip_display_name(chip), if u == 1 { "" } else { "s" }));
                        }
                    }
                    ui.add_space(4.0);
                    fixed_label(ui, &format!("load {:>3}%", st.load_pct.load(Ordering::Relaxed).min(999)), 10, egui::Align::Max).on_hover_text("Audio render time, in percent of the time the sound card allows");
                    // the checker's verdict; a click shows the Check song tab
                    let (text, color) = crate::check_ui::verdict(self.check_report());
                    let b = egui::Button::new(RichText::new(format!("{text:>11}")).monospace().color(color)).frame(false).min_size(Vec2::new(0.0, if crate::platform::touch_first() { 26.0 } else { 0.0 }));
                    if ui.add(b).on_hover_text("Song check: click for the list in the Check song tab (again to collapse it)").clicked() {
                        self.uist.verdict_click();
                    }
                    if self.uist.show_scope {
                        let (r, p) = ui.allocate_painter(Vec2::new(160.0, 18.0), Sense::hover());
                        p.rect_filled(r.rect, CornerRadius::same(3), theme::BG);
                        if let Ok(sc) = self.handle.status.scope.try_lock() {
                            let n = sc.len();
                            if n > 2 {
                                let step = (n / 160).max(1);
                                let mut last: Option<Pos2> = None;
                                for (i, v) in sc.iter().step_by(step).enumerate() {
                                    let x = r.rect.min.x + i as f32 * (r.rect.width() / (n / step) as f32);
                                    let y = r.rect.center().y - v.clamp(-1.0, 1.0) * r.rect.height() * 0.48;
                                    let pt = Pos2::new(x, y);
                                    if let Some(l) = last {
                                        p.line_segment([l, pt], Stroke::new(1.0_f32, theme::OK));
                                    }
                                    last = Some(pt);
                                }
                            }
                        }
                    }
                    // keyboard / on-screen piano velocity and octave (right-to-left: vel sits right of oct)
                    let h = if crate::platform::touch_first() { 26.0 } else { 0.0 };
                    // where sound goes, when it is not only the speakers
                    if self.output_device().is_some() {
                        let missing = self.midi_out.is_none();
                        let text = if missing { "→ MIDI ?" } else { "→ MIDI" };
                        let b = egui::Button::new(RichText::new(text).small().color(if missing { theme::WARN } else { TEXT_DIM })).frame(false).min_size(Vec2::new(0.0, h));
                        if ui.add(b).on_hover_text(format!("{} (Setup tab)", self.output_text().replace("Sound output: ", "Sound goes to "))).clicked() {
                            self.uist.tab = Some(RightTab::Setup);
                        }
                    }
                    if !self.midi_in.is_empty() {
                        // MIDI activity: lit for a moment after each message
                        let lit = self.midi_in_activity.map(|t| t.elapsed().as_millis() < 120).unwrap_or(false);
                        let (r, p) = ui.allocate_painter(Vec2::new(12.0, 12.0), Sense::hover());
                        p.circle_filled(r.rect.center(), 4.0, if lit { ACCENT } else { Color32::from_gray(70) });
                        let names: Vec<&str> = self.midi_in.iter().map(|m| m.name.as_str()).collect();
                        r.on_hover_text(format!("MIDI in: {}", names.join(", ")));
                        if lit {
                            ctx.request_repaint_after(std::time::Duration::from_millis(130));
                        }
                    }
                    ui.add(egui::DragValue::new(&mut self.keymap.velocity).range(1..=127).speed(0.5).prefix("vel ")).on_hover_text("Velocity of played and added notes (F2 / F3)");
                    if ui.add(egui::Button::new(RichText::new("+").small()).min_size(Vec2::new(h, h))).on_hover_text("Octave up (PageUp)").clicked() {
                        self.shift_octave(1);
                    }
                    ui.label(RichText::new(format!("oct {:+}", self.keymap.octave)).small().color(TEXT_DIM));
                    if ui.add(egui::Button::new(RichText::new("-").small()).min_size(Vec2::new(h, h))).on_hover_text("Octave down (PageDown)").clicked() {
                        self.shift_octave(-1);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let (text, is_hint) = self.status_text();
                        if is_hint {
                            ui.add(egui::Label::new(RichText::new(format!("? {text}")).color(TEXT_DIM)).truncate());
                        } else {
                            ui.add(egui::Label::new(RichText::new(text).color(theme::TEXT)).truncate());
                            // repaint when the message expires so the hint appears without input
                            let left = crate::hints::STATUS_SECS - self.status_set_at.elapsed().as_secs_f32();
                            if left > 0.0 && self.uist.hints {
                                ctx.request_repaint_after(std::time::Duration::from_secs_f32(left + 0.05));
                            }
                        }
                    });
                });
        });
        if self.uist.show_keys {
            egui::TopBottomPanel::bottom("keys").frame(egui::Frame::NONE).show(ctx, |ui| {
                crate::keyboard_strip::keyboard_strip(ui, self);
            });
        }
        // above the piano: the dock (Pads, Channels, Check song, Mixer tabs), at
        // most dock::MAX_SHARE of the central area so the roll or grid keeps
        // the rest
        self.pad_hits.clear();
        self.pads.follow_track(self.selected_is_percussion());
        crate::dock::dock_panel(ctx, self);

        // ---------------------------------------------------------- side panels
        egui::SidePanel::left("tracks").default_width(250.0).min_width(200.0).show(ctx, |ui| {
            theme::section(ui, "Tracks");
            crate::tracks_ui::track_list(ui, self);
        });

        egui::SidePanel::right("side").default_width(340.0).min_width(280.0).show(ctx, |ui| {
            // four tabs fit the narrowest panel; wrapped if the text is bigger
            ui.horizontal_wrapped(|ui| {
                for (t, l) in [(RightTab::Sound, "Sound"), (RightTab::Assist, "Assist"), (RightTab::Song, "Song"), (RightTab::Setup, "Setup")] {
                    if ui.add(egui::Button::selectable(self.tab() == t, l).min_size(Vec2::new(60.0, 24.0))).clicked() {
                        self.uist.tab = Some(t);
                    }
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab() {
                RightTab::Sound => self.sound_tab(ui),
                RightTab::Assist => crate::assist_ui::assist_panel(ui, self),
                RightTab::Song => self.song_tab(ui),
                RightTab::Setup => self.setup_tab(ui),
            });
        });

        // ---------------------------------------------------------- centre
        {
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| match self.view {
            View::Roll => {
                let sel = self.selected.unwrap_or(0);
                let mut extra: Vec<Note> = self.take.iter().filter(|(t, _)| *t == sel).map(|(_, n)| n.clone()).collect();
                for ((t, p), (start, vel)) in &self.pending {
                    if played > *start && *t == sel {
                        extra.push(Note::new(repeats.to_source(*start).0, played - *start, *p, *vel));
                    }
                }
                let ann = if self.assist.show_harmony {
                    self.assist.harmony.as_ref().map(|h| crate::roll::Annotations {
                        chords: h.chords.iter().map(|c| (c.bar, format!("{} {}", c.chord.name, c.roman))).collect(),
                        out_of_key: self.selected.and_then(|t| h.out_of_key.get(t)).cloned().unwrap_or_default(),
                    })
                } else {
                    None
                };
                self.roll.can_paste = self.clip.is_some();
                self.roll.key = self.key();
                self.roll.shade_scale = self.uist.key_rows;
                self.roll.repeats = repeats.clone();
                self.roll.snap_time = self.snap_time;
                self.roll.expire_marks(self.doc.revision);
                self.roll.guide = self.open_guide(self.selected);
                let roll_t0 = std::time::Instant::now();
                let roll_action = self.roll.show(ui, self.doc.song(), self.selected, played, playing, self.quant.ticks(), &extra, ann.as_ref());
                self.roll_time = roll_t0.elapsed();
                if std::mem::take(&mut self.tut.reveal) {
                    // the roll knows its size now: bring the guide notes into view
                    self.reveal_guide();
                    self.tut.reveal = false;
                    ctx.request_repaint();
                }
                match roll_action {
                    RollAction::Seek(t) => match repeats.played_end() {
                        // past the end of a play order: the bars there are not played
                        Some(end) if t >= end => self.set_status("Not played: these bars are not in the play order"),
                        _ => self.handle.send(Command::Seek(t)),
                    },
                    RollAction::AddNote { start, pitch } => self.roll_add_note(start, pitch),
                    RollAction::MoveSelected { dt, dp } => self.move_selected(dt, dp),
                    RollAction::ResizeSelected { ddur } => {
                        if let Some(ti) = self.selected {
                            let sel = self.roll.selection.clone();
                            let q = self.quant.ticks() as i64;
                            self.doc.edit("resize notes", |s| {
                                for (i, n) in s.tracks[ti].notes.iter_mut().enumerate() {
                                    if sel.contains(&i) {
                                        n.dur = (n.dur as i64 + ddur).max(q) as Tick;
                                    }
                                }
                            });
                        }
                    }
                    RollAction::DeleteNote(i) => {
                        if let Some(ti) = self.selected {
                            self.roll.selection.remove(&i);
                            self.doc.edit("delete note", |s| {
                                if i < s.tracks[ti].notes.len() {
                                    s.tracks[ti].notes.remove(i);
                                }
                            });
                            self.roll.selection.clear();
                        }
                    }
                    RollAction::SetVelocity(changes) => {
                        if let Some(ti) = self.selected {
                            self.doc.edit_coalesced("velocity", |s| {
                                for (i, v) in changes {
                                    if let Some(n) = s.tracks[ti].notes.get_mut(i) {
                                        n.vel = v;
                                    }
                                }
                            });
                        }
                    }
                    RollAction::SetEffect { key, value } => {
                        if let Some(ti) = self.selected {
                            let sel = self.roll.selection.clone();
                            let label = match &value {
                                Some(v) => format!("set {key}={v}"),
                                None if key == "*" => "clear effects".to_string(),
                                None => format!("clear {key}"),
                            };
                            self.doc.edit(label, |s| {
                                for (i, n) in s.tracks[ti].notes.iter_mut().enumerate() {
                                    if !sel.contains(&i) {
                                        continue;
                                    }
                                    match (&key[..], &value) {
                                        ("*", _) => n.effects.clear(),
                                        (k, Some(v)) => score::set_attr(&mut n.effects, k, v.clone()),
                                        (k, None) => n.effects.retain(|(ek, _)| ek != k),
                                    }
                                }
                            });
                        }
                    }
                    RollAction::Copy => {
                        self.copy_selection();
                    }
                    RollAction::Cut => self.cut_selection(),
                    RollAction::Paste(t) => self.paste(Some(t)),
                    RollAction::SetTempo { tick, bpm } => self.set_tempo_change(tick, bpm),
                    RollAction::SetTimeSig { bar, sig: Some(sig) } => self.set_time_sig(bar, sig),
                    RollAction::SetTimeSig { bar, sig: None } => self.remove_time_sig(bar),
                    RollAction::SetLanePoints { param, points, label } => self.set_lane_points(param, points, label),
                    RollAction::AddGuide(n) => {
                        if let Some(ti) = self.selected {
                            self.add_guide_note(ti, &n);
                        }
                    }
                    RollAction::None => {}
                }
            }
            View::Grid => {
                self.grid.follow_play = playing && self.roll.follow_pref;
                self.grid.guide = self.guide_marks().map(|(t, _)| (t, self.open_guide(Some(t))));
                match self.grid.show(ui, self.doc.song(), pos, self.quant.ticks(), self.selected) {
                    GridAction::SetCursor(r, c) => {
                        self.grid.row = r;
                        self.grid.col = c;
                        self.selected = Some(c);
                    }
                    GridAction::SetTempo { tick, bpm } => self.set_tempo_change(tick, bpm),
                    GridAction::SetTimeSig { bar, sig: Some(sig) } => self.set_time_sig(bar, sig),
                    GridAction::SetTimeSig { bar, sig: None } => self.remove_time_sig(bar),
                    GridAction::AddGuide(r, c, n) => {
                        self.grid.row = r;
                        self.grid.col = c;
                        self.selected = Some(c);
                        self.add_guide_note(c, &n);
                    }
                    GridAction::None => {}
                }
            }
        });
        }

        self.help_window(ctx);
        self.sound_picker_window(ctx);
        self.tutorial_window(ctx);
        self.template_dialog(ctx);
        self.file_browser_window(ctx);
        self.poll_recording();
        self.poll_mcp();
        if self.doc.revision != self.last_sent_revision {
            self.push_song();
        }
    }

    fn welcome(&mut self, ui: &mut egui::Ui) {
        const CARD: Vec2 = Vec2::new(162.0, 86.0);
        const GAP: f32 = 12.0;
        let chips: [(&str, &str, Color32); 5] = [
            ("nes", "2 pulse · triangle · noise", theme::TRACK_COLORS[0]),
            ("gameboy", "2 pulse · wave · noise", theme::TRACK_COLORS[2]),
            ("c64", "3 voices · filter", theme::TRACK_COLORS[3]),
            ("atari", "4 channels · distortion", theme::TRACK_COLORS[1]),
            ("gm", "SoundFont · 128 programs", theme::TRACK_COLORS[4]),
        ];
        let avail = ui.available_width();
        let cols = (((avail - 32.0 + GAP) / (CARD.x + GAP)).floor() as usize).clamp(1, chips.len());
        let rows = chips.len().div_ceil(cols);
        let unsaved = self.leftover_slots();
        let recent: Vec<String> = self.settings.recent.iter().take(5).cloned().collect();
        // rough content height so the block sits a little above centre
        // a short window (a tablet) gets less air between the blocks
        let gap_y = if ui.available_height() < 720.0 { 12.0 } else { 22.0 };
        let content_h = 120.0 + rows as f32 * (CARD.y + GAP) + 60.0 + if unsaved.is_empty() { 0.0 } else { 16.0 + 22.0 * unsaved.len() as f32 } + 130.0 + if recent.is_empty() || ui.available_width() >= 1000.0 { 0.0 } else { 30.0 + 22.0 * recent.len() as f32 } + 40.0;
        let top = ((ui.available_height() - content_h) * 0.4).max(if gap_y < 22.0 { 6.0 } else { 16.0 });
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(top);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Retro Music Lab").size(34.0).strong());
            ui.add_space(2.0);
            ui.label(RichText::new("NES, Game Boy, C64, Atari and MIDI, made easy.").size(15.0).color(TEXT_DIM));
            ui.add_space(gap_y);
            ui.label(RichText::new("START A NEW SONG WITH").small().color(TEXT_DIM));
            ui.add_space(8.0);

            let grid_w = cols as f32 * CARD.x + (cols - 1) as f32 * GAP;
            let mut picked: Option<&str> = None;
            for row in chips.chunks(cols) {
                let row_w = row.len() as f32 * CARD.x + (row.len() - 1) as f32 * GAP;
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() - row_w).max(0.0) / 2.0);
                    for (chip, sub, color) in row {
                        let (rect, resp) = ui.allocate_exact_size(CARD, Sense::click());
                        let p = ui.painter();
                        let fill = if resp.hovered() { theme::PANEL_2 } else { theme::PANEL };
                        p.rect_filled(rect, CornerRadius::same(8), fill);
                        p.rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0_f32, if resp.hovered() { *color } else { theme::BORDER }), egui::StrokeKind::Inside);
                        let bar = egui::Rect::from_min_size(rect.min + Vec2::new(14.0, 12.0), Vec2::new(26.0, 4.0));
                        p.rect_filled(bar, CornerRadius::same(2), *color);
                        p.text(rect.min + Vec2::new(14.0, 30.0), egui::Align2::LEFT_TOP, chips::presets::chip_display_name(chip), egui::FontId::proportional(16.0), theme::TEXT);
                        p.text(rect.min + Vec2::new(14.0, 56.0), egui::Align2::LEFT_TOP, *sub, egui::FontId::proportional(11.5), TEXT_DIM);
                        if resp.clicked() {
                            picked = Some(chip);
                        }
                        ui.add_space(GAP - ui.spacing().item_spacing.x);
                    }
                });
                ui.add_space(GAP - ui.spacing().item_spacing.y);
            }
            let _ = grid_w;
            if let Some(chip) = picked {
                let how = if crate::platform::touch_first() { "Tap the piano at the bottom, press ● to record." } else { "Play the keys (Z-M, Q-P), press ● or Ctrl+R to record." };
                self.load_song(engine::presets::start_song(chip), None, format!("New {} song: track 1 is selected. {how}", chips::presets::chip_display_name(chip)));
            }

            ui.add_space(if gap_y < 22.0 { 8.0 } else { 14.0 });
            let btn = |t: &str| egui::Button::new(RichText::new(t).size(14.0)).min_size(Vec2::new(132.0, 34.0));
            let row_w = 4.0 * 132.0 + 3.0 * GAP;
            ui.horizontal_wrapped(|ui| {
                ui.add_space((ui.available_width() - row_w).max(0.0) / 2.0);
                if ui.add(btn("🎹 Start jamming")).on_hover_text("A looping NES beat you can play over right away").clicked() {
                    self.start_jamming();
                }
                ui.add_space(GAP - ui.spacing().item_spacing.x);
                if ui.add(btn("▶ Hear a demo")).on_hover_text("Plays the NES demo song").clicked() {
                    self.load_song(engine::presets::demo_song("nes"), None, "Demo song for NES (2A03)".into());
                    self.handle.send(Command::Play);
                }
                ui.add_space(GAP - ui.spacing().item_spacing.x);
                if ui.add(btn("Open…")).on_hover_text("Open a .score or .mid file (Ctrl+O)").clicked() {
                    self.open_dialog();
                }
                ui.add_space(GAP - ui.spacing().item_spacing.x);
                if ui.add(btn(if crate::platform::touch_first() { "Help" } else { "Shortcuts (F1)" })).clicked() {
                    self.uist.show_help = true;
                }
            });

            if !unsaved.is_empty() {
                ui.add_space(16.0);
                for slot in &unsaved {
                    if ui.link(RichText::new(slot.label()).color(ACCENT)).on_hover_text("Autosaved changes that were never saved; opens them (Save keeps them, File > Revert to saved drops them)").clicked() {
                        self.open_slot(slot);
                    }
                }
            }

            // LEARN (the tutorials in three groups side by side) with RECENT
            // beside it when the window is wide enough, so both fit a
            // tablet's height; else RECENT under it
            ui.add_space(gap_y);
            let (col_w, recent_w, gap) = (212.0, 200.0, 24.0);
            let learn_w = 3.0 * col_w + 2.0 * 14.0;
            let side = !recent.is_empty() && ui.available_width() >= learn_w + gap + recent_w;
            if side {
                ui.horizontal_top(|ui| {
                    ui.add_space((ui.available_width() - (learn_w + gap + recent_w)).max(0.0) / 2.0);
                    ui.allocate_ui_with_layout(Vec2::new(learn_w, 0.0), egui::Layout::top_down(egui::Align::Center), |ui| {
                        ui.set_width(learn_w);
                        ui.label(RichText::new("LEARN").small().color(TEXT_DIM));
                        ui.add_space(4.0);
                        self.learn_block(ui, col_w);
                    });
                    ui.add_space(gap);
                    ui.allocate_ui_with_layout(Vec2::new(recent_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(recent_w);
                        ui.label(RichText::new("RECENT").small().color(TEXT_DIM));
                        ui.add_space(4.0);
                        for r in &recent {
                            let name = std::path::Path::new(r).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| r.clone());
                            if ui.link(RichText::new(&name).size(14.0)).on_hover_text(r).clicked() {
                                self.open(PathBuf::from(r));
                            }
                        }
                    });
                });
            } else {
                ui.label(RichText::new("LEARN").small().color(TEXT_DIM));
                ui.add_space(4.0);
                self.learn_block(ui, col_w);
            }

            if !recent.is_empty() && !side {
                ui.add_space(gap_y);
                ui.label(RichText::new("RECENT").small().color(TEXT_DIM));
                ui.add_space(4.0);
                for r in &recent {
                    let path = std::path::Path::new(r);
                    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| r.clone());
                    let dir = path.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
                    ui.horizontal(|ui| {
                        let w = 420.0_f32.min(ui.available_width());
                        ui.add_space((ui.available_width() - w).max(0.0) / 2.0);
                        if ui.link(RichText::new(&name).size(14.0)).on_hover_text(r).clicked() {
                            self.open(PathBuf::from(r));
                        }
                        ui.label(RichText::new(dir).small().color(TEXT_DIM));
                    });
                }
            }

            ui.add_space(28.0);
            let hint = if crate::platform::touch_first() { "Tap the piano at the bottom to play (several fingers for chords; swipe with two fingers or tap ◀ ▶ for other octaves), ▶ plays, ● records. Songs live in Android/data/com.cbravo.retromusiclab/files." } else { "Play with the computer keyboard (Z–M and Q–P rows), Space plays, Ctrl+R records, F1 lists every shortcut." };
            ui.label(RichText::new(hint).small().color(TEXT_DIM));
            ui.add_space(16.0);
        });
        });
    }

    fn sound_tab(&mut self, ui: &mut egui::Ui) {
        let Some(ti) = self.selected.filter(|i| *i < self.doc.song().tracks.len()) else {
            ui.label(RichText::new("Select a track to edit its sound.").color(TEXT_DIM));
            return;
        };
        let song = self.doc.song();
        let tr = &song.tracks[ti];
        let current = tr.instrument;
        theme::section(ui, &format!("Track {}: {}", ti + 1, tr.name));
        let ins = current.and_then(|id| song.instrument(id));
        let label = match ins {
            Some(i) => i.name.clone(),
            None if tr.is_percussion() => "Drum kit".to_string(),
            None => score::notes::gm_name(tr.program).to_string(),
        };
        let tag = crate::sound_picker::kind_tag(ins);
        let mut add: Option<(String, Vec<(String, String)>)> = None;
        let mut sample_pick: Option<crate::samples_ui::SampleTarget> = None;
        let mut dmc_pick = false;
        let mut open_picker = false;
        ui.horizontal(|ui| {
            let h = if crate::platform::touch_first() { 36.0 } else { 26.0 };
            ui.label(RichText::new(tag).small().strong().color(theme::ACCENT_2));
            ui.label(RichText::new(label).strong().size(15.0));
            if ui.add(egui::Button::new(RichText::new("Change sound…").strong().color(Color32::BLACK)).fill(ACCENT).min_size(Vec2::new(0.0, h))).on_hover_text("Every sound in one list: this song's, General MIDI, chips, samples, your presets (Ctrl+I); a MIDI device is chosen in the Setup tab").clicked() {
                open_picker = true;
            }
            ui.menu_button(RichText::new("+ New sound").small().color(TEXT_DIM), |ui| {
                for chip in chips::presets::CHIPS {
                    ui.menu_button(chips::presets::chip_display_name(chip), |ui| {
                        for (name, params) in chips::presets::templates(chip) {
                            if ui.button(name).clicked() {
                                add = Some((name.to_lowercase(), params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()));
                                ui.close();
                            }
                        }
                    });
                }
                ui.menu_button("Sampler (your WAV files)", |ui| {
                    if ui.button("WAV file…").on_hover_text("Pick a WAV: it plays pitched from C4 on this track").clicked() {
                        sample_pick = Some(crate::samples_ui::SampleTarget { inst: None, key: None, track: Some(ti) });
                        ui.close();
                    }
                    if ui.button("Kit of WAVs").on_hover_text("A drum kit: add drums and pick a WAV for each in the editor below").clicked() {
                        add = Some(("sample kit".into(), vec![("kit".into(), "sample".into())]));
                        ui.close();
                    }
                    if ui.button("NES DMC sample (DPCM)…").on_hover_text("The NES's fifth channel: 1-bit delta samples at a hardware rate").clicked() {
                        add = Some(("dpcm".into(), vec![("chip".into(), "nes".into()), ("voice".into(), "dpcm".into())]));
                        dmc_pick = true;
                        ui.close();
                    }
                    if ui.button("NES DMC kit (DPCM)").clicked() {
                        add = Some(("dpcm kit".into(), vec![("chip".into(), "nes".into()), ("voice".into(), "dpcm".into()), ("kit".into(), "sample".into())]));
                        ui.close();
                    }
                });
                ui.menu_button("General MIDI (SoundFont)", |ui| {
                    for (name, program) in [("Square lead", 80), ("Saw lead", 81), ("Synth bass", 38), ("Strings", 48), ("Piano", 0), ("Organ", 16), ("Brass", 61), ("Drum kit", 255)] {
                        if ui.button(name).clicked() {
                            let params: Vec<(String, String)> = if program == 255 { vec![("sf2".into(), "gm".into()), ("bank".into(), "128".into()), ("program".into(), "0".into())] } else { vec![("sf2".into(), "gm".into()), ("program".into(), program.to_string())] };
                            add = Some((name.to_lowercase(), params));
                            ui.close();
                        }
                    }
                });
                ui.separator();
                ui.menu_button("My presets", |ui| {
                    if !self.editor.presets_loaded {
                        self.editor.presets = crate::library::list_presets();
                        self.editor.presets_loaded = true;
                    }
                    if self.editor.presets.is_empty() {
                        ui.label(RichText::new("none saved yet (Save preset in the editor)").small().color(TEXT_DIM));
                    }
                    let mut del: Option<String> = None;
                    for (name, params) in self.editor.presets.clone() {
                        ui.horizontal(|ui| {
                            if ui.button(&name).clicked() {
                                add = Some((name.clone(), params.clone()));
                                ui.close();
                            }
                            if ui.small_button("x").on_hover_text("Delete preset").clicked() {
                                del = Some(name.clone());
                            }
                        });
                    }
                    if let Some(n) = del {
                        let _ = crate::library::delete_preset(&n);
                        self.editor.presets_loaded = false;
                    }
                });
            });
        });
        if current.is_none() && !tr.is_percussion() {
            let mut prog = tr.program;
            ui.horizontal(|ui| {
                ui.label("Program");
                egui::ComboBox::from_id_salt("gm_prog").selected_text(score::notes::gm_name(prog)).width(200.0).show_ui(ui, |ui| {
                    for p in 0..128u8 {
                        ui.selectable_value(&mut prog, p, format!("{p:3} {}", score::notes::gm_name(p)));
                    }
                });
            });
            if prog != tr.program {
                self.doc.edit("set program", |s| s.tracks[ti].program = prog);
            }
        }
        if open_picker {
            self.open_picker(ti);
        }
        if let Some((name, params)) = add {
            let id = self.doc.song().next_instrument_id();
            let inst = Instrument { id, name: name.clone(), params };
            self.doc.edit(format!("add sound {name}"), |s| {
                s.instruments.push(inst);
                s.tracks[ti].instrument = Some(id);
            });
            if dmc_pick {
                sample_pick = Some(crate::samples_ui::SampleTarget { inst: Some(id), key: None, track: None });
            }
        }
        if let Some(t) = sample_pick {
            self.sample_dialog(t);
        }
        ui.add_space(6.0);
        theme::section(ui, "Track effects");
        crate::song_build::echo_controls(ui, self, ti);
        crate::mixer_ui::send_controls(ui, self, ti, &[crate::mixer_ui::Ctl::Reverb, crate::mixer_ui::Ctl::Chorus]);
        ui.add_space(6.0);
        if let Some(id) = self.doc.song().tracks[ti].instrument {
            theme::section(ui, "Instrument");
            crate::inst_editor::instrument_editor(ui, self, id);
            ui.add_space(8.0);
            let used_by: Vec<String> = self.doc.song().tracks.iter().filter(|t| t.instrument == Some(id)).map(|t| t.name.clone()).collect();
            ui.label(RichText::new(format!("Used by: {}", used_by.join(", "))).small().color(TEXT_DIM));
            ui.horizontal(|ui| {
                if ui.button("Duplicate sound").on_hover_text("Copy so this track can be tweaked independently").clicked() {
                    let src = self.doc.song().instrument(id).cloned().unwrap();
                    let nid = self.doc.song().next_instrument_id();
                    self.doc.edit("duplicate sound", |s| {
                        s.instruments.push(Instrument { id: nid, name: format!("{} copy", src.name), params: src.params.clone() });
                        s.tracks[ti].instrument = Some(nid);
                    });
                }
                if used_by.len() <= 1 && ui.button(RichText::new("Remove sound").color(REC)).clicked() {
                    self.doc.edit("remove sound", |s| {
                        s.instruments.retain(|i| i.id != id);
                        s.tracks[ti].instrument = None;
                    });
                }
            });
        }
        ui.add_space(8.0);
        ui.collapsing("All sounds in this song", |ui| {
            let list: Vec<(u32, String, String)> = self.doc.song().instruments.iter().map(|i| (i.id, i.name.clone(), i.chip().map(chips::presets::chip_display_name).unwrap_or("SoundFont / MIDI").to_string())).collect();
            for (id, name, kind) in list {
                ui.horizontal(|ui| {
                    ui.label(format!("{id}  {name}  ·  {kind}"));
                    if ui.small_button("use").clicked() {
                        self.doc.edit("set track sound", |s| s.tracks[ti].instrument = Some(id));
                    }
                });
            }
        });
    }

    /// Android: what to do when a MIDI port list is empty (devices come over USB OTG).
    fn usb_midi_hint(&self, ui: &mut egui::Ui, empty: bool) {
        if !crate::platform::ANDROID {
            return;
        }
        if !self.midi_available {
            ui.label(RichText::new("This device has no MIDI support").small().color(TEXT_DIM));
        } else if empty {
            ui.label(RichText::new("Plug a USB MIDI device in (OTG)").small().color(TEXT_DIM));
        }
    }

    /// The Setup tab: what belongs to the app rather than the song (sound
    /// output, MIDI input, SoundFont, agent server).
    fn setup_tab(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "Output");
        self.output_chooser(ui);
        let (sr, frames, load) = {
            let st = &self.handle.status;
            (st.sample_rate.load(Ordering::Relaxed), st.buffer_frames.load(Ordering::Relaxed), st.load_pct.load(Ordering::Relaxed))
        };
        ui.label(RichText::new(format!("Audio: {sr} Hz, {frames} frames, load {load}%, {}", self.audio_driver)).small().color(TEXT_DIM));
        if crate::platform::ANDROID {
            // AAudio is the default; OpenSL ES (deprecated) stays as a choice and
            // as the automatic failover. SDL picks the driver once, at start.
            ui.horizontal(|ui| {
                ui.label("Audio engine");
                let opensles = self.settings.audio_opensles;
                let a = ui.selectable_label(!opensles, "AAudio").on_hover_text("Android's current audio API (default)");
                let b = ui.selectable_label(opensles, "OpenSL ES").on_hover_text("The older API, deprecated by Android; also used when AAudio cannot open");
                let want = if a.clicked() { Some(false) } else if b.clicked() { Some(true) } else { None };
                if let Some(v) = want.filter(|v| *v != opensles) {
                    self.settings.audio_opensles = v;
                    self.settings.save();
                    self.set_status("Audio engine changes when Retro Music Lab starts next");
                }
            });
            let chosen = if self.settings.audio_opensles { "openslES" } else { "AAudio" };
            if chosen != self.audio_driver {
                ui.label(RichText::new(format!("Running on {} until the next start", self.audio_driver)).small().color(TEXT_DIM));
            }
        }

        theme::section(ui, "Input");
        ui.horizontal(|ui| {
            ui.label("MIDI in");
            let chosen = self.midi_in.iter().find(|m| !m.is_virtual).map(|m| m.name.clone());
            let choice = self.midi_in_choice.clone();
            let ports = self.midi_in_ports.clone();
            let mut action: Option<String> = None;
            let shown = match (&chosen, choice.as_str()) {
                (_, "all") => "all inputs".to_string(),
                (Some(n), _) => n.clone(),
                (None, "") => "none".to_string(),
                (None, c) => format!("{c} (not found)"),
            };
            egui::ComboBox::from_id_salt("midi_in_port").selected_text(shown).width(200.0).show_ui(ui, |ui| {
                if ui.selectable_label(choice.is_empty() || choice == "none", "none").clicked() {
                    action = Some(String::new());
                }
                if ui.selectable_label(choice == "all", "all inputs").clicked() {
                    action = Some("all".into());
                }
                for p in &ports {
                    if ui.selectable_label(chosen.as_deref() == Some(p.as_str()), p).clicked() {
                        action = Some(p.clone());
                    }
                }
            });
            if ui.small_button("⟳").on_hover_text("Rescan ports").clicked() {
                self.midi_in_ports = crate::midi::list_input_ports();
            }
            match action {
                Some(p) if p.is_empty() => self.close_midi_in(),
                Some(p) => self.open_midi_in(&p),
                None => {}
            }
        });
        ui.checkbox(&mut self.midi_ch10_drums, "Channel 10 plays the drum track").on_hover_text("Notes on MIDI channel 10 (the General MIDI drum channel) play and record into the song's drum track, whatever track is selected");
        ui.horizontal(|ui| {
            let mut range = self.bend_range as i32;
            ui.label("Pitch bend range");
            if ui.add(egui::DragValue::new(&mut range).range(1..=12).suffix(" semitones")).on_hover_text("How far a full pitch bend moves, from a MIDI keyboard or the on-screen ribbon (View > Wheels). The wheels, mod (vibrato), CC 7 volume and CC 11 expression play live and are not saved; a program change on a General MIDI track sets its program").changed() {
                self.set_bend_range(range as u8);
            }
        });
        if self.midi_in.iter().any(|m| m.is_virtual) {
            ui.label(RichText::new(format!("Virtual port \"{}\" is open", crate::midi::VIRTUAL_IN)).small().color(TEXT_DIM));
        } else if let Some(e) = &self.midi_virtual_err {
            ui.label(RichText::new(format!("Virtual port: {e}")).small().color(TEXT_DIM));
        }
        self.usb_midi_hint(ui, self.midi_in_ports.is_empty());

        theme::section(ui, "SoundFont");
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.sf2_name.clone()).small());
            let h = if crate::platform::touch_first() { 30.0 } else { 0.0 };
            if ui.add(egui::Button::new("Load…").min_size(Vec2::new(0.0, h))).on_hover_text("The SoundFont General MIDI sounds play with (also File > Load SoundFont…)").clicked() {
                self.load_soundfont_dialog();
            }
        });

        theme::section(ui, "Agent (MCP)");
        if self.uist.mcp_url.is_empty() {
            ui.label(RichText::new("server not running (started with --no-mcp)").small().color(TEXT_DIM));
        } else {
            ui.label(RichText::new(&self.uist.mcp_url).monospace().small());
            ui.label(RichText::new("claude mcp add --transport http retromusiclab <url>").small().color(TEXT_DIM));
        }
    }

    /// Setup > Output: the speakers or a MIDI device, one row each (finger
    /// sized on touch), and under a chosen device "also the speakers".
    fn output_chooser(&mut self, ui: &mut egui::Ui) {
        use engine::Output;
        let h = if crate::platform::touch_first() { 32.0 } else { 22.0 };
        let device = self.output_device();
        let mut ports = self.midi_ports.clone();
        if let Some(d) = device.as_ref().filter(|d| !d.is_empty() && !ports.iter().any(|p| p == *d || p.contains(d.as_str()))) {
            ports.push(d.clone());
        }
        let mut choose: Option<(Output, String)> = None;
        let w = ui.available_width();
        if ui.add(egui::Button::selectable(self.output == Output::Local, "Speakers (this device)").min_size(Vec2::new(w, h))).on_hover_text("Chips, samples and the SoundFont play here").clicked() {
            choose = Some((Output::Local, String::new()));
        }
        for p in &ports {
            let chosen = device.as_deref().is_some_and(|d| d == p || p.contains(d));
            let missing = chosen && self.midi_out.is_none();
            let label = if missing { format!("{p} (not found), playing here") } else { p.clone() };
            if ui.add(egui::Button::selectable(chosen, label).min_size(Vec2::new(w, h))).on_hover_text("Every track, the keys and the pads play on this MIDI device, each track on its own channel with a General MIDI program").clicked() && !chosen {
                let keep_both = self.output == Output::Both;
                choose = Some((if keep_both { Output::Both } else { Output::Midi }, p.clone()));
            }
            if chosen {
                let mut both = self.output == Output::Both;
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    if ui.checkbox(&mut both, "Also play on the speakers").on_hover_text("The app's own sound as well as the device").changed() {
                        choose = Some((if both { Output::Both } else { Output::Midi }, p.clone()));
                    }
                });
                if both {
                    let cur = self.settings.device_delay;
                    let buffer_ms = self.buffer_ms();
                    let mut set = None;
                    ui.horizontal(|ui| {
                        ui.add_space(16.0);
                        ui.label("Device delay").on_hover_text(DEVICE_DELAY_HELP);
                        let auto = format!("auto ({buffer_ms:.0} ms)");
                        if ui.add(egui::Button::selectable(cur.is_none(), auto).min_size(Vec2::new(0.0, h))).on_hover_text(DEVICE_DELAY_HELP).clicked() && cur.is_some() {
                            set = Some(None);
                        }
                        if ui.add(egui::Button::selectable(cur.is_some(), "custom").min_size(Vec2::new(0.0, h))).on_hover_text(DEVICE_DELAY_HELP).clicked() && cur.is_none() {
                            set = Some(Some(buffer_ms.round() as u32));
                        }
                    });
                    if let Some(mut ms) = cur {
                        ui.horizontal(|ui| {
                            ui.add_space(16.0);
                            ui.label(RichText::new("the device waits").color(TEXT_DIM));
                            let max = crate::settings::MAX_DEVICE_DELAY_MS;
                            let r = ui.add_sized(Vec2::new(72.0, h), egui::DragValue::new(&mut ms).range(0..=max).suffix(" ms").speed(0.5)).on_hover_text(DEVICE_DELAY_HELP);
                            if r.changed() {
                                set = Some(Some(ms));
                            }
                        });
                    }
                    if let Some(v) = set {
                        self.set_device_delay(v);
                    }
                }
            }
        }
        ui.horizontal(|ui| {
            if ports.is_empty() {
                ui.label(RichText::new("No MIDI output devices").small().color(TEXT_DIM));
            }
            if ui.add(egui::Button::new("⟳ Rescan").small().min_size(Vec2::new(0.0, if crate::platform::touch_first() { 28.0 } else { 0.0 }))).on_hover_text("Look for MIDI devices again").clicked() {
                self.midi_ports = crate::midi::list_ports();
            }
        });
        self.usb_midi_hint(ui, self.midi_ports.is_empty());
        if let Some((o, p)) = choose {
            self.set_output(o, &p);
        }
        ui.label(RichText::new(self.output_text()).small().color(TEXT_DIM));
    }

    fn song_tab(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "Song");
        let mut title = self.doc.song().title.clone();
        // title, artist: and album: in one grid; the three go into an audio
        // export's tags
        egui::Grid::new("song_tags").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
            ui.label("Title");
            if ui.add(egui::TextEdit::singleline(&mut title).desired_width(200.0)).changed() {
                self.doc.edit_coalesced("title", |s| s.title = title.clone());
            }
            ui.end_row();
            for (label, key, hint) in [("Artist", "artist", "Who made the song: written into the tags of a FLAC, MP3, OGG or WAV export"), ("Album", "album", "The album or collection: written into the tags of a FLAC, MP3, OGG or WAV export")] {
                let mut v = score::attr(&self.doc.song().extra_header, key).unwrap_or("").to_string();
                ui.label(label).on_hover_text(hint);
                if ui.add(egui::TextEdit::singleline(&mut v).desired_width(200.0)).on_hover_text(hint).changed() {
                    self.doc.edit_coalesced(key, |s| score::set_header_text(s, key, &v));
                }
                ui.end_row();
            }
        });
        let mut swing = self.doc.song().swing;
        let unit = match self.doc.song().grid { 1 => "quarter", 2 => "eighth", 3 => "triplet eighth", 4 => "sixteenth", 8 => "32nd", _ => "grid" };
        if ui.add(egui::Slider::new(&mut swing, 0.0..=60.0).text("swing %").integer()).on_hover_text(format!("Plays every second {unit} note late by this share of half a {unit} (the song's grid); recording takes it out again before quantizing. The Vary menu swings a selection instead.")).changed() {
            self.doc.edit_coalesced("swing", |s| s.swing = swing);
        }
        self.tempo_list(ui);
        self.time_list(ui);
        let preset = self.doc.song().preset.clone();
        ui.horizontal(|ui| {
            ui.label("Default chip for new sounds");
            let mut p = preset.clone();
            egui::ComboBox::from_id_salt("preset").selected_text(chips::presets::chip_display_name(&p)).show_ui(ui, |ui| {
                for c in ["gm", "nes", "gameboy", "c64", "atari"] {
                    ui.selectable_value(&mut p, c.to_string(), chips::presets::chip_display_name(c));
                }
            });
            if p != preset {
                self.doc.edit("preset", |s| s.preset = p);
            }
        });
        crate::mixer_ui::song_controls(ui, self);
        let mut strict = score::is_strict(self.doc.song());
        if ui.checkbox(&mut strict, "Hardware accurate").on_hover_text("One real chip per type: its voice limits apply (extra notes steal voices instead of adding a chip), a chip sound plays one note at a time unless its poly= says otherwise, and drum hits cut each other on the shared channel, as on the console. Off by default: chips are added as needed, chords work on any sound and drums ring together.").changed() {
            self.doc.edit("strict", |s| {
                if strict {
                    score::set_attr(&mut s.extra_header, "strict", "1");
                } else {
                    s.extra_header.retain(|(k, _)| k != "strict");
                }
            });
        }
        if let Some(p) = &self.doc.path {
            ui.label(RichText::new(p.display().to_string()).small().color(TEXT_DIM));
        }

        theme::section(ui, "Chips in use");
        let st = &self.handle.status;
        let mut any = false;
        for (i, chip) in chips::presets::CHIPS.iter().enumerate() {
            let units = st.chip_units[i].load(Ordering::Relaxed);
            if units == 0 {
                continue;
            }
            any = true;
            let voices = st.chip_voices[i].load(Ordering::Relaxed);
            let text = format!("{}: {voices} voices · {units} unit{}", chips::presets::chip_display_name(chip), if units == 1 { "" } else { "s" });
            if units > 1 {
                ui.label(RichText::new(format!("{text}  (more than one real chip; fine unless you want hardware accuracy)")).color(TEXT_DIM));
            } else {
                ui.label(text);
            }
        }
        if !any {
            ui.label(RichText::new("no chip voices in use").small().color(TEXT_DIM));
        }

        theme::section(ui, "History");
        let labels: Vec<String> = self.doc.undo_labels().take(12).map(str::to_string).collect();
        if labels.is_empty() {
            ui.label(RichText::new("no edits yet").small().color(TEXT_DIM));
        }
        for l in labels {
            ui.label(RichText::new(l).small());
        }
    }

    /// The Song tab's tempo list: every change with its position (tap to go
    /// there), its bpm and a remove button, and a button that adds one at
    /// the playhead's bar.
    fn tempo_list(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "Tempo");
        let h = if crate::platform::touch_first() { 30.0 } else { 0.0 };
        let tempos = self.doc.song().tempos.clone();
        let mut commit: Option<(Tick, Option<f64>)> = None;
        for (i, t) in tempos.iter().enumerate() {
            ui.horizontal(|ui| {
                let pos = score::write::fmt_pos(self.doc.song(), t.tick);
                if ui.add(egui::Button::new(RichText::new(pos).monospace()).min_size(Vec2::new(0.0, h))).on_hover_text("Go there").clicked() {
                    self.seek_reveal(t.tick);
                }
                let mut v = match self.uist.tempo_edit {
                    Some((tick, v)) if tick == t.tick => v,
                    _ => t.bpm,
                };
                let r = ui.add(egui::DragValue::new(&mut v).range(20.0..=400.0).speed(0.5).suffix(" bpm").max_decimals(1));
                if r.changed() {
                    self.uist.tempo_edit = Some((t.tick, v));
                }
                if (r.drag_stopped() || r.lost_focus()) && self.uist.tempo_edit.map(|(tick, _)| tick == t.tick).unwrap_or(false) {
                    commit = Some((t.tick, Some(v)));
                }
                if i > 0 && ui.add(egui::Button::new("✕").min_size(Vec2::new(h, h))).on_hover_text("Remove this tempo change").clicked() {
                    commit = Some((t.tick, None));
                }
            });
        }
        if let Some((tick, bpm)) = commit {
            self.uist.tempo_edit = None;
            self.set_tempo_change(tick, bpm);
        }
        let at = self.playhead_bar();
        if at > 0 && ui.add(egui::Button::new(format!("+ Tempo change at bar {}", self.doc.song().bar_beat(at).0)).min_size(Vec2::new(0.0, h))).on_hover_text("Also: right-click (long-press) a bar number in the roll").clicked() {
            let bpm = self.doc.song().bpm_at(at);
            // same bpm as now: a marker to edit in the list
            self.set_tempo_change(at, Some(bpm));
        } else if at == 0 {
            ui.label(RichText::new("Move the playhead past bar 1 to add a change there, or right-click (long-press) a bar number in the roll").small().color(TEXT_DIM));
        }
    }

    /// The Song tab's time signatures: bar 1's and every change, each with
    /// its bar (tap to go there), its signature (tap to change it) and a
    /// remove button; a change at the playhead's bar; the pickup.
    fn time_list(&mut self, ui: &mut egui::Ui) {
        theme::section(ui, "Time signature");
        let h = if crate::platform::touch_first() { 30.0 } else { 0.0 };
        let song = self.doc.song();
        let mut rows: Vec<(u32, score::TimeSig)> = vec![(1, song.time_sig)];
        rows.extend(song.time_changes.iter().map(|c| (c.bar, c.sig)));
        let mut set: Option<(u32, Option<score::TimeSig>)> = None;
        for (bar, sig) in rows {
            ui.horizontal(|ui| {
                let at = self.doc.song().tick_of_bar(bar);
                if ui.add(egui::Button::new(RichText::new(format!("bar {bar:03}")).monospace()).min_size(Vec2::new(0.0, h))).on_hover_text("Go there").clicked() {
                    self.seek_reveal(at);
                }
                let r = ui.menu_button(RichText::new(sig.to_string()).strong(), |ui| {
                    let mut buf = self.uist.time_buf.unwrap_or(sig);
                    if let Some(pick) = crate::roll::time_menu(ui, self.doc.song(), at, &mut buf) {
                        set = Some((bar, pick));
                    }
                    self.uist.time_buf = Some(buf);
                });
                if r.response.clicked() {
                    self.uist.time_buf = Some(sig);
                }
                if bar > 1 && ui.add(egui::Button::new("✕").min_size(Vec2::new(h, h))).on_hover_text("Remove this time change").clicked() {
                    set = Some((bar, None));
                }
                if bar == 1 && engine::arrange::pickup_ticks(self.doc.song()) > 0 {
                    ui.label(RichText::new("pickup").small().color(TEXT_DIM));
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            let bar = self.doc.song().bar_at(self.play_pos());
            let at = self.doc.song().tick_of_bar(bar);
            if bar > 1 {
                let r = ui.menu_button(format!("+ Time change at bar {bar}"), |ui| {
                    let mut buf = self.uist.time_buf.unwrap_or(self.doc.song().sig_at_bar(bar));
                    if let Some(pick) = crate::roll::time_menu(ui, self.doc.song(), at, &mut buf) {
                        set = Some((bar, pick));
                    }
                    self.uist.time_buf = Some(buf);
                });
                if r.response.clicked() {
                    self.uist.time_buf = Some(self.doc.song().sig_at_bar(bar));
                }
                r.response.on_hover_text("Also: right-click (long-press) a bar number in the roll");
            } else {
                ui.label(RichText::new("A change: move the playhead past bar 1, or right-click (long-press) a bar number").small().color(TEXT_DIM));
            }
            let pickup = engine::arrange::pickup_ticks(self.doc.song()) as f64 / score::PPQ as f64;
            let label = if pickup == 1.0 {
                "Pickup… (1 beat)".to_string()
            } else if pickup > 0.0 {
                format!("Pickup… ({pickup} beats)")
            } else {
                "Pickup…".to_string()
            };
            let r = ui.menu_button(label, |ui| {
                ui.label(RichText::new("An upbeat before the first full bar: bar 1 gets this many beats (quarter notes) and the song's first full bar is bar 2").small().weak());
                let mut b = self.uist.pickup_buf.unwrap_or(if pickup > 0.0 { pickup } else { 1.0 });
                ui.add(egui::DragValue::new(&mut b).range(0.25..=15.75).speed(0.05).fixed_decimals(2).suffix(" beats"));
                self.uist.pickup_buf = Some(b);
                if ui.add(egui::Button::new(if pickup > 0.0 { "Resize the pickup" } else { "Put a pickup in front" }).min_size(Vec2::new(0.0, h))).clicked() {
                    let q = (b * 4.0).round() / 4.0;
                    self.set_pickup_beats(q);
                    self.uist.pickup_buf = None;
                    ui.close();
                }
                if pickup > 0.0 && ui.add(egui::Button::new("No pickup (deletes bar 1 and its notes)").min_size(Vec2::new(0.0, h))).clicked() {
                    self.set_pickup_beats(0.0);
                    self.uist.pickup_buf = None;
                    ui.close();
                }
            });
            r.response.on_hover_text("A short first bar (an upbeat): put one in front, resize it, or take it out");
        });
        match set {
            Some((bar, Some(sig))) => self.set_time_sig(bar, sig),
            Some((bar, None)) => self.remove_time_sig(bar),
            None => {}
        }
    }

    fn help_window(&mut self, ctx: &egui::Context) {
        if self.uist.show_help {
            let mut open = true;
            egui::Window::new("Keyboard shortcuts").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
                // scrolls when the window is shorter than the list
                egui::ScrollArea::vertical().max_height((ctx.content_rect().height() - 120.0).max(200.0)).show(ui, |ui| {
                    egui::Grid::new("help").num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                        for (k, d) in [
                            ("Space", "play / stop"),
                            ("Ctrl+R", "record into the selected track (1-bar count-in); with Loop on, every pass adds notes. Notes are kept as played until Stop, which snaps them (Snap time, Snap key) as its own undo step and outlines the moved ones"),
                            ("Help > Tutorials", "eight step-by-step guides in three groups (Start here, Write and arrange, Sound and mix), the suggested next one marked; dashed outlines in the roll and grid are a step's guide notes: click inside one to add it, or Fill it in for me"),
                            ("Home / End", "to start / to the last bar with notes (the roll scrolls there)"),
                            ("Ctrl+L", "loop on/off"),
                            ("Ctrl+M", "metronome"),
                            ("Z … /  and  Q … ]", "play notes (two rows, from C3 and C4)"),
                            ("Numeric keypad", "pads: 7 8 9 / 4 5 6 / 1 2 3 Enter / 0 . * play drums, scale notes or chords"),
                            ("NumLock", "next pad bank (Drums · Scale · Chords · Samples)"),
                            ("Hold keypad + / −", "accented (127) / soft (55) pad hits"),
                            ("Shift+pad", "note repeat on the grid while held"),
                            ("Dock above the piano", "Pads, Channels, Check song and Mixer as tabs, each with its own height; tap the active tab or ▾ to collapse to the tab row, any tab to open it, ✕ hides a tab"),
                            ("View > Channels", "every chip channel side by side: sound, track, note and level (extra chips show as #2, #3)"),
                            ("View > Mixer", "a strip per track: meter with peak hold, volume fader, pan, reverb and chorus sends, mute, solo (tap the name to select the track); the master strip at the right: master level, stereo meter, what the limiter takes off, a clip light (tap clears it). A drag is one undo step; double-click (double-tap) resets a control; \"auto\" marks a volume or pan with a lane"),
                            ("View > Check song", "the checker's findings with Go buttons that show the place and select the notes; the status bar verdict (✓ / N warnings) opens it, a second click collapses the dock"),
                            ("View > Pads", "on-screen pads in the dock above the piano; right-click a pad to change its sound"),
                            ("Pads tab: plays", "the pads' own track: Auto sends drum pads to the drum track and scale / chord pads to a melodic one"),
                            ("File > Import sample…", "a WAV becomes a sound on a new track (desktop: or drop the file on the window); saving copies it into <song>.samples/"),
                            ("Ctrl+I", "sound picker for the selected track (also the sound button under each track name): every sound with search, Audition and Use"),
                            ("Sound tab > + New sound > Sampler", "a WAV, a kit of WAVs, or the NES DMC (DPCM); the editor's Sample… button replaces a file"),
                            ("File > Export > NSF", "the NES tracks as an NSF for NES players and the console (hardware accurate; GM and other chips are left out and the status bar says so)"),
                            ("Pads: Samples bank", "the song's sample sounds, one per pad; a pad's menu also has Sample and Note…"),
                            ("Setup tab > Output", "where sound goes: the speakers or a MIDI device (every track, the keys and pads, each track on its own channel); \"also play on the speakers\" for both; → MIDI in the status bar while a device plays"),
                            ("Setup tab > Input", "MIDI in port (or all); virtual port \"Retro Music Lab in\"; channel 10 plays the drum track; pitch bend range"),
                            ("View > Wheels", "pitch bend ribbon (springs back) and mod wheel (vibrato) left of the piano; a MIDI keyboard's bend, mod wheel, aftertouch, CC 7 / CC 11 and program change work too"),
                            ("PageUp / PageDown", "octave up / down"),
                            ("F2 / F3", "key velocity down / up"),
                            ("Ctrl+T", "Snap time (on by default): notes you draw, step or record move to the Grid value when written (a recording at Stop); off, they stay where played"),
                            ("Ctrl+K", "Snap key (off by default): notes you draw, step or record move to the nearest note of the key when written (its section's key, else the song's; minor keeps its raised sixth and seventh); what you hear while playing never changes; drums excluded"),
                            ("Key (transport)", "the key at the playhead (◆: a section's own); tap for the tonic and scale menus (major, the minors, the modes, pentatonics, blues, chromatic), the scale's notes, a field to type one, and the playhead's section key"),
                            ("Ctrl+H", "chord mode (one key = diatonic triad)"),
                            ("Tab", "piano roll / pattern grid"),
                            ("Click", "roll: add a note on the selected track"),
                            ("Drag / edge drag", "roll: move / resize every selected note (a drag on an unselected note selects it; Ctrl+drag adds it)"),
                            ("Drag on empty space", "roll: box-select notes (Shift adds, Ctrl toggles; touch: Select toggle in the header)"),
                            ("Alt+drag / middle-drag", "roll: pan"),
                            ("Right-click", "roll: note menu (delete, arpeggio, slide, duty, vibrato)"),
                            ("Ctrl+E", "step record: keys write at the playhead and advance; Enter (or Rest) leaves a rest"),
                            ("Ctrl+Shift+L", "loop the bars of the selection"),
                            ("Ctrl+D", "duplicate the selection one phrase later"),
                            ("Shift+click / Ctrl+click", "roll: add a note to the selection or take it out"),
                            ("Arrows", "roll: nudge selection · grid: move cursor"),
                            ("Delete", "delete selection / clear grid cell"),
                            ("Ctrl+A", "select all notes of the track"),
                            ("Ctrl+C / Ctrl+X", "copy / cut the selection (grid: the cursor cell)"),
                            ("Ctrl+V", "paste at the start of the playhead's bar (grid: at the cursor)"),
                            ("Ctrl+Shift+V", "paste after the last note of the track"),
                            ("Right-click empty roll", "Paste here / Select all in this bar"),
                            ("View > Ghost notes", "the other tracks' notes, faint, behind the selected track's (drums only with drums); on by default"),
                            ("Vol (roll, left of the velocity lane)", "volume automation lane: click adds a point, drag moves, right-click removes, double-click clears (touch: tap, drag, long-press, double-tap)"),
                            ("Pan (roll, under Vol)", "pan automation lane, edited like the volume lane: up is right, down is left (every track follows it; chip tracks stay centred when the song is strict)"),
                            ("Sound tab > On a MIDI device", "the GM program (gm=) and drum (gmkey=) the sound plays on a MIDI device"),
                            ("Setup > Output > Device delay", "with a device and the speakers: auto waits one audio buffer so both line up; custom sets the wait in ms (0-250, 0 sends at once)"),
                            ("Sections > Key…", "with a section selected: its own key (Same as the song removes it), play it transposed (badge in the bar header), modulate its notes to another key (the section key follows), or move them ±1 / ±12"),
                            ("Assist > Detect key", "names the key from the notes; a song that has a key keeps it and Detect offers Use / Keep"),
                            ("Sections > Sounds…", "with a section selected: give tracks another sound inside it"),
                            ("Sections > Play again", "with a section selected: play it again later in the song without copying it (after the Order entry you picked, else at the end); the first one starts the order from the sections as they are"),
                            ("Order row (under Sections)", "the order the sections play in: tap an entry for transpose (±1, ±12, a number), times, move left / right, play from here, remove; drag an entry onto another to move it (desktop); Use the written order removes it. Later passes are ghosted in the roll with their badge (Chorus 3/3 +2) and edit the written notes; sections left out are drawn after the end, marked not played, and stay editable"),
                            ("Sections > bars < >", "move the section's written bars (the notes move); Unroll writes repeats and the play order out as real bars"),
                            ("Sound tab > Echo", "delayed, quieter copies of a track's notes (also the track's right-click menu); Freeze writes them as notes"),
                            ("Sound tab > Reverb / Chorus", "how much of the track goes to the song's one reverb and chorus (also the track's right-click menu and the mixer); every kind of sound shares the room"),
                            ("Song tab > master, Reverb room", "the whole song's level before the limiter, the reverb's room (room, hall, plate) and its decay in seconds"),
                            ("File > Export > Audio…", "the song as FLAC, MP3, OGG Vorbis or WAV: the file name's extension picks (the last one used is the default); tags from the title and the Song tab's Artist and Album; the status line gives length, peak, gain and size (tablet: FLAC and WAV, a button per format)"),
                            ("File > Export > Stems…", "one file per track in a folder (01 Lead.flac...), each as long as the mix so they line up at zero; muted tracks skipped; the last audio format"),
                            ("File > Export > WAV bit depth, Quality", "16 or 24-bit for WAV and FLAC; Smaller / Standard / Best for MP3 (LAME V5/V2/V0) and OGG (q3/q5/q8)"),
                            ("File > Export > Normalise audio exports", "on by default: an audio export is scaled so its peak is -1 dBFS (stems: all by the mix's gain), and the status line says by how much; a song with reverb gets its tail"),
                            ("Right-click a bar number", "roll and grid: tempo change, and time signature change (1 to 16 over 2, 4, 8 or 16), from that bar (touch: long-press); Song tab > Tempo and Time signature list them; a teal flag marks a signature change"),
                            ("Time signature (transport)", "the signature at the playhead (◆: the song has changes); picking one changes the signature in force there, the notes keep their place and the bar lines after it move"),
                            ("Song tab > Pickup…", "a short first bar (an upbeat) of that many beats: put in front, resized or taken out; the first full bar is then bar 2"),
                            ("Metronome in other metres", "each bar clicks its own beat: quarters in 3/4, eighths in 6/8 with the fourth lighter, 5/4 as 3+2, 7/8 as 2+2+3; the count-in is one bar of the signature at the playhead"),
                            ("Ctrl+Z / Ctrl+Y", "undo / redo (also ↶ ↷ in the transport); the view scrolls to the change and selects its track"),
                            ("Edit > History", "jump back or forward several steps at once"),
                            ("Follow (transport)", "scroll the roll with the playhead; scrolling away pauses it (the button dims) until the playhead is back in view, you press play, or you click Follow again"),
                            ("oct - + / vel (status bar)", "octave and velocity of the keyboard and on-screen piano"),
                            ("Ctrl+S", "save; unsaved work is also autosaved to a side file and comes back on the next start (File > Revert to saved drops it)"),
                            ("Wheel / Shift+wheel / Ctrl+wheel", "roll: scroll pitch / scroll time / zoom time about the pointer"),
                            ("Ctrl+Shift+wheel / Alt+wheel", "roll: taller or shorter rows about the pointer (View > Zoom rows; touch: pinch, or − + Fit in the roll header)"),
                            ("Ctrl+= / Ctrl+- / Ctrl+0", "UI scale"),
                            ("Esc", "all notes off; with no key held, clears the selection"),
                            ("F1", "this window"),
                        ] {
                            ui.label(RichText::new(k).monospace().color(ACCENT));
                            ui.label(d);
                            ui.end_row();
                        }
                    });
                });
            });
            self.uist.show_help = open;
        }
        if self.uist.about {
            let mut open = true;
            egui::Window::new("About").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
                ui.heading("Retro Music Lab");
                ui.label("A music maker with NES, Game Boy, C64 SID and Atari POKEY chips, SoundFont instruments, smart assist, MCP for coding agents.");
                ui.label(RichText::new(format!("version {}", env!("CARGO_PKG_VERSION"))).small().color(TEXT_DIM));
                ui.hyperlink("https://github.com/carlosbravoa/chipsmith");
            });
            self.uist.about = open;
        }
    }

    /// Transport bar, first group: ◀◀ ▶ ● ↶ ↷ Loop Click, the position,
    /// tempo, time signature and key.
    fn transport_row(&mut self, ui: &mut egui::Ui, playing: bool, pos: Tick, played: Tick, repeats: &engine::arrange::RepeatMap) {
        let big = |t: &str| RichText::new(t).size(17.0);
        if ui.add(egui::Button::new(big("◀◀")).min_size(Vec2::new(34.0, 30.0))).on_hover_text("To start (Home)").clicked() {
            self.seek_reveal(0);
        }
        let play = ui.add(egui::Button::new(big(if playing { "■" } else { "▶" })).min_size(Vec2::new(44.0, 30.0)).fill(if playing { theme::faint(ACCENT, 90) } else { theme::PANEL_2 }));
        if play.on_hover_text("Play / stop (Space)").clicked() {
            self.toggle_play();
        }
        let rec = ui.add(egui::Button::new(RichText::new("●").size(17.0).color(if self.recording { Color32::WHITE } else { REC })).min_size(Vec2::new(34.0, 30.0)).fill(if self.recording { REC } else { theme::PANEL_2 }));
        if rec.on_hover_text("Record the keyboard into the selected track after a 1-bar count-in (Ctrl+R). With Loop on, every pass adds notes").clicked() {
            self.toggle_record();
        }
        // one-tap undo / redo (the Edit menu is two taps away on a tablet)
        let undo_tip = self.doc.undo_labels().next().map(|l| format!("Undo {l}")).unwrap_or_else(|| "Nothing to undo".to_string());
        if ui.add_enabled(self.doc.can_undo(), egui::Button::new(big("↶")).min_size(Vec2::new(34.0, 30.0))).on_hover_text(undo_tip).on_disabled_hover_text("Nothing to undo").clicked() {
            self.undo_steps(1);
        }
        let redo_tip = self.doc.redo_labels().next().map(|l| format!("Redo {l}")).unwrap_or_else(|| "Nothing to redo".to_string());
        if ui.add_enabled(self.doc.can_redo(), egui::Button::new(big("↷")).min_size(Vec2::new(34.0, 30.0))).on_hover_text(redo_tip).on_disabled_hover_text("Nothing to redo").clicked() {
            self.redo_steps(1);
        }
        let mut lp = self.looping;
        if ui.add(egui::Button::selectable(lp, RichText::new("⟲ Loop")).min_size(Vec2::new(0.0, 30.0))).on_hover_text("Ctrl+L").clicked() {
            lp = !lp;
            self.looping = lp;
            self.apply_loop();
        }
        let mut met = self.metronome;
        if ui.add(egui::Button::selectable(met, "Click").min_size(Vec2::new(0.0, 30.0))).on_hover_text("Metronome (Ctrl+M)").clicked() {
            met = !met;
            self.metronome = met;
            self.handle.send(Command::SetMetronome(met));
        }
        ui.separator();
        // time display
        let (bar, beat) = self.doc.song().bar_beat(pos);
        let countin = self.handle.status.countin.load(Ordering::Relaxed);
        let time = if countin > 0 { format!("count {}", (countin as f64 / score::PPQ as f64).ceil() as u32) } else { format!("{bar:03}:{beat:05.2}") };
        let (r, p) = ui.allocate_painter(Vec2::new(118.0, 30.0), Sense::hover());
        p.rect_filled(r.rect, CornerRadius::same(5), theme::BG);
        p.text(r.rect.center(), egui::Align2::CENTER_CENTER, time, egui::FontId::monospace(18.0), if countin > 0 { ACCENT } else { theme::TEXT });
        // inside a repeated section: which pass (the bar shown is the written
        // one); with a play order the section, its pass and its transpose
        if countin == 0 {
            if let Some(text) = pass_text(self.doc.song(), repeats, played) {
                ui.label(RichText::new(text).monospace().color(TEXT_DIM)).on_hover_text("Which time this section plays (the bar shown is the written bar)");
            }
        }
        // tempo
        let mut bpm = self.doc.song().initial_bpm();
        let r = ui.add(egui::DragValue::new(&mut bpm).range(20.0..=400.0).speed(0.5).suffix(" bpm").max_decimals(1));
        if r.changed() {
            self.doc.edit_coalesced("tempo", |s| s.tempos[0].bpm = bpm);
        }
        // time signature: the one at the playhead; picking one changes the
        // signature in force there (the header's or the last TIME line)
        let ts = self.doc.song().sig_at(pos);
        let changed_here = self.doc.song().has_time_changes();
        let mut pick: Option<(u8, u8)> = None;
        let label = if changed_here { format!("{ts}◆") } else { ts.to_string() };
        let r = egui::ComboBox::from_id_salt("tsig").selected_text(label).width(60.0).show_ui(ui, |ui| {
            for (n, d) in [(4, 4), (3, 4), (2, 4), (6, 8), (5, 4), (7, 8), (9, 8), (12, 8), (2, 2)] {
                if ui.selectable_label(ts.num == n && ts.den == d, format!("{n}/{d}")).clicked() {
                    pick = Some((n, d));
                }
            }
        });
        if changed_here {
            r.response.on_hover_text("The time signature at the playhead (◆: the song has changes); picking one changes the signature in force here. Changes: right-click (long-press) a bar number, or the Song tab");
        }
        if let Some((n, d)) = pick {
            self.set_time_sig_at_playhead(score::TimeSig { num: n, den: d });
        }
        // key: the key at the playhead, its picker (and the section's)
        self.key_control(ui);
    }

    /// Transport bar, second group: grid, step entry, the two snaps and chord, the
    /// view toggles and Follow.
    fn tools_row(&mut self, ui: &mut egui::Ui) {
        egui::ComboBox::from_id_salt("quant").selected_text(format!("Grid {}", self.quant.label())).show_ui(ui, |ui| {
            for (q, l) in Quant::CHOICES {
                ui.selectable_value(&mut self.quant, q, l);
            }
        });
        ui.toggle_value(&mut self.step_record, "Step").on_hover_text("Ctrl+E: while stopped, keys write notes at the playhead and advance by the grid");
        if self.step_record && ui.button("Rest").on_hover_text("Enter: leave a rest, one grid step").clicked() {
            self.step_rest();
        }
        if ui.add(egui::Button::selectable(self.snap_time, "Snap time")).on_hover_text("Ctrl+T: notes you draw or record move to the Grid value when they are written (a recording when you stop it). Off: they stay exactly where you play or draw them").clicked() {
            self.toggle_snap_time();
        }
        if ui.add(egui::Button::selectable(self.snap_key, "Snap key")).on_hover_text("Ctrl+K: notes you draw or record move to the nearest note of the key (the section's or the song's) when they are written (a recording when you stop it); what you hear while playing never changes. Drums are left alone").clicked() {
            self.toggle_snap_key();
        }
        ui.toggle_value(&mut self.chord_mode, "Chord").on_hover_text("Ctrl+H: one key plays a diatonic triad");
        ui.separator();
        let roll = self.view == View::Roll;
        if ui.add(egui::Button::selectable(roll, "Roll")).clicked() {
            self.view = View::Roll;
        }
        if ui.add(egui::Button::selectable(!roll, "Grid")).on_hover_text("Tab").clicked() {
            self.view = View::Grid;
            self.grid.scroll_to_cursor = true;
        }
        // lit while the roll follows (or will when play starts); dim while a
        // scroll away from the playhead has paused it
        let playing = self.handle.status.is_playing();
        let paused = self.roll.follow_pref && !self.roll.follow && playing;
        let tip = if paused { "Paused while you look elsewhere: click to go back to the playhead (it also resumes when the playhead comes into view, or on play)" } else { "Scroll the roll with the playhead" };
        if ui.add(egui::Button::selectable(self.roll.follow_pref && !paused, "Follow")).on_hover_text(tip).clicked() {
            if paused {
                self.roll.follow = true;
            } else {
                self.roll.follow_pref = !self.roll.follow_pref;
                self.roll.follow = self.roll.follow_pref;
            }
        }
    }

    /// The peak meter (and REC) at the right end of the transport bar.
    fn transport_meter(&mut self, ui: &mut egui::Ui) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // peak meter
            let peak = self.handle.status.peak.load(Ordering::Relaxed) as f32 / 1000.0;
            // takes what the bar leaves (at 1280 wide the undo buttons
            // use most of the room it had), so it never overlaps Follow
            let rec_w = if self.recording { 34.0 } else { 0.0 };
            // (left out when even 20 points are not there)
            let meter_w = (ui.available_width() - rec_w - 8.0).min(90.0);
            if meter_w >= 20.0 {
                let (r, p) = ui.allocate_painter(Vec2::new(meter_w, 10.0), Sense::hover());
                p.rect_filled(r.rect, CornerRadius::same(3), theme::BG);
                let w = r.rect.width() * peak.min(1.0);
                let c = if peak > 0.95 { REC } else if peak > 0.7 { ACCENT } else { theme::OK };
                p.rect_filled(Rect::from_min_size(r.rect.min, Vec2::new(w, r.rect.height())), CornerRadius::same(3), c);
            }
            if self.recording {
                ui.label(RichText::new("REC").color(REC).strong());
            }
        });
    }

    fn template_dialog(&mut self, ctx: &egui::Context) {
        let Some((mut name, mut notes)) = self.uist.template_dialog.clone() else { return };
        let mut close = false;
        egui::Window::new("Save as template").collapsible(false).resizable(false).show(ctx, |ui| {
            ui.label("Keeps the instruments and the track layout for File > New from template.");
            ui.horizontal(|ui| {
                ui.label("Name");
                ui.text_edit_singleline(&mut name);
            });
            ui.checkbox(&mut notes, "Include notes and sections");
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() && !name.trim().is_empty() {
                    match crate::library::save_template(name.trim(), self.doc.song(), notes) {
                        Ok(p) => self.set_status(format!("Template saved: {}", p.display())),
                        Err(e) => self.set_status(format!("Template failed: {e}")),
                    }
                    self.uist.templates.clear();
                    close = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });
        });
        self.uist.template_dialog = if close { None } else { Some((name, notes)) };
    }
}

/// Hover text of Setup > Output > Device delay.
/// The transport's pass text at played tick `played`: `2/3` inside a
/// repeated section; with a play order `Chorus 3/3 +2` (the section, which
/// time it plays and the pass's transpose). None where nothing repeats.
pub fn pass_text(song: &score::Song, map: &engine::arrange::RepeatMap, played: Tick) -> Option<String> {
    let seg = map.segment_at(played)?;
    if map.has_order() {
        let name = seg.section.and_then(|i| song.sections.get(i)).map(|s| s.name.as_str())?;
        let mut t = name.to_string();
        if seg.passes > 1 {
            t.push_str(&format!(" {}/{}", seg.pass + 1, seg.passes));
        }
        if seg.transpose != 0 {
            t.push_str(&format!(" {:+}", seg.transpose));
        }
        return Some(t);
    }
    (seg.passes > 1).then(|| format!("{}/{}", seg.pass + 1, seg.passes))
}

const DEVICE_DELAY_HELP: &str = "How long the device waits so it lines up with the speakers. Auto is the audio buffer; a larger value helps when the speakers add their own latency (PipeWire, Bluetooth).";
