//! Instrument editor: real controls per instrument kind (chip voice/wave,
//! envelope with graph, vibrato, arpeggio, chip extras, SoundFont program,
//! MIDI out), audition, and save-as-preset.

use crate::theme::{self, ACCENT, ACCENT_2, TEXT_DIM};
use crate::App;
use chips::instrument::{Envelope, Vibrato};
use egui::{Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};
use engine::Command;
use score::Instrument;

pub struct EditorState {
    pub preset_name: String,
    pub show_advanced: bool,
    pub new_key: String,
    pub new_val: String,
    pub audition_key: u8,
    pub audition_until: Option<std::time::Instant>,
    pub audition_track: u16,
    pub presets: Vec<(String, Vec<(String, String)>)>,
    pub presets_loaded: bool,
}

impl Default for EditorState {
    fn default() -> Self {
        EditorState { preset_name: String::new(), show_advanced: false, new_key: String::new(), new_val: String::new(), audition_key: 60, audition_until: None, audition_track: 0, presets: Vec::new(), presets_loaded: false }
    }
}

fn get<'a>(inst: &'a Instrument, k: &str) -> Option<&'a str> {
    inst.get(k)
}

impl App {
    /// Set (or remove with None) one param of an instrument as a coalesced undo step.
    pub fn set_inst_param(&mut self, id: u32, key: &str, value: Option<String>) {
        let key = key.to_string();
        self.doc.edit_coalesced("edit instrument", |s| {
            if let Some(i) = s.instruments.iter_mut().find(|i| i.id == id) {
                match value {
                    Some(v) => score::set_attr(&mut i.params, &key, v),
                    None => i.params.retain(|(k, _)| *k != key),
                }
            }
        });
    }

    pub fn audition(&mut self, track: u16, key: u8) {
        self.stop_audition();
        self.handle.send(Command::NoteOn { track, key, vel: 100 });
        self.editor.audition_key = key;
        self.editor.audition_track = track;
        self.editor.audition_until = Some(std::time::Instant::now() + std::time::Duration::from_millis(600));
    }

    pub fn stop_audition(&mut self) {
        if self.editor.audition_until.take().is_some() {
            let (t, k) = (self.editor.audition_track, self.editor.audition_key);
            self.handle.send(Command::NoteOff { track: t, key: k });
        }
    }

    pub fn poll_audition(&mut self) {
        if let Some(u) = self.editor.audition_until {
            if std::time::Instant::now() >= u {
                self.stop_audition();
            }
        }
    }

    pub fn reload_presets(&mut self) {
        self.editor.presets = crate::library::list_presets();
        self.editor.presets_loaded = true;
    }
}

fn envelope_graph(ui: &mut egui::Ui, env: &Envelope, hw: Option<[u8; 4]>) {
    let (resp, p) = ui.allocate_painter(Vec2::new(ui.available_width().min(260.0), 54.0), Sense::hover());
    let r = resp.rect;
    p.rect_filled(r, CornerRadius::same(4), theme::BG);
    let (a, d, s, rel) = match hw {
        Some([a, d, s, rl]) => {
            const AT: [f32; 16] = [0.002, 0.008, 0.016, 0.024, 0.038, 0.056, 0.068, 0.08, 0.1, 0.25, 0.5, 0.8, 1.0, 3.0, 5.0, 8.0];
            (AT[a as usize & 15], AT[d as usize & 15] * 3.0, s as f32 / 15.0, AT[rl as usize & 15] * 3.0)
        }
        None => (env.attack, env.decay, env.sustain, env.release),
    };
    let hold = 0.25;
    let total = (a + d + hold + rel).max(0.05);
    let x = |t: f32| r.min.x + 4.0 + (r.width() - 8.0) * (t / total);
    let y = |l: f32| r.max.y - 4.0 - (r.height() - 8.0) * l;
    let pts = [Pos2::new(x(0.0), y(0.0)), Pos2::new(x(a), y(1.0)), Pos2::new(x(a + d), y(s)), Pos2::new(x(a + d + hold), y(s)), Pos2::new(x(total), y(0.0))];
    for w in pts.windows(2) {
        p.line_segment([w[0], w[1]], Stroke::new(2.0_f32, ACCENT));
    }
    p.text(Pos2::new(r.max.x - 4.0, r.min.y + 2.0), egui::Align2::RIGHT_TOP, format!("{:.2}s", total), egui::FontId::proportional(10.0), TEXT_DIM);
}

