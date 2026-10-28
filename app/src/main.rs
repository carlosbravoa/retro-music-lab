//! Chipsmith: retro music maker. SDL2 window, egui UI, audio callback into the
//! engine. See SCOPE.md for the milestones.

mod arrange_ui;
mod assist_ui;
mod bridge;
mod grid;
mod keys;
mod midi;
mod panel;
mod settings;
mod render;
mod roll;

use anyhow::{Context, Result};
use egui_sdl2_gl::egui::FullOutput;
use egui_sdl2_gl::sdl2::audio::{AudioCallback, AudioSpecDesired};
use egui_sdl2_gl::sdl2::event::Event;
use egui_sdl2_gl::sdl2::keyboard::{Keycode, Mod, Scancode};
use egui_sdl2_gl::sdl2::video::{GLProfile, SwapInterval};
use egui_sdl2_gl::{egui, gl, sdl2, DpiScaling, ShaderVersion};
use engine::theory::Key;
use engine::{Command, Document, EngineHandle};
use grid::{GridAction, GridView};
use keys::KeyMap;
use panel::PanelState;
use roll::{RollAction, RollView};
use score::{Note, Song, Tick, PPQ};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Instant;

struct Callback {
    engine: engine::AudioEngine,
}

impl AudioCallback for Callback {
    type Channel = f32;
    fn callback(&mut self, out: &mut [f32]) {
        self.engine.render(out);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Roll,
    Grid,
}

/// Quantize grid: divisions per beat, optionally triplet.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Quant {
    div: u32,
    triplet: bool,
}

impl Quant {
    const CHOICES: [(Quant, &'static str); 7] = [
        (Quant { div: 1, triplet: false }, "1/4"),
        (Quant { div: 2, triplet: false }, "1/8"),
        (Quant { div: 4, triplet: false }, "1/16"),
        (Quant { div: 8, triplet: false }, "1/32"),
        (Quant { div: 2, triplet: true }, "1/8T"),
        (Quant { div: 4, triplet: true }, "1/16T"),
        (Quant { div: 1, triplet: true }, "1/4T"),
    ];
    fn ticks(self) -> Tick {
        let t = PPQ as Tick / self.div as Tick;
        if self.triplet { t * 2 / 3 } else { t }
    }
    fn label(self) -> &'static str {
        Self::CHOICES.iter().find(|(q, _)| *q == self).map(|(_, l)| *l).unwrap_or("?")
    }
}

pub struct App {
    doc: Document,
    handle: EngineHandle,
    roll: RollView,
    grid: GridView,
    panel: PanelState,
    view: View,
    selected: Option<usize>,
    keymap: KeyMap,
    /// Scancode -> sounding pitches (several in chord mode).
    held: HashMap<Scancode, Vec<u8>>,
    assist: assist_ui::AssistState,
    arr: arrange_ui::ArrangeState,
    looping: bool,
    /// Loop range set by an agent or a section; None = whole song.
    loop_custom: Option<(Tick, Tick)>,
    mcp_rx: Option<std::sync::mpsc::Receiver<mcp::Call>>,
    metronome: bool,
    scale_lock: bool,
    chord_mode: bool,
    quant: Quant,
    recording: bool,
    /// Notes recorded in the current pass, not yet committed.
    take: Vec<Note>,
    /// Pitch -> (start tick, velocity) for keys still held while recording.
    pending: HashMap<u8, (Tick, u8)>,
    last_wraps: u32,
    settings: settings::Settings,
    midi_out: Option<midi::MidiOut>,
    midi_ports: Vec<String>,
    gm_to_midi: bool,
    status_line: String,
    sf2_name: String,
    path_field: String,
    last_sent_revision: u64,
}

impl App {
    fn new(handle: EngineHandle, sf2_name: String) -> App {
        App {
            doc: Document::new(Song::default(), None),
            handle,
            roll: RollView::default(),
            grid: GridView::default(),
            panel: PanelState::default(),
            view: View::Roll,
            selected: None,
            keymap: KeyMap::default(),
            held: HashMap::new(),
            assist: assist_ui::AssistState::default(),
            arr: arrange_ui::ArrangeState::default(),
            looping: false,
            loop_custom: None,
            mcp_rx: None,
            metronome: false,
            scale_lock: false,
            chord_mode: false,
            quant: Quant { div: 4, triplet: false },
            recording: false,
            take: Vec::new(),
            pending: HashMap::new(),
            last_wraps: 0,
            settings: settings::Settings::default(),
            midi_out: None,
            midi_ports: Vec::new(),
            gm_to_midi: false,
            status_line: "New or Demo to start, or open a .score/.mid. Space plays, Z-/ and Q-] play notes, Ctrl+R records.".into(),
            sf2_name,
            path_field: String::new(),
            last_sent_revision: u64::MAX,
        }
    }

    /// Apply loaded settings to the live state.
    fn apply_settings(&mut self) {
        let s = self.settings.clone();
        self.quant = Quant { div: s.quant_div.max(1), triplet: s.quant_triplet };
        self.metronome = s.metronome;
        self.handle.send(Command::SetMetronome(s.metronome));
        self.keymap.velocity = s.velocity.clamp(1, 127);
        self.keymap.octave = s.octave.clamp(-4, 4);
        if !s.midi_port.is_empty() {
            self.open_midi_port(&s.midi_port);
        }
    }

    fn snapshot_settings(&mut self) {
        self.settings.quant_div = self.quant.div;
        self.settings.quant_triplet = self.quant.triplet;
        self.settings.metronome = self.metronome;
        self.settings.velocity = self.keymap.velocity;
        self.settings.octave = self.keymap.octave;
        self.settings.midi_port = self.midi_out.as_ref().map(|m| m.name.clone()).unwrap_or_default();
        self.settings.last_file = self.doc.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
    }

