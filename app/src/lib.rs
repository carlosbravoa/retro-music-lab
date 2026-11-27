//! Retro Music Lab: retro music maker. SDL2 window, egui UI, audio callback into the
//! engine. See SCOPE.md for the milestones.
//!
//! This is a library so the desktop binary (`main.rs`) and the Android port
//! (`../chipsmith-android`, which exports `SDL_main`) share every line; the
//! platform differences are gated in `platform.rs`, `midi.rs`, `filebrowser.rs`
//! and a few `cfg!(target_os = "android")` branches in [`run`].

mod arrange_ui;
mod assist_ui;
mod autosave;
mod bridge;
mod clipboard;
mod crash;
mod filebrowser;
mod grid;
mod hints;
mod inst_editor;
mod key_ui;
mod keyboard_strip;
mod keys;
mod library;
mod midi;
mod midi_in;
mod mixer_ui;
mod pads;
mod channels_ui;
mod check_ui;
mod dock;
mod pads_ui;
mod platform;
mod settings;
mod song_build;
mod sound_picker;
mod theme;
mod tracks_ui;
mod tutorial;
mod ui;
#[cfg(test)]
mod input_tests;
#[cfg(test)]
mod usability_tests;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod play_order_tests;
#[cfg(test)]
mod time_sig_tests;
mod encode;
#[cfg(test)]
mod export_tests;
mod render;
mod roll;
mod samples_ui;

use anyhow::{Context, Result};
use egui_sdl2_gl::egui::FullOutput;
use egui_sdl2_gl::sdl2::audio::{AudioCallback, AudioSpecDesired};
use egui_sdl2_gl::sdl2::event::{Event, WindowEvent};
use egui_sdl2_gl::sdl2::keyboard::{Keycode, Mod, Scancode};
use egui_sdl2_gl::sdl2::video::{GLProfile, SwapInterval};
use egui_sdl2_gl::{egui, gl, sdl2, DpiScaling, ShaderVersion};
use engine::theory::Key;
use engine::{Command, Document, EngineHandle};
use grid::GridView;
use keys::KeyMap;
use roll::RollView;
use score::{Note, Song, Tick, PPQ};
use std::collections::HashMap;
use midi_in::MidiEvent;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Instant;

/// What the SoundFont loader thread sends: the synth and the file name, or
/// the error.
pub type SfLoad = std::result::Result<(Box<sf2::GmSynth>, String), String>;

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

/// What is holding a note down: a PC key, a finger on the on-screen piano or
/// pads, a key of a MIDI controller (by key number; channels are not told
/// apart) or a pad played from the keypad or the mouse.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum HeldKey {
    Key(Scancode),
    Finger(i64),
    Midi(u8),
    Pad(u8),
}

/// A pad held with note repeat: it retriggers on every grid step.
#[derive(Clone, Copy, Debug)]
pub struct PadRepeat {
    /// Clock reading (ticks) at the last hit.
    pub last: Tick,
    /// While stopped the clock is wall time from here, counted in ticks at the song tempo.
    pub since: Instant,
    /// The transport was playing at the last hit (switching clocks restarts the count).
    pub playing: bool,
    pub vel: u8,
    /// Retriggers so far.
    pub hits: u32,
}

/// Shortest note a recording keeps while it runs (a 1/64 note), so a quick
/// tap stays visible before Stop snaps it.
const MIN_TAKE_LEN: Tick = PPQ as Tick / 16;

/// Quantize grid: divisions per beat, optionally triplet.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Quant {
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
    pub doc: Document,
    pub handle: EngineHandle,
    pub roll: RollView,
    pub grid: GridView,
    pub view: View,
    pub uist: ui::UiState,
    pub editor: inst_editor::EditorState,
    pub tracks_ui: tracks_ui::TracksState,
    /// The sound picker, when open ([`sound_picker`]).
    pub picker: Option<sound_picker::PickerState>,
    pub quit: bool,
    /// Continuous autosave of the open document to its side file ([`autosave`]).
    pub autosave: autosave::AutosaveState,
    /// The unsaved song as text for the panic hook ([`crash`]), and the
    /// document (revision, dirty) it was taken at.
    pub recovery: crash::RecoverySlot,
    pub recovery_rev: Option<(u64, bool)>,
    pub selected: Option<usize>,
    pub keymap: KeyMap,
    /// Held key or finger -> sounding pitches (several in chord mode).
    pub held: HashMap<HeldKey, Vec<u8>>,
    /// Piano keys of the on-screen strip, as drawn this frame (black keys first).
    pub key_hits: Vec<(u8, egui::Rect)>,
    /// Last touch event; the strip ignores SDL's emulated mouse click meanwhile.
    pub last_touch: Option<Instant>,
    /// On-screen piano geometry and the fingers on it (octave swipe).
    pub strip: keyboard_strip::StripState,
    /// Pitch bend ribbon and mod wheel (on screen and from MIDI).
    pub wheels: keyboard_strip::Wheels,
    /// Semitones of a full pitch bend (Song tab > Input).
    pub bend_range: u8,
    /// In-app file browser (Android), when open.
    pub browser: Option<filebrowser::FileBrowser>,
    pub assist: assist_ui::AssistState,
    pub tut: tutorial::TutorialState,
    pub arr: arrange_ui::ArrangeState,
    pub looping: bool,
    /// Loop range set by an agent or a section; None = whole song.
    pub loop_custom: Option<(Tick, Tick)>,
    /// The loop last sent to the transport, in played ticks (the roll draws it).
    pub loop_sent: Option<(Tick, Tick)>,
    /// The key picker's typed text (song, section) between frames.
    pub key_typed: [String; 2],
    pub mcp_rx: Option<std::sync::mpsc::Receiver<mcp::Call>>,
    pub metronome: bool,
    /// Snap time (Ctrl+T, on by default): notes drawn, stepped or recorded
    /// move to the Grid value when they are written (a recording at Stop).
    pub snap_time: bool,
    /// Snap key (Ctrl+K, off by default): notes drawn, stepped or recorded
    /// move to the nearest note of the song key when they are written. What
    /// sounds while playing never changes.
    pub snap_key: bool,
    pub chord_mode: bool,
    pub step_record: bool,
    pub quant: Quant,
    pub recording: bool,
    /// Notes recorded in the current pass (track, note), not yet committed.
    pub take: Vec<(usize, Note)>,
    /// Every note committed since Record was pressed (all loop passes), as
    /// played: Stop snaps these.
    pub recorded: Vec<(usize, Note)>,
    /// (Track, pitch) -> (start tick, velocity) for keys still held while recording.
    pub pending: HashMap<(usize, u8), (Tick, u8)>,
    /// Track each held key or finger sounds on (MIDI channel 10 can play the
    /// drum track while another is selected).
    pub held_track: HashMap<HeldKey, usize>,
    /// MIDI sustain pedal and the keys it holds.
    pub sustain: midi_in::SustainState,
    /// Pad controller (keypad, on-screen pads).
    pub pads: pads::Pads,
    /// On-screen pads as drawn this frame, for the touch handling.
    pub pad_hits: Vec<(u8, egui::Rect)>,
    /// Last chip channel snapshot from the audio thread (View > Channels).
    pub channels: Vec<chips::VoiceInfo>,
    /// The mixer's meters between frames (View > Mixer).
    pub mixer: mixer_ui::MixerState,
    /// Fingers holding an on-screen pad -> pad index.
    pub pad_fingers: HashMap<i64, usize>,
    /// Pads held with note repeat on (Shift, or the Repeat toggle).
    pub pad_repeat: HashMap<HeldKey, PadRepeat>,
    pub last_wraps: u32,
    pub settings: settings::Settings,
    /// Current UI scale (points -> pixels) and the detected default.
    pub ui_scale: f32,
    pub auto_scale: f32,
    /// Set when the user changed the scale; the main loop rebuilds the painter.
    pub rescale: bool,
    pub midi_out: Option<midi::MidiOut>,
    pub midi_ports: Vec<String>,
    /// A chosen MIDI output that is not open (unplugged, or not yet plugged
    /// in at startup): reopened when it shows up; sound plays here meanwhile.
    pub midi_out_wanted: Option<String>,
    /// Where sound goes (Setup tab > Output): the speakers, the MIDI device
    /// `midi_port_choice`, or both. See [`App::set_output`].
    pub output: engine::Output,
    /// The MIDI device last chosen as the output (kept while the output is
    /// the speakers, saved as `midi_port`).
    pub midi_port_choice: String,
    /// `--midi-out` chose the output for this run only: not saved.
    pub output_from_cli: bool,
    /// The real app (not a test): rescan the MIDI outputs every couple of
    /// seconds on the desktop while a device is the output, to notice it
    /// being unplugged or plugged back in.
    pub midi_hotplug: bool,
    /// The desktop's ALSA announce watcher runs ([`midi::watch_devices`]):
    /// device changes arrive as events and the two-second rescan is off.
    pub midi_announce: bool,
    midi_rescan_at: Instant,
    /// The platform can do MIDI at all (false on an Android device without the feature).
    pub midi_available: bool,
    /// Open MIDI inputs: the virtual "Retro Music Lab in" port and the chosen device(s).
    pub midi_in: Vec<midi::MidiIn>,
    /// Shared ring the inputs push into (None until [`App::init_midi_in`]).
    pub midi_in_sink: Option<std::sync::Arc<midi::MidiInSink>>,
    pub midi_in_rx: Option<rtrb::Consumer<midi::MidiInMsg>>,
    pub midi_in_ports: Vec<String>,
    /// SDL audio driver in use (`AAudio`, `openslES`, `pulseaudio`...), for the Song tab.
    pub audio_driver: String,
    /// The input the user chose: "" none, "all", or a port name.
    pub midi_in_choice: String,
    /// Why the virtual input port could not be created, if it could not.
    pub midi_virtual_err: Option<String>,
    /// When the last MIDI message arrived (status bar indicator).
    pub midi_in_activity: Option<Instant>,
    /// MIDI channel 10 plays the drum track (Song tab checkbox).
    pub midi_ch10_drums: bool,
    /// RML_MIDI_LOG is set: print every MIDI message to stderr.
    pub midi_log: bool,
    /// Last event message; read it, but write it with [`App::set_status`].
    pub status_line: String,
    /// When `status_line` was last set; after a while the context hint shows instead.
    pub status_set_at: Instant,
    pub sf2_name: String,
    /// A SoundFont loading on a thread: the synth (or the error) arrives here.
    pub sf_loading: Option<std::sync::mpsc::Receiver<SfLoad>>,
    /// Wakes the idle main loop from another thread (SDL user event).
    pub wake: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
    pub path_field: String,
    pub last_sent_revision: u64,
    /// Notes copied with Ctrl+C / Ctrl+X, pasted with Ctrl+V.
    pub clip: Option<clipboard::Clip>,
    /// Text for the system clipboard, handed to egui on the next frame.
    pub clipboard_out: Option<String>,
    /// Last check report and the document revision it was made for.
    pub check_cache: Option<(u64, engine::check::Report)>,
    /// Each track's MIDI device channel and whether it shares it, by
    /// document revision (the Channels tab marks shared channels).
    pub dev_channels_cache: Option<(u64, Vec<(u8, bool)>)>,
    /// File > Export > Audio or Stems running in the background.
    pub export_job: Option<render::ExportJob>,
    /// Time the piano roll took to build its shapes this frame
    /// (`RML_FRAME_STATS=1`).
    pub roll_time: std::time::Duration,
    /// A running NSF export: its file and the worker's result.
    pub nsf_job: Option<(PathBuf, std::sync::mpsc::Receiver<Result<engine::nsf::NsfExport, String>>)>,
}

impl App {
    fn new(handle: EngineHandle, sf2_name: String) -> App {
        App {
            doc: Document::new(Song::default(), None),
            handle,
            roll: RollView::default(),
            grid: GridView::default(),
            view: View::Roll,
            uist: ui::UiState { show_keys: true, show_scope: true, key_rows: true, hints: true, dock_open: true, ..Default::default() },
            editor: inst_editor::EditorState::default(),
            tracks_ui: tracks_ui::TracksState::default(),
            picker: None,
            quit: false,
            autosave: Default::default(),
            recovery: std::sync::Arc::new(std::sync::Mutex::new(None)),
            recovery_rev: None,
            selected: None,
            keymap: KeyMap::default(),
            held: HashMap::new(),
            key_hits: Vec::new(),
            last_touch: None,
            strip: keyboard_strip::StripState::default(),
            wheels: keyboard_strip::Wheels::default(),
            bend_range: 2,
            browser: None,
            assist: assist_ui::AssistState::default(),
            tut: tutorial::TutorialState::default(),
            arr: arrange_ui::ArrangeState::default(),
            looping: false,
            loop_custom: None,
            loop_sent: None,
            key_typed: Default::default(),
            mcp_rx: None,
            metronome: false,
            snap_time: true,
            snap_key: false,
            chord_mode: false,
            step_record: false,
            quant: Quant { div: 4, triplet: false },
            recording: false,
            take: Vec::new(),
            recorded: Vec::new(),
            pending: HashMap::new(),
            held_track: HashMap::new(),
            sustain: midi_in::SustainState::default(),
            pads: pads::Pads::default(),
            pad_hits: Vec::new(),
            channels: Vec::new(),
            mixer: Default::default(),
            pad_fingers: HashMap::new(),
            pad_repeat: HashMap::new(),
            last_wraps: 0,
            settings: settings::Settings::default(),
            ui_scale: 1.0,
            auto_scale: 1.0,
            rescale: false,
            midi_out: None,
            midi_ports: Vec::new(),
            midi_out_wanted: None,
            output: engine::Output::Local,
            midi_port_choice: String::new(),
            output_from_cli: false,
            midi_hotplug: false,
            midi_announce: false,
            midi_rescan_at: Instant::now(),
            midi_available: true,
            midi_in: Vec::new(),
            midi_in_sink: None,
            midi_in_rx: None,
            midi_in_ports: Vec::new(),
            audio_driver: String::new(),
            midi_in_choice: String::new(),
            midi_virtual_err: None,
            midi_in_activity: None,
            midi_ch10_drums: true,
            midi_log: std::env::var_os("RML_MIDI_LOG").is_some(),
            status_line: if platform::touch_first() { "New or Demo to start, or open a .score/.mid. Tap the piano to play, ● records.".into() } else { "New or Demo to start, or open a .score/.mid. Space plays, Z-/ and Q-] play notes, Ctrl+R records.".into() },
            status_set_at: Instant::now(),
            sf2_name,
            sf_loading: None,
            wake: None,
            path_field: String::new(),
            last_sent_revision: u64::MAX,
            clip: None,
            clipboard_out: None,
            check_cache: None,
            dev_channels_cache: None,
            export_job: None,
            nsf_job: None,
            roll_time: std::time::Duration::ZERO,
        }
    }