fn gb_wave_editor(ui: &mut egui::Ui, hex: &mut String) -> bool {
    let mut vals: Vec<u8> = hex.chars().filter_map(|c| c.to_digit(16).map(|d| d as u8)).collect();
    vals.resize(32, 8);
    let (resp, p) = ui.allocate_painter(Vec2::new(ui.available_width().min(260.0), 64.0), Sense::click_and_drag());
    let r = resp.rect;
    p.rect_filled(r, CornerRadius::same(4), theme::BG);
    let bw = r.width() / 32.0;
    let mut changed = false;
    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let i = (((pos.x - r.min.x) / bw).floor() as i32).clamp(0, 31) as usize;
            let v = (15.0 - ((pos.y - r.min.y) / r.height() * 16.0).floor()).clamp(0.0, 15.0) as u8;
            if vals[i] != v {
                vals[i] = v;
                changed = true;
            }
        }
    }
    for (i, v) in vals.iter().enumerate() {
        let x0 = r.min.x + i as f32 * bw;
        let h = r.height() * (*v as f32 + 1.0) / 16.0;
        p.rect_filled(Rect::from_min_max(Pos2::new(x0 + 0.5, r.max.y - h), Pos2::new(x0 + bw - 0.5, r.max.y)), CornerRadius::ZERO, ACCENT_2);
    }
    if changed {
        *hex = vals.iter().map(|v| format!("{v:x}")).collect();
    }
    changed
}

/// Slider bound to a float param with a default; returns the new value when changed.
fn param_slider(ui: &mut egui::Ui, label: &str, value: f32, range: std::ops::RangeInclusive<f32>, suffix: &str) -> Option<f32> {
    let mut v = value;
    let r = ui.add(egui::Slider::new(&mut v, range).text(label).suffix(suffix).clamping(egui::SliderClamping::Always));
    (r.changed()).then_some(v)
}

pub fn instrument_editor(ui: &mut egui::Ui, app: &mut App, id: u32) {
    let Some(inst) = app.doc.song().instrument(id).cloned() else { return };
    let chip = inst.chip().map(|c| c.to_string());
    let track = app.selected.unwrap_or(0) as u16;

    // name + audition + save
    ui.horizontal(|ui| {
        let mut name = inst.name.clone();
        if ui.add(egui::TextEdit::singleline(&mut name).desired_width(120.0)).changed() {
            app.doc.edit_coalesced("rename instrument", |s| {
                if let Some(i) = s.instruments.iter_mut().find(|i| i.id == id) {
                    i.name = name.clone();
                }
            });
        }
        if ui.button("▶ Audition").on_hover_text("Play C4 on this track").clicked() {
            app.audition(track, if inst.get("kit").is_some() { 36 } else { 60 });
        }
        if ui.button("Save preset").on_hover_text("Store in your library (~/.config/retromusiclab/instruments)").clicked() {
            let name = if app.editor.preset_name.trim().is_empty() { inst.name.clone() } else { app.editor.preset_name.trim().to_string() };
            match crate::library::save_preset(&name, &inst.params) {
                Ok(p) => {
                    app.set_status(format!("Preset saved: {}", p.display()));
                    app.reload_presets();
                }
                Err(e) => app.set_status(format!("Save preset failed: {e}")),
            }
        }
    });

    let kind_label = match (&chip, inst.get("sf2"), inst.get("midi")) {
        (Some(c), _, _) => chips::presets::chip_display_name(c).to_string(),
        (_, Some(_), _) => "SoundFont (General MIDI)".to_string(),
        (_, _, Some(_)) => "MIDI out".to_string(),
        _ => "?".to_string(),
    };
    ui.label(egui::RichText::new(kind_label).color(TEXT_DIM).small());

    match chip.as_deref() {
        Some(c) => chip_editor(ui, app, &inst, c),
        None if inst.get("sf2").is_some() => sf2_editor(ui, app, &inst),
        None if inst.get("midi").is_some() => midi_editor(ui, app, &inst),
        None => {}
    }

    // advanced raw params
    ui.add_space(4.0);
    let adv = ui.collapsing("Advanced (raw parameters)", |ui| {
        let mut remove: Option<String> = None;
        egui::Grid::new(("raw", id)).num_columns(3).striped(true).show(ui, |ui| {
            for (k, v) in &inst.params {
                ui.label(egui::RichText::new(k).monospace());
                let mut val = v.clone();
                if ui.add(egui::TextEdit::singleline(&mut val).desired_width(120.0)).lost_focus() && val != *v {
                    app.set_inst_param(id, k, Some(val));
                }
                if ui.small_button("x").clicked() {
                    remove = Some(k.clone());
                }
                ui.end_row();
            }
        });
        if let Some(k) = remove {
            app.set_inst_param(id, &k, None);
        }
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut app.editor.new_key).hint_text("key").desired_width(70.0));
            ui.add(egui::TextEdit::singleline(&mut app.editor.new_val).hint_text("value").desired_width(100.0));
            if ui.button("+").clicked() && !app.editor.new_key.trim().is_empty() {
                let (k, v) = (app.editor.new_key.trim().to_string(), app.editor.new_val.trim().to_string());
                app.set_inst_param(id, &k, Some(v));
                app.editor.new_key.clear();
                app.editor.new_val.clear();
            }
        });
    });
    let _ = adv;
}