    pub fn save_settings(&mut self) {
        self.snapshot_settings();
        self.settings.save();
    }

    pub fn open_midi_port(&mut self, name: &str) {
        self.close_midi_port();
        let (tx, rx) = rtrb::RingBuffer::new(4096);
        match midi::MidiOut::open(name, rx) {
            Ok(m) => {
                self.status_line = format!("MIDI out: {}", m.name);
                self.midi_out = Some(m);
                self.handle.send(Command::SetMidiOut(Some(tx)));
            }
            Err(e) => self.status_line = format!("MIDI out: {e}"),
        }
    }

    pub fn close_midi_port(&mut self) {
        if self.midi_out.is_some() {
            self.handle.send(Command::SetMidiOut(None));
            self.midi_out = None;
        }
    }

    fn push_song(&mut self) {
        self.handle.send(Command::SetSong(self.doc.playable()));
        self.last_sent_revision = self.doc.revision;
        if self.selected.map(|s| s >= self.doc.song().tracks.len()).unwrap_or(true) {
            self.selected = (!self.doc.song().tracks.is_empty()).then_some(0);
        }
        self.apply_loop();
    }

    fn loop_range(&self) -> (Tick, Tick) {
        if let Some(r) = self.loop_custom {
            return r;
        }
        let song = self.doc.song();
        let end = song.tick_of_bar(song.length_bars() + 1);
        (0, end.max(song.ticks_per_bar()))
    }

    fn apply_loop(&mut self) {
        let range = self.looping.then(|| self.loop_range());
        self.handle.send(Command::SetLoop(range));
    }

    fn key(&self) -> Option<Key> {
        self.doc.song().key.as_deref().and_then(Key::parse)
    }

    fn open(&mut self, path: PathBuf) {
        match score::load_path(&path) {
            Ok(song) => {
                let n: usize = song.tracks.iter().map(|t| t.notes.len()).sum();
                let msg = format!("Loaded {} ({} tracks, {} notes, {:.0} bpm)", path.display(), song.tracks.len(), n, song.initial_bpm());
                self.load_song(song, Some(path), msg);
            }
            Err(e) => self.status_line = format!("Open failed: {e}"),
        }
    }

    fn load_song(&mut self, song: Song, path: Option<PathBuf>, msg: String) {
        self.status_line = msg;
        self.path_field = path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
        self.doc = Document::new(song, path);
        self.selected = None;
        self.roll.selection.clear();
        self.recording = false;
        self.take.clear();
        self.pending.clear();
        self.handle.send(Command::Stop);
        self.handle.send(Command::Seek(0));
        self.push_song();
    }

    fn save(&mut self) {
        if self.doc.path.as_ref().map(|p| p.extension().map(|e| e != "score").unwrap_or(true)).unwrap_or(true) {
            let p = self.doc.path.clone().unwrap_or_else(|| PathBuf::from("untitled.score")).with_extension("score");
            self.doc.path = Some(p);
        }
        match self.doc.save() {
            Ok(p) => {
                self.status_line = format!("Saved {}", p.display());
                self.path_field = p.display().to_string();
            }
            Err(e) => self.status_line = format!("Save failed: {e}"),
        }
    }

    fn toggle_play(&mut self) {
        if self.handle.status.is_playing() {
            self.stop();
        } else {
            self.handle.send(Command::Play);
        }
    }

    fn stop(&mut self) {
        self.handle.send(Command::Stop);
        if self.recording {
            self.finish_pending(self.handle.status.position());
            self.commit_take("record");
            self.recording = false;
        }
    }

    fn toggle_record(&mut self) {
        if self.recording {
            self.finish_pending(self.handle.status.position());
            self.commit_take("record");
            self.recording = false;
            self.status_line = "Recording stopped".into();
            return;
        }
        if self.selected.is_none() {
            self.status_line = "Select a track to record into".into();
            return;
        }
        self.recording = true;
        self.last_wraps = self.handle.status.loop_wraps.load(Ordering::Relaxed);
        if !self.handle.status.is_playing() {
            if !self.looping {
                self.looping = true;
                self.apply_loop();
            }
            let bar = self.doc.song().ticks_per_bar();
            self.handle.send(Command::PlayCountIn(bar));
            self.status_line = "Count-in... play on the keyboard, the loop records every pass (Ctrl+R stops)".into();
        } else {
            self.status_line = "Recording".into();
        }
    }

    /// Pitches a physical key produces right now (scale lock, chord mode).
    fn pitches_for(&self, sc: Scancode) -> Vec<u8> {
        let Some(raw) = self.keymap.note(sc) else { return vec![] };
        let key = self.key();
        let p = match (self.scale_lock, key) {
            (true, Some(k)) => k.snap(raw),
            _ => raw,
        };
        match (self.chord_mode, key) {
            (true, Some(k)) => k.chord(p, false),
            (true, None) => vec![p, p + 4, p + 7].into_iter().filter(|x| *x <= 127).collect(),
            _ => vec![p],
        }
    }

