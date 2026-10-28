//! Chipsmith: retro music maker. M0 = load a .score/.mid, play it through a
//! SoundFont, see it in a piano roll, jam on the PC keyboard.

mod keys;
mod panel;
mod render;
mod roll;

use anyhow::{Context, Result};
use egui_sdl2_gl::egui::FullOutput;
use egui_sdl2_gl::sdl2::audio::{AudioCallback, AudioSpecDesired};
use egui_sdl2_gl::sdl2::event::Event;
use egui_sdl2_gl::sdl2::keyboard::{Keycode, Mod, Scancode};
use egui_sdl2_gl::sdl2::video::{GLProfile, SwapInterval};
use egui_sdl2_gl::{egui, gl, sdl2, DpiScaling, ShaderVersion};
use engine::{Command, Document, EngineHandle};
use keys::KeyMap;
use panel::PanelState;
use roll::{RollAction, RollView};
use score::Song;
use std::collections::HashSet;
use std::path::PathBuf;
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

struct App {
    doc: Document,
    handle: EngineHandle,
    roll: RollView,
    panel: PanelState,
    selected: Option<usize>,
    keymap: KeyMap,
    held: HashSet<Scancode>,
    looping: bool,
    status_line: String,
    sf2_name: String,
    path_field: String,
    last_sent_revision: u64,
}

impl App {
    fn push_song(&mut self) {
        self.handle.send(Command::SetSong(self.doc.playable()));
        self.last_sent_revision = self.doc.revision;
        if self.selected.map(|s| s >= self.doc.song().tracks.len()).unwrap_or(true) {
            self.selected = (!self.doc.song().tracks.is_empty()).then_some(0);
        }
        self.apply_loop();
    }

    fn apply_loop(&mut self) {
        let song = self.doc.song();
        let range = if self.looping {
            let end = song.tick_of_bar(song.length_bars() + 1);
            Some((0, end.max(song.ticks_per_bar())))
        } else {
            None
        };
        self.handle.send(Command::SetLoop(range));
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
        self.handle.send(Command::Stop);
        self.handle.send(Command::Seek(0));
        self.push_song();
    }

    fn save(&mut self) {
        if self.doc.path.as_ref().map(|p| p.extension().map(|e| e != "score").unwrap_or(true)).unwrap_or(true) {
            // imported MIDI or untitled: save next to it as .score
            let p = self.doc.path.clone().unwrap_or_else(|| PathBuf::from("untitled.score")).with_extension("score");
            self.doc.path = Some(p);
        }
        match self.doc.save() {
            Ok(p) => self.status_line = format!("Saved {}", p.display()),
            Err(e) => self.status_line = format!("Save failed: {e}"),
        }
    }

    fn toggle_play(&mut self) {
        if self.handle.status.is_playing() {
            self.handle.send(Command::Stop);
        } else {
            self.handle.send(Command::Play);
        }
    }

    fn key_down(&mut self, sc: Scancode, keycode: Option<Keycode>, m: Mod, repeat: bool) {
        let ctrl = m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
        if repeat {
            return;
        }
        match keycode {
            Some(Keycode::Space) => return self.toggle_play(),
            Some(Keycode::Home) => return self.handle.send(Command::Seek(0)),
            Some(Keycode::Escape) => return self.handle.send(Command::Panic),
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
            _ => {}
        }
        if ctrl {
            return;
        }
        if let Some(note) = self.keymap.note(sc) {
            if self.held.insert(sc) {
                let track = self.selected.unwrap_or(0) as u16;
                self.handle.send(Command::NoteOn { track, key: note, vel: self.keymap.velocity });
            }
        }
    }