fn combo(ui: &mut egui::Ui, id: &str, label: &str, current: &str, options: &[(&str, &str)]) -> Option<String> {
    let mut pick = None;
    ui.horizontal(|ui| {
        ui.label(label);
        let shown = options.iter().find(|(v, _)| *v == current).map(|(_, l)| *l).unwrap_or(current);
        egui::ComboBox::from_id_salt(id).selected_text(shown).show_ui(ui, |ui| {
            for (v, l) in options {
                if ui.selectable_label(*v == current, *l).clicked() {
                    pick = Some(v.to_string());
                }
            }
        });
    });
    pick
}

fn chip_editor(ui: &mut egui::Ui, app: &mut App, inst: &Instrument, chip: &str) {
    let id = inst.id;
    let voice = get(inst, "voice").unwrap_or(if chip == "c64" { "sid" } else if chip == "atari" { "pokey" } else { "pulse" }).to_string();
    let is_kit = get(inst, "kit").is_some();
    let dmc = chip == "nes" && matches!(voice.as_str(), "dpcm" | "pcm");
    let sampled = chip == "sampler" || dmc;

    // ---- voice / timbre
    match chip {
        "sampler" => crate::samples_ui::sample_controls(ui, app, inst, false),
        "nes" => {
            if let Some(v) = combo(ui, "voice", "Voice", &voice, &[("pulse", "Pulse"), ("tri", "Triangle"), ("noise", "Noise"), ("dpcm", "DMC: DPCM samples"), ("pcm", "DMC: 7-bit PCM")]) {
                app.set_inst_param(id, "voice", Some(v));
            }
            if dmc {
                crate::samples_ui::sample_controls(ui, app, inst, true);
            }
            if voice == "pulse" {
                if let Some(v) = combo(ui, "duty", "Duty", get(inst, "duty").unwrap_or("50"), &[("12", "12.5 %"), ("25", "25 %"), ("50", "50 %"), ("75", "75 %")]) {
                    app.set_inst_param(id, "duty", Some(v));
                }
            }
            if voice == "noise" {
                if let Some(v) = combo(ui, "nmode", "Mode", get(inst, "duty").unwrap_or("long"), &[("long", "Long (white)"), ("short", "Short (metallic)")]) {
                    app.set_inst_param(id, "duty", Some(v));
                }
            }
        }
        "gameboy" => {
            if let Some(v) = combo(ui, "voice", "Voice", &voice, &[("pulse", "Pulse"), ("wave", "Wave"), ("noise", "Noise")]) {
                app.set_inst_param(id, "voice", Some(v));
            }
            if voice == "pulse" {
                if let Some(v) = combo(ui, "duty", "Duty", get(inst, "duty").unwrap_or("50"), &[("12", "12.5 %"), ("25", "25 %"), ("50", "50 %"), ("75", "75 %")]) {
                    app.set_inst_param(id, "duty", Some(v));
                }
            }
            if voice == "wave" {
                let cur = get(inst, "wave").unwrap_or("saw");
                let cur_key = if cur.len() == 32 { "custom" } else { cur };
                if let Some(v) = combo(ui, "wave", "Wave", cur_key, &[("saw", "Sawtooth"), ("tri", "Triangle"), ("sine", "Sine"), ("square", "Square"), ("organ", "Organ"), ("pulse25", "Pulse 25 %"), ("bass", "Bass"), ("custom", "Custom (draw)")]) {
                    let val = if v == "custom" { "0123456789abcdefffedcba987654321".to_string() } else { v };
                    app.set_inst_param(id, "wave", Some(val));
                }
                if cur.len() == 32 {
                    let mut hex = cur.to_string();
                    if gb_wave_editor(ui, &mut hex) {
                        app.set_inst_param(id, "wave", Some(hex));
                    }
                }
            }
            if voice == "noise" {
                if let Some(v) = combo(ui, "nmode", "Mode", get(inst, "duty").unwrap_or("long"), &[("long", "15-bit (white)"), ("short", "7-bit (metallic)")]) {
                    app.set_inst_param(id, "duty", Some(v));
                }
            }
            if let Some(v) = combo(ui, "pan", "Pan", get(inst, "pan").unwrap_or("c"), &[("l", "Left"), ("c", "Centre"), ("r", "Right")]) {
                app.set_inst_param(id, "pan", Some(v));
            }
        }
        "c64" => {
            let wave = get(inst, "wave").unwrap_or("pulse").to_string();
            let mut bits: Vec<&str> = wave.split('+').collect();
            ui.horizontal(|ui| {
                ui.label("Waveform");
                let mut changed = false;
                for (k, l) in [("tri", "Tri"), ("saw", "Saw"), ("pulse", "Pulse"), ("noise", "Noise")] {
                    let mut on = bits.contains(&k);
                    if ui.toggle_value(&mut on, l).changed() {
                        if on {
                            bits.push(k);
                        } else {
                            bits.retain(|b| *b != k);
                        }
                        changed = true;
                    }
                }
                if changed {
                    let v = if bits.is_empty() { "pulse".to_string() } else { ["tri", "saw", "pulse", "noise"].iter().filter(|b| bits.contains(b)).copied().collect::<Vec<_>>().join("+") };
                    app.set_inst_param(id, "wave", Some(v));
                }
            });
            if bits.contains(&"pulse") {
                let pw = get(inst, "pw").and_then(|v| v.parse().ok()).unwrap_or(0.5);
                if let Some(v) = param_slider(ui, "pulse width", pw, 0.02..=0.98, "") {
                    app.set_inst_param(id, "pw", Some(format!("{v:.2}")));
                }
            }
            ui.horizontal(|ui| {
                for (k, l) in [("sync", "Hard sync"), ("ring", "Ring mod")] {
                    let mut on = get(inst, k) == Some("1");
                    if ui.checkbox(&mut on, l).changed() {
                        app.set_inst_param(id, k, on.then(|| "1".to_string()));
                    }
                }
            });
            // hardware ADSR
            let adsr: [u8; 4] = get(inst, "adsr").map(|a| {
                let v: Vec<u8> = a.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                [*v.first().unwrap_or(&0), *v.get(1).unwrap_or(&8), *v.get(2).unwrap_or(&10), *v.get(3).unwrap_or(&8)]
            }).unwrap_or([0, 8, 10, 8]);
            let sw_env = get(inst, "env").map(|e| e != "hw").unwrap_or(false);
            if !sw_env {
                theme::section(ui, "Hardware envelope (SID ADSR 0-15)");
                let mut a = adsr;
                let mut changed = false;
                for (i, l) in ["attack", "decay", "sustain", "release"].iter().enumerate() {
                    let mut v = a[i] as i32;
                    if ui.add(egui::Slider::new(&mut v, 0..=15).text(*l)).changed() {
                        a[i] = v as u8;
                        changed = true;
                    }
                }
                if changed {
                    app.set_inst_param(id, "adsr", Some(format!("{},{},{},{}", a[0], a[1], a[2], a[3])));
                }
                envelope_graph(ui, &Envelope::named("hw").unwrap(), Some(a));
            }
            theme::section(ui, "Filter");
            let filt = get(inst, "filter") == Some("1");
            let mut on = filt;
            if ui.checkbox(&mut on, "Route through filter").changed() {
                app.set_inst_param(id, "filter", on.then(|| "1".to_string()));
            }
            if filt {
                if let Some(v) = combo(ui, "fmode", "Mode", get(inst, "fmode").unwrap_or("lp"), &[("lp", "Low-pass"), ("bp", "Band-pass"), ("hp", "High-pass"), ("lp+hp", "Notch (LP+HP)")]) {
                    app.set_inst_param(id, "fmode", Some(v));
                }
                let cutoff = get(inst, "cutoff").and_then(|v| v.parse().ok()).unwrap_or(0.5);
                if let Some(v) = param_slider(ui, "cutoff", cutoff, 0.0..=1.0, "") {
                    app.set_inst_param(id, "cutoff", Some(format!("{v:.2}")));
                }
                let res = get(inst, "res").and_then(|v| v.parse().ok()).unwrap_or(0.2);
                if let Some(v) = param_slider(ui, "resonance", res, 0.0..=1.0, "") {
                    app.set_inst_param(id, "res", Some(format!("{v:.2}")));
                }
                ui.label(egui::RichText::new("Filter mode, cutoff and resonance are shared by every voice of the chip.").small().color(TEXT_DIM));
            }
        }
        "atari" => {
            if let Some(v) = combo(ui, "dist", "Distortion", get(inst, "dist").unwrap_or("pure"), &[("pure", "Pure tone"), ("poly4", "4-bit poly (buzz)"), ("poly5", "5-bit poly (gritty)"), ("poly17", "17-bit poly (noise)"), ("poly5+17", "5+17-bit poly"), ("poly5+4", "5+4-bit poly")]) {
                app.set_inst_param(id, "dist", Some(v));
            }
            if let Some(v) = combo(ui, "clock", "Clock", get(inst, "clock").unwrap_or("64k"), &[("64k", "64 kHz (standard)"), ("15k", "15 kHz (low, chip-wide)"), ("1.79m", "1.79 MHz (fine pitch, ch 1/3)")]) {
                app.set_inst_param(id, "clock", Some(v));
            }
            let mut pair = get(inst, "pair") == Some("1");
            if ui.checkbox(&mut pair, "16-bit pair (uses two channels, accurate pitch)").changed() {
                app.set_inst_param(id, "pair", pair.then(|| "1".to_string()));
            }
        }
        _ => {}
    }

    // ---- kit (sample instruments choose theirs above)
    if !sampled {
        if let Some(v) = combo(ui, "kit", "Drum kit", get(inst, "kit").unwrap_or("none"), &[("none", "none (melodic)"), ("basic", "basic kit (GM key layout)")]) {
            app.set_inst_param(id, "kit", (v != "none").then_some(v));
        }
    }
    if is_kit && sampled {
        return;
    }
    if is_kit {
        ui.label(egui::RichText::new("Kit keys: 36 kick, 38 snare, 42/46 hats, 49 crash, 51 ride, 41-50 toms, 37 stick, 39 clap, 56 cowbell").small().color(TEXT_DIM));
        return;
    }

    // ---- software envelope
    let sw_env_possible = chip != "c64" || get(inst, "env").map(|e| e != "hw").unwrap_or(false);
    if chip == "c64" {
        let mut sw = sw_env_possible;
        if ui.checkbox(&mut sw, "Software envelope instead of SID ADSR").changed() {
            app.set_inst_param(id, "env", Some(if sw { "lead".into() } else { "hw".into() }));
        }
    }
    if sw_env_possible {
        theme::section(ui, "Envelope");
        let env = get(inst, "env").and_then(Envelope::parse).unwrap_or_else(|| if chip == "sampler" { chips::instrument::sampler_env() } else if dmc { Envelope::named("organ").unwrap() } else { Envelope::named("lead").unwrap() });
        let mut e = env.clone();
        let mut changed = false;
        if let Some(v) = param_slider(ui, "attack", e.attack, 0.0..=2.0, " s") {
            e.attack = v;
            changed = true;
        }
        if let Some(v) = param_slider(ui, "decay", e.decay, 0.0..=2.0, " s") {
            e.decay = v;
            changed = true;
        }
        if let Some(v) = param_slider(ui, "sustain", e.sustain, 0.0..=1.0, "") {
            e.sustain = v;
            changed = true;
        }
        if let Some(v) = param_slider(ui, "release", e.release, 0.0..=3.0, " s") {
            e.release = v;
            changed = true;
        }
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("presets:").small().color(TEXT_DIM));
            for n in ["lead", "pluck", "bass", "organ", "pad", "short", "hit"] {
                if ui.small_button(n).clicked() {
                    app.set_inst_param(id, "env", Some(n.into()));
                }
            }
        });
        if changed {
            app.set_inst_param(id, "env", Some(format!("{:.3},{:.3},{:.2},{:.3}", e.attack, e.decay, e.sustain, e.release)));
        }
        envelope_graph(ui, &e, None);
    }

    // ---- modulation
    theme::section(ui, "Modulation");
    let vib = get(inst, "vib").and_then(Vibrato::parse);
    let mut vib_on = vib.is_some();
    if ui.checkbox(&mut vib_on, "Vibrato").changed() {
        app.set_inst_param(id, "vib", vib_on.then(|| "5/0.2/0.25".to_string()));
    }
    if let Some(v) = vib {
        let mut nv = v;
        let mut ch = false;
        if let Some(x) = param_slider(ui, "rate", v.rate_hz, 0.5..=12.0, " Hz") {
            nv.rate_hz = x;
            ch = true;
        }
        if let Some(x) = param_slider(ui, "depth", v.depth_semis, 0.0..=2.0, " st") {
            nv.depth_semis = x;
            ch = true;
        }
        if let Some(x) = param_slider(ui, "delay", v.delay_s, 0.0..=1.5, " s") {
            nv.delay_s = x;
            ch = true;
        }
        if ch {
            app.set_inst_param(id, "vib", Some(format!("{:.1}/{:.2}/{:.2}", nv.rate_hz, nv.depth_semis, nv.delay_s)));
        }
    }
    ui.horizontal(|ui| {
        ui.label("Arpeggio");
        let mut arp = get(inst, "arp").unwrap_or("").to_string();
        if ui.add(egui::TextEdit::singleline(&mut arp).desired_width(80.0).hint_text("0,4,7")).lost_focus() {
            let v = arp.trim().to_string();
            app.set_inst_param(id, "arp", (!v.is_empty()).then_some(v));
        }
        for (l, v) in [("maj", "0,4,7"), ("min", "0,3,7"), ("oct", "0,12"), ("off", "")] {
            if ui.small_button(l).clicked() {
                app.set_inst_param(id, "arp", (!v.is_empty()).then(|| v.to_string()));
            }
        }
        let speed: i32 = get(inst, "arpspeed").and_then(|v| v.parse().ok()).unwrap_or(1);
        let mut sp = speed;
        if ui.add(egui::DragValue::new(&mut sp).range(1..=8).prefix("x")).changed() {
            app.set_inst_param(id, "arpspeed", (sp != 1).then(|| sp.to_string()));
        }
    });
    if (chip == "nes" || chip == "gameboy") && voice == "pulse" {
        ui.horizontal(|ui| {
            ui.label("Duty sequence");
            let mut seq = get(inst, "dutyseq").unwrap_or("").to_string();
            if ui.add(egui::TextEdit::singleline(&mut seq).desired_width(90.0).hint_text("50,25,12")).lost_focus() {
                let v = seq.trim().to_string();
                app.set_inst_param(id, "dutyseq", (!v.is_empty()).then_some(v));
            }
        });
    }

    // ---- pitch and level
    theme::section(ui, "Pitch and level");
    ui.horizontal(|ui| {
        let mut tr: i32 = get(inst, "transpose").and_then(|v| v.parse().ok()).unwrap_or(0);
        if ui.add(egui::DragValue::new(&mut tr).range(-36..=36).prefix("transpose ")).changed() {
            app.set_inst_param(id, "transpose", (tr != 0).then(|| tr.to_string()));
        }
        let mut det: f32 = get(inst, "detune").and_then(|v| v.parse().ok()).unwrap_or(0.0);
        if ui.add(egui::DragValue::new(&mut det).range(-100.0..=100.0).prefix("detune ").suffix(" c")).changed() {
            app.set_inst_param(id, "detune", (det != 0.0).then(|| format!("{det:.0}")));
        }
        let mut poly: i32 = get(inst, "poly").and_then(|v| v.parse().ok()).unwrap_or(0);
        let poly_text = |v: f64, _: std::ops::RangeInclusive<usize>| if v < 0.5 { "poly auto".to_string() } else { format!("poly {}", v as i32) };
        let poly_parse = |s: &str| if s.contains("auto") { Some(0.0) } else { s.trim().trim_start_matches("poly").trim().parse().ok() };
        if ui.add(egui::DragValue::new(&mut poly).range(0..=8).custom_formatter(poly_text).custom_parser(poly_parse)).on_hover_text("Notes this sound may play at once. Auto: one with Hardware accurate on (a chip channel plays one note), up to 8 otherwise. 1 forces a mono voice where notes steal each other.").changed() {
            app.set_inst_param(id, "poly", (poly != 0).then(|| poly.to_string()));
        }
    });
    let gain = get(inst, "gain").and_then(|v| v.parse().ok()).unwrap_or(1.0);
    if let Some(v) = param_slider(ui, "gain", gain, 0.0..=1.5, "") {
        app.set_inst_param(id, "gain", ((v - 1.0).abs() > 0.005).then(|| format!("{v:.2}")));
    }
    device_params(ui, app, inst);
}