    fn note_down(&mut self, sc: Scancode) {
        if self.held.contains_key(&sc) {
            return;
        }
        let pitches = self.pitches_for(sc);
        if pitches.is_empty() {
            return;
        }
        let track = self.selected.unwrap_or(0) as u16;
        let vel = self.keymap.velocity;
        let pos = self.handle.status.position();
        let recording_live = self.recording && self.handle.status.is_playing() && self.handle.status.countin.load(Ordering::Relaxed) == 0;
        for &p in &pitches {
            self.handle.send(Command::NoteOn { track, key: p, vel });
            if recording_live {
                self.pending.insert(p, (pos, vel));
            }
        }
        if self.view == View::Grid {
            let step = self.quant.ticks();
            let row = self.grid.row;
            let col = self.grid.col;
            let tick = row as Tick * step;
            let dur = step * self.grid.step.max(1) as Tick;
            if col < self.doc.song().tracks.len() {
                self.doc.edit("enter note", |s| {
                    let t = &mut s.tracks[col];
                    t.notes.retain(|n| !(n.start == tick && pitches.contains(&n.pitch)));
                    for &p in &pitches {
                        t.notes.push(Note::new(tick, dur, p, vel));
                    }
                });
                self.grid.row += self.grid.step.max(1);
                self.grid.scroll_to_cursor = true;
            }
        }
        self.held.insert(sc, pitches);
    }

    fn note_up(&mut self, sc: Scancode) {
        let Some(pitches) = self.held.remove(&sc) else { return };
        let track = self.selected.unwrap_or(0) as u16;
        let pos = self.handle.status.position();
        for p in pitches {
            self.handle.send(Command::NoteOff { track, key: p });
            if let Some((start, vel)) = self.pending.remove(&p) {
                self.add_to_take(start, pos, p, vel);
            }
        }
    }

    fn add_to_take(&mut self, start: Tick, end: Tick, pitch: u8, vel: u8) {
        let q = self.quant.ticks();
        let (loop_start, loop_end) = self.loop_range();
        let s = (start + q / 2) / q * q;
        let mut e = if end >= start { end } else { loop_end }; // key released after a wrap
        e = ((e + q / 2) / q * q).max(s + q);
        if self.looping {
            e = e.min(loop_end.max(s + q));
        }
        let _ = loop_start;
        self.take.push(Note::new(s, e - s, pitch, vel));
    }

    /// Close notes still held (loop wrapped or recording stopped) at `at`.
    fn finish_pending(&mut self, at: Tick) {
        let pend: Vec<(u8, (Tick, u8))> = self.pending.drain().collect();
        for (p, (start, vel)) in pend {
            self.add_to_take(start, at, p, vel);
            // keep recording the held key from the loop start
            if self.recording {
                self.pending.insert(p, (0, vel));
            }
        }
    }

    fn commit_take(&mut self, label: &str) {
        if self.take.is_empty() {
            return;
        }
        let Some(ti) = self.selected else { return };
        let notes = std::mem::take(&mut self.take);
        let n = notes.len();
        self.doc.edit(format!("{label} ({n} notes)"), |s| {
            if let Some(t) = s.tracks.get_mut(ti) {
                t.notes.extend(notes);
            }
        });
    }

    /// Called every frame: commit a recording pass when the loop wraps.
    fn poll_recording(&mut self) {
        if !self.recording {
            return;
        }
        let wraps = self.handle.status.loop_wraps.load(Ordering::Relaxed);
        if wraps != self.last_wraps {
            self.last_wraps = wraps;
            let (_, end) = self.loop_range();
            self.finish_pending(end);
            self.commit_take("record pass");
        }
        if !self.handle.status.is_playing() {
            self.finish_pending(self.handle.status.position());
            self.commit_take("record");
            self.recording = false;
        }
    }

    fn delete_selection(&mut self) {
        match self.view {
            View::Roll => {
                let Some(ti) = self.selected else { return };
                if self.roll.selection.is_empty() {
                    return;
                }
                let sel = std::mem::take(&mut self.roll.selection);
                self.doc.edit(format!("delete {} notes", sel.len()), |s| {
                    let t = &mut s.tracks[ti];
                    let mut i = 0;
                    t.notes.retain(|_| {
                        let keep = !sel.contains(&i);
                        i += 1;
                        keep
                    });
                });
            }
            View::Grid => {
                let step = self.quant.ticks();
                let tick = self.grid.row as Tick * step;
                let col = self.grid.col;
                if col < self.doc.song().tracks.len() {
                    self.doc.edit("clear cell", |s| s.tracks[col].notes.retain(|n| !(n.start >= tick && n.start < tick + step)));
                }
            }
        }
    }