    /// Show an event message in the status bar (it gives way to the context hint after a while).
    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status_line = msg.into();
        self.status_set_at = Instant::now();
    }

    /// Apply loaded settings to the live state.
    fn apply_settings(&mut self) {
        let s = self.settings.clone();
        self.quant = Quant { div: s.quant_div.max(1), triplet: s.quant_triplet };
        self.metronome = s.metronome;
        self.handle.send(Command::SetMetronome(s.metronome));
        self.snap_time = s.snap_time;
        self.snap_key = s.snap_key;
        self.set_device_delay(s.device_delay);
        self.keymap.velocity = s.velocity.clamp(1, 127);
        self.keymap.octave = s.octave.clamp(-4, 4);
        self.tut.completed = s.tutorials_done.clone();
        self.uist.show_keys = s.show_keys;
        self.uist.show_scope = s.show_scope;
        self.uist.big_keys = s.big_keys;
        self.uist.key_rows = s.key_rows;
        self.uist.hints = s.hints;
        self.midi_ch10_drums = s.midi_ch10_drums;
        self.uist.show_pads = s.show_pads;
        self.uist.show_channels = s.show_channels;
        self.uist.show_mixer = s.show_mixer;
        self.uist.show_wheels = s.show_wheels;
        self.set_bend_range(s.bend_range);
        self.roll.show_ghosts = s.show_ghosts;
        self.uist.show_check = s.show_check;
        self.uist.dock_tab = s.dock_tab;
        self.uist.dock_open = s.dock_open;
        self.uist.dock_fix();
        self.roll.show_volume = s.volume_lane;
        self.roll.show_pan = s.pan_lane;
        self.pads.load_setting(&s.pads);
        self.pads.target = pads::PadTarget::from_setting(&s.pads_track);
        if s.roll_row_h > 0.0 {
            self.roll.row_h = s.roll_row_h.clamp(roll::ROW_H_MIN, roll::ROW_H_MAX);
        }
        self.midi_port_choice = s.midi_port.clone();
        if s.output != engine::Output::Local && !s.midi_port.is_empty() {
            self.set_output(s.output, &s.midi_port);
        }
        if !s.midi_in_port.is_empty() && s.midi_in_port != "none" {
            self.open_midi_in(&s.midi_in_port);
        } else {
            self.midi_in_choice = s.midi_in_port.clone();
        }
    }

    pub fn set_scale(&mut self, scale: f32) {
        let scale = (scale * 4.0).round() / 4.0;
        self.ui_scale = scale.clamp(0.75, 4.0);
        self.settings.ui_scale = if (self.ui_scale - self.auto_scale).abs() < 0.01 { 0.0 } else { self.ui_scale };
        self.rescale = true;
        self.set_status(format!("UI scale {}x (Ctrl+= / Ctrl+- / Ctrl+0 auto)", self.ui_scale));
    }

    fn snapshot_settings(&mut self) {
        self.settings.quant_div = self.quant.div;
        self.settings.quant_triplet = self.quant.triplet;
        self.settings.metronome = self.metronome;
        self.settings.snap_time = self.snap_time;
        self.settings.snap_key = self.snap_key;
        self.settings.velocity = self.keymap.velocity;
        self.settings.octave = self.keymap.octave;
        if !self.output_from_cli {
            self.settings.output = self.output;
            self.settings.midi_port = self.midi_port_choice.clone();
        }
        self.settings.midi_in_port = self.midi_in_choice.clone();
        self.settings.midi_ch10_drums = self.midi_ch10_drums;
        self.settings.show_pads = self.uist.show_pads;
        self.settings.show_channels = self.uist.show_channels;
        self.settings.show_mixer = self.uist.show_mixer;
        self.settings.show_wheels = self.uist.show_wheels;
        self.settings.bend_range = self.bend_range;
        self.settings.pads = self.pads.to_setting();
        self.settings.pads_track = self.pads.target.to_setting();
        self.settings.last_file = self.doc.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
        self.settings.show_keys = self.uist.show_keys;
        self.settings.show_scope = self.uist.show_scope;
        self.settings.big_keys = self.uist.big_keys;
        self.settings.key_rows = self.uist.key_rows;
        self.settings.hints = self.uist.hints;
        self.settings.roll_row_h = self.roll.row_h;
        self.settings.show_ghosts = self.roll.show_ghosts;
        self.settings.show_check = self.uist.show_check;
        self.settings.dock_tab = self.uist.dock_tab;
        self.settings.dock_open = self.uist.dock_open;
        self.settings.volume_lane = self.roll.show_volume;
        self.settings.pan_lane = self.roll.show_pan;
    }

    pub fn save_settings(&mut self) {
        self.snapshot_settings();
        self.settings.save();
    }

    /// Open the MIDI output whose name contains `name` (closing the open
    /// one). When it is not there it becomes the wanted port, reopened when
    /// it shows up. Only the output choice calls this ([`App::set_output`]).
    fn open_midi_port(&mut self, name: &str) -> bool {
        self.close_midi_port();
        // tests never open a real port (a hardware synth may be behind it):
        // there the port is always "not found"
        if cfg!(test) {
            self.midi_out_wanted = Some(name.to_string());
            return false;
        }
        let (tx, rx) = rtrb::RingBuffer::new(4096);
        match midi::MidiOut::open(name, rx) {
            Ok(m) => {
                self.midi_out = Some(m);
                self.handle.send(Command::SetMidiOut(Some(tx)));
                true
            }
            Err(e) => {
                eprintln!("MIDI out: {e}");
                // a USB device may be plugged in later: keep looking for it
                self.midi_out_wanted = Some(name.to_string());
                false
            }
        }
    }

    pub fn close_midi_port(&mut self) {
        self.midi_out_wanted = None;
        if self.midi_out.is_some() {
            self.handle.send(Command::SetMidiOut(None));
            self.midi_out = None;
        }
    }

    /// Choose where sound goes: the speakers (`port` is then ignored and
    /// the device closed), or the MIDI device `port` alone or with the
    /// speakers. A device that is not there plays here until it shows up.
    pub fn set_output(&mut self, output: engine::Output, port: &str) {
        if output == engine::Output::Local || port.is_empty() {
            self.close_midi_port();
            self.output = engine::Output::Local;
        } else {
            self.midi_port_choice = port.to_string();
            let open = self.midi_out.as_ref().is_some_and(|m| m.name == port || m.name.contains(port));
            if !open {
                self.open_midi_port(port);
            }
            self.output = output;
        }
        self.handle.send(Command::SetOutput(self.output));
        self.set_status(self.output_text());
    }

    /// Setup > Output > Device delay: with the device and the speakers both
    /// playing, the device waits one audio buffer (None, auto) or `ms`
    /// milliseconds so the two line up.
    pub fn set_device_delay(&mut self, ms: Option<u32>) {
        let ms = ms.map(|v| v.min(crate::settings::MAX_DEVICE_DELAY_MS));
        self.settings.device_delay = ms;
        self.handle.send(Command::SetDeviceDelay(ms));
    }

    /// The audio buffer in milliseconds (the automatic device delay).
    pub fn buffer_ms(&self) -> f32 {
        let st = &self.handle.status;
        st.buffer_frames.load(std::sync::atomic::Ordering::Relaxed) as f32 * 1000.0 / st.sample_rate.load(std::sync::atomic::Ordering::Relaxed).max(1) as f32
    }

    /// The device the output names, when the output includes one.
    pub fn output_device(&self) -> Option<String> {
        if self.output == engine::Output::Local {
            return None;
        }
        self.midi_out.as_ref().map(|m| m.name.clone()).or_else(|| self.midi_out_wanted.clone()).or_else(|| Some(self.midi_port_choice.clone()))
    }

    /// Where sound goes, for the status line and the Setup tab.
    pub fn output_text(&self) -> String {
        match (self.output, &self.midi_out) {
            (engine::Output::Local, _) => "Sound output: speakers".into(),
            (engine::Output::Both, Some(m)) => format!("Sound output: {} and the speakers", m.name),
            (_, Some(m)) => format!("Sound output: {}", m.name),
            (_, None) => format!("Sound output: {} (not found), playing here", self.output_device().unwrap_or_default()),
        }
    }

    /// Desktop hot-plug for the output device when the ALSA announce
    /// watcher could not start: every two seconds while one is chosen (one
    /// port listing, cheap). See [`App::check_midi_out`].
    fn rescan_midi_out(&mut self) {
        if !self.midi_hotplug || platform::ANDROID || self.midi_announce || self.output == engine::Output::Local || self.midi_rescan_at.elapsed() < std::time::Duration::from_secs(2) {
            return;
        }
        self.midi_rescan_at = Instant::now();
        self.check_midi_out(midi::list_ports());
    }

    /// The output ports are now `ports`: an open port that left the list
    /// was unplugged, so sound plays here; a wanted one that is back reopens.
    fn check_midi_out(&mut self, ports: Vec<String>) {
        self.midi_ports = ports;
        if let Some(name) = self.midi_out.as_ref().map(|m| m.name.clone()) {
            if !self.midi_ports.contains(&name) {
                self.handle.send(Command::SetMidiOut(None));
                self.midi_out = None;
                self.midi_out_wanted = Some(self.midi_port_choice.clone());
                self.set_status(self.output_text());
            }
        } else if let Some(want) = self.midi_out_wanted.clone() {
            if self.midi_ports.iter().any(|p| p.contains(&want)) && self.open_midi_port(&want) {
                self.handle.send(Command::SetOutput(self.output));
                self.set_status(self.output_text());
            }
        }
    }

    /// Create the MIDI input ring; `wake` is called (on midir's thread) after
    /// every message so an idle main loop wakes at once. On the desktop this
    /// also opens the virtual "Retro Music Lab in" port (a failure is only shown in
    /// the Song tab).
    pub fn init_midi_in(&mut self, wake: Box<dyn Fn() + Send + Sync>, open_virtual: bool) {
        let (sink, rx) = midi::MidiInSink::new(1024, wake);
        self.midi_in_rx = Some(rx);
        self.midi_in_sink = Some(sink.clone());
        self.midi_in_ports = midi::list_input_ports();
        if open_virtual {
            match midi::MidiIn::open_virtual(sink) {
                Ok(m) => self.midi_in.push(m),
                Err(e) => self.midi_virtual_err = Some(e.to_string()),
            }
        }
    }

    /// Open the MIDI input whose name contains `name` ("all" = every input),
    /// replacing the previously chosen one; the virtual port stays open.
    pub fn open_midi_in(&mut self, name: &str) {
        self.close_midi_in();
        self.midi_in_choice = name.to_string();
        let Some(sink) = self.midi_in_sink.clone() else { return };
        match midi::MidiIn::open(name, sink) {
            Ok(m) => {
                self.set_status(format!("MIDI in: {}", m.name));
                self.midi_in.push(m);
            }
            Err(e) => self.set_status(format!("MIDI in: {e}")),
        }
    }

    /// Close the chosen MIDI input (the virtual port stays open). The choice
    /// becomes "none", which, unlike never having chosen, stops a plugged-in
    /// device from being opened automatically.
    pub fn close_midi_in(&mut self) {
        self.midi_in.retain(|m| m.is_virtual);
        self.midi_in_choice = "none".to_string();
        self.release_midi_keys();
    }

    /// Release every note held from a MIDI controller.
    fn release_midi_keys(&mut self) {
        let ids: Vec<HeldKey> = self.held.keys().copied().filter(|k| matches!(k, HeldKey::Midi(_))).collect();
        for id in ids {
            self.release(id);
        }
    }

    /// Called every frame (hot-plug, Android only in practice): when a device
    /// came or went, refresh both port lists and reopen the chosen ports that
    /// are not open; apply the asynchronous open results and unplugs.
    pub fn poll_midi_devices(&mut self) {
        self.rescan_midi_out();
        for (input, name, open) in midi::take_state_events() {
            self.midi_device_state(input, &name, open);
        }
        if !midi::take_devices_changed() {
            return;
        }
        let (ins, outs) = (midi::list_input_ports(), midi::list_ports());
        if !platform::ANDROID {
            // the announce watcher hears every port of every program: act
            // only when the lists changed, and on an unplugged output
            if ins == self.midi_in_ports && outs == self.midi_ports {
                return;
            }
            self.midi_in_ports = ins;
            self.set_status("MIDI devices changed");
            self.check_midi_out(outs);
            if self.midi_out.is_none() && self.midi_out_wanted.is_some() {
                // still missing: keep the "(not found)" line
                self.set_status(self.output_text());
            }
        } else {
            self.midi_in_ports = ins;
            self.midi_ports = outs;
            self.set_status("MIDI devices changed");
        }
        let choice = self.midi_in_choice.clone();
        if platform::ANDROID && choice.is_empty() && !self.midi_in_ports.is_empty() {
            // never chosen: a controller that just appeared is meant to be
            // played, so listen to every input until the user picks one
            self.open_midi_in("all");
            if self.midi_in.iter().any(|m| !m.is_virtual) {
                self.set_status("MIDI in connected automatically (Setup > Input to change)");
            }
        } else if choice == "all" {
            // reopen so the new set of devices is the one listening
            if self.midi_in_ports.is_empty() {
                self.drop_midi_in();
            } else {
                self.open_midi_in(&choice);
            }
        } else if !choice.is_empty() && !self.midi_in.iter().any(|m| !m.is_virtual) && self.midi_in_ports.iter().any(|p| p.contains(&choice)) {
            self.open_midi_in(&choice);
        }
        if self.midi_out.is_none() {
            if let Some(want) = self.midi_out_wanted.clone() {
                if self.midi_ports.iter().any(|p| p.contains(&want)) && self.open_midi_port(&want) {
                    self.set_status(self.output_text());
                }
            }
        }
    }

    /// A device finished opening (`open`), failed to, or was unplugged. A
    /// closed device that is the open one is dropped but stays chosen, so it
    /// reopens when it comes back.
    fn midi_device_state(&mut self, input: bool, name: &str, open: bool) {
        let dir = if input { "in" } else { "out" };
        if open {
            self.set_status(format!("MIDI {dir}: {name}"));
            return;
        }
        self.set_status(format!("MIDI {dir} closed: {name}"));
        if input {
            if self.midi_in.iter().any(|m| !m.is_virtual && m.name == name) {
                self.drop_midi_in();
            }
        } else if self.midi_out.as_ref().is_some_and(|m| m.name == name) {
            self.handle.send(Command::SetMidiOut(None));
            self.midi_out = None;
            self.midi_out_wanted = Some(name.to_string());
            self.set_status(self.output_text());
        }
    }

    /// Close the device input(s) but keep the choice (for a reconnect).
    fn drop_midi_in(&mut self) {
        self.midi_in.retain(|m| m.is_virtual);
        self.release_midi_keys();
    }

    /// Called every frame: handle the MIDI messages that arrived since the last one.
    pub fn poll_midi_in(&mut self) {
        let Some(rx) = &mut self.midi_in_rx else { return };
        let mut msgs = Vec::new();
        while let Ok(m) = rx.pop() {
            msgs.push(m);
        }
        if msgs.is_empty() {
            return;
        }
        self.midi_in_activity = Some(Instant::now());
        for m in msgs {
            self.midi_message(m);
        }
    }

    /// One MIDI message from a controller: notes play and record like the
    /// keyboard (channel 10 into the drum track when that option is on), the
    /// sustain pedal holds them, all-notes-off stops them, and Start /
    /// Continue / Stop drive the transport. Other messages are ignored.
    pub fn midi_message(&mut self, msg: midi::MidiInMsg) {
        let (b, n) = msg;
        let bytes = &b[..(n as usize).min(3)];
        let Some(ev) = midi_in::parse_midi(bytes) else { return };
        if self.midi_log {
            let ch = ev.channel().map(|c| format!("ch {} ", c + 1)).unwrap_or_default();
            eprintln!("midi in: {ch}{} {bytes:02x?}", ev.kind());
        }
        let countin = self.handle.status.countin.load(Ordering::Relaxed) > 0;
        match ev {
            MidiEvent::NoteOn { ch, key, vel } => {
                self.tut.keys_played = true;
                self.sustain.note_on(key);
                self.release(HeldKey::Midi(key));
                let track = self.midi_track(ch);
                let pitches = if track != self.selected.unwrap_or(0) { vec![key] } else { self.pitches_for_raw(key) };
                self.press_to(HeldKey::Midi(key), pitches, vel, track);
            }
            MidiEvent::NoteOff { key, .. } => {
                if self.sustain.note_off(key) {
                    self.release(HeldKey::Midi(key));
                }
            }
            MidiEvent::Control { cc: 64, value, .. } => {
                for key in self.sustain.pedal(value) {
                    self.release(HeldKey::Midi(key));
                }
            }
            MidiEvent::Control { cc: 120 | 123, .. } => {
                self.sustain.clear();
                self.release_all();
                self.handle.send(Command::Panic);
            }
            MidiEvent::Start | MidiEvent::Continue if !countin => {
                if ev == MidiEvent::Start {
                    self.handle.send(Command::Seek(0));
                }
                if !self.handle.status.is_playing() {
                    self.toggle_play();
                }
            }
            MidiEvent::Stop if !countin && self.handle.status.is_playing() => self.stop(),
            MidiEvent::PitchBend { ch, value } => {
                let track = self.midi_track(ch) as u16;
                self.bend_track(track, value);
            }
            MidiEvent::Control { ch, cc: 1, value } => {
                self.wheels.modulation = value as f32 / 127.0;
                self.send_mod(self.midi_track(ch) as u16);
            }
            MidiEvent::Pressure { ch, value } => {
                self.wheels.pressure = value as f32 / 127.0;
                self.send_mod(self.midi_track(ch) as u16);
            }
            MidiEvent::Control { ch, cc: 7, value } => self.handle.send(Command::Control { track: self.midi_track(ch) as u16, ctl: engine::Control::Volume(value) }),
            MidiEvent::Control { ch, cc: 11, value } => self.handle.send(Command::Control { track: self.midi_track(ch) as u16, ctl: engine::Control::Expression(value) }),
            MidiEvent::ProgramChange { ch, program } => self.midi_program(self.midi_track(ch), program),
            _ => {}
        }
    }

    /// Refresh the song the panic hook would write: serialized only when the
    /// document changed, cleared when there is nothing unsaved.
    pub fn update_recovery(&mut self) {
        let rev = (self.doc.revision, self.doc.dirty);
        if self.recovery_rev == Some(rev) {
            return;
        }
        self.recovery_rev = Some(rev);
        let rec = if self.doc.dirty && !self.doc.song().tracks.is_empty() {
            self.recovery_target().map(|(slot, origin)| crash::Recovery { slot, origin, text: self.doc.text() })
        } else {
            None
        };
        if let Ok(mut slot) = self.recovery.lock() {
            *slot = rec;
        }
    }

    /// Load the SoundFont at `path` on a thread; [`App::poll_soundfont`]
    /// swaps the synth in when it is ready. Until then GM tracks are silent
    /// and everything else works.
    pub fn load_soundfont(&mut self, path: PathBuf) {
        let rate = self.handle.status.sample_rate.load(Ordering::Relaxed).max(8000);
        let (tx, rx) = std::sync::mpsc::channel();
        let wake = self.wake.clone();
        let spawned = std::thread::Builder::new().name("retromusiclab-sf2".into()).spawn(move || {
            let t0 = Instant::now();
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let r = sf2::load_soundfont(&path).and_then(|sf| sf2::GmSynth::new(&sf, &path, rate)).map(|g| (Box::new(g), name)).map_err(|e| e.to_string());
            eprintln!("startup: SoundFont ready in {:.0} ms on its thread", t0.elapsed().as_secs_f64() * 1000.0);
            let _ = tx.send(r);
            if let Some(w) = wake {
                w();
            }
        });
        if spawned.is_ok() {
            self.sf_loading = Some(rx);
        }
    }

    /// A SoundFont that finished loading goes to the engine (once per frame).
    pub fn poll_soundfont(&mut self) {
        let Some(rx) = &self.sf_loading else { return };
        let r = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("loader stopped".into()),
        };
        self.sf_loading = None;
        let waiting = self.status_line.starts_with("Loading SoundFont");
        match r {
            Ok((gm, name)) => {
                self.handle.send(Command::SetGm(Some(gm)));
                if waiting {
                    self.set_status(format!("SoundFont ready: {name}"));
                }
                self.sf2_name = name;
            }
            Err(e) => {
                eprintln!("soundfont: {e}");
                self.set_status(format!("SoundFont: {e}"));
            }
        }
    }

    /// Step record: leave a rest, moving the playhead one grid step on
    /// (Enter, or the Rest button next to Step).
    pub fn step_rest(&mut self) {
        if !self.step_record || self.handle.status.is_playing() {
            return;
        }
        let step = self.quant.ticks();
        let tick = self.play_pos() / step * step;
        self.seek_src(tick + step);
        self.roll.follow = true;
    }

    /// Wheel `which` (0 bend, 1 mod) to where a finger is.
    fn wheel_to(&mut self, which: usize, pos: egui::Pos2) {
        let v = self.wheels.value_at(which, pos);
        if which == 0 {
            self.set_bend(v);
        } else {
            self.set_mod(v);
        }
    }

    /// Bend the selected track's notes, -1..1 of the bend range (the
    /// on-screen ribbon; 0 springs back).
    pub fn set_bend(&mut self, v: f32) {
        let track = self.selected.unwrap_or(0) as u16;
        self.bend_track(track, (v.clamp(-1.0, 1.0) * 8191.0).round() as i16);
    }

    /// Mod wheel of the selected track, 0..1.
    pub fn set_mod(&mut self, v: f32) {
        let v = v.clamp(0.0, 1.0);
        if v != self.wheels.modulation {
            self.wheels.modulation = v;
            self.send_mod(self.selected.unwrap_or(0) as u16);
        }
    }

    fn bend_track(&mut self, track: u16, value: i16) {
        let v = value as f32 / 8191.0;
        if (v - self.wheels.bend).abs() > f32::EPSILON || value == 0 {
            self.wheels.bend = v.clamp(-1.0, 1.0);
            self.handle.send(Command::Control { track, ctl: engine::Control::Bend(value) });
        }
    }

    /// The mod depth sent: the wheel or the channel pressure, whichever is more.
    fn send_mod(&mut self, track: u16) {
        let v = self.wheels.modulation.max(self.wheels.pressure);
        self.handle.send(Command::Control { track, ctl: engine::Control::Mod((v * 127.0).round() as u8) });
    }

    /// Semitones a full pitch bend moves (1..=12).
    pub fn set_bend_range(&mut self, semis: u8) {
        self.bend_range = semis.clamp(1, 12);
        self.handle.send(Command::SetBendRange(self.bend_range));
    }

    /// A program change from a MIDI controller on `track`: on a General MIDI
    /// track it changes the program (its SoundFont sound's, or the track's),
    /// as one undo step; chip, sampler, MIDI-out and drum tracks ignore it.
    pub fn midi_program(&mut self, track: usize, program: u8) {
        let song = self.doc.song();
        let Some(tr) = song.tracks.get(track) else { return };
        if tr.is_percussion() {
            return;
        }
        let program = program & 127;
        match song.instrument_for_track(tr) {
            Some(i) if i.is_sf2() && i.get("bank") != Some("128") && i.get("kit").is_none() => {
                if i.get("program").and_then(|p| p.parse::<u8>().ok()).unwrap_or(0) != program {
                    let id = i.id;
                    self.doc.edit(format!("program {program}"), |s| {
                        if let Some(inst) = s.instruments.iter_mut().find(|x| x.id == id) {
                            score::set_attr(&mut inst.params, "program", program.to_string());
                        }
                    });
                }
            }
            None if tr.program != program => self.doc.edit(format!("program {program}"), |s| s.tracks[track].program = program),
            _ => return,
        }
        self.set_status(format!("Program {program} {}", score::notes::gm_name(program)));
    }

    /// Track a MIDI note on channel `ch` (0-based) plays: the selected one, or
    /// the first drum track for channel 10 when that option is on.
    fn midi_track(&self, ch: u8) -> usize {
        let sel = self.selected.unwrap_or(0);
        if ch == 9 && self.midi_ch10_drums {
            return self.doc.song().tracks.iter().position(|t| t.is_percussion()).unwrap_or(sel);
        }
        sel
    }

    pub fn push_song(&mut self) {
        self.handle.send(Command::SetSong(self.doc.playable()));
        self.last_sent_revision = self.doc.revision;
        if self.selected.map(|s| s >= self.doc.song().tracks.len()).unwrap_or(true) {
            self.selected = (!self.doc.song().tracks.is_empty()).then_some(0);
        }
        self.apply_loop();
    }

    pub fn loop_range(&self) -> (Tick, Tick) {
        if let Some(r) = self.loop_custom {
            return r;
        }
        let song = self.doc.song();
        let end = song.tick_of_bar(song.length_bars() + 1);
        (0, end.max(song.tick_of_bar(2)))
    }

    pub fn apply_loop(&mut self) {
        // the loop is in written bars; the transport runs in played time
        let range = self.looping.then(|| self.loop_played()).flatten();
        self.loop_sent = range;
        self.handle.send(Command::SetLoop(range));
    }

    /// The loop in played ticks: the whole played song, or the written
    /// loop's bars in the pass the playhead is in (the next one that plays
    /// them when it is elsewhere; see `RepeatMap::loop_range`). None when a
    /// play order leaves the loop's bars out.
    pub fn loop_played(&self) -> Option<(Tick, Tick)> {
        let map = self.repeats();
        match (self.loop_custom, map.played_end()) {
            (None, Some(end)) => Some((0, end.max(1))),
            _ => {
                let (a, b) = self.loop_range();
                map.loop_range(a, b, self.handle.status.position())
            }
        }
    }

    /// The song's `repeat=` mapping between written and played time
    /// ([`engine::arrange::RepeatMap`]; cheap: one entry per repeat).
    pub fn repeats(&self) -> engine::arrange::RepeatMap {
        engine::arrange::RepeatMap::new(self.doc.song())
    }

    /// The playhead in written ticks (the transport counts played ticks:
    /// inside a repeated section's second pass this is the bar it repeats).
    pub fn play_pos(&self) -> Tick {
        self.repeats().to_source(self.handle.status.position()).0
    }

    /// Move the transport to written tick `t`: in the pass the playhead is
    /// in when that pass plays it, else the next pass that does, else its
    /// first. A bar a play order leaves out is not played: nothing moves.
    /// Returns the played tick it went to.
    pub fn seek_src(&mut self, t: Tick) -> Option<Tick> {
        let to = self.repeats().to_played_near(t, self.handle.status.position());
        match to {
            Some(played) => self.handle.send(Command::Seek(played)),
            None => self.set_status("Those bars are not in the play order: add their section to the Order row to hear them"),
        }
        to
    }

    /// The song's key (`key:`).
    pub fn key(&self) -> Option<Key> {
        self.doc.song().key.as_deref().and_then(Key::parse)
    }

    /// The key at written tick `t`: its section's `key=`, else the song's.
    pub fn key_at(&self, t: Tick) -> Option<Key> {
        engine::theory::key_at(self.doc.song(), t)
    }

    /// The key at the playhead (the pads, chord mode, the keyboard strip
    /// and the transport's key control follow it).
    pub fn key_here(&self) -> Option<Key> {
        self.key_at(self.play_pos())
    }

    /// Open a song file. When its autosave slot holds changes the file
    /// lacks, the slot is loaded instead (dirty, path = the file); the file
    /// itself is untouched.
    pub fn open(&mut self, path: PathBuf) {
        self.autosave_now();
        if let Some(slot) = self.pending_slot_for(&path) {
            if self.restore_slot(&slot) {
                return;
            }
        }
        match score::load_path(&path) {
            Ok(song) => {
                let n: usize = song.tracks.iter().map(|t| t.notes.len()).sum();
                let msg = format!("Loaded {} ({} tracks, {} notes, {:.0} bpm)", path.display(), song.tracks.len(), n, song.initial_bpm());
                self.load_song(song, Some(path), msg);
            }
            Err(e) => self.set_status(format!("Open failed: {e}")),
        }
    }

    /// Replace the document. Unsaved work in the old one is written to its
    /// autosave slot first, so nothing is lost.
    pub fn load_song(&mut self, song: Song, path: Option<PathBuf>, msg: String) {
        self.autosave_now();
        self.replace_document(song, path, msg);
    }

    /// [`App::load_song`] without the autosave of the old document (Revert to saved).
    pub(crate) fn replace_document(&mut self, song: Song, path: Option<PathBuf>, msg: String) {
        self.autosave_reset();
        self.set_status(msg);
        if let Some(p) = &path {
            self.settings.push_recent(&p.display().to_string());
        }
        self.path_field = path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
        self.doc = Document::new(song, path);
        self.selected = (!self.doc.song().tracks.is_empty()).then_some(0);
        if let pads::PadTarget::Track(n) = self.pads.target {
            if n >= self.doc.song().tracks.len() {
                self.pads.target = pads::PadTarget::Auto;
            }
        }
        self.roll.selection.clear();
        self.recording = false;
        self.take.clear();
        self.recorded.clear();
        self.roll.clear_marks();
        self.pending.clear();
        self.handle.send(Command::Stop);
        self.handle.send(Command::Seek(0));
        self.push_song();
    }

    pub fn save(&mut self) {
        if self.doc.path.as_ref().map(|p| p.extension().map(|e| e != "score").unwrap_or(true)).unwrap_or(true) {
            let p = self.doc.path.clone().unwrap_or_else(|| PathBuf::from("untitled.score")).with_extension("score");
            self.doc.path = Some(p);
        }
        match self.doc.save() {
            Ok(p) => {
                self.set_status(format!("Saved {}", p.display()));
                self.path_field = p.display().to_string();
                self.settings.push_recent(&p.display().to_string());
                self.drop_autosave();
            }
            Err(e) => self.set_status(format!("Save failed: {e}")),
        }
    }

    pub fn toggle_play(&mut self) {
        if self.handle.status.is_playing() {
            self.stop();
        } else {
            self.roll.follow = self.roll.follow_pref;
            self.handle.send(Command::Play);
        }
    }

    pub fn stop(&mut self) {
        self.handle.send(Command::Stop);
        if self.recording {
            self.end_recording();
        }
    }

    /// Close held notes, commit the take, leave recording mode, then snap
    /// everything recorded since Record was pressed (all passes) as its own
    /// undo step, and report.
    fn end_recording(&mut self) {
        self.finish_pending(self.handle.status.position());
        self.commit_take("record");
        self.recording = false;
        self.handle.send(Command::FreeRun(false));
        let notes = std::mem::take(&mut self.recorded);
        let n = notes.len();
        if n == 0 {
            self.set_status("Nothing recorded: play the keys (Z-M, Q-P rows) while the playhead runs, then press ● again");
            return;
        }
        let moves: Vec<(usize, Note, Note)> = notes.into_iter().filter_map(|(ti, old)| {
            let new = self.snap_recorded_note(ti, &old);
            (new != old).then_some((ti, old, new))
        }).collect();
        let (nt, nk) = self.apply_snap(moves);
        let head = format!("Recorded {n} notes into track {}", self.selected.map(|i| i + 1).unwrap_or(1));
        let key = self.key().map(|k| k.name()).unwrap_or_default();
        let msg = match (nt, nk) {
            (0, 0) if !self.snap_time && !self.snap_key => format!("{head} (Snap time and Snap key are off)"),
            (0, 0) => format!("{head} (nothing to snap)"),
            (t, 0) => format!("{head} · {t} moved to {} (Ctrl+Z undoes the snap)", self.quant.label()),
            (0, k) => format!("{head} · {k} moved into {key} (Ctrl+Z undoes the snap)"),
            (t, k) => format!("{head} · {t} moved to {}, {k} into {key} (Ctrl+Z undoes the snap)", self.quant.label()),
        };
        self.set_status(msg);
    }

    /// Record button / Ctrl+R. With the loop on, every pass over the loop is
    /// added (overdub). Otherwise it records linearly from the playhead until
    /// stopped, so an empty song just grows.
    pub fn toggle_record(&mut self) {
        if self.recording {
            self.end_recording();
            return;
        }
        if self.doc.song().tracks.is_empty() {
            self.set_status("Add a track first (+ Add track)");
            return;
        }
        if self.selected.is_none() {
            self.selected = Some(0);
        }
        self.recording = true;
        self.recorded.clear();
        self.roll.follow = true;
        self.last_wraps = self.handle.status.loop_wraps.load(Ordering::Relaxed);
        let track = self.selected.unwrap_or(0) + 1;
        if !self.handle.status.is_playing() {
            // one bar of the signature at the record point
            let bar = self.doc.song().sig_at(self.play_pos()).bar_ticks();
            if self.looping {
                self.handle.send(Command::PlayCountIn(bar));
                self.set_status(format!("Count-in, then recording track {track} over the loop; every pass adds notes. ● or Space stops"));
            } else {
                self.handle.send(Command::FreeRun(true));
                self.handle.send(Command::PlayCountIn(bar));
                self.set_status(format!("Count-in, then recording track {track} from the playhead. Play the keys; ● or Space stops"));
            }
        } else {
            self.handle.send(Command::FreeRun(true));
            self.set_status(format!("Recording track {track}"));
        }
    }

    /// The track pad `pad` plays on now (the pads' target, see `pads::target_track`).
    /// Keep the Samples pad bank in step with the song's sample sounds.
    pub fn sync_sample_pads(&mut self) {
        let ids: Vec<u32> = crate::samples_ui::sample_instruments(self.doc.song()).iter().map(|i| i.id).collect();
        self.pads.fill_samples(&ids);
    }

    pub fn pad_track(&self, pad: usize) -> usize {
        pads::target_track(self.pads.target, self.pads.sound(pad), self.doc.song(), self.selected)
    }

    /// Track `ti` plays a drum kit.
    pub fn track_is_percussion(&self, ti: usize) -> bool {
        self.doc.song().tracks.get(ti).map(|t| t.is_percussion()).unwrap_or(false)
    }

    /// The selected track plays a drum kit: keys are drums, not pitches.
    pub fn selected_is_percussion(&self) -> bool {
        self.selected.and_then(|i| self.doc.song().tracks.get(i)).map(|t| t.is_percussion()).unwrap_or(false)
    }

    /// Pitches a physical key produces right now (chord mode).
    fn pitches_for(&self, sc: Scancode) -> Vec<u8> {
        let perc = self.selected_is_percussion();
        let Some(raw) = self.keymap.note(sc, perc) else { return vec![] };
        self.pitches_for_raw(raw)
    }

    /// Pitches for a raw note (keyboard, pads, MIDI in, fingers). The key
    /// pressed always sounds as itself: Snap key moves notes when they are
    /// written, never while playing. Chord mode adds the in-key third and
    /// fifth above it; drums play as-is.
    fn pitches_for_raw(&self, raw: u8) -> Vec<u8> {
        if self.selected_is_percussion() {
            return vec![raw]; // drums: no chords
        }
        match (self.chord_mode, self.key_here()) {
            (true, Some(k)) => {
                // the chord of the nearest in-key root, with the pressed key as its root
                let mut c = k.chord(raw, false);
                c[0] = raw;
                c
            }
            (true, None) => vec![raw, raw + 4, raw + 7].into_iter().filter(|x| *x <= 127).collect(),
            _ => vec![raw],
        }
    }

    fn note_down(&mut self, sc: Scancode) {
        self.tut.keys_played = true;
        if self.held.contains_key(&HeldKey::Key(sc)) {
            return;
        }
        let pitches = self.pitches_for(sc);
        self.press(HeldKey::Key(sc), pitches);
    }

    fn note_up(&mut self, sc: Scancode) {
        self.release(HeldKey::Key(sc));
    }

    /// C the pads' tonic sits above: middle C (the Q row) plus the octave shift.
    pub fn pad_base(&self) -> u8 {
        (self.keymap.base(false) + 12).clamp(0, 115) as u8
    }

    /// Pad `pad` went down (keypad, mouse or finger `id`); repeats if the
    /// Repeat toggle is on.
    pub fn pad_down(&mut self, pad: usize, id: HeldKey) {
        let repeat = self.uist.pads_repeat;
        self.pad_down_with(pad, id, repeat);
    }

    /// Play pad `pad` through the keyboard path at the pad velocity; with
    /// `repeat` it retriggers every grid step while held. The modifier pads
    /// set accent / soft instead.
    pub fn pad_down_with(&mut self, pad: usize, id: HeldKey, repeat: bool) {
        if pad == pads::ACCENT_PAD {
            self.pads.accent = true;
            return;
        }
        if pad == pads::SOFT_PAD {
            self.pads.soft = true;
            return;
        }
        self.tut.keys_played = true;
        if self.held.contains_key(&id) {
            return;
        }
        // the pads have their own target track (Auto: drums to a drum track,
        // the rest to a melodic one), so they can play next to the keyboard
        self.sync_sample_pads();
        let track = self.pad_track(pad);
        let perc = self.track_is_percussion(track);
        let pitches = match self.pads.sound(pad) {
            pads::PadSound::Sample(id) => {
                if self.doc.song().tracks.get(track).and_then(|t| t.instrument) != Some(id) {
                    let name = self.doc.song().instrument(id).map(|i| i.name.clone()).unwrap_or_default();
                    self.set_status(format!("Pads: no track plays the sample \"{name}\"; pick it as a track's sound in the Sound tab"));
                    return;
                }
                vec![crate::samples_ui::sample_root(self.doc.song(), id)]
            }
            _ => self.pads.resolve(pad, self.key_here().as_ref(), self.pad_base(), perc),
        };
        if pitches.is_empty() {
            let name = self.doc.song().tracks.get(track).map(|t| t.name.clone()).unwrap_or_default();
            match self.pads.sound(pad) {
                pads::PadSound::Degree(_) | pads::PadSound::Chord(_) => self.set_status(format!("Pads: they play on {name}, a drum track. Pick the Drums bank, or set the pads' \"plays\" menu to a melodic track")),
                pads::PadSound::Drum(_) => self.set_status(format!("Pads: drum pads need a drum track and they play on {name}. Add a drum track, or pick the Scale bank")),
                _ => {}
            }
            return;
        }
        let vel = self.pads.velocity(self.keymap.velocity);
        self.press_to(id, pitches, vel, track);
        if repeat {
            let playing = self.handle.status.is_playing();
            let last = if playing { self.handle.status.position() } else { 0 };
            self.pad_repeat.insert(id, PadRepeat { last, since: Instant::now(), playing, vel, hits: 0 });
        }
    }

    /// Called every frame: retrigger held repeating pads on each grid step,
    /// in time with the transport when playing, at the tempo's step rate when stopped.
    pub fn poll_pads(&mut self) {
        self.poll_pads_at(Instant::now());
    }

    fn poll_pads_at(&mut self, now: Instant) {
        if self.pad_repeat.is_empty() {
            return;
        }
        self.pad_repeat.retain(|id, _| self.held.contains_key(id));
        let step = self.quant.ticks();
        let playing = self.handle.status.is_playing();
        let pos = self.handle.status.position();
        let ticks_per_sec = self.doc.song().bpm_at(self.repeats().to_source(pos).0) / 60.0 * PPQ as f64;
        let ids: Vec<HeldKey> = self.pad_repeat.keys().copied().collect();
        for id in ids {
            let Some(mut r) = self.pad_repeat.get(&id).copied() else { continue };
            if r.playing != playing {
                // the transport started or stopped under the held pad: count afresh
                r = PadRepeat { last: if playing { pos } else { 0 }, since: now, playing, ..r };
            }
            let clock = if playing { pos } else { (now.saturating_duration_since(r.since).as_secs_f64() * ticks_per_sec) as Tick };
            if pads::repeat_due(r.last, clock, step) {
                self.retrigger(id, r.vel);
                r.last = clock;
                r.hits += 1;
            }
            self.pad_repeat.insert(id, r);
        }
    }

    /// Sound a held key again: note-off and note-on, closing the recorded
    /// note and opening a new one when recording (no step entry).
    fn retrigger(&mut self, id: HeldKey, vel: u8) {
        let Some(pitches) = self.held.get(&id).cloned() else { return };
        let ti = self.held_track.get(&id).copied().unwrap_or(self.selected.unwrap_or(0));
        let track = ti as u16;
        let pos = self.handle.status.position();
        let recording_live = self.recording && self.handle.status.is_playing() && self.handle.status.countin.load(Ordering::Relaxed) == 0;
        for &p in &pitches {
            self.handle.send(Command::NoteOff { track, key: p });
            if let Some((start, v)) = self.pending.remove(&(ti, p)) {
                self.add_to_take(ti, start, pos, p, v);
            }
            self.handle.send(Command::NoteOn { track, key: p, vel });
            if recording_live {
                self.pending.insert((ti, p), (pos, vel));
            }
        }
    }

    /// Pad `pad` (held as `id`) came up.
    pub fn pad_up(&mut self, pad: usize, id: HeldKey) {
        match pad {
            pads::ACCENT_PAD => self.pads.accent = false,
            pads::SOFT_PAD => self.pads.soft = false,
            _ => self.release(id),
        }
    }

    /// Whether pad `i` is sounding (keypad, mouse or a finger).
    pub fn pad_lit(&self, i: usize) -> bool {
        match i {
            pads::ACCENT_PAD => self.pads.accent,
            pads::SOFT_PAD => self.pads.soft,
            _ => self.held.contains_key(&HeldKey::Pad(i as u8)) || self.pad_fingers.iter().any(|(f, p)| *p == i && self.held.contains_key(&HeldKey::Finger(*f))),
        }
    }

    /// A finger landed on (or slid onto) key `raw` of the on-screen piano.
    pub fn touch_down(&mut self, finger: i64, raw: u8) {
        self.tut.keys_played = true;
        if self.held.get(&HeldKey::Finger(finger)).map(|p| p.first() == Some(&raw)).unwrap_or(false) {
            return;
        }
        self.release(HeldKey::Finger(finger));
        let pitches = self.pitches_for_raw(raw);
        self.press(HeldKey::Finger(finger), pitches);
    }

    pub fn touch_up(&mut self, finger: i64) {
        self.release(HeldKey::Finger(finger));
    }

    /// Move the PC keyboard and the on-screen piano by `d` octaves.
    pub fn shift_octave(&mut self, d: i32) {
        self.keymap.octave = (self.keymap.octave + d).clamp(-4, 4);
        self.strip.pan(7.0 * d as f32);
    }

    /// Two fingers are panning the piano: the keys follow their mean x.
    fn strip_swipe_update(&mut self) {
        let Some(sw) = &self.strip.swipe else { return };
        let xs: Vec<f32> = sw.ids.iter().filter_map(|id| self.strip.fingers.get(id)).map(|(_, x)| *x).collect();
        if xs.is_empty() {
            return;
        }
        let avg = xs.iter().sum::<f32>() / xs.len() as f32;
        let target = sw.scroll0 - (avg - sw.anchor) / self.strip.key_w.max(1.0);
        self.strip.set_scroll(target);
    }

    /// A finger on the screen: play the on-screen piano (several fingers at
    /// once, gliding along the keys), tap an octave button, or pan the keys
    /// with two fingers.
    pub fn finger(&mut self, phase: egui::TouchPhase, finger_id: i64, pos: egui::Pos2) {
        use egui::TouchPhase;
        // the sound picker covers the piano and pads: a finger lands on it, not them
        if self.picker.is_some() && phase == TouchPhase::Start {
            return;
        }
        let key = self.key_hits.iter().find(|(_, r)| r.contains(pos)).map(|(k, _)| *k);
        // the wheels: a finger that lands on one drives it until it lifts
        match phase {
            TouchPhase::Start => {
                if let Some(w) = self.wheels.hits.iter().position(|r| r.contains(pos)) {
                    self.wheels.fingers.insert(finger_id, w);
                    self.wheel_to(w, pos);
                    return;
                }
            }
            TouchPhase::Move => {
                if let Some(w) = self.wheels.fingers.get(&finger_id).copied() {
                    self.wheel_to(w, pos);
                    return;
                }
            }
            TouchPhase::End | TouchPhase::Cancel => {
                if let Some(w) = self.wheels.fingers.remove(&finger_id) {
                    if w == 0 {
                        self.set_bend(0.0);
                    }
                    return;
                }
            }
        }
        // the pads come first: a finger on a pad never reaches the piano
        match phase {
            TouchPhase::Start => {
                if let Some(pad) = self.pad_hits.iter().find(|(_, r)| r.contains(pos)).map(|(p, _)| *p as usize) {
                    if !self.uist.pads_edit {
                        self.pad_fingers.insert(finger_id, pad);
                        if pads::is_modifier(pad) {
                            // on screen the modifiers latch
                            if pad == pads::ACCENT_PAD {
                                self.pads.accent = !self.pads.accent;
                            } else {
                                self.pads.soft = !self.pads.soft;
                            }
                        } else {
                            self.pad_down(pad, HeldKey::Finger(finger_id));
                        }
                    }
                    return;
                }
            }
            TouchPhase::Move if self.pad_fingers.contains_key(&finger_id) => return,
            TouchPhase::End | TouchPhase::Cancel if self.pad_fingers.remove(&finger_id).is_some() => {
                self.release(HeldKey::Finger(finger_id));
                return;
            }
            _ => {}
        }
        match phase {
            TouchPhase::Start => {
                let nav = self.strip.nav;
                if nav[0].contains(pos) || nav[1].contains(pos) {
                    self.strip.pan(if nav[0].contains(pos) { -7.0 } else { 7.0 });
                    self.strip.nav_fingers.insert(finger_id);
                    return;
                }
                if self.strip.rect.contains(pos) {
                    self.strip.fingers.insert(finger_id, (pos.x, pos.x));
                }
                if self.strip.swipe.is_some() {
                    return; // no new notes while scrolling octaves
                }
                if let Some(k) = key {
                    self.touch_down(finger_id, k);
                }
            }
            TouchPhase::Move => {
                if self.strip.nav_fingers.contains(&finger_id) {
                    return;
                }
                if let Some(f) = self.strip.fingers.get_mut(&finger_id) {
                    f.1 = pos.x;
                }
                if self.strip.swipe.is_some() {
                    self.strip_swipe_update();
                    return;
                }
                // two or more fingers moving sideways together: pan the keys, not a chord
                if self.strip.fingers.len() >= 2 {
                    let dx: Vec<f32> = self.strip.fingers.values().map(|(s, x)| x - s).collect();
                    if dx.iter().all(|d| *d > SWIPE_START) || dx.iter().all(|d| *d < -SWIPE_START) {
                        let ids: Vec<i64> = self.strip.fingers.keys().copied().collect();
                        for id in &ids {
                            self.touch_up(*id);
                        }
                        let anchor = self.strip.fingers.values().map(|(_, x)| *x).sum::<f32>() / ids.len() as f32;
                        let scroll0 = self.strip.scroll.unwrap_or(0.0);
                        self.strip.swipe = Some(keyboard_strip::Swipe { ids, anchor, scroll0 });
                        self.strip_swipe_update();
                        return;
                    }
                }
                // glide along the keys; leaving the strip releases the note
                if self.held.contains_key(&HeldKey::Finger(finger_id)) {
                    match key {
                        Some(k) => self.touch_down(finger_id, k),
                        None => self.touch_up(finger_id),
                    }
                }
            }
            TouchPhase::End | TouchPhase::Cancel => {
                self.strip.nav_fingers.remove(&finger_id);
                self.strip.fingers.remove(&finger_id);
                if let Some(sw) = &mut self.strip.swipe {
                    sw.ids.retain(|id| *id != finger_id);
                    if sw.ids.is_empty() {
                        self.strip.swipe = None;
                        self.strip.snap();
                    }
                }
                self.touch_up(finger_id);
            }
        }
    }

    /// Sound `pitches` on the selected track at the keyboard velocity.
    fn press(&mut self, id: HeldKey, pitches: Vec<u8>) {
        let (vel, track) = (self.keymap.velocity, self.selected.unwrap_or(0));
        self.press_to(id, pitches, vel, track);
    }

    /// Sound `pitches` on `track`, record them if recording, step-enter them if stopped.
    fn press_to(&mut self, id: HeldKey, pitches: Vec<u8>, vel: u8, track: usize) {
        if pitches.is_empty() {
            return;
        }
        let routed = track != self.selected.unwrap_or(0);
        let ti = track;
        let track = track as u16;
        let pos = self.handle.status.position();
        let src = self.play_pos();
        let recording_live = self.recording && self.handle.status.is_playing() && self.handle.status.countin.load(Ordering::Relaxed) == 0;
        for &p in &pitches {
            self.handle.send(Command::NoteOn { track, key: p, vel });
            if recording_live {
                self.pending.insert((ti, p), (pos, vel));
            }
        }
        if self.view == View::Roll && self.step_record && !self.handle.status.is_playing() && self.selected.is_some() && ti < self.doc.song().tracks.len() {
            let step = self.quant.ticks();
            // Snap time off: at the playhead exactly, the next step one grid value on
            let tick = if self.snap_time { src / step * step } else { src };
            let dur = step;
            let written = self.snap_key_pitches(ti, tick, &pitches);
            let w = written.clone();
            self.doc.edit("step note", |s| {
                let t = &mut s.tracks[ti];
                t.notes.retain(|n| !(n.start == tick && w.contains(&n.pitch)));
                for &p in &w {
                    t.notes.push(Note::new(tick, dur, p, vel));
                }
            });
            self.mark_written(ti, tick, dur, vel, &pitches, &written);
            self.seek_src(tick + step);
            self.roll.follow = true;
        }
        if self.view == View::Grid {
            let step = self.quant.ticks();
            let row = self.grid.row;
            let col = if routed { ti } else { self.grid.col };
            let tick = row as Tick * step;
            let dur = step * self.grid.step.max(1) as Tick;
            if col < self.doc.song().tracks.len() {
                let written = self.snap_key_pitches(col, tick, &pitches);
                self.doc.edit("enter note", |s| {
                    let t = &mut s.tracks[col];
                    t.notes.retain(|n| !(n.start == tick && written.contains(&n.pitch)));
                    for &p in &written {
                        t.notes.push(Note::new(tick, dur, p, vel));
                    }
                });
                self.grid.row += self.grid.step.max(1);
                self.grid.scroll_to_cursor = true;
            }
        }
        self.held.insert(id, pitches);
        self.held_track.insert(id, ti);
    }

    fn release(&mut self, id: HeldKey) {
        let Some(pitches) = self.held.remove(&id) else { return };
        let ti = self.held_track.remove(&id).unwrap_or(self.selected.unwrap_or(0));
        let track = ti as u16;
        let pos = self.handle.status.position();
        for p in pitches {
            self.handle.send(Command::NoteOff { track, key: p });
            if let Some((start, vel)) = self.pending.remove(&(ti, p)) {
                self.add_to_take(ti, start, pos, p, vel);
            }
        }
    }

    /// All keys and fingers up (window lost focus, app backgrounded).
    pub fn release_all(&mut self) {
        self.sustain.clear();
        let ids: Vec<HeldKey> = self.held.keys().copied().collect();
        for id in ids {
            self.release(id);
        }
    }

    /// Add a played note to the take exactly as played (no rounding): Stop
    /// snaps the recording ([`App::end_recording`]).
    pub(crate) fn add_to_take(&mut self, track: usize, start: Tick, end: Tick, pitch: u8, vel: u8) {
        // the transport's ticks are played time: a note played in a repeat's
        // second pass lands in the bars it repeats, with its played length
        let map = self.repeats();
        let s = map.to_source(start).0;
        let (_, loop_end) = self.loop_range();
        let mut e = if end >= start { s + (end - start) } else { loop_end }; // key released after a wrap
        e = e.max(s + MIN_TAKE_LEN);
        if self.looping {
            e = e.min(loop_end.max(s + MIN_TAKE_LEN));
        }
        self.take.push((track, Note::new(s, e - s, pitch, vel)));
    }

    /// Where Stop puts a recorded note: with Snap time its start and end on
    /// the Grid value (the swing taken out first, so a late off-beat against
    /// a swung song lands on the straight grid and playback swings it
    /// again); with Snap key its pitch on the nearest note of the song key,
    /// except on drum tracks.
    pub(crate) fn snap_recorded_note(&self, ti: usize, n: &Note) -> Note {
        let mut m = n.clone();
        if self.snap_time {
            let q = self.quant.ticks().max(1);
            let song = self.doc.song();
            let (us, ue) = (score::expand::unswing_tick(song, n.start), score::expand::unswing_tick(song, n.end()));
            let s = (us + q / 2) / q * q;
            let mut e = ((ue + q / 2) / q * q).max(s + q);
            if self.looping {
                let (_, loop_end) = self.loop_range();
                e = e.min(loop_end.max(s + q));
            }
            m.start = s;
            m.dur = e - s;
        }
        if let (true, Some(k), false) = (self.snap_key, self.key_at(n.start), self.track_is_percussion(ti)) {
            m.pitch = k.snap(n.pitch);
        }
        m
    }

    /// Replace `moves` (track, note as it is, note as it becomes) in the
    /// song as one undo step, highlight them in the roll, and return how
    /// many moved in time and how many in pitch. Nothing is edited when the
    /// list is empty.
    fn apply_snap(&mut self, moves: Vec<(usize, Note, Note)>) -> (usize, usize) {
        if moves.is_empty() {
            return (0, 0);
        }
        let nt = moves.iter().filter(|(_, a, b)| a.start != b.start || a.dur != b.dur).count();
        let nk = moves.iter().filter(|(_, a, b)| a.pitch != b.pitch).count();
        let label = format!("snap {} notes", moves.len());
        let ms = moves.clone();
        self.doc.edit(label, |s| {
            // find every note first, then replace, so a snapped note is never
            // mistaken for another one still to move
            let mut found: Vec<(usize, usize, Note)> = Vec::new();
            for (ti, old, new) in ms {
                let Some(t) = s.tracks.get(ti) else { continue };
                if let Some(i) = t.notes.iter().enumerate().position(|(i, n)| *n == old && !found.iter().any(|(ft, fi, _)| *ft == ti && *fi == i)) {
                    found.push((ti, i, new));
                }
            }
            for (ti, i, new) in found {
                s.tracks[ti].notes[i] = new;
            }
        });
        self.roll.selection.clear();
        self.roll.mark_moved(moves, self.doc.revision);
        (nt, nk)
    }

    /// Snap key on the pitches about to be written on track `ti` (drawn,
    /// stepped, entered in the grid): the moved notes and a status line.
    fn snap_key_pitches(&mut self, ti: usize, tick: Tick, pitches: &[u8]) -> Vec<u8> {
        let key = match (self.snap_key, self.key_at(tick), self.track_is_percussion(ti)) {
            (true, Some(k), false) => k,
            _ => return pitches.to_vec(),
        };
        let out: Vec<u8> = pitches.iter().map(|p| key.snap(*p)).collect();
        let moved: Vec<String> = pitches.iter().zip(&out).filter(|(a, b)| a != b).map(|(a, b)| format!("{} → {}", key.spell(*a), key.spell(*b))).collect();
        if !moved.is_empty() {
            self.set_status(format!("{} (Snap key)", moved.join(", ")));
        }
        out
    }

    /// Highlight the notes Snap key just moved while writing (old pitch to
    /// new) on track `ti`; the edit that wrote them is the undo step.
    fn mark_written(&mut self, ti: usize, start: Tick, dur: Tick, vel: u8, played: &[u8], written: &[u8]) {
        let moves: Vec<(usize, Note, Note)> = played.iter().zip(written).filter(|(a, b)| a != b).map(|(a, b)| (ti, Note::new(start, dur, *a, vel), Note::new(start, dur, *b, vel))).collect();
        if !moves.is_empty() {
            self.roll.mark_moved(moves, self.doc.revision);
        }
    }

    /// A click on empty roll space (`RollAction::AddNote`): a note of one
    /// grid step on the selected track, its pitch moved into the key with
    /// Snap key; selected and auditioned.
    pub fn roll_add_note(&mut self, start: Tick, pitch: u8) {
        let Some(ti) = self.selected else { return };
        self.add_note_on(ti, start, pitch, self.quant.ticks());
    }

    /// Add a note of `dur` ticks on track `ti` (one undo step), its pitch
    /// moved into the key with Snap key; selected when `ti` is the selected
    /// track, and auditioned. A click on empty roll space and on a
    /// tutorial's guide note both come here.
    pub fn add_note_on(&mut self, ti: usize, start: Tick, pitch: u8, dur: Tick) {
        if ti >= self.doc.song().tracks.len() {
            return;
        }
        let vel = self.keymap.velocity;
        let p = self.snap_key_pitches(ti, start, &[pitch])[0];
        self.doc.edit("add note", |s| s.tracks[ti].notes.push(Note::new(start, dur, p, vel)));
        self.mark_written(ti, start, dur, vel, &[pitch], &[p]);
        let t = &self.doc.song().tracks[ti];
        if self.selected == Some(ti) {
            if let Some(i) = t.notes.iter().position(|n| n.start == start && n.pitch == p) {
                self.roll.selection.insert(i);
            }
        }
        self.audition(ti as u16, p);
    }

    /// Ctrl+K / the Snap key toggle.
    pub fn toggle_snap_key(&mut self) {
        self.snap_key = !self.snap_key;
        self.set_status(match (self.snap_key, self.key()) {
            (false, _) => "Snap key off: notes are written at the pitch played".to_string(),
            (true, Some(k)) => format!("Snap key on: notes you draw or record move into {} when they are written", k.name()),
            (true, None) => "Snap key on, but the song has no key: type one in the transport bar (e.g. A minor)".to_string(),
        });
    }

    /// Ctrl+T / the Snap time toggle.
    pub fn toggle_snap_time(&mut self) {
        self.snap_time = !self.snap_time;
        self.set_status(if self.snap_time { format!("Snap time on: notes you draw or record move to the Grid ({}) when they are written", self.quant.label()) } else { "Snap time off: notes stay where you play or draw them".to_string() });
    }

    /// Close notes still held (loop wrapped or recording stopped) at `at`.
    fn finish_pending(&mut self, at: Tick) {
        let pend: Vec<((usize, u8), (Tick, u8))> = self.pending.drain().collect();
        for ((ti, p), (start, vel)) in pend {
            self.add_to_take(ti, start, at, p, vel);
            // keep recording the held key from the loop start
            if self.recording {
                self.pending.insert((ti, p), (0, vel));
            }
        }
    }

    fn commit_take(&mut self, label: &str) -> usize {
        if self.take.is_empty() {
            return 0;
        }
        let notes = std::mem::take(&mut self.take);
        let n = notes.len();
        if self.recording {
            self.recorded.extend(notes.iter().cloned());
        }
        // each note goes to the track it was played on (one undo step)
        self.doc.edit(format!("{label} ({n} notes)"), |s| {
            for (ti, note) in notes {
                if let Some(t) = s.tracks.get_mut(ti) {
                    t.notes.push(note);
                }
            }
        });
        n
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
            self.end_recording();
        }
    }

    pub fn delete_selection(&mut self) {
        match self.view {
            View::Roll => {
                if self.selected.is_none() || self.roll.selection.is_empty() {
                    return;
                }
                let label = format!("delete {} notes", self.roll.selection.len());
                self.remove_selected(label);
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

    /// Remove the roll selection from the selected track as one undo step.
    fn remove_selected(&mut self, label: String) {
        let Some(ti) = self.selected else { return };
        let sel = std::mem::take(&mut self.roll.selection);
        if sel.is_empty() {
            return;
        }
        self.doc.edit(label, |s| {
            let t = &mut s.tracks[ti];
            let mut i = 0;
            t.notes.retain(|_| {
                let keep = !sel.contains(&i);
                i += 1;
                keep
            });
        });
    }

    /// One click to sound: a new NES song with a two-bar four-on-the-floor
    /// beat looping, the lead selected and the piano showing. No snap is
    /// switched on: what is played is what sounds.
    pub fn start_jamming(&mut self) {
        self.load_song(engine::presets::new_song("nes"), None, String::new());
        let song = self.doc.song();
        let drums = song.tracks.iter().position(|t| t.is_percussion());
        let beat = engine::assist::drum_pattern(song, "four", (1, 2)).unwrap_or_default();
        let needs_key = self.key().is_none();
        self.doc.edit("start jamming", |s| {
            if let Some(d) = drums {
                s.tracks[d].notes = beat;
            }
            if needs_key {
                s.key = Some("A minor".into());
            }
        });
        let song = self.doc.song();
        self.selected = song.tracks.iter().position(|t| !t.is_percussion()).or(self.selected);
        self.looping = true;
        self.loop_custom = Some((0, song.tick_of_bar(3)));
        self.uist.show_keys = true;
        self.metronome = false;
        self.handle.send(Command::SetMetronome(false));
        self.push_song(); // also applies the loop
        self.handle.send(Command::Play);
        self.set_status(if platform::touch_first() { "Tap the piano over the beat. ● records a pass." } else { "Play Z-/ or Q-] over the beat. ● records a pass." });
    }

    /// Undo `n` steps (Ctrl+Z, ↶, Edit > History), say where that landed and
    /// bring the change into view.
    pub fn undo_steps(&mut self, n: usize) {
        if let Some((l, span)) = self.doc.undo_n(n) {
            self.roll.selection.clear();
            self.set_status(if n == 1 { format!("Undo {l}") } else { format!("Undid {n} steps to before \"{l}\"") });
            self.show_span(&span);
        }
    }

    /// Redo `n` steps (Ctrl+Y, ↷, Edit > History) and bring the change into view.
    pub fn redo_steps(&mut self, n: usize) {
        if let Some((l, span)) = self.doc.redo_n(n) {
            self.roll.selection.clear();
            self.set_status(if n == 1 { format!("Redo {l}") } else { format!("Redid {n} steps up to \"{l}\"") });
            self.show_span(&span);
        }
    }

    /// Select the first track an undo step touched and scroll the roll and
    /// the grid to its changed notes, so an undo never happens off screen.
    fn show_span(&mut self, span: &engine::EditSpan) {
        let n = self.doc.song().tracks.len();
        let Some(&ti) = span.tracks.iter().find(|t| **t < n) else { return };
        if self.selected != Some(ti) {
            self.selected = Some(ti);
            self.tracks_ui.scroll_to_selected = true;
        }
        self.grid.col = ti;
        if span.notes > 0 {
            self.roll.reveal(span.lo, span.hi, span.pitch_lo, span.pitch_hi);
            self.grid.row = (span.lo / self.quant.ticks().max(1)) as usize;
            self.grid.scroll_to_cursor = true;
        }
    }

    /// Move the playhead and scroll the roll to it, Follow or not (◀◀, Home,
    /// End, a section): otherwise the bar moves off screen and nothing seems
    /// to happen.
    pub fn seek_reveal(&mut self, t: Tick) {
        if let Some(played) = self.repeats().to_played_near(t, self.handle.status.position()) {
            self.handle.send(Command::Seek(played));
        }
        self.roll.reveal_at = Some(t);
    }

    // ------------------------------------------------------------ clipboard

    /// Notes of the grid cell under the cursor (track, notes).
    fn grid_cell_notes(&self) -> Option<(usize, Vec<Note>)> {
        let step = self.quant.ticks();
        let tick = self.grid.row as Tick * step;
        let t = self.doc.song().tracks.get(self.grid.col)?;
        let notes: Vec<Note> = t.notes.iter().filter(|n| n.start >= tick && n.start < tick + step).cloned().collect();
        Some((self.grid.col, notes))
    }

    /// Something to copy: notes selected in the roll, or a non-empty grid cell.
    pub fn can_copy(&self) -> bool {
        match self.view {
            View::Roll => self.selected.is_some() && !self.roll.selection.is_empty(),
            View::Grid => self.grid_cell_notes().map(|(_, n)| !n.is_empty()).unwrap_or(false),
        }
    }

    /// Copy the roll selection (or the grid cell) into the clip and the system clipboard.
    pub fn copy_selection(&mut self) -> bool {
        let (ti, notes) = match self.view {
            View::Roll => {
                let Some(ti) = self.selected.filter(|t| *t < self.doc.song().tracks.len()) else { return false };
                let t = &self.doc.song().tracks[ti];
                let mut idx: Vec<usize> = self.roll.selection.iter().copied().filter(|i| *i < t.notes.len()).collect();
                idx.sort_unstable();
                (ti, idx.into_iter().map(|i| t.notes[i].clone()).collect::<Vec<Note>>())
            }
            View::Grid => self.grid_cell_notes().unwrap_or((0, Vec::new())),
        };
        let song = self.doc.song();
        let perc = song.tracks.get(ti).map(|t| t.is_percussion()).unwrap_or(false);
        let Some(clip) = clipboard::Clip::from_notes(song, &notes, perc) else {
            self.set_status(if self.view == View::Grid { "Nothing in this cell to copy".to_string() } else if platform::touch_first() { "Select notes first (long-press a note, or turn on Select and drag a box)".to_string() } else { "Select notes first (drag a box or Shift+click)".to_string() });
            return false;
        };
        let n = clip.notes.len();
        self.clipboard_out = Some(clip.as_score_lines(song));
        self.clip = Some(clip);
        self.set_status(if platform::touch_first() { format!("Copied {n} notes (Paste in the Edit menu, or long-press the roll)") } else { format!("Copied {n} notes (Ctrl+V pastes at the playhead bar)") });
        true
    }

    /// Copy, then remove the copied notes as one undo step.
    pub fn cut_selection(&mut self) {
        if !self.copy_selection() {
            return;
        }
        let n = self.clip.as_ref().map(|c| c.notes.len()).unwrap_or(0);
        match self.view {
            View::Roll => self.remove_selected(format!("cut {n} notes")),
            View::Grid => {
                let step = self.quant.ticks();
                let tick = self.grid.row as Tick * step;
                let col = self.grid.col;
                self.doc.edit(format!("cut {n} notes"), |s| s.tracks[col].notes.retain(|n| !(n.start >= tick && n.start < tick + step)));
            }
        }
        self.set_status(format!("Cut {n} notes (Ctrl+V pastes them, Ctrl+Z puts them back)"));
    }

    /// Start of the bar holding the playhead.
    fn playhead_bar_start(&self) -> Tick {
        let song = self.doc.song();
        let (bar, _) = song.bar_beat(self.play_pos());
        song.tick_of_bar(bar)
    }

    /// Paste the clip into the selected track with its bar start at `anchor`
    /// (default: the bar of the playhead). Existing notes stay; the pasted
    /// notes become the selection.
    pub fn paste(&mut self, anchor: Option<Tick>) {
        let anchor = anchor.unwrap_or_else(|| self.playhead_bar_start());
        let Some(clip) = &self.clip else {
            self.set_status("Nothing to paste");
            return;
        };
        let notes = clip.paste_at(anchor);
        self.paste_notes(notes, anchor);
    }

    /// Paste at the start of the bar after the last note of the selected track.
    pub fn paste_at_end(&mut self) {
        let Some(ti) = self.selected.filter(|t| *t < self.doc.song().tracks.len()) else { return };
        let song = self.doc.song();
        let end = match song.tracks[ti].end_tick() {
            0 => 0,
            e => song.tick_of_bar(song.bar_at(e - 1) + 1),
        };
        self.paste(Some(end));
    }

    /// Grid: paste with the clip's first note on the cursor row.
    pub fn paste_in_grid(&mut self) {
        let Some(clip) = &self.clip else {
            self.set_status("Nothing to paste");
            return;
        };
        let tick = self.grid.row as Tick * self.quant.ticks();
        let notes = clip.paste_first_at(tick);
        self.selected = Some(self.grid.col);
        self.paste_notes(notes, tick);
    }

    fn paste_notes(&mut self, notes: Vec<Note>, at: Tick) {
        let Some(ti) = self.selected.filter(|t| *t < self.doc.song().tracks.len()) else {
            self.set_status("Select a track to paste into");
            return;
        };
        let Some(clip) = &self.clip else { return };
        let n = notes.len();
        let track = &self.doc.song().tracks[ti];
        let mixed = clip.percussion != track.is_percussion();
        let name = track.name.clone();
        let (bar, _) = self.doc.song().bar_beat(at);
        self.doc.edit(format!("paste {n} notes"), |s| s.tracks[ti].notes.extend(notes.iter().cloned()));
        let t = &self.doc.song().tracks[ti];
        self.roll.selection = t.notes.iter().enumerate().filter(|(_, x)| notes.contains(x)).map(|(i, _)| i).collect();
        self.set_status(if mixed { format!("Pasted {n} notes into {name} (pitches kept)") } else { format!("Pasted {n} notes into {name} at bar {bar}") });
    }

    fn key_down(&mut self, sc: Scancode, keycode: Option<Keycode>, m: Mod, repeat: bool) {
        let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
        let shift = m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        if repeat && !matches!(keycode, Some(Keycode::Up | Keycode::Down | Keycode::Left | Keycode::Right)) {
            return;
        }
        // the keypad plays the pads (by scancode: with NumLock off its keys
        // report Home, arrows...); Ctrl+keypad stays the UI scale
        if !ctrl {
            if pads::is_bank_key(sc) {
                self.pads.cycle();
                return self.set_status(format!("Pads: {} bank (NumLock for the next)", self.pads.current().name));
            }
            if let Some(i) = pads::pad_index(sc) {
                // Shift held with a pad: note repeat
                return self.pad_down_with(i, HeldKey::Pad(i as u8), shift || self.uist.pads_repeat);
            }
        }
        match keycode {
            Some(Keycode::Space) => return self.toggle_play(),
            Some(Keycode::Home) => return self.seek_reveal(0),
            Some(Keycode::End) => {
                // start of the last bar that has notes
                let song = self.doc.song();
                let (bar, _) = song.bar_beat(song.end_tick().saturating_sub(1));
                return self.seek_reveal(song.tick_of_bar(bar));
            }
            Some(Keycode::Escape) if self.picker.is_some() => return self.picker_cancel(),
            Some(Keycode::Escape) => {
                // all notes off; with nothing held, also drop the roll selection
                self.handle.send(Command::Panic);
                if self.held.is_empty() {
                    self.roll.selection.clear();
                }
                return;
            }
            Some(Keycode::Tab) => {
                self.view = if self.view == View::Roll { View::Grid } else { View::Roll };
                self.grid.scroll_to_cursor = true;
                return;
            }
            Some(Keycode::Return) if self.step_record => return self.step_rest(),
            Some(Keycode::Delete) | Some(Keycode::Backspace) => return self.delete_selection(),
            Some(Keycode::Z) if ctrl && shift => return self.redo_steps(1),
            Some(Keycode::Z) if ctrl => return self.undo_steps(1),
            Some(Keycode::Y) if ctrl => return self.redo_steps(1),
            Some(Keycode::S) if ctrl => {
                if self.doc.path.is_some() {
                    self.save();
                } else {
                    self.save_as_dialog();
                }
                return;
            }
            Some(Keycode::O) if ctrl => return self.open_dialog(),
            Some(Keycode::A) if ctrl => return self.select_all(),
            Some(Keycode::C) if ctrl => {
                self.copy_selection();
                return;
            }
            Some(Keycode::X) if ctrl => return self.cut_selection(),
            Some(Keycode::V) if ctrl && shift => return self.paste_at_end(),
            Some(Keycode::V) if ctrl => {
                return if self.view == View::Grid { self.paste_in_grid() } else { self.paste(None) };
            }
            Some(Keycode::D) if ctrl => return self.duplicate_selection(),
            Some(Keycode::F1) => {
                self.uist.show_help = !self.uist.show_help;
                return;
            }
            Some(Keycode::F2) => {
                self.keymap.velocity = (self.keymap.velocity as i32 - 10).max(10) as u8;
                return;
            }
            Some(Keycode::F3) => {
                self.keymap.velocity = (self.keymap.velocity as i32 + 10).min(127) as u8;
                return;
            }
            Some(Keycode::Equals) | Some(Keycode::Plus) | Some(Keycode::KpPlus) if ctrl => return self.set_scale(self.ui_scale + 0.25),
            Some(Keycode::Minus) | Some(Keycode::KpMinus) if ctrl => return self.set_scale(self.ui_scale - 0.25),
            Some(Keycode::Num0) | Some(Keycode::Kp0) if ctrl => return self.set_scale(self.auto_scale),
            Some(Keycode::R) if ctrl => return self.toggle_record(),
            Some(Keycode::M) if ctrl => {
                self.metronome = !self.metronome;
                return self.handle.send(Command::SetMetronome(self.metronome));
            }
            Some(Keycode::K) if ctrl => return self.toggle_snap_key(),
            Some(Keycode::T) if ctrl => return self.toggle_snap_time(),
            Some(Keycode::I) if ctrl => {
                if let Some(t) = self.selected {
                    self.open_picker(t);
                }
                return;
            }
            Some(Keycode::E) if ctrl => {
                self.step_record = !self.step_record;
                return;
            }
            Some(Keycode::H) if ctrl => {
                self.chord_mode = !self.chord_mode;
                return;
            }
            Some(Keycode::L) if ctrl && shift => return self.loop_selection(),
            Some(Keycode::L) if ctrl => {
                self.looping = !self.looping;
                if !self.looping {
                    self.loop_custom = None;
                }
                return self.apply_loop();
            }
            Some(Keycode::PageUp) => return self.shift_octave(1),
            Some(Keycode::PageDown) => return self.shift_octave(-1),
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

    /// Copy the selected notes one bar later (or the whole track's last bar if nothing is selected).
    pub fn duplicate_selection(&mut self) {
        let Some(ti) = self.selected else { return };
        let song = self.doc.song();
        let sel: Vec<Note> = if self.roll.selection.is_empty() {
            let last_bar = song.tracks[ti].notes.iter().map(|n| song.bar_at(n.start)).max().unwrap_or(1);
            song.tracks[ti].notes.iter().filter(|n| song.bar_at(n.start) == last_bar).cloned().collect()
        } else {
            self.roll.selection.iter().filter_map(|i| song.tracks[ti].notes.get(*i)).cloned().collect()
        };
        if sel.is_empty() {
            return;
        }
        let lo = song.bar_start(sel.iter().map(|n| n.start).min().unwrap());
        let hi = sel.iter().map(|n| n.end()).max().unwrap();
        // whole bars of the song's own signatures, from the first one's line
        let span = song.tick_of_bar(song.bar_at(hi.max(lo + 1) - 1) + 1) - lo;
        let copies: Vec<Note> = sel.iter().map(|n| Note { start: n.start + span, ..n.clone() }).collect();
        let count = copies.len();
        self.doc.edit(format!("duplicate {count} notes"), |s| s.tracks[ti].notes.extend(copies.clone()));
        let t = &self.doc.song().tracks[ti];
        self.roll.selection = t.notes.iter().enumerate().filter(|(_, n)| n.start >= lo + span && n.start < hi + span).map(|(i, _)| i).collect();
        self.set_status(format!("Duplicated {count} notes one phrase later (Ctrl+D)"));
    }

    pub fn select_all(&mut self) {
        if let Some(ti) = self.selected {
            self.roll.selection = (0..self.doc.song().tracks[ti].notes.len()).collect();
        }
    }

    fn nudge_selection(&mut self, dt: i64, dp: i32) {
        if self.view == View::Roll && !self.roll.selection.is_empty() {
            self.move_selected(dt, dp);
        }
    }

    pub fn move_selected(&mut self, dt: i64, dp: i32) {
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
        if let Some(i) = pads::pad_index(sc) {
            return self.pad_up(i, HeldKey::Pad(i as u8));
        }
        self.note_up(sc);
    }
}

/// Multiply pointer coordinates of an SDL event (logical -> physical pixels).
fn scale_pointer(ev: Event, m: f32) -> Event {
    match ev {
        Event::MouseMotion { timestamp, window_id, which, mousestate, x, y, xrel, yrel } => Event::MouseMotion {
            timestamp,
            window_id,
            which,
            mousestate,
            x: (x as f32 * m) as i32,
            y: (y as f32 * m) as i32,
            xrel: (xrel as f32 * m) as i32,
            yrel: (yrel as f32 * m) as i32,
        },
        Event::MouseButtonDown { timestamp, window_id, which, mouse_btn, clicks, x, y } => Event::MouseButtonDown { timestamp, window_id, which, mouse_btn, clicks, x: (x as f32 * m) as i32, y: (y as f32 * m) as i32 },
        Event::MouseButtonUp { timestamp, window_id, which, mouse_btn, clicks, x, y } => Event::MouseButtonUp { timestamp, window_id, which, mouse_btn, clicks, x: (x as f32 * m) as i32, y: (y as f32 * m) as i32 },
        other => other,
    }
}

/// One line about a finished NSF export: where, how long, how big, and
/// what was left out.
/// `FLAC 24-bit`, `MP3 V2`, `OGG Vorbis q5`: what a `--render` wrote.
fn format_text(o: &encode::EncodeOptions) -> String {
    match o.format {
        encode::AudioFormat::Wav | encode::AudioFormat::Flac => format!("{} {}-bit", o.format.name(), o.bits),
        encode::AudioFormat::Mp3 => format!("MP3 V{}", o.quality.lame_v()),
        encode::AudioFormat::Ogg => format!("OGG Vorbis q{}", o.quality.vorbis_q()),
    }
}

pub(crate) fn nsf_summary(path: &std::path::Path, e: &engine::nsf::NsfExport) -> String {
    let secs = e.frames as f64 / 60.0;
    let banks = if e.nsf.bankswitched { ", bankswitched" } else { "" };
    let mut s = format!("Exported {} ({secs:.1} s, {} KB{banks})", path.display(), e.nsf.bytes.len().div_ceil(1024));
    if !e.warnings.is_empty() {
        s.push_str(": ");
        s.push_str(&e.warnings.join("; "));
    }
    s
}

/// A path whose extension names a MIDI file (`.mid`, `.midi`).
pub(crate) fn is_midi_path(p: &std::path::Path) -> bool {
    p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("mid") || e.eq_ignore_ascii_case("midi")).unwrap_or(false)
}

/// Write `song` as a Standard MIDI File (as the MIDI device output plays
/// it) and say so on stdout.
fn write_midi(song: &score::Song, out: &std::path::Path) -> Result<()> {
    let bytes = engine::export::export_midi(song).map_err(|e| anyhow::anyhow!("{e}"))?;
    std::fs::write(out, &bytes).with_context(|| format!("write {}", out.display()))?;
    let notes: usize = song.tracks.iter().map(|t| t.notes.len()).sum();
    println!("exported {} ({} track(s), {notes} note(s), {} bytes)", out.display(), song.tracks.len(), bytes.len());
    Ok(())
}

struct Cli {
    path: Option<PathBuf>,
    render: Option<PathBuf>,
    nsf: Option<PathBuf>,
    seconds: Option<f64>,
    screenshot: Option<PathBuf>,
    frames: u32,
    /// `--frames` was given (without `--screenshot` it ends the run).
    frames_set: bool,
    play: bool,
    demo: Option<String>,
    grid: bool,
    pads: bool,
    no_mcp: bool,
    midi_out: Option<String>,
    midi_in: Option<String>,
    scale: Option<f32>,
    size: (u32, u32),
    check: bool,
    /// `--all` with `--check`: list every out-of-key note.
    check_all: bool,
    save: Option<PathBuf>,
    /// `--export-midi out.mid`: write the song as a MIDI file, headless.
    export_midi: Option<PathBuf>,
    tutorial: Option<String>,
    /// `--picker CAT`: open the sound picker on the selected track at that
    /// category (screenshots of it; song|gm|chips|samples|presets).
    picker: Option<String>,
    /// `--tab NAME`: the right panel's tab at start (sound|assist|song|setup).
    tab: Option<String>,
    /// `--normalize`: scale a `--render` so its peak is -1 dBFS.
    normalize: bool,
    /// `--bits 16|24`: WAV and FLAC bit depth.
    bits: Option<u16>,
    /// `--quality low|standard|best`: MP3 and OGG.
    quality: Option<encode::Quality>,
    /// `--stems DIR`: one file per playing track into DIR.
    stems: Option<PathBuf>,
    /// `--format ext`: the stems' format (default wav).
    format: Option<String>,
    /// `--mixer`: open the dock on the Mixer tab (screenshots).
    mixer: bool,
}

fn parse_cli() -> Result<Cli> {
    let mut cli = Cli { path: None, render: None, nsf: None, seconds: None, screenshot: None, frames: 30, frames_set: false, play: false, demo: None, grid: false, pads: false, no_mcp: false, midi_out: None, midi_in: None, scale: None, size: (1280, 760), check: false, check_all: false, save: None, export_midi: None, tutorial: None, picker: None, tab: None, normalize: false, bits: None, quality: None, stems: None, format: None, mixer: false };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--render" => cli.render = Some(PathBuf::from(args.next().with_context(|| format!("--render needs a file: {}", encode::AudioFormat::known_text()))?)),
            "--stems" => cli.stems = Some(PathBuf::from(args.next().context("--stems needs a folder")?)),
            "--format" => cli.format = Some(args.next().with_context(|| format!("--format needs one of {}", encode::AudioFormat::known_text()))?),
            "--bits" => {
                let v = args.next().context("--bits needs 16 or 24")?;
                cli.bits = Some(match v.as_str() {
                    "16" => 16,
                    "24" => 24,
                    _ => anyhow::bail!("--bits needs 16 or 24, not {v}"),
                });
            }
            "--quality" => {
                let v = args.next().context("--quality needs low, standard or best")?;
                cli.quality = Some(encode::Quality::parse(&v).with_context(|| format!("--quality needs low, standard or best, not {v}"))?);
            }
            "--nsf" => cli.nsf = Some(PathBuf::from(args.next().context("--nsf needs a .nsf path")?)),
            "--seconds" => cli.seconds = Some(args.next().context("--seconds needs a number")?.parse()?),
            "--screenshot" => cli.screenshot = Some(PathBuf::from(args.next().context("--screenshot needs a .ppm path")?)),
            "--frames" => {
                cli.frames = args.next().context("--frames needs a number")?.parse()?;
                cli.frames_set = true;
            }
            "--play" => cli.play = true,
            "--normalize" | "--normalise" => cli.normalize = true,
            "--mixer" => cli.mixer = true,
            "--check" => cli.check = true,
            "--all" => cli.check_all = true,
            "--tutorial" => {
                let ids = tutorial::list_order().into_iter().map(|i| tutorial::tutorials()[i].id).collect::<Vec<_>>().join("|");
                let id = args.next().with_context(|| format!("--tutorial needs an id: {ids}"))?;
                if !tutorial::tutorials().iter().any(|t| t.id == id) {
                    anyhow::bail!("unknown tutorial {id}: {ids}");
                }
                cli.tutorial = Some(id);
            }
            "--tab" => cli.tab = Some(args.next().context("--tab needs a tab: sound|assist|song|setup")?),
            "--picker" => cli.picker = Some(args.next().context("--picker needs a category: song|gm|chips|samples|presets")?),
            "--save" => cli.save = Some(PathBuf::from(args.next().context("--save needs a .score or .mid path")?)),
            "--export-midi" => cli.export_midi = Some(PathBuf::from(args.next().context("--export-midi needs a .mid path")?)),
            "--grid" => cli.grid = true,
            "--pads" => cli.pads = true,
            "--no-mcp" => cli.no_mcp = true,
            // before the Setup tab: also send General MIDI tracks to the
            // port; every track goes there now, so it is a no-op kept for scripts
            "--midi-all" => eprintln!("--midi-all is no longer needed: with --midi-out every track goes to the device"),
            "--scale" => cli.scale = Some(args.next().context("--scale needs a number")?.parse()?),
            "--size" => {
                let v = args.next().context("--size needs WxH, e.g. 1920x1080")?;
                let (w, h) = v.split_once('x').context("--size needs WxH, e.g. 1920x1080")?;
                cli.size = (w.parse()?, h.parse()?);
            }
            "--midi-out" => cli.midi_out = Some(args.next().context("--midi-out needs a port name substring")?),
            "--midi-in" => cli.midi_in = Some(args.next().context("--midi-in needs a port name substring or all")?),
            "--demo" => cli.demo = Some(args.next().context("--demo needs a chip: nes|gameboy|c64|atari|gm")?),
            "-h" | "--help" => {
                println!("retromusiclab [song.score|song.mid] [--demo nes|gameboy|c64|atari|gm] [--play] [--check [--all]] [--save out.score|out.mid] [--export-midi out.mid] [--render out.wav|.flac|.mp3|.ogg [--seconds N] [--normalize] [--bits 16|24] [--quality low|standard|best]] [--stems DIR [--format wav|flac|mp3|ogg] [--normalize] [--bits 16|24] [--quality ...]] [--nsf out.nsf] [--grid] [--pads] [--mixer] [--tutorial first-beat|melody|jam|accompany|arrange|form|sound|mix] [--picker song|gm|chips|samples|presets] [--tab sound|assist|song|setup] [--no-mcp] [--midi-out name (every track to that MIDI device, this run only)] [--midi-in name|all] [--scale N] [--size WxH (UI points)] [--screenshot out.ppm [--frames N]]");
                std::process::exit(0);
            }
            other if !other.starts_with('-') => cli.path = Some(PathBuf::from(other)),
            other => anyhow::bail!("unknown option {other}"),
        }
    }
    Ok(cli)
}

/// Parse the command line and run the app (headless modes included) until quit.
/// Open the SDL audio subsystem and the playback device, and build the engine
/// inside the callback. Dropping the returned subsystem on failure quits it, so
/// a caller can change `SDL_AUDIODRIVER` and try again (the Android failover).
fn open_audio(sdl: &sdl2::Sdl) -> Result<(sdl2::AudioSubsystem, sdl2::audio::AudioDevice<Callback>, EngineHandle)> {
    let audio = sdl.audio().map_err(anyhow::Error::msg)?;
    let desired = AudioSpecDesired { freq: Some(48000), channels: Some(2), samples: Some(256) };
    let mut handle_slot: Option<EngineHandle> = None;
    let driver = audio.current_audio_driver().to_string();
    let device = audio
        .open_playback(None, &desired, |spec| {
            let (engine, handle) = engine::create(spec.freq as u32, spec.samples as u32, None);
            handle_slot = Some(handle);
            eprintln!("audio: {} Hz, {} frames, {} ch via {driver}", spec.freq, spec.samples, spec.channels);
            Callback { engine }
        })
        .map_err(anyhow::Error::msg)?;
    device.resume();
    let handle = handle_slot.context("audio callback not constructed")?;
    Ok((audio, device, handle))
}

pub fn run() -> Result<()> {
    let boot = Instant::now();
    let cli = parse_cli()?;
    if cli.check || cli.save.is_some() || cli.export_midi.is_some() {
        // Headless: validate and/or write a song, no window, no audio.
        let song = match (&cli.demo, &cli.path) {
            (Some(chip), _) => engine::presets::demo_song(chip),
            (None, Some(path)) => match score::load_path(path) {
                Ok(s) => s,
                Err(e) => {
                    println!("{}: {e}\nFAIL: 1 error(s)", path.display());
                    std::process::exit(1);
                }
            },
            (None, None) => anyhow::bail!("--check/--save/--export-midi need a song file or --demo"),
        };
        let mut failed = false;
        if cli.check {
            let base = cli.path.as_deref().filter(|_| cli.demo.is_none()).map(|p| p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new(".")));
            let report = engine::check::check_at(&song, base);
            println!("{}", if cli.check_all { report.to_text_all() } else { report.to_text() });
            failed = report.errors() > 0;
        }
        if let Some(out) = &cli.save {
            // the extension picks the format: .mid / .midi is a MIDI file
            if is_midi_path(out) {
                write_midi(&song, out)?;
            } else {
                std::fs::write(out, score::write_score(&song)).with_context(|| format!("write {}", out.display()))?;
                println!("saved {}", out.display());
            }
        }
        if let Some(out) = &cli.export_midi {
            write_midi(&song, out)?;
        }
        std::process::exit(if failed { 1 } else { 0 });
    }
    if cli.render.is_some() || cli.stems.is_some() {
        let song = match (&cli.demo, &cli.path) {
            (Some(chip), _) => engine::presets::demo_song(chip),
            (None, Some(path)) => score::load_path(path)?,
            (None, None) => anyhow::bail!("--render and --stems need a song file or --demo"),
        };
        let score_path = if cli.demo.is_some() { None } else { cli.path.as_deref() };
        let opts = |format| encode::EncodeOptions { format, bits: cli.bits.unwrap_or(16), quality: cli.quality.unwrap_or_default() };
        let given = match &cli.format {
            Some(f) => Some(encode::AudioFormat::parse(f).map_err(anyhow::Error::msg)?),
            None => None,
        };
        if let Some(out) = &cli.render {
            // the extension picks the format
            let format = encode::AudioFormat::for_path(out).map_err(anyhow::Error::msg)?;
            if given.is_some_and(|g| g != format) && cli.stems.is_none() {
                anyhow::bail!("{} is a {} file but --format says {}", out.display(), format.name(), given.map(|g| g.name()).unwrap_or_default());
            }
            let mut buf = render::render_song(&song, cli.seconds, score_path)?;
            if cli.normalize {
                match render::normalize(&mut buf) {
                    Some(db) => println!("normalised by {}", render::db_text(db)),
                    None => println!("silent: not normalised"),
                }
            }
            let (peak, rms) = render::stats(&buf);
            let o = opts(format);
            let bytes = encode::write_file(out, &buf, render::SAMPLE_RATE, &o, &encode::Tags::from_song(&song), &|_| {})?;
            println!("rendered {:.1} s to {} (peak {:.3}, rms {:.4})", buf.len() as f64 / 2.0 / render::SAMPLE_RATE as f64, out.display(), peak, rms);
            println!("{}, {}", format_text(&o), render::size_text(bytes));
        }
        if let Some(dir) = &cli.stems {
            if cli.seconds.is_some() {
                eprintln!("--seconds does not apply to --stems: every stem is the whole song");
            }
            let format = given.unwrap_or(encode::AudioFormat::Wav);
            let set = render::ExportSettings { enc: opts(format), normalize: cli.normalize };
            let (done, total) = (std::sync::atomic::AtomicU32::new(0), std::sync::atomic::AtomicU32::new(1000));
            let res = render::export_stems(&song, dir, score_path, &set, &done, &total)?;
            for f in &res.files {
                println!("wrote {}", f.display());
            }
            println!("{}", res.summary(&render::ExportTarget::Stems(dir.clone())));
        }
        return Ok(());
    }
    if let Some(out) = &cli.nsf {
        let song = match (&cli.demo, &cli.path) {
            (Some(chip), _) => engine::presets::demo_song(chip),
            (None, Some(path)) => score::load_path(path)?,
            (None, None) => anyhow::bail!("--nsf needs a song file or --demo"),
        };
        let e = engine::nsf::export(&song, if cli.demo.is_some() { None } else { cli.path.as_deref() }).map_err(anyhow::Error::msg)?;
        std::fs::write(out, &e.nsf.bytes).with_context(|| format!("write {}", out.display()))?;
        println!("{}", nsf_summary(out, &e));
        return Ok(());
    }
    let arg_path = cli.path.clone();

    if platform::ANDROID {
        // Back becomes a key (SDLK_AC_BACK) instead of finishing the activity;
        // tablets hold a DAW layout in landscape; the first finger drives egui's
        // pointer and every finger also arrives as a finger event (the piano).
        sdl2::hint::set("SDL_ANDROID_TRAP_BACK_BUTTON", "1");
        sdl2::hint::set("SDL_IOS_ORIENTATIONS", "LandscapeLeft LandscapeRight");
        sdl2::hint::set("SDL_TOUCH_MOUSE_EVENTS", "1");
        sdl2::hint::set("SDL_MOUSE_TOUCH_EVENTS", "0");
        sdl2::hint::set("SDL_RETURN_KEY_HIDES_IME", "1");
    }
    // settings are plain files under XDG_CONFIG_HOME, readable before SDL is up;
    // a first start after the rename copies the old chipsmith folder over
    let migrated = library::migrate_old_config();
    if let Some(m) = &migrated {
        eprintln!("{m}");
    }
    let pre_settings = settings::Settings::load();
    if platform::ANDROID {
        // AAudio is Android's current audio API; OpenSL ES is deprecated since
        // Android 11 and SDL would still pick it first. AAudio needs 8.1 (SDL
        // refuses it below API 27); open_audio falls back when it cannot open.
        sdl2::hint::set("SDL_AUDIODRIVER", if pre_settings.audio_opensles { "openslES" } else { "AAudio" });
    }
    let sdl = sdl2::init().map_err(anyhow::Error::msg)?;
    let video = sdl.video().map_err(anyhow::Error::msg)?;
    let gl_attr = video.gl_attr();
    if platform::ANDROID {
        gl_attr.set_context_profile(GLProfile::GLES);
        gl_attr.set_context_version(3, 0);
    } else {
        gl_attr.set_context_profile(GLProfile::Core);
    }
    gl_attr.set_double_buffer(true);
    let mut builder = video.window("Retro Music Lab", cli.size.0, cli.size.1);
    builder.opengl().allow_highdpi();
    if platform::ANDROID {
        builder.fullscreen(); // immersive: no status / navigation bar
    } else {
        builder.resizable().position_centered();
    }
    let mut window = builder.build().context("create window")?;
    eprintln!("startup: window after {:.0} ms", boot.elapsed().as_secs_f64() * 1000.0);
    let _gl_ctx = window.gl_create_context().map_err(anyhow::Error::msg)?;
    // frame stats measure the UI's own cost: no waiting for the display
    let vsync = if std::env::var_os("RML_FRAME_STATS").is_some() { SwapInterval::Immediate } else { SwapInterval::VSync };
    let _ = window.subsystem().gl_set_swap_interval(vsync);
    // GLSL 150 on the desktop; the adaptive shaders also compile as GLSL ES 1.00
    // inside the GLES 3.0 context Android gives us.
    let shader = || if platform::ANDROID { ShaderVersion::Adaptive } else { ShaderVersion::Default };

    // the SoundFont (150 MB for FluidR3) loads on a thread once the window is
    // up; GM tracks are silent until it arrives (App::poll_soundfont)
    let sf_path = if !pre_settings.soundfont.is_empty() && std::path::Path::new(&pre_settings.soundfont).is_file() {
        Some(PathBuf::from(&pre_settings.soundfont))
    } else {
        sf2::find_soundfont()
    };
    if sf_path.is_none() {
        eprintln!("no SoundFont found (set RML_SF2=/path/to/file.sf2)");
    }
    // `_device` keeps the playback device (and the engine inside its callback) alive
    let (audio, _device, handle) = match open_audio(&sdl) {
        Ok(ok) => ok,
        Err(e) if platform::ANDROID && !pre_settings.audio_opensles => {
            // failover: the deprecated path still exists on every Android
            eprintln!("audio: AAudio failed ({e}); falling back to OpenSL ES");
            sdl2::hint::set("SDL_AUDIODRIVER", "openslES");
            open_audio(&sdl)?
        }
        Err(e) => return Err(e),
    };
    let audio_driver = audio.current_audio_driver().to_string();

    let auto_scale = theme::detect_scale(&window);
    let pre_scale = cli.scale.unwrap_or(if pre_settings.ui_scale > 0.0 { pre_settings.ui_scale } else { auto_scale });
    // `--size` (default 1280x760) is in UI points. Window units are points on
    // Wayland/macOS (drawable > window) but pixels on X11, where the DPI path
    // picked the scale; size the window so the UI gets the points it asked for,
    // capped to the usable display area. Android: the window is the screen.
    if !platform::ANDROID {
        let (ww, wh) = window.size();
        let (dw, _) = window.drawable_size();
        let ratio = if ww > 0 { dw as f32 / ww as f32 } else { 1.0 };
        let mut want = ((cli.size.0 as f32 * pre_scale / ratio).round() as u32, (cli.size.1 as f32 * pre_scale / ratio).round() as u32);
        if let Ok(b) = video.display_usable_bounds(window.display_index().unwrap_or(0)) {
            want.0 = want.0.min(b.width().saturating_sub(24).max(640));
            want.1 = want.1.min(b.height().saturating_sub(72).max(400));
        }
        if want != (ww, wh) {
            let _ = window.set_size(want.0, want.1);
            window.set_position(sdl2::video::WindowPos::Centered, sdl2::video::WindowPos::Centered);
        }
    }
    let (mut painter, mut egui_state) = egui_sdl2_gl::with_sdl2(&window, shader(), DpiScaling::Custom(pre_scale));
    let egui_ctx = egui::Context::default();
    theme::apply(&egui_ctx);
    eprintln!("ui scale {pre_scale} (auto {auto_scale}), drawable {:?}", window.drawable_size());
    let mut event_pump = sdl.event_pump().map_err(anyhow::Error::msg)?;

    let mut app = App::new(handle, "no SoundFont".into());
    if let (Some(base), Some(dir)) = (library::base(), autosave::default_dir()) {
        autosave::migrate_old(&base, &dir);
    }
    app.autosave.dir = autosave::default_dir();
    crash::install(app.recovery.clone());
    let sf_wake = UiWaker::new(&sdl);
    app.wake = Some(std::sync::Arc::new(move || if let Some(w) = &sf_wake { w.wake() }));
    if let Some(p) = sf_path {
        app.load_soundfont(p);
    }
    app.settings = pre_settings;
    app.audio_driver = audio_driver;
    app.ui_scale = pre_scale;
    app.auto_scale = auto_scale;
    app.midi_available = midi::available();
    app.midi_ports = midi::list_ports();
    if platform::ANDROID {
        // logcat: shows the JNI path to RetroMusicLabMidi works before any device is plugged in
        eprintln!("MIDI: {}, {} input(s), {} output(s)", if app.midi_available { "available" } else { "not supported" }, midi::list_input_ports().len(), app.midi_ports.len());
    }
    // MIDI input wakes the idle loop like an MCP call does
    let midi_wake = UiWaker::new(&sdl);
    app.init_midi_in(Box::new(move || if let Some(w) = &midi_wake { w.wake() }), !platform::ANDROID);
    app.apply_settings();
    app.midi_hotplug = true;
    if !platform::ANDROID {
        // plugging and unplugging MIDI devices wakes the idle loop
        let hotplug_wake = UiWaker::new(&sdl);
        app.midi_announce = midi::watch_devices(std::sync::Arc::new(move || if let Some(w) = &hotplug_wake { w.wake() }));
    }
    if let Some(p) = &cli.midi_out {
        app.set_output(engine::Output::Midi, p);
        app.output_from_cli = true;
    }
    if let Some(p) = &cli.midi_in {
        app.open_midi_in(p);
    }
    // A controller already attached at startup, never chosen: open it (see
    // poll_midi_devices for the same rule on hot-plug). Android only, where
    // the inputs are USB devices the user plugged into a tablet on purpose.
    if platform::ANDROID && app.midi_in_choice.is_empty() && !app.midi_in_ports.is_empty() {
        app.open_midi_in("all");
        if app.midi_in.iter().any(|m| !m.is_virtual) {
            app.set_status("MIDI in connected automatically (Setup > Input to change)");
        }
    }
    app.push_song();
    // Work in progress comes back by itself: the newest autosave slot that
    // differs from its file opens, unless the command line names a song.
    let restored = arg_path.is_none() && cli.demo.is_none() && cli.tutorial.is_none() && app.restore_newest();
    let restored_msg = restored.then(|| app.status_line.clone());
    if let Some(p) = arg_path {
        app.open(p);
    }
    if let Some(chip) = &cli.demo {
        app.load_song(engine::presets::demo_song(chip), None, format!("Demo song for {}", chips::presets::chip_display_name(chip)));
    }
    if cli.play {
        app.handle.send(Command::Play);
    }
    if app.sf_loading.is_some() {
        app.set_status("Loading SoundFont…");
    }
    if let Some(m) = migrated {
        app.set_status(m);
    }
    if let Some(m) = restored_msg {
        // after "Loading SoundFont…", which would hide it
        app.set_status(m);
    }
    if cli.grid {
        app.view = View::Grid;
    }
    if cli.pads {
        app.uist.dock_show(dock::Tab::Pads);
    }
    if cli.mixer {
        app.uist.dock_show(dock::Tab::Mixer);
    }
    // screenshots of a whole arrangement: the roll's zoom (points per beat)
    if let Some(z) = std::env::var("RML_ROLL_ZOOM").ok().and_then(|v| v.parse::<f32>().ok()) {
        app.roll.px_per_beat = z.clamp(2.0, 400.0);
    }
    if let Some(id) = &cli.tutorial {
        app.start_tutorial_by_id(id);
        // RML_TUTORIAL_STEP=<n>: open at step n (from 1), running the earlier steps' preparations
        if let Some(n) = std::env::var("RML_TUTORIAL_STEP").ok().and_then(|v| v.trim().parse::<usize>().ok()) {
            app.tutorial_jump(n.saturating_sub(1));
        }
    }
    if let Some(t) = &cli.tab {
        app.uist.tab = match t.as_str() {
            "sound" => Some(ui::RightTab::Sound),
            "assist" => Some(ui::RightTab::Assist),
            "song" => Some(ui::RightTab::Song),
            "setup" => Some(ui::RightTab::Setup),
            other => anyhow::bail!("unknown tab {other}: sound|assist|song|setup"),
        };
    }
    if let Some(cat) = &cli.picker {
        app.open_picker(app.selected.unwrap_or(0));
        if let (Some(st), Some(c)) = (app.picker.as_mut(), sound_picker::Category::from_id(cat)) {
            st.cat = c;
        }
    }
    if !cli.no_mcp {
        // Calls are answered on the UI thread, which may be idling in
        // wait_event_timeout: a forwarding thread pushes an SDL event per call
        // so the agent never waits for the idle timeout.
        let (tx, rx) = std::sync::mpsc::channel::<mcp::Call>();
        let (tx_ui, rx_ui) = std::sync::mpsc::channel::<mcp::Call>();
        let wake = UiWaker::new(&sdl);
        std::thread::Builder::new()
            .name("retromusiclab-mcp-wake".into())
            .spawn(move || {
                while let Ok(c) = rx.recv() {
                    if tx_ui.send(c).is_err() {
                        break;
                    }
                    if let Some(w) = &wake {
                        w.wake();
                    }
                }
            })
            .ok();
        match mcp::start(tx) {
            Ok(info) => {
                eprintln!("MCP server at {}", info.url);
                app.mcp_rx = Some(rx_ui);
                app.uist.mcp_url = info.url.clone();
            }
            Err(e) => eprintln!("MCP server not started: {e}"),
        }
    }
    let mut frame_no: u32 = 0;
    // RML_FPS_LOG=1 prints frames per second every 5 s (idle pacing
    // check); always on under Android, where it goes to logcat.
    let fps_log = platform::ANDROID || std::env::var_os("RML_FPS_LOG").is_some();
    let mut fps_t = Instant::now();
    let mut fps_n = 0u32;
    let mut text_active = false;
    // RML_FRAME_STATS=1 prints the UI's CPU time per frame every second:
    // building the shapes (of which the piano roll), tessellating, painting
    let mut stats = std::env::var_os("RML_FRAME_STATS").map(|_| FrameStats::default());
    // An event picked up while idling (see the end of the loop) is handled first.
    let mut pending: Vec<Event> = Vec::new();

    let start = Instant::now();
    'running: loop {
        let wants_text = egui_ctx.wants_keyboard_input();
        if platform::ANDROID && wants_text != text_active {
            // the soft keyboard follows egui's text fields
            let ti = video.text_input();
            if wants_text {
                ti.start();
            } else {
                ti.stop();
            }
            text_active = wants_text;
        }
        if app.rescale {
            app.rescale = false;
            let (p, st) = egui_sdl2_gl::with_sdl2(&window, shader(), DpiScaling::Custom(app.ui_scale));
            painter = p;
            egui_state = st;
        }
        // SDL reports pointer positions in window units; egui wants physical pixels / ppp.
        let (ww, _) = window.size();
        let drawable = window.drawable_size();
        let pointer_mul = if ww > 0 { drawable.0 as f32 / ww as f32 } else { 1.0 };
        let ppp = painter.pixels_per_point;
        let events: Vec<Event> = pending.drain(..).chain(event_pump.poll_iter()).collect();
        for event in events {
            let event = if (pointer_mul - 1.0).abs() > 0.01 { scale_pointer(event, pointer_mul) } else { event };
            match &event {
                Event::Quit { .. } => break 'running,
                _ if app.quit => break 'running,
                Event::KeyDown { keycode: Some(Keycode::AcBack), .. } => {
                    // Android back: all notes off and close what is open; never quits
                    app.handle.send(Command::Panic);
                    app.picker_cancel();
                    app.uist.show_help = false;
                    app.uist.about = false;
                    app.browser = None;
                    // egui closes menus and popups on Escape
                    for pressed in [true, false] {
                        egui_state.input.events.push(egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::default() });
                    }
                    continue;
                }
                Event::KeyDown { scancode: Some(sc), keycode, keymod, repeat, .. } if !wants_text => {
                    app.key_down(*sc, *keycode, *keymod, *repeat);
                }
                Event::KeyUp { scancode: Some(sc), .. } => app.key_up(*sc),
                Event::AppWillEnterBackground { .. } | Event::AppTerminating { .. } => {
                    // the process may be killed while in the background: keep the work
                    app.release_all();
                    app.handle.send(Command::Panic);
                    app.autosave_now();
                    app.save_settings();
                    eprintln!("background: autosave and settings written");
                }
                Event::Window { win_event: WindowEvent::FocusLost, .. } => app.release_all(),
                Event::DropFile { filename, .. } => app.dropped_file(std::path::PathBuf::from(filename)),
                _ => {}
            }
            if finger_event(&mut app, &mut egui_state, &event, drawable, ppp) {
                continue;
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
        let t0 = Instant::now();
        // free what the audio thread handed back (old songs) on this thread
        app.handle.reclaim();
        egui_ctx.begin_pass(egui_state.input.take());
        app.ui(&egui_ctx);
        let FullOutput { platform_output, textures_delta, shapes, pixels_per_point, viewport_output, .. } = egui_ctx.end_pass();
        egui_state.process_output(&window, &platform_output);
        // links (the tutorials' manual link): the backend does not open them
        for cmd in &platform_output.commands {
            if let egui::OutputCommand::OpenUrl(u) = cmd {
                if let Err(e) = sdl2::url::open_url(&u.url) {
                    app.set_status(format!("Could not open {}: {e}", u.url));
                }
            }
        }
        let t1 = Instant::now();
        let jobs = egui_ctx.tessellate(shapes, pixels_per_point);
        let t2 = Instant::now();
        let meshes = jobs.len();
        painter.paint_jobs(None, textures_delta, jobs);
        if let Some(s) = stats.as_mut() {
            s.add(t1 - t0, app.roll_time, t2 - t1, t2.elapsed(), meshes);
        }
        frame_no += 1;
        if frame_no == 1 {
            eprintln!("startup: first frame after {:.0} ms", boot.elapsed().as_secs_f64() * 1000.0);
        }
        if app.quit {
            break 'running;
        }
        if cli.screenshot.is_none() && cli.frames_set && frame_no >= cli.frames {
            // --frames without --screenshot: run that many frames and quit (timing runs)
            break 'running;
        }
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
        if fps_log {
            fps_n += 1;
            if fps_t.elapsed().as_secs() >= 5 {
                eprintln!("fps {:.1}", fps_n as f32 / fps_t.elapsed().as_secs_f32());
                fps_t = Instant::now();
                fps_n = 0;
            }
        }

        // Idle pacing: while nothing moves (transport stopped, no key held, no
        // sound, no egui animation) wait for an event instead of redrawing.
        // Up to 100 ms while sound still tails off so the meter and scope
        // follow it, then 500 ms: input, MCP calls and lifecycle changes all
        // arrive as events and end the wait at once.
        let repaint = viewport_output.values().map(|v| v.repaint_delay).min().unwrap_or(std::time::Duration::ZERO);
        let st = &app.handle.status;
        let sounding = st.active_keys[0].load(Ordering::Relaxed) != 0 || st.active_keys[1].load(Ordering::Relaxed) != 0;
        let busy = st.is_playing() || app.recording || !app.held.is_empty() || sounding || repaint.is_zero() || app.rescale || cli.screenshot.is_some();
        if !busy {
            let tail = st.peak.load(Ordering::Relaxed) > 0;
            let cap = if tail { 100 } else { 500 };
            let ms = repaint.as_millis().clamp(1, cap) as u32;
            if let Some(ev) = event_pump.wait_event_timeout(ms) {
                pending.push(ev);
            }
        }
    }
    if let Some(s) = stats.as_mut() {
        s.total();
    }
    // every way out of the loop (window closed, File > Quit, --frames) ends here
    app.autosave_now();
    app.save_settings();
    app.close_midi_port();
    app.midi_in.clear();
    Ok(())
}