/// "On a MIDI device": the General MIDI program (`gm=`) and the drum key
/// (`gmkey=`) the sound plays when a MIDI device is the sound output. The
/// chips ignore both; "auto" shows what the app picks without them.
fn device_params(ui: &mut egui::Ui, app: &mut App, inst: &Instrument) {
    let id = inst.id;
    let Some(def) = chips::instrument::InstrumentDef::from_params(id, &inst.name, &inst.params) else { return };
    theme::section(ui, "On a MIDI device");
    let h = if crate::platform::touch_first() { 28.0 } else { 0.0 };
    // what the app picks for the voice, without gm= / gmkey=
    let mut bare = def.clone();
    bare.gm = None;
    bare.gm_key = None;
    let (auto_prog, auto_perc) = engine::playable::gm_for_sound(&bare);
    let kit = def.kit.is_some();
    let gm = def.gm;
    let gm_key = def.gm_key;
    ui.horizontal(|ui| {
        ui.label("Program");
        let shown = match gm {
            Some(p) => format!("{p:3} {}", score::notes::gm_name(p)),
            None if auto_perc || kit => "auto (drums on channel 10)".to_string(),
            None => format!("auto: {auto_prog} {}", score::notes::gm_name(auto_prog)),
        };
        let mut pick: Option<Option<u8>> = None;
        egui::ComboBox::from_id_salt(("gmprog", id)).selected_text(shown).height(320.0).show_ui(ui, |ui| {
            if ui.add(egui::Button::selectable(gm.is_none(), "auto").min_size(egui::Vec2::new(0.0, h))).clicked() {
                pick = Some(None);
            }
            for n in 0..128u8 {
                if ui.add(egui::Button::selectable(gm == Some(n), format!("{n:3} {}", score::notes::gm_name(n))).min_size(egui::Vec2::new(0.0, h))).clicked() {
                    pick = Some(Some(n));
                }
            }
        })
        .response
        .on_hover_text("gm=: the General MIDI program a MIDI device plays this sound with (Setup > Output); auto picks the nearest one for the chip voice");
        if let Some(p) = pick {
            app.set_inst_param(id, "gm", p.map(|p| p.to_string()));
        }
    });
    if kit {
        ui.label(egui::RichText::new("A kit plays each pad's own drum on channel 10.").small().color(TEXT_DIM));
        return;
    }
    ui.horizontal(|ui| {
        ui.label("Drum");
        let shown = match gm_key {
            Some(k) => format!("{k} {}", score::notes::drum_name(k).unwrap_or("")),
            None if auto_perc && gm.is_none() => "auto: by pitch (kick … crash)".to_string(),
            None => "none (melodic)".to_string(),
        };
        let mut pick: Option<Option<u8>> = None;
        egui::ComboBox::from_id_salt(("gmkey", id)).selected_text(shown).height(320.0).show_ui(ui, |ui| {
            if ui.add(egui::Button::selectable(gm_key.is_none(), if auto_perc { "auto: by pitch" } else { "none (melodic)" }).min_size(egui::Vec2::new(0.0, h))).clicked() {
                pick = Some(None);
            }
            for (k, name) in score::notes::DRUM_NAMES {
                if ui.add(egui::Button::selectable(gm_key == Some(*k), format!("{k} {name}")).min_size(egui::Vec2::new(0.0, h))).clicked() {
                    pick = Some(Some(*k));
                }
            }
        })
        .response
        .on_hover_text("gmkey=: every note of this sound plays this drum on channel 10 of a MIDI device. Auto: a noise sound's low notes are a kick, then snare, closed hat, open hat and crash going up");
        if let Some(k) = pick {
            app.set_inst_param(id, "gmkey", k.map(|k| score::notes::drum_name(k).map(str::to_string).unwrap_or_else(|| k.to_string())));
        }
    });
}