    fn key_up(&mut self, sc: Scancode) {
        if self.held.remove(&sc) {
            if let Some(note) = self.keymap.note(sc) {
                let track = self.selected.unwrap_or(0) as u16;
                self.handle.send(Command::NoteOff { track, key: note });
            }
        }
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
                            ui.close_menu();
                        }
                    }
                });
                ui.menu_button("Demo", |ui| {
                    for chip in ["gm", "nes", "gameboy", "c64", "atari"] {
                        if ui.button(chips::presets::chip_display_name(chip)).clicked() {
                            new_song = Some((chip.to_string(), true));
                            ui.close_menu();
                        }
                    }
                });
                if let Some((chip, demo)) = new_song {
                    let song = if demo { engine::presets::demo_song(&chip) } else { engine::presets::new_song(&chip) };
                    let msg = format!("{} song for {}", if demo { "Demo" } else { "New" }, chips::presets::chip_display_name(&chip));
                    self.load_song(song, None, msg);
                }
                ui.separator();
                if ui.button(if playing { "■ Stop" } else { "▶ Play" }).clicked() {
                    self.toggle_play();
                }
                if ui.button("⏮").on_hover_text("Home: to start").clicked() {
                    self.handle.send(Command::Seek(0));
                }
                let mut lp = self.looping;
                if ui.toggle_value(&mut lp, "Loop").on_hover_text("Ctrl+L").changed() {
                    self.looping = lp;
                    self.apply_loop();
                }
                ui.separator();
                let (bar, beat) = self.doc.song().bar_beat(pos);
                ui.monospace(format!("{bar:03}:{beat:05.2}"));
                ui.label(format!("{:.0} bpm", self.doc.song().bpm_at(pos)));
                ui.separator();
                ui.label("File:");
                let r = ui.add(egui::TextEdit::singleline(&mut self.path_field).desired_width(360.0));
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

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(&self.status_line);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let st = &self.handle.status;
                    ui.label(format!(
                        "{}  {} Hz / {} frames  load {}%  keys oct {:+}",
                        self.sf2_name,
                        st.sample_rate.load(std::sync::atomic::Ordering::Relaxed),
                        st.buffer_frames.load(std::sync::atomic::Ordering::Relaxed),
                        st.load_pct.load(std::sync::atomic::Ordering::Relaxed),
                        self.keymap.octave
                    ));
                });
            });
        });

        egui::SidePanel::left("tracks").default_width(260.0).show(ctx, |ui| {
            ui.heading(if self.doc.song().title.is_empty() { "Tracks" } else { self.doc.song().title.as_str() });
            ui.label(format!("preset: {}   key: {}", self.doc.song().preset, self.doc.song().key.as_deref().unwrap_or("?")));
            ui.separator();
            let mut mute_change: Option<(usize, bool)> = None;
            let mut select: Option<usize> = None;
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
                        let label = format!("{i:2} {}  ·  {inst}  ·  {} notes", tr.name, tr.notes.len());
                        if ui.selectable_label(self.selected == Some(i), label).clicked() {
                            select = Some(i);
                        }
                    });
                }
            });
            if let Some(i) = select {
                self.selected = Some(i);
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
                // keep the audio snapshot in sync without re-sending notes
                self.last_sent_revision = self.doc.revision;
            }
        });

        egui::SidePanel::right("instruments").default_width(300.0).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                panel::instrument_panel(ui, &mut self.panel, &mut self.doc, self.selected, &self.handle.status);
            });
        });

        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
            match self.roll.show(ui, self.doc.song(), self.selected, pos, playing) {
                RollAction::Seek(t) => self.handle.send(Command::Seek(t)),
                RollAction::None => {}
            }
        });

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
}

fn parse_cli() -> Result<Cli> {
    let mut cli = Cli { path: None, render: None, seconds: None, screenshot: None, frames: 30, play: false, demo: None };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--render" => cli.render = Some(PathBuf::from(args.next().context("--render needs a .wav path")?)),
            "--seconds" => cli.seconds = Some(args.next().context("--seconds needs a number")?.parse()?),
            "--screenshot" => cli.screenshot = Some(PathBuf::from(args.next().context("--screenshot needs a .ppm path")?)),
            "--frames" => cli.frames = args.next().context("--frames needs a number")?.parse()?,
            "--play" => cli.play = true,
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
    let window = video
        .window("Chipsmith", 1280, 760)
        .opengl()
        .resizable()
        .build()
        .context("create window")?;
    let _gl_ctx = window.gl_create_context().map_err(anyhow::Error::msg)?;
    let _ = window.subsystem().gl_set_swap_interval(SwapInterval::VSync);

    // Audio: build the engine inside the callback factory so it knows the real spec.
    let sf_path = sf2::find_soundfont();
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
            let gm = sf.as_ref().and_then(|sf| {
                sf2::GmSynth::new(sf, sf_path.as_deref().unwrap(), spec.freq as u32)
                    .map_err(|e| eprintln!("synth: {e}"))
                    .ok()
            });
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

    let mut app = App {
        doc: Document::new(Song::default(), None),
        handle,
        roll: RollView::default(),
        panel: PanelState::default(),
        selected: None,
        keymap: KeyMap::default(),
        held: HashSet::new(),
        looping: false,
        status_line: "Open a .score or .mid file. Space plays, Z–M / Q–P keys play notes.".into(),
        sf2_name: sf_path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "no SoundFont".into()),
        path_field: String::new(),
        last_sent_revision: u64::MAX,
    };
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
        // VSync paces us; if it is unavailable, don't spin.
        if !app.handle.status.is_playing() {
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
    }
    Ok(())
}