    fn key_down(&mut self, sc: Scancode, keycode: Option<Keycode>, m: Mod, repeat: bool) {
        let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
        let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        if repeat && !matches!(keycode, Some(Keycode::Up | Keycode::Down | Keycode::Left | Keycode::Right)) {
            return;
        }
        match keycode {
            Some(Keycode::Space) => return self.toggle_play(),
            Some(Keycode::Home) => return self.handle.send(Command::Seek(0)),
            Some(Keycode::Escape) => return self.handle.send(Command::Panic),
            Some(Keycode::Tab) => {
                self.view = if self.view == View::Roll { View::Grid } else { View::Roll };
                self.grid.scroll_to_cursor = true;
                return;
            }
            Some(Keycode::Delete) | Some(Keycode::Backspace) => return self.delete_selection(),
            Some(Keycode::Z) if ctrl && shift => {
                if let Some(l) = self.doc.redo() {
                    self.status_line = format!("Redo {l}");
                }
                return;
            }
            Some(Keycode::Z) if ctrl => {
                if let Some(l) = self.doc.undo() {
                    self.status_line = format!("Undo {l}");
                }
                return;
            }
            Some(Keycode::Y) if ctrl => {
                if let Some(l) = self.doc.redo() {
                    self.status_line = format!("Redo {l}");
                }
                return;
            }
            Some(Keycode::S) if ctrl => return self.save(),
            Some(Keycode::R) if ctrl => return self.toggle_record(),
            Some(Keycode::M) if ctrl => {
                self.metronome = !self.metronome;
                return self.handle.send(Command::SetMetronome(self.metronome));
            }
            Some(Keycode::K) if ctrl => {
                self.scale_lock = !self.scale_lock;
                return;
            }
            Some(Keycode::H) if ctrl => {
                self.chord_mode = !self.chord_mode;
                return;
            }
            Some(Keycode::L) if ctrl => {
                self.looping = !self.looping;
                return self.apply_loop();
            }
            Some(Keycode::PageUp) => {
                self.keymap.octave = (self.keymap.octave + 1).min(4);
                return;
            }
            Some(Keycode::PageDown) => {
                self.keymap.octave = (self.keymap.octave - 1).max(-4);
                return;
            }
            Some(Keycode::Up) if self.view == View::Grid => {
                self.grid.row = self.grid.row.saturating_sub(if ctrl { 4 } else { 1 });
                self.grid.scroll_to_cursor = true;
                return;
            }
            Some(Keycode::Down) if self.view == View::Grid => {
                self.grid.row += if ctrl { 4 } else { 1 };
                self.grid.scroll_to_cursor = true;
                return;
            }
            Some(Keycode::Left) if self.view == View::Grid => {
                self.grid.col = self.grid.col.saturating_sub(1);
                self.selected = Some(self.grid.col);
                return;
            }
            Some(Keycode::Right) if self.view == View::Grid => {
                self.grid.col = (self.grid.col + 1).min(self.doc.song().tracks.len().saturating_sub(1));
                self.selected = Some(self.grid.col);
                return;
            }
            Some(Keycode::Up) => return self.nudge_selection(0, 1),
            Some(Keycode::Down) => return self.nudge_selection(0, -1),
            Some(Keycode::Left) => return self.nudge_selection(-(self.quant.ticks() as i64), 0),
            Some(Keycode::Right) => return self.nudge_selection(self.quant.ticks() as i64, 0),
            _ => {}
        }
        if ctrl {
            return;
        }
        self.note_down(sc);
    }

    fn nudge_selection(&mut self, dt: i64, dp: i32) {
        if self.view == View::Roll && !self.roll.selection.is_empty() {
            self.move_selected(dt, dp);
        }
    }

    fn move_selected(&mut self, dt: i64, dp: i32) {
        let Some(ti) = self.selected else { return };
        let sel = self.roll.selection.clone();
        let mut moved: Vec<Note> = Vec::new();
        self.doc.edit("move notes", |s| {
            let t = &mut s.tracks[ti];
            let mut i = 0;
            t.notes.retain(|n| {
                let hit = sel.contains(&i);
                i += 1;
                if hit {
                    let mut m = n.clone();
                    m.start = (m.start as i64 + dt).max(0) as Tick;
                    m.pitch = (m.pitch as i32 + dp).clamp(0, 127) as u8;
                    moved.push(m);
                }
                !hit
            });
            t.notes.extend(moved.iter().cloned());
        });
        // reselect the moved notes in the re-sorted track
        let t = &self.doc.song().tracks[ti];
        self.roll.selection = t.notes.iter().enumerate().filter(|(_, n)| moved.contains(n)).map(|(i, _)| i).collect();
    }

    fn key_up(&mut self, sc: Scancode) {
        self.note_up(sc);
    }