fn sf2_editor(ui: &mut egui::Ui, app: &mut App, inst: &Instrument) {
    let id = inst.id;
    let is_kit = get(inst, "bank") == Some("128");
    let mut kit = is_kit;
    if ui.checkbox(&mut kit, "Drum kit (percussion bank)").changed() {
        app.set_inst_param(id, "bank", kit.then(|| "128".to_string()));
    }
    if !kit {
        let prog: u8 = get(inst, "program").and_then(|v| v.parse().ok()).unwrap_or(0);
        let mut p = prog;
        ui.horizontal(|ui| {
            ui.label("Program");
            egui::ComboBox::from_id_salt(("sf2prog", id)).selected_text(format!("{p:3} {}", score::notes::gm_name(p))).show_ui(ui, |ui| {
                for n in 0..128u8 {
                    ui.selectable_value(&mut p, n, format!("{n:3} {}", score::notes::gm_name(n)));
                }
            });
        });
        if p != prog {
            app.set_inst_param(id, "program", Some(p.to_string()));
        }
    }
    let gain = get(inst, "gain").and_then(|v| v.parse().ok()).unwrap_or(1.0);
    if let Some(v) = param_slider(ui, "gain", gain, 0.0..=1.5, "") {
        app.set_inst_param(id, "gain", ((v - 1.0).abs() > 0.005).then(|| format!("{v:.2}")));
    }
    let _ = Color32::WHITE;
}