/// UI frame timings for `RML_FRAME_STATS=1`: a line per second of
/// averages per frame, and one for the whole run at exit.
#[derive(Default)]
struct FrameStats {
    since: Option<Instant>,
    /// (frames, ui, roll, tessellate, paint, meshes) in the current second and in total.
    sec: (u32, f64, f64, f64, f64, f64),
    all: (u32, f64, f64, f64, f64, f64),
}

impl FrameStats {
    fn add(&mut self, ui: std::time::Duration, roll: std::time::Duration, tess: std::time::Duration, paint: std::time::Duration, meshes: usize) {
        let since = *self.since.get_or_insert_with(Instant::now);
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
        for acc in [&mut self.sec, &mut self.all] {
            acc.0 += 1;
            acc.1 += ms(ui);
            acc.2 += ms(roll);
            acc.3 += ms(tess);
            acc.4 += ms(paint);
            acc.5 += meshes as f64;
        }
        if since.elapsed().as_secs_f64() >= 1.0 {
            Self::print("frame", self.sec);
            self.sec = Default::default();
            self.since = Some(Instant::now());
        }
    }

    fn total(&self) {
        Self::print("total", self.all);
    }

    fn print(what: &str, (n, ui, roll, tess, paint, meshes): (u32, f64, f64, f64, f64, f64)) {
        let n = n.max(1) as f64;
        eprintln!("{what} stats: {:.0} frames, ui {:.3} ms (roll {:.3}), tessellate {:.3} ms, paint {:.3} ms ({:.0} meshes), cpu {:.3} ms per frame", n, ui / n, roll / n, tess / n, paint / n, meshes / n, (ui + tess + paint) / n);
    }
}