    fn ui(&mut self, ctx: &egui::Context) {
        let playing = self.handle.status.is_playing();
        let pos = self.handle.status.position();

        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let mut new_song: Option<(String, bool)> = None;
                ui.menu_button("New", |ui| {
                    for chip in ["gm", "nes", "gameboy", "c64", "atari"] {
                        if ui.button(chips::presets::chip_display_name(chip)).clicked() {
                            new_song = Some((chip.to_string(), false));
                            ui.close();
                        }
                    }
                });
                ui.menu_button("Demo", |ui| {
                    for chip in ["gm", "nes", "gameboy", "c64", "atari"] {
                        if ui.button(chips::presets::chip_display_name(chip)).clicked() {
                            new_song = Some((chip.to_string(), true));
                            ui.close();
                        }
                    }
                });
                if let Some((chip, demo)) = new_song {
                    let song = if demo { engine::presets::demo_song(&chip) } else { engine::presets::new_song(&chip) };
                    let msg = format!("{} song for {}", if demo { "Demo" } else { "New" }, chips::presets::chip_display_name(&chip));
                    self.load_song(song, None, msg);
                }
                ui.separator();
                if ui.button(if playing { "Stop" } else { "Play" }).on_hover_text("Space").clicked() {
                    self.toggle_play();
                }
                if ui.button("|<").on_hover_text("Home: to start").clicked() {
                    self.handle.send(Command::Seek(0));
                }
                let rec_label = if self.recording { egui::RichText::new("REC").color(egui::Color32::from_rgb(255, 70, 70)).strong() } else { egui::RichText::new("Rec") };
                if ui.button(rec_label).on_hover_text("Ctrl+R: record over the loop (1 bar count-in)").clicked() {
                    self.toggle_record();
                }
                let mut lp = self.looping;
                if ui.toggle_value(&mut lp, "Loop").on_hover_text("Ctrl+L").changed() {
                    self.looping = lp;
                    self.apply_loop();
                }
                let mut met = self.metronome;
                if ui.toggle_value(&mut met, "Click").on_hover_text("Ctrl+M metronome").changed() {
                    self.metronome = met;
                    self.handle.send(Command::SetMetronome(met));
                }
                ui.separator();
                let (bar, beat) = self.doc.song().bar_beat(pos);
                ui.monospace(format!("{bar:03}:{beat:05.2}"));
                ui.label(format!("{:.0} bpm", self.doc.song().bpm_at(pos)));
                ui.separator();
                egui::ComboBox::from_id_salt("quant").selected_text(format!("Grid {}", self.quant.label())).show_ui(ui, |ui| {
                    for (q, l) in Quant::CHOICES {
                        ui.selectable_value(&mut self.quant, q, l);
                    }
                });
                ui.toggle_value(&mut self.scale_lock, "Scale").on_hover_text("Ctrl+K: keys snap to the song key");
                ui.toggle_value(&mut self.chord_mode, "Chord").on_hover_text("Ctrl+H: one key plays a diatonic triad");
                let mut grid = self.view == View::Grid;
                if ui.toggle_value(&mut grid, "Grid view").on_hover_text("Tab").changed() {
                    self.view = if grid { View::Grid } else { View::Roll };
                    self.grid.scroll_to_cursor = true;
                }
                ui.separator();
                let r = ui.add(egui::TextEdit::singleline(&mut self.path_field).desired_width(260.0).hint_text("path/to/song.score"));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button("Open").clicked() || enter {
                    let p = PathBuf::from(self.path_field.trim());
                    self.open(p);
                }
                if ui.button("Save").on_hover_text("Ctrl+S").clicked() {
                    self.save();
                }
                ui.add_enabled_ui(self.doc.can_undo(), |ui| {
                    if ui.button("Undo").clicked() {
                        self.doc.undo();
                    }
                });
                ui.add_enabled_ui(self.doc.can_redo(), |ui| {
                    if ui.button("Redo").clicked() {
                        self.doc.redo();
                    }
                });
            });
        });

        egui::TopBottomPanel::top("arrangement").show(ctx, |ui| {
            arrange_ui::arrangement_strip(ui, self);
        });

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(&self.status_line);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let st = &self.handle.status;
                    let key = self.key().map(|k| k.name()).unwrap_or_else(|| "no key".into());
                    ui.label(format!(
                        "{}  {} Hz / {} frames  load {}%  |  {key}  keys oct {:+}  vel {}",
                        self.sf2_name,
                        st.sample_rate.load(Ordering::Relaxed),
                        st.buffer_frames.load(Ordering::Relaxed),
                        st.load_pct.load(Ordering::Relaxed),
                        self.keymap.octave,
                        self.keymap.velocity
                    ));
                });
            });
        });

        egui::SidePanel::left("tracks").default_width(240.0).show(ctx, |ui| {
            let title = self.doc.song().title.clone();
            ui.heading(if title.is_empty() { "Tracks" } else { title.as_str() });
            let song_key = self.doc.song().key.clone().unwrap_or_default();
            let mut key_text = song_key.clone();
            ui.horizontal(|ui| {
                ui.label("Key:");
                let r = ui.add(egui::TextEdit::singleline(&mut key_text).desired_width(90.0).hint_text("A minor"));
                if r.lost_focus() && key_text != song_key {
                    let k = key_text.trim().to_string();
                    self.doc.edit("set key", |s| s.key = if k.is_empty() { None } else { Some(k) });
                }
                ui.label(format!("preset {}", self.doc.song().preset));
            });
            ui.separator();
            let mut mute_change: Option<(usize, bool)> = None;
            let mut select: Option<usize> = None;
            let mut add_track = false;
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (i, tr) in self.doc.song().tracks.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let mut muted = matches!(score::attr(&tr.attrs, "mute"), Some("1"));
                        if ui.toggle_value(&mut muted, "M").changed() {
                            mute_change = Some((i, muted));
                        }
                        let inst = match self.doc.song().instrument_for_track(tr) {
                            Some(ins) => ins.name.clone(),
                            None if tr.is_percussion() => "GM drums".to_string(),
                            None => score::notes::gm_name(tr.program).to_string(),
                        };
                        let c = roll::PALETTE[i % roll::PALETTE.len()];
                        let label = egui::RichText::new(format!("{i:2} {}  ·  {inst}  ·  {}", tr.name, tr.notes.len())).color(c);
                        if ui.selectable_label(self.selected == Some(i), label).clicked() {
                            select = Some(i);
                        }
                    });
                }
                if ui.button("+ track").clicked() {
                    add_track = true;
                }
            });
            if let Some(i) = select {
                self.selected = Some(i);
                self.grid.col = i;
                self.roll.selection.clear();
            }
            if add_track {
                let n = self.doc.song().tracks.len();
                self.doc.edit("add track", |s| {
                    let mut t = score::Track::new(format!("Track {n}"), (n % 15) as u8 + if n % 15 >= 9 { 1 } else { 0 }, 80);
                    t.instrument = s.instruments.first().map(|i| i.id);
                    s.tracks.push(t);
                });
                self.selected = Some(n);
            }
            if let Some((i, m)) = mute_change {
                self.doc.edit(if m { "mute track" } else { "unmute track" }, |s| {
                    if m {
                        score::set_attr(&mut s.tracks[i].attrs, "mute", "1");
                    } else {
                        s.tracks[i].attrs.retain(|(k, _)| k != "mute");
                    }
                });
                self.handle.send(Command::SetMute(i as u16, m));
                self.last_sent_revision = self.doc.revision;
            }
        });

        egui::SidePanel::right("instruments").default_width(320.0).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let open = self.midi_out.as_ref().map(|m| m.name.clone());
                let ports = self.midi_ports.clone();
                match panel::instrument_panel(ui, &mut self.panel, &mut self.doc, self.selected, &self.handle.status, &ports, open.as_deref()) {
                    panel::PanelAction::OpenMidi(p) => self.open_midi_port(&p),
                    panel::PanelAction::CloseMidi => self.close_midi_port(),
                    panel::PanelAction::None => {}
                }
                if self.midi_out.is_some() {
                    let mut all = self.gm_to_midi;
                    if ui.checkbox(&mut all, "GM tracks to MIDI out").on_hover_text("Play General MIDI tracks on the hardware synth instead of the SoundFont").changed() {
                        self.gm_to_midi = all;
                        self.handle.send(Command::SetGmToMidi(all));
                    }
                }
                ui.separator();
                assist_ui::assist_panel(ui, self);
            });
        });

        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| match self.view {
            View::Roll => {
                // live preview of notes being recorded
                let mut extra: Vec<Note> = self.take.clone();
                for (p, (start, vel)) in &self.pending {
                    if pos > *start {
                        extra.push(Note::new(*start, pos - *start, *p, *vel));
                    }
                }
                let ann = if self.assist.show_harmony {
                    self.assist.harmony.as_ref().map(|h| roll::Annotations {
                        chords: h.chords.iter().map(|c| (c.bar, format!("{} {}", c.chord.name, c.roman))).collect(),
                        out_of_key: self.selected.and_then(|t| h.out_of_key.get(t)).cloned().unwrap_or_default(),
                    })
                } else {
                    None
                };
                match self.roll.show(ui, self.doc.song(), self.selected, pos, playing, self.quant.ticks(), &extra, ann.as_ref()) {
                    RollAction::Seek(t) => self.handle.send(Command::Seek(t)),
                    RollAction::AddNote { start, pitch } => {
                        if let Some(ti) = self.selected {
                            let dur = self.quant.ticks();
                            let vel = self.keymap.velocity;
                            self.doc.edit("add note", |s| s.tracks[ti].notes.push(Note::new(start, dur, pitch, vel)));
                            let t = &self.doc.song().tracks[ti];
                            if let Some(i) = t.notes.iter().position(|n| n.start == start && n.pitch == pitch) {
                                self.roll.selection.insert(i);
                            }
                            let track = ti as u16;
                            self.handle.send(Command::NoteOn { track, key: pitch, vel });
                            self.handle.send(Command::NoteOff { track, key: pitch });
                        }
                    }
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
                    RollAction::None => {}
                }
            }
            View::Grid => match self.grid.show(ui, self.doc.song(), pos, self.quant.ticks(), self.selected) {
                GridAction::SetCursor(r, c) => {
                    self.grid.row = r;
                    self.grid.col = c;
                    self.selected = Some(c);
                }
                GridAction::None => {}
            },
        });

        self.poll_recording();
        self.poll_mcp();
        if self.doc.revision != self.last_sent_revision {
            self.push_song();
        }
    }
}