fn midi_editor(ui: &mut egui::Ui, app: &mut App, inst: &Instrument) {
    let id = inst.id;
    ui.horizontal(|ui| {
        let mut ch: i32 = get(inst, "channel").and_then(|v| v.parse().ok()).unwrap_or(0);
        if ui.add(egui::DragValue::new(&mut ch).range(0..=15).prefix("channel ")).changed() {
            app.set_inst_param(id, "channel", Some(ch.to_string()));
        }
        let mut prog: i32 = get(inst, "program").and_then(|v| v.parse().ok()).unwrap_or(0);
        if ui.add(egui::DragValue::new(&mut prog).range(0..=127).prefix("program ")).changed() {
            app.set_inst_param(id, "program", Some(prog.to_string()));
        }
        let mut bank: i32 = get(inst, "bank").and_then(|v| v.parse().ok()).unwrap_or(0);
        if ui.add(egui::DragValue::new(&mut bank).range(0..=127).prefix("bank ")).changed() {
            app.set_inst_param(id, "bank", (bank != 0).then(|| bank.to_string()));
        }
    });
    let to = match app.output_device() {
        Some(d) => format!("Plays on this channel and program on {d} (Setup tab > Output)."),
        None => "Plays on the SoundFont while the sound output is the speakers; on a MIDI device (Setup tab > Output) it keeps this channel and program.".into(),
    };
    ui.label(egui::RichText::new(to).small().color(TEXT_DIM));
}