/// Wakes the UI thread from `wait_event_timeout` by pushing an SDL user
/// event; usable from any thread (MCP calls, MIDI input).
struct UiWaker {
    sender: sdl2::event::EventSender,
    ty: u32,
}

impl UiWaker {
    fn new(sdl: &sdl2::Sdl) -> Option<UiWaker> {
        // register_event is unsafe only because the type id must come from SDL
        sdl.event().ok().and_then(|ev| unsafe { ev.register_event() }.ok().map(|ty| UiWaker { sender: ev.event_sender(), ty }))
    }

    fn wake(&self) {
        let _ = self.sender.push_event(Event::User { timestamp: 0, window_id: 0, type_: self.ty, code: 0, data1: std::ptr::null_mut(), data2: std::ptr::null_mut() });
    }
}

/// A finger has to travel this far sideways (points) before two of them count
/// as a pan rather than a chord.
const SWIPE_START: f32 = 16.0;

/// Finger events: fed to egui as touches (pinch zoom, long press) and matched
/// against the on-screen piano so several fingers can play at once. On the
/// piano, a tap on an octave button or a two-finger sideways drag scrolls the
/// keys instead of playing. Returns true when the event was a finger event.
fn finger_event(app: &mut App, state: &mut egui_sdl2_gl::EguiStateHandler, ev: &Event, drawable: (u32, u32), ppp: f32) -> bool {
    use egui::TouchPhase;
    let (phase, touch_id, finger_id, x, y, pressure) = match *ev {
        Event::FingerDown { touch_id, finger_id, x, y, pressure, .. } => (TouchPhase::Start, touch_id, finger_id, x, y, pressure),
        Event::FingerMotion { touch_id, finger_id, x, y, pressure, .. } => (TouchPhase::Move, touch_id, finger_id, x, y, pressure),
        Event::FingerUp { touch_id, finger_id, x, y, pressure, .. } => (TouchPhase::End, touch_id, finger_id, x, y, pressure),
        _ => return false,
    };
    app.last_touch = Some(Instant::now());
    let pos = egui::pos2(x * drawable.0 as f32 / ppp, y * drawable.1 as f32 / ppp);
    state.input.events.push(egui::Event::Touch { device_id: egui::TouchDeviceId(touch_id as u64), id: egui::TouchId(finger_id as u64), phase, pos, force: Some(pressure) });
    if phase == TouchPhase::End {
        // SDL has already reported the lift as a mouse release. Without this the
        // pointer stays where the finger left, so the next tap elsewhere reads as
        // a drag from there, which a scroll area applies as a jump (eframe does
        // the same for touch screens).
        state.input.events.push(egui::Event::PointerGone);
    }
    app.finger(phase, finger_id, pos);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drive the engine by hand (no audio device) and check the recording path:
    /// count-in, quantized note capture, commit on loop wrap, snap at Stop, chords.
    /// Two fingers sliding sideways on the on-screen piano pan the keys under
    /// them and stop sounding; a still two-finger chord, and the octave
    /// buttons, work.
    #[test]
    fn two_finger_drag_pans_the_keys_instead_of_playing() {
        use egui::{pos2, Rect, TouchPhase::*};
        let (_eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.load_song(engine::presets::new_song("nes"), None, String::new());
        app.selected = Some(0);
        // as if the big strip had been drawn: 15 keys of 60 pt from x=48, scrolled to C3
        let r = |x0: f32, x1: f32| Rect::from_min_max(pos2(x0, 700.0), pos2(x1, 800.0));
        app.strip.rect = r(0.0, 1000.0);
        app.strip.nav = [r(0.0, 48.0), r(952.0, 1000.0)];
        app.strip.visible = 15.0;
        app.strip.key_w = 60.0;
        app.strip.set_scroll(keyboard_strip::white_index(48) as f32);
        let c3 = app.strip.scroll.unwrap();
        app.key_hits = vec![(60, r(100.0, 160.0)), (64, r(220.0, 280.0))];

        app.finger(Start, 1, pos2(120.0, 750.0));
        app.finger(Start, 2, pos2(240.0, 750.0));
        assert_eq!(app.held.len(), 2, "two fingers play two notes");
        // both slide right past the threshold: a pan, the notes stop
        app.finger(Move, 1, pos2(140.0, 750.0));
        app.finger(Move, 2, pos2(260.0, 750.0));
        assert!(app.strip.swipe.is_some());
        assert!(app.held.is_empty());
        // 150 pt further right = 2.5 keys: the keys follow (lower notes come in from the left)
        app.finger(Move, 1, pos2(290.0, 750.0));
        app.finger(Move, 2, pos2(410.0, 750.0));
        assert!((app.strip.scroll.unwrap() - (c3 - 2.5)).abs() < 1e-3, "scroll {:?}", app.strip.scroll);
        // a third finger landing mid-pan does not play
        app.finger(Start, 3, pos2(120.0, 750.0));
        assert!(app.held.is_empty());
        // lifting settles on a whole key
        app.finger(End, 1, pos2(290.0, 750.0));
        app.finger(End, 2, pos2(410.0, 750.0));
        app.finger(End, 3, pos2(120.0, 750.0));
        assert!(app.strip.swipe.is_none());
        assert!(app.held.is_empty());
        assert_eq!(app.strip.scroll.unwrap(), c3 - 2.0);

        // octave buttons move seven white keys
        app.finger(Start, 4, pos2(970.0, 750.0));
        app.finger(End, 4, pos2(970.0, 750.0));
        assert_eq!(app.strip.scroll.unwrap(), c3 + 5.0);
        assert!(app.held.is_empty());
        app.finger(Start, 5, pos2(20.0, 750.0));
        app.finger(Move, 5, pos2(120.0, 750.0)); // sliding off the button onto a key plays nothing
        app.finger(End, 5, pos2(120.0, 750.0));
        assert_eq!(app.strip.scroll.unwrap(), c3 - 2.0);
        assert!(app.held.is_empty());
        // the keyboard ends at G9 / C-1
        app.strip.pan(1000.0);
        assert_eq!(app.strip.scroll.unwrap(), keyboard_strip::WHITES - 15.0);
        app.strip.pan(-1000.0);
        assert_eq!(app.strip.scroll.unwrap(), 0.0);
        assert_eq!(keyboard_strip::white_pitch(keyboard_strip::WHITES as i32 - 1), 127);
        assert_eq!(keyboard_strip::white_index(127), keyboard_strip::WHITES as i32 - 1);

        // a chord with a little finger wobble is not a pan
        app.finger(Start, 6, pos2(120.0, 750.0));
        app.finger(Start, 7, pos2(240.0, 750.0));
        app.finger(Move, 6, pos2(126.0, 750.0));
        app.finger(Move, 7, pos2(234.0, 750.0));
        assert!(app.strip.swipe.is_none());
        assert_eq!(app.held.len(), 2);
        app.finger(End, 6, pos2(126.0, 750.0));
        app.finger(End, 7, pos2(234.0, 750.0));
        assert!(app.held.is_empty());
    }

    /// An unplugged output keeps its name as the wanted port (saved in the
    /// settings, shown as not found); the speakers forget nothing but close
    /// it. A state event for a device that is not open only touches the
    /// status line. (Tests never open a port: here every port is missing.)
    #[test]
    fn unplugged_midi_out_stays_chosen() {
        let (_eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.midi_device_state(false, "DOREMiDi MIDI-USB", false);
        assert!(app.midi_out_wanted.is_none());
        assert_eq!(app.status_line, "MIDI out closed: DOREMiDi MIDI-USB");
        app.set_output(engine::Output::Midi, "DOREMiDi MIDI-USB");
        assert_eq!(app.midi_out_wanted.as_deref(), Some("DOREMiDi MIDI-USB"));
        assert_eq!(app.status_line, "Sound output: DOREMiDi MIDI-USB (not found), playing here");
        assert_eq!(app.output_device().as_deref(), Some("DOREMiDi MIDI-USB"));
        app.snapshot_settings();
        assert_eq!((app.settings.output, app.settings.midi_port.as_str()), (engine::Output::Midi, "DOREMiDi MIDI-USB"));
        app.set_output(engine::Output::Local, "");
        assert_eq!(app.status_line, "Sound output: speakers");
        assert!(app.midi_out_wanted.is_none() && app.output_device().is_none());
        app.snapshot_settings();
        assert_eq!((app.settings.output, app.settings.midi_port.as_str()), (engine::Output::Local, "DOREMiDi MIDI-USB"), "the port is remembered");
        // desktop: no hot-plug events and no rescans in tests, polling is a no-op
        app.poll_midi_devices();
        assert_eq!(app.status_line, "Sound output: speakers");
        // --midi-out is for the run: the saved choice stays
        app.set_output(engine::Output::Midi, "Other synth");
        app.output_from_cli = true;
        app.snapshot_settings();
        assert_eq!((app.settings.output, app.settings.midi_port.as_str()), (engine::Output::Local, "DOREMiDi MIDI-USB"));
    }

    /// With a MIDI device as the output, a key played on the on-screen
    /// piano or the computer keyboard goes to the selected track's channel,
    /// a chip track included. The device is the ring its port would drain.
    #[test]
    fn live_keys_go_to_the_selected_tracks_channel_on_the_device() {
        let (mut eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.load_song(engine::presets::demo_song("nes"), None, String::new());
        let (tx, mut rx) = rtrb::RingBuffer::new(4096);
        app.handle.send(Command::SetMidiOut(Some(tx)));
        app.handle.send(Command::SetOutput(engine::Output::Midi));
        let mut buf = vec![0f32; 512];
        eng.render(&mut buf);
        while rx.pop().is_ok() {}
        app.selected = Some(1);
        app.press(HeldKey::Key(Scancode::Z), vec![48]);
        app.release(HeldKey::Key(Scancode::Z));
        eng.render(&mut buf);
        let mut got = Vec::new();
        while let Ok(m) = rx.pop() {
            got.push(m.msg);
        }
        assert_eq!(got, vec![[0x91, 48, 100], [0x81, 48, 0]], "the bass track's channel 2");
    }

    /// A note-on pushed into the MIDI input ring plays when the frame polls it.
    #[test]
    fn midi_ring_delivers_notes_to_press() {
        let (_eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.load_song(engine::presets::new_song("nes"), None, String::new());
        app.init_midi_in(Box::new(|| {}), false);
        let sink = app.midi_in_sink.clone().unwrap();
        sink.push(&[0x90, 60, 100]);
        app.poll_midi_in();
        assert_eq!(app.held.get(&HeldKey::Midi(60)), Some(&vec![60]));
        assert!(app.midi_in_activity.is_some());
        sink.push(&[0x80, 60, 0]);
        sink.push(&[0xF0, 1, 2]); // SysEx is dropped
        app.poll_midi_in();
        assert!(app.held.is_empty());
    }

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
        app.looping = true;
        app.apply_loop();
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
        let raw = app.take[0].1.clone();
        assert_eq!(raw.pitch, 48);
        assert!(raw.start > 0, "kept as played while recording: {raw:?}");

        // loop wraps (4 bars at 120 = 8 s): the pass is committed into track 0, unsnapped
        run(&mut eng, 48000 * 9);
        app.poll_recording();
        assert!(app.take.is_empty());
        assert_eq!(app.doc.song().tracks[0].notes, vec![raw.clone()]);
        assert!(app.doc.undo_labels().next().unwrap().starts_with("record pass"));

        // Snap key + chord mode in A minor: the pressed C# still sounds (never
        // D); chord mode adds the key's third and fifth of D above it
        app.snap_key = true;
        assert_eq!(app.pitches_for(Scancode::S), vec![49], "S = C#3 sounds as C#3");
        app.chord_mode = true;
        assert_eq!(app.pitches_for(Scancode::S), vec![49, 53, 57]);
        app.chord_mode = false;
        app.snap_key = false;
        // Stop: the late key moves back to the downbeat, one beat long, as its own step
        app.toggle_record();
        assert!(!app.recording);
        let n = &app.doc.song().tracks[0].notes[0];
        assert_eq!(n.start, 0, "late key should snap back to the downbeat");
        assert_eq!(n.dur, PPQ as Tick, "one beat, quantized to the 16th grid");
        assert_eq!(app.doc.undo_labels().next(), Some("snap 1 notes"));
        assert!(app.status_line.contains("1 moved to 1/16"), "{}", app.status_line);
        app.undo_steps(1);
        assert_eq!(app.doc.song().tracks[0].notes, vec![raw], "one undo gives back the raw take");
    }

    /// Fresh song, no loop: recording runs past the (empty) end and commits on stop.
    #[test]
    fn records_linearly_without_a_loop() {
        let (mut eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.load_song(engine::presets::new_song("gameboy"), None, String::new());
        assert_eq!(app.selected, Some(0), "first track is selected after loading");
        let mut buf = vec![0f32; 512];
        let mut run = |eng: &mut engine::AudioEngine, frames: usize| {
            for _ in 0..frames / 256 {
                eng.render(&mut buf);
            }
        };
        app.toggle_record();
        assert!(app.recording && !app.looping);
        run(&mut eng, 48000 * 2); // count-in
        assert_eq!(app.handle.status.countin.load(Ordering::Relaxed), 0);
        run(&mut eng, 48000 * 12); // 6 bars at 120 bpm, far past the empty song's end
        assert!(app.handle.status.is_playing(), "free run keeps the transport going");
        app.poll_recording();
        assert!(app.recording);
        app.note_down(Scancode::Q);
        run(&mut eng, 24000);
        app.note_up(Scancode::Q);
        assert_eq!(app.take.len(), 1);
        assert!(app.take[0].1.start >= 5 * 4 * PPQ as Tick, "note lands where it was played, bar 6+");
        app.toggle_record();
        assert!(!app.recording);
        let notes = &app.doc.song().tracks[0].notes;
        assert_eq!(notes.len(), 1);
        let q = PPQ as Tick / 4;
        assert!(notes[0].start.is_multiple_of(q) && notes[0].dur.is_multiple_of(q), "on the grid after Stop: {:?}", notes[0]);
        assert!(app.status_line.starts_with("Recorded 1 notes"));
        // a second start and stop with nothing played says so
        app.handle.send(Command::Stop);
        run(&mut eng, 512);
        app.toggle_record();
        app.toggle_record();
        assert!(app.status_line.starts_with("Nothing recorded"));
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
    fn step_record_writes_at_playhead() {
        let (_eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.load_song(engine::presets::new_song("gm"), None, String::new());
        app.selected = Some(0);
        app.step_record = true;
        app.note_down(Scancode::Q);
        app.note_up(Scancode::Q);
        app.note_down(Scancode::W);
        app.note_up(Scancode::W);
        let t = &app.doc.song().tracks[0];
        assert_eq!(t.notes.len(), 2);
        assert_eq!(t.notes[0].start, 0);
        assert_eq!(t.notes[0].pitch, 60);
        // the second note lands one grid step later only once the engine has processed the seek;
        // without an audio thread the playhead stays at 0, so both share the start but differ in pitch
        assert_eq!(t.notes[1].pitch, 62);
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