struct Cli {
    path: Option<PathBuf>,
    render: Option<PathBuf>,
    seconds: Option<f64>,
    screenshot: Option<PathBuf>,
    frames: u32,
    play: bool,
    demo: Option<String>,
    grid: bool,
    no_mcp: bool,
    midi_out: Option<String>,
    midi_all: bool,
}

fn parse_cli() -> Result<Cli> {
    let mut cli = Cli { path: None, render: None, seconds: None, screenshot: None, frames: 30, play: false, demo: None, grid: false, no_mcp: false, midi_out: None, midi_all: false };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--render" => cli.render = Some(PathBuf::from(args.next().context("--render needs a .wav path")?)),
            "--seconds" => cli.seconds = Some(args.next().context("--seconds needs a number")?.parse()?),
            "--screenshot" => cli.screenshot = Some(PathBuf::from(args.next().context("--screenshot needs a .ppm path")?)),
            "--frames" => cli.frames = args.next().context("--frames needs a number")?.parse()?,
            "--play" => cli.play = true,
            "--grid" => cli.grid = true,
            "--no-mcp" => cli.no_mcp = true,
            "--midi-all" => cli.midi_all = true,
            "--midi-out" => cli.midi_out = Some(args.next().context("--midi-out needs a port name substring")?),
            "--demo" => cli.demo = Some(args.next().context("--demo needs a chip: nes|gameboy|c64|atari|gm")?),
            "-h" | "--help" => {
                println!("chipsmith [song.score|song.mid] [--demo nes|gameboy|c64|atari|gm] [--play] [--render out.wav [--seconds N]] [--screenshot out.ppm [--frames N]]");
                std::process::exit(0);
            }
            other if !other.starts_with('-') => cli.path = Some(PathBuf::from(other)),
            other => anyhow::bail!("unknown option {other}"),
        }
    }
    Ok(cli)
}

fn main() -> Result<()> {
    let cli = parse_cli()?;
    if let Some(out) = &cli.render {
        let song = match (&cli.demo, &cli.path) {
            (Some(chip), _) => engine::presets::demo_song(chip),
            (None, Some(path)) => score::load_path(path)?,
            (None, None) => anyhow::bail!("--render needs a song file or --demo"),
        };
        let buf = render::render_song(&song, cli.seconds)?;
        let (peak, rms) = render::stats(&buf);
        render::write_wav(out, &buf, render::SAMPLE_RATE)?;
        println!("rendered {:.1} s to {} (peak {:.3}, rms {:.4})", buf.len() as f64 / 2.0 / render::SAMPLE_RATE as f64, out.display(), peak, rms);
        return Ok(());
    }
    let arg_path = cli.path.clone();

    let sdl = sdl2::init().map_err(anyhow::Error::msg)?;
    let video = sdl.video().map_err(anyhow::Error::msg)?;
    let audio = sdl.audio().map_err(anyhow::Error::msg)?;
    let gl_attr = video.gl_attr();
    gl_attr.set_context_profile(GLProfile::Core);
    gl_attr.set_double_buffer(true);
    let window = video.window("Chipsmith", 1280, 760).opengl().resizable().build().context("create window")?;
    let _gl_ctx = window.gl_create_context().map_err(anyhow::Error::msg)?;
    let _ = window.subsystem().gl_set_swap_interval(SwapInterval::VSync);

    let pre_settings = settings::Settings::load();
    let sf_path = if !pre_settings.soundfont.is_empty() && std::path::Path::new(&pre_settings.soundfont).is_file() {
        Some(PathBuf::from(&pre_settings.soundfont))
    } else {
        sf2::find_soundfont()
    };
    let sf = match &sf_path {
        Some(p) => match sf2::load_soundfont(p) {
            Ok(sf) => Some(sf),
            Err(e) => {
                eprintln!("soundfont: {e}");
                None
            }
        },
        None => {
            eprintln!("no SoundFont found (set CHIPSMITH_SF2=/path/to/file.sf2)");
            None
        }
    };
    let desired = AudioSpecDesired { freq: Some(48000), channels: Some(2), samples: Some(256) };
    let mut handle_slot: Option<EngineHandle> = None;
    let device = audio
        .open_playback(None, &desired, |spec| {
            let gm = sf.as_ref().and_then(|sf| sf2::GmSynth::new(sf, sf_path.as_deref().unwrap(), spec.freq as u32).map_err(|e| eprintln!("synth: {e}")).ok());
            let (engine, handle) = engine::create(spec.freq as u32, spec.samples as u32, gm);
            handle_slot = Some(handle);
            eprintln!("audio: {} Hz, {} frames, {} ch", spec.freq, spec.samples, spec.channels);
            Callback { engine }
        })
        .map_err(anyhow::Error::msg)?;
    device.resume();
    let handle = handle_slot.expect("audio callback not constructed");

    let (mut painter, mut egui_state) = egui_sdl2_gl::with_sdl2(&window, ShaderVersion::Default, DpiScaling::Default);
    let egui_ctx = egui::Context::default();
    let mut event_pump = sdl.event_pump().map_err(anyhow::Error::msg)?;

    let sf2_name = sf_path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "no SoundFont".into());
    let mut app = App::new(handle, sf2_name);
    app.settings = settings::Settings::load();
    app.midi_ports = midi::list_ports();
    app.apply_settings();
    if let Some(p) = &cli.midi_out {
        app.open_midi_port(p);
    }
    if cli.midi_all {
        app.gm_to_midi = true;
        app.handle.send(Command::SetGmToMidi(true));
    }
    app.push_song();
    if let Some(p) = arg_path {
        app.open(p);
    }
    if let Some(chip) = &cli.demo {
        app.load_song(engine::presets::demo_song(chip), None, format!("Demo song for {}", chips::presets::chip_display_name(chip)));
    }
    if cli.play {
        app.handle.send(Command::Play);
    }
    if cli.grid {
        app.view = View::Grid;
    }
    if !cli.no_mcp {
        let (tx, rx) = std::sync::mpsc::channel();
        match mcp::start(tx) {
            Ok(info) => {
                eprintln!("MCP server at {}", info.url);
                app.mcp_rx = Some(rx);
                app.status_line = format!("{}  |  MCP: {}", app.status_line, info.url);
            }
            Err(e) => eprintln!("MCP server not started: {e}"),
        }
    }
    let mut frame_no: u32 = 0;

    let start = Instant::now();
    'running: loop {
        let wants_text = egui_ctx.wants_keyboard_input();
        for event in event_pump.poll_iter() {
            match &event {
                Event::Quit { .. } => break 'running,
                Event::KeyDown { scancode: Some(sc), keycode, keymod, repeat, .. } if !wants_text => {
                    app.key_down(*sc, *keycode, *keymod, *repeat);
                }
                Event::KeyUp { scancode: Some(sc), .. } => app.key_up(*sc),
                _ => {}
            }
            // Tab would move egui focus; our Tab toggles views, so swallow it.
            if matches!(&event, Event::KeyDown { keycode: Some(Keycode::Tab), .. } | Event::KeyUp { keycode: Some(Keycode::Tab), .. }) && !wants_text {
                continue;
            }
            egui_state.process_input(&window, event, &mut painter);
        }

        unsafe {
            gl::ClearColor(0.08, 0.08, 0.09, 1.0);
            gl::Clear(gl::COLOR_BUFFER_BIT);
        }
        egui_state.input.time = Some(start.elapsed().as_secs_f64());
        egui_ctx.begin_pass(egui_state.input.take());
        app.ui(&egui_ctx);
        let FullOutput { platform_output, textures_delta, shapes, pixels_per_point, .. } = egui_ctx.end_pass();
        egui_state.process_output(&window, &platform_output);
        let jobs = egui_ctx.tessellate(shapes, pixels_per_point);
        painter.paint_jobs(None, textures_delta, jobs);
        frame_no += 1;
        if let Some(shot) = &cli.screenshot {
            if frame_no == cli.frames {
                let (w, h) = window.drawable_size();
                let mut px = vec![0u8; (w * h * 3) as usize];
                unsafe {
                    gl::PixelStorei(gl::PACK_ALIGNMENT, 1);
                    gl::ReadPixels(0, 0, w as i32, h as i32, gl::RGB, gl::UNSIGNED_BYTE, px.as_mut_ptr() as *mut _);
                }
                let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
                for row in (0..h).rev() {
                    let o = (row * w * 3) as usize;
                    ppm.extend_from_slice(&px[o..o + (w * 3) as usize]);
                }
                std::fs::write(shot, ppm)?;
                eprintln!("screenshot written to {}", shot.display());
                break 'running;
            }
        }
        window.gl_swap_window();
        if !app.handle.status.is_playing() {
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
    }
    app.save_settings();
    app.close_midi_port();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drive the engine by hand (no audio device) and check the recording path:
    /// count-in, quantized note capture, commit on loop wrap, scale lock, chords.
    #[test]
    fn records_quantized_notes_over_the_loop() {
        let (mut eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.load_song(engine::presets::new_song("nes"), None, String::new());
        app.selected = Some(0);
        app.quant = Quant { div: 4, triplet: false };
        let mut buf = vec![0f32; 512];
        let mut run = |eng: &mut engine::AudioEngine, frames: usize| {
            for _ in 0..frames / 256 {
                eng.render(&mut buf);
            }
        };
        app.toggle_record();
        assert!(app.recording && app.looping);
        run(&mut eng, 48000 * 2); // 1 bar count-in at 120 bpm = 2 s
        assert_eq!(app.handle.status.countin.load(Ordering::Relaxed), 0);
        assert!(app.handle.status.is_playing());
        let pos0 = app.handle.status.position();
        assert!(pos0 < PPQ as Tick, "song should have just started, pos {pos0}");

        // play C3 (Z) slightly late, release after ~ one beat
        run(&mut eng, 2048); // ~43 ms late
        app.note_down(Scancode::Z);
        assert_eq!(app.pending.len(), 1);
        run(&mut eng, 24000); // half a second = one beat at 120
        app.note_up(Scancode::Z);
        assert_eq!(app.take.len(), 1);
        let n = &app.take[0];
        assert_eq!(n.pitch, 48);
        assert_eq!(n.start, 0, "late key should snap back to the downbeat");
        assert_eq!(n.dur, PPQ as Tick, "one beat, quantized to the 16th grid");

        // loop wraps (4 bars at 120 = 8 s): the pass is committed into track 0
        run(&mut eng, 48000 * 9);
        app.poll_recording();
        assert!(app.take.is_empty());
        assert_eq!(app.doc.song().tracks[0].notes.len(), 1);
        assert!(app.doc.undo_labels().next().unwrap().starts_with("record pass"));

        // scale lock + chord mode in A minor: C# snaps to D, chord on D is D-F-A
        app.scale_lock = true;
        app.chord_mode = true;
        let pitches = app.pitches_for(Scancode::S); // S = C#3 (49)
        assert_eq!(pitches, vec![50, 53, 57]);
        app.toggle_record();
        assert!(!app.recording);
    }

    #[test]
    fn assist_actions_write_tracks() {
        let (_eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.load_song(engine::presets::new_song("nes"), None, String::new());
        app.assist.bars = (1, 4);
        app.write_drums();
        let drums = app.doc.song().tracks.iter().position(|t| t.is_percussion()).unwrap();
        assert!(app.doc.song().tracks[drums].notes.len() > 30);
        app.fill_in();
        assert!(app.status_line.contains("Fill"));
        app.assist.progression = "i VI III VII".into();
        app.generate_accompaniment();
        let names: Vec<String> = app.doc.song().tracks.iter().map(|t| t.name.to_lowercase()).collect();
        assert!(names.iter().any(|n| n.contains("bass")));
        assert!(names.iter().any(|n| n.contains("comp")));
        let comp = app.doc.song().tracks.iter().find(|t| t.name.to_lowercase().contains("comp")).unwrap();
        assert_eq!(comp.notes.len(), 4 * 16);
        assert!(comp.instrument.is_some(), "comp track got a chip instrument");
        // quantize the comp track after humanizing it
        app.selected = app.doc.song().tracks.iter().position(|t| t.name.to_lowercase().contains("comp"));
        app.humanize_target();
        let t = app.selected.unwrap();
        assert!(app.doc.song().tracks[t].notes.iter().any(|n| n.start % (PPQ as Tick / 4) != 0));
        app.assist.strength = 1.0;
        app.quantize_target();
        assert!(app.doc.song().tracks[t].notes.iter().all(|n| n.start % (PPQ as Tick / 4) == 0));
        app.refresh_harmony();
        assert_eq!(app.assist.harmony.as_ref().unwrap().chords[0].roman, "i");
    }

    #[test]
    fn arrangement_actions() {
        let (_eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.load_song(engine::presets::demo_song("nes"), None, String::new());
        app.select_section(1);
        assert_eq!(app.assist.bars, (5, 8));
        assert!(app.looping);
        app.selected = Some(0);
        let before = app.doc.song().tracks[0].notes.iter().filter(|n| n.start >= app.doc.song().tick_of_bar(5)).map(|n| n.pitch).collect::<Vec<_>>();
        app.apply_variation(engine::arrange::Variation::Octave(1), "Octave up");
        let after = app.doc.song().tracks[0].notes.iter().filter(|n| n.start >= app.doc.song().tick_of_bar(5)).map(|n| n.pitch).collect::<Vec<_>>();
        assert_eq!(after.iter().map(|p| *p as i32).sum::<i32>(), before.iter().map(|p| *p as i32 + 12).sum::<i32>());
        app.add_counter_line();
        assert_eq!(app.doc.song().tracks.len(), 4);
        assert!(app.doc.song().tracks[3].name.contains("counter"));
        assert!(!app.doc.song().tracks[3].notes.is_empty());
        assert_eq!(app.doc.song().tracks[3].instrument, Some(0));
    }

    #[test]
    fn grid_entry_and_delete() {
        let (_eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.load_song(engine::presets::new_song("gm"), None, String::new());
        app.view = View::Grid;
        app.selected = Some(1);
        app.grid.col = 1;
        app.grid.row = 4;
        app.note_down(Scancode::Q); // C4
        app.note_up(Scancode::Q);
        assert_eq!(app.grid.row, 5);
        let t = &app.doc.song().tracks[1];
        assert_eq!(t.notes.len(), 1);
        assert_eq!(t.notes[0].start, 4 * app.quant.ticks());
        assert_eq!(t.notes[0].pitch, 60);
        app.grid.row = 4;
        app.delete_selection();
        assert!(app.doc.song().tracks[1].notes.is_empty());
    }
}
