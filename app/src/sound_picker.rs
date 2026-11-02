//! The sound picker: one modal for choosing a track's sound, whatever its
//! kind. A search box filters every list; categories on the left (this
//! song's sounds, General MIDI by family, chip presets, samples, the user's
//! presets, MIDI out); a bottom bar with the chosen sound, Audition, Use and
//! Cancel.
//!
//! Audition plays a short phrase on the track with the chosen sound
//! already in place: the picker sends the engine a preview of the song
//! with the choice applied (not an edit, nothing on the undo stack) and
//! puts the document's song back when it closes. Use applies the same
//! change as one undo step, `sound of Lead: Square lead`.
//!
//! The pure parts ([`rows`], [`filter`], [`apply`], [`is_current`]) take
//! a song and are tested without a window.

use crate::theme::{ACCENT, TEXT, TEXT_DIM, WARN};
use crate::App;
use egui::{RichText, Vec2};
use score::{Attrs, Instrument, Song};
use std::time::{Duration, Instant};

/// The picker's categories, in the order of the left column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Song,
    Gm,
    Chips,
    Samples,
    Presets,
    Advanced,
}

impl Category {
    pub const ALL: [Category; 6] = [Category::Song, Category::Gm, Category::Chips, Category::Samples, Category::Presets, Category::Advanced];

    pub fn label(self) -> &'static str {
        match self {
            Category::Song => "This song",
            Category::Gm => "General MIDI",
            Category::Chips => "Chips",
            Category::Samples => "Samples",
            Category::Presets => "My presets",
            Category::Advanced => "Advanced",
        }
    }

    /// The category a `--picker` argument names (`song`, `gm`, `chips`,
    /// `samples`, `presets`, `advanced`).
    pub fn from_id(id: &str) -> Option<Category> {
        Some(match id {
            "song" => Category::Song,
            "gm" => Category::Gm,
            "chips" => Category::Chips,
            "samples" => Category::Samples,
            "presets" => Category::Presets,
            "advanced" => Category::Advanced,
            _ => return None,
        })
    }
}

/// What a row of the picker does to the track when used.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    /// One of the song's instruments.
    Existing(u32),
    /// A General MIDI program (see [`apply`] for when this makes an instrument).
    Gm(u8),
    /// The General MIDI drum kit.
    GmDrums,
    /// A new instrument with these params (chip presets, kits, user presets).
    New { name: String, params: Attrs },
    /// A WAV picked in the file dialog becomes a new sample instrument.
    SampleFile,
    /// A new NES DMC instrument, then the file dialog for its sample.
    DmcSample,
    /// A new MIDI-out instrument on the track's channel and program.
    MidiOut,
}

impl Choice {
    /// Audition makes sense before Use (the file choices need their file first).
    pub fn can_audition(&self) -> bool {
        !matches!(self, Choice::SampleFile | Choice::DmcSample)
    }
}

/// One row of the picker.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub cat: Category,
    /// Sub-header inside the category ("Piano", "NES (2A03)"), or empty.
    pub group: String,
    pub label: String,
    /// Dim text on the right (kind, users, program number, port state).
    pub detail: String,
    pub choice: Choice,
}

/// The 16 General MIDI families, one per 8 programs.
pub const GM_FAMILIES: [&str; 16] = ["Piano", "Chromatic percussion", "Organ", "Guitar", "Bass", "Strings", "Ensemble", "Brass", "Reed", "Pipe", "Synth lead", "Synth pad", "Synth effects", "Ethnic", "Percussive", "Sound effects"];

/// The short tag of a sound's kind, as the track row shows it: `GM`, `NES`,
/// `GB`, `SID`, `POKEY`, `WAV` or `MIDI` (None: the track's GM program).
pub fn kind_tag(ins: Option<&Instrument>) -> &'static str {
    let Some(i) = ins else { return "GM" };
    if i.get("midi").is_some() {
        return "MIDI";
    }
    match i.chip() {
        Some("nes") => "NES",
        Some("gameboy") => "GB",
        Some("c64") => "SID",
        Some("atari") => "POKEY",
        Some("sampler") => "WAV",
        Some(_) => "CHIP",
        None => "GM",
    }
}

fn tag_of_params(params: &Attrs) -> &'static str {
    kind_tag(Some(&Instrument { id: 0, name: String::new(), params: params.clone() }))
}

fn owned(params: &[(&str, &str)]) -> Attrs {
    params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// Every row the picker offers for track `ti`, in category order.
pub fn rows(song: &Song, ti: usize, presets: &[(String, Attrs)], port_open: bool) -> Vec<Row> {
    let mut out = Vec::new();
    let row = |cat, group: &str, label: String, detail: String, choice| Row { cat, group: group.to_string(), label, detail, choice };
    for ins in &song.instruments {
        let users: Vec<&str> = song.tracks.iter().filter(|t| t.instrument == Some(ins.id)).map(|t| t.name.as_str()).collect();
        let users = if users.is_empty() { "unused".to_string() } else { users.join(", ") };
        out.push(row(Category::Song, "", ins.name.clone(), format!("{} · {users}", kind_tag(Some(ins))), Choice::Existing(ins.id)));
    }
    if song.tracks.get(ti).map(|t| t.is_percussion()).unwrap_or(false) {
        out.push(row(Category::Gm, "", "Drum kit".into(), "GM channel 10".into(), Choice::GmDrums));
    }
    for p in 0..128u8 {
        out.push(row(Category::Gm, GM_FAMILIES[p as usize / 8], score::notes::gm_name(p).to_string(), format!("GM {p}"), Choice::Gm(p)));
    }
    for chip in chips::presets::CHIPS {
        let group = chips::presets::chip_display_name(chip);
        for (name, params) in chips::presets::templates(chip) {
            let params = owned(&params);
            out.push(row(Category::Chips, group, name.to_string(), tag_of_params(&params).to_string(), Choice::New { name: name.to_string(), params }));
        }
    }
    out.push(row(Category::Samples, "", "WAV file…".into(), "plays pitched from C4".into(), Choice::SampleFile));
    out.push(row(Category::Samples, "", "Kit of WAVs".into(), "pick a WAV per drum in the editor".into(), Choice::New { name: "Sample kit".into(), params: owned(&[("kit", "sample")]) }));
    out.push(row(Category::Samples, "", "NES DMC sample (DPCM)…".into(), "1-bit samples on the fifth channel".into(), Choice::DmcSample));
    out.push(row(Category::Samples, "", "NES DMC kit (DPCM)".into(), "a DPCM drum kit".into(), Choice::New { name: "DMC kit".into(), params: owned(&[("chip", "nes"), ("voice", "dpcm"), ("kit", "sample")]) }));
    for (name, params) in presets {
        out.push(row(Category::Presets, "", name.clone(), tag_of_params(params).to_string(), Choice::New { name: name.clone(), params: params.clone() }));
    }
    let port = if port_open { "port open".to_string() } else { "no port: silent".to_string() };
    out.push(row(Category::Advanced, "", "MIDI out (hardware synth)".into(), port, Choice::MidiOut));
    out
}

/// The rows to show: the category's rows with an empty query, else every
/// row of every category whose label, detail, group or category name
/// contains the query (case-insensitive).
pub fn filter<'a>(rows: &'a [Row], cat: Category, query: &str) -> Vec<&'a Row> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return rows.iter().filter(|r| r.cat == cat).collect();
    }
    rows.iter().filter(|r| [r.label.as_str(), r.detail.as_str(), r.group.as_str(), r.cat.label()].iter().any(|s| s.to_lowercase().contains(&q))).collect()
}

/// The name a choice gives the sound (undo label, bottom bar).
pub fn sound_name(song: &Song, choice: &Choice) -> String {
    match choice {
        Choice::Existing(id) => song.instrument(*id).map(|i| i.name.clone()).unwrap_or_else(|| format!("sound {id}")),
        Choice::Gm(p) => score::notes::gm_name(*p).to_string(),
        Choice::GmDrums => "Drum kit".into(),
        Choice::New { name, .. } => name.clone(),
        Choice::SampleFile => "WAV file".into(),
        Choice::DmcSample => "NES DMC sample".into(),
        Choice::MidiOut => "MIDI out".into(),
    }
}

/// The track already plays this choice (the row is highlighted).
pub fn is_current(song: &Song, ti: usize, choice: &Choice) -> bool {
    let Some(tr) = song.tracks.get(ti) else { return false };
    let ins = tr.instrument.and_then(|id| song.instrument(id));
    let sf2_prog = ins.filter(|i| i.is_sf2()).map(|i| (i.get("program").and_then(|p| p.parse::<u8>().ok()).unwrap_or(0), i.get("bank") == Some("128")));
    match choice {
        Choice::Existing(id) => tr.instrument == Some(*id),
        Choice::Gm(p) => !tr.is_percussion() && match (ins, sf2_prog) {
            (None, _) => tr.program == *p,
            (_, Some((prog, drums))) => !drums && prog == *p,
            _ => false,
        },
        Choice::GmDrums => match (ins, sf2_prog) {
            (None, _) => tr.is_percussion(),
            (_, Some((_, drums))) => drums,
            _ => false,
        },
        Choice::New { params, .. } => ins.map(|i| &i.params == params).unwrap_or(false),
        Choice::MidiOut => ins.map(|i| i.get("midi").is_some()).unwrap_or(false),
        Choice::SampleFile | Choice::DmcSample => false,
    }
}

/// A MIDI channel no other track uses, skipping 10 (drums); 0 when all are taken.
fn free_melodic_channel(song: &Song, ti: usize) -> u8 {
    (0..16u8).filter(|c| *c != 9).find(|c| !song.tracks.iter().enumerate().any(|(j, t)| j != ti && t.channel == *c)).unwrap_or(0)
}

/// A GM program (`Some`) or the drum kit (`None`) on track `ti`. A track
/// without a SoundFont instrument changes its own program (no instrument).
/// A track with one edits that instrument when no other track uses it, else
/// gets a copy with the new program. A drum track picking a melodic program
/// moves to a free melodic channel, since channel 10 always plays drums.
fn apply_gm(song: &mut Song, ti: usize, program: Option<u8>) {
    let name = program.map(score::notes::gm_name).unwrap_or("Drum kit").to_string();
    let set = |params: &mut Attrs| match program {
        Some(p) => {
            score::set_attr(params, "program", p.to_string());
            if score::attr(params, "bank") == Some("128") {
                params.retain(|(k, _)| k != "bank");
            }
        }
        None => {
            score::set_attr(params, "bank", "128");
            score::set_attr(params, "program", "0");
        }
    };
    if program.is_some() && song.tracks[ti].is_percussion() {
        song.tracks[ti].channel = free_melodic_channel(song, ti);
    }
    let sf2 = song.tracks[ti].instrument.and_then(|id| song.instrument(id)).filter(|i| i.is_sf2()).cloned();
    match sf2 {
        Some(ins) => {
            let shared = song.tracks.iter().enumerate().any(|(j, t)| j != ti && t.instrument == Some(ins.id));
            if shared {
                let id = song.next_instrument_id();
                let mut params = ins.params.clone();
                set(&mut params);
                song.instruments.push(Instrument { id, name, params });
                song.tracks[ti].instrument = Some(id);
            } else if let Some(i) = song.instruments.iter_mut().find(|i| i.id == ins.id) {
                set(&mut i.params);
                i.name = name;
            }
        }
        None => {
            let tr = &mut song.tracks[ti];
            tr.instrument = None;
            match program {
                Some(p) => tr.program = p,
                None => tr.channel = 9,
            }
        }
    }
}

fn add_instrument(song: &mut Song, ti: usize, name: String, params: Attrs) {
    let id = song.next_instrument_id();
    song.instruments.push(Instrument { id, name, params });
    song.tracks[ti].instrument = Some(id);
}

/// Give track `ti` the chosen sound. [`Choice::SampleFile`] changes nothing
/// here (the import does it once a file is picked).
pub fn apply(song: &mut Song, ti: usize, choice: &Choice) {
    if ti >= song.tracks.len() {
        return;
    }
    match choice {
        Choice::Existing(id) => song.tracks[ti].instrument = Some(*id),
        Choice::Gm(p) => apply_gm(song, ti, Some(*p)),
        Choice::GmDrums => apply_gm(song, ti, None),
        Choice::New { name, params } => add_instrument(song, ti, name.clone(), params.clone()),
        Choice::DmcSample => add_instrument(song, ti, "DMC sample".into(), owned(&[("chip", "nes"), ("voice", "dpcm")])),
        Choice::MidiOut => {
            let tr = &song.tracks[ti];
            let params = vec![("midi".into(), "out".into()), ("channel".into(), tr.channel.to_string()), ("program".into(), tr.program.to_string())];
            add_instrument(song, ti, "MIDI out".into(), params);
        }
        Choice::SampleFile => {}
    }
}

/// Use needs a yes first: MIDI out with no port open would be silent.
pub fn needs_confirm(choice: &Choice, port_open: bool) -> bool {
    matches!(choice, Choice::MidiOut) && !port_open
}

/// Four notes that show a sound off: a rising arpeggio from C4, or kick,
/// hat, snare, hat for drum sounds.
fn phrase_keys(song: &Song, ti: usize) -> [u8; 4] {
    let Some(tr) = song.tracks.get(ti) else { return [60, 64, 67, 72] };
    let ins = song.instrument_for_track(tr);
    let kit = ins.map(|i| i.get("kit").is_some() || i.get("bank") == Some("128")).unwrap_or(false);
    let gm_drums = tr.is_percussion() && ins.map(|i| i.is_sf2() || i.get("midi").is_some()).unwrap_or(true);
    if kit || gm_drums {
        [36, 42, 38, 42]
    } else {
        [60, 64, 67, 72]
    }
}

/// Milliseconds between the audition phrase's notes.
const PHRASE_STEP_MS: u64 = 220;

struct Phrase {
    start: Instant,
    keys: [u8; 4],
    next: usize,
}

/// What [`App::picker_use`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseOutcome {
    /// The sound is on the track (or the file dialog is open for it); the picker closed.
    Applied,
    /// The choice needs a yes first (MIDI out without a port); the picker stays.
    Confirm,
    /// Nothing chosen, or the track already plays it.
    Nothing,
}

/// The open picker.
pub struct PickerState {
    /// The track whose sound is being chosen.
    pub track: usize,
    pub cat: Category,
    pub search: String,
    pub chosen: Option<Choice>,
    /// Use was pressed on a choice that needs a yes ([`needs_confirm`]).
    pub confirm_silent: bool,
    presets: Vec<(String, Attrs)>,
    /// A preview song is in the engine; the document's goes back on close.
    previewing: bool,
    phrase: Option<Phrase>,
    /// First frame: focus the search box (desktop) and scroll to the current sound.
    first_frame: bool,
}

impl App {
    /// Open the picker for track `ti`, which becomes the selected track.
    pub fn open_picker(&mut self, ti: usize) {
        let song = self.doc.song();
        let Some(tr) = song.tracks.get(ti) else { return };
        let cat = match tr.instrument.and_then(|id| song.instrument(id)) {
            None => Category::Gm,
            Some(_) => Category::Song,
        };
        self.picker_close();
        self.selected = Some(ti);
        self.grid.col = ti;
        self.roll.selection.clear();
        self.picker = Some(PickerState { track: ti, cat, search: String::new(), chosen: None, confirm_silent: false, presets: crate::library::list_presets(), previewing: false, phrase: None, first_frame: true });
    }

    /// Choose a row (tap or click); with `audition`, play it at once.
    pub fn picker_choose(&mut self, choice: Choice, audition: bool) {
        let Some(st) = self.picker.as_mut() else { return };
        if st.chosen.as_ref() != Some(&choice) {
            st.confirm_silent = false;
        }
        st.chosen = Some(choice);
        if audition {
            self.picker_audition();
        }
    }

    /// Play the audition phrase on the track with the chosen sound in place.
    pub fn picker_audition(&mut self) {
        let Some(st) = self.picker.as_mut() else { return };
        let Some(choice) = st.chosen.clone().filter(Choice::can_audition) else { return };
        let mut song = self.doc.song().clone();
        apply(&mut song, st.track, &choice);
        let keys = phrase_keys(&song, st.track);
        st.previewing = true;
        st.phrase = Some(Phrase { start: Instant::now(), keys, next: 0 });
        self.stop_audition();
        self.handle.send(engine::Command::SetSong(self.doc.playable_of(song)));
    }

    /// Use the chosen sound: one undo step, then the picker closes.
    pub fn picker_use(&mut self) -> UseOutcome {
        let port_open = self.midi_out.is_some();
        let Some(st) = self.picker.as_mut() else { return UseOutcome::Nothing };
        let Some(choice) = st.chosen.clone() else { return UseOutcome::Nothing };
        if needs_confirm(&choice, port_open) && !st.confirm_silent {
            st.confirm_silent = true;
            return UseOutcome::Confirm;
        }
        let ti = st.track;
        self.picker_close();
        if ti >= self.doc.song().tracks.len() {
            return UseOutcome::Nothing;
        }
        self.selected = Some(ti);
        if choice == Choice::SampleFile {
            self.sample_dialog(crate::samples_ui::SampleTarget { inst: None, key: None, track: Some(ti) });
            return UseOutcome::Applied;
        }
        let song = self.doc.song();
        let (track, name) = (song.tracks[ti].name.clone(), sound_name(song, &choice));
        if is_current(song, ti, &choice) {
            self.set_status(format!("{track} already plays {name}"));
            return UseOutcome::Nothing;
        }
        self.doc.edit(format!("sound of {track}: {name}"), |s| apply(s, ti, &choice));
        match choice {
            Choice::DmcSample => {
                let id = self.doc.song().tracks[ti].instrument;
                self.sample_dialog(crate::samples_ui::SampleTarget { inst: id, key: None, track: None });
            }
            Choice::MidiOut if !port_open => self.set_status("This track now plays through MIDI out: open a port in Song tab > Output, or it stays silent"),
            _ => self.set_status(format!("{track} now plays {name}")),
        }
        UseOutcome::Applied
    }

    /// Close without changing the song.
    pub fn picker_cancel(&mut self) {
        self.picker_close();
    }

    /// Close the picker; an audition's preview gives way to the document's song.
    fn picker_close(&mut self) {
        if let Some(st) = self.picker.take() {
            if st.phrase.is_some() || st.previewing {
                self.stop_audition();
            }
            if st.previewing {
                self.push_song();
            }
        }
    }

    /// Advance the audition phrase (called every frame while the picker is open).
    fn picker_tick(&mut self, ctx: &egui::Context) {
        let Some(st) = self.picker.as_mut() else { return };
        let Some(ph) = st.phrase.as_mut() else { return };
        let due = (ph.start.elapsed().as_millis() as u64 / PHRASE_STEP_MS) as usize;
        let mut play = None;
        if ph.next <= due && ph.next < ph.keys.len() {
            play = Some(ph.keys[ph.next]);
            ph.next += 1;
        }
        if ph.next >= ph.keys.len() {
            st.phrase = None;
        }
        ctx.request_repaint_after(Duration::from_millis(30));
        let track = st.track as u16;
        if let Some(k) = play {
            self.audition(track, k);
        }
    }

    /// Draw the picker when it is open.
    pub fn sound_picker_window(&mut self, ctx: &egui::Context) {
        let Some(ti) = self.picker.as_ref().map(|s| s.track) else { return };
        if ti >= self.doc.song().tracks.len() {
            return self.picker_close();
        }
        self.picker_tick(ctx);
        let touch = crate::platform::touch_first();
        let screen = ctx.content_rect().size();
        let size = if touch { screen * 0.8 } else { Vec2::new(520.0, 600.0).min(screen - Vec2::splat(32.0)) };
        let row_h = if touch { 36.0 } else { 24.0 };
        let port_open = self.midi_out.is_some();

        enum Act {
            Cat(Category),
            Choose(Choice, bool),
            ChooseAndUse(Choice),
            Audition,
            Use,
            Cancel,
            DeletePreset(String),
        }
        let mut acts: Vec<Act> = Vec::new();
        let st = self.picker.as_mut().expect("picker open");
        let song = self.doc.song();
        let all = rows(song, ti, &st.presets, port_open);
        let mut search = st.search.clone();
        let (cat, chosen, confirm, first) = (st.cat, st.chosen.clone(), st.confirm_silent, st.first_frame);
        st.first_frame = false;

        let frame = egui::Frame::window(&ctx.style()).fill(crate::theme::PANEL).inner_margin(egui::Margin::same(12));
        let modal = egui::Modal::new(egui::Id::new("sound_picker")).frame(frame).show(ctx, |ui| {
            ui.set_width(size.x);
            ui.set_height(size.y);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Sound for {}", song.tracks[ti].name)).strong().size(16.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let tr = &song.tracks[ti];
                    let ins = song.instrument_for_track(tr);
                    let now = match ins {
                        Some(i) => i.name.clone(),
                        None if tr.is_percussion() => "Drum kit".into(),
                        None => score::notes::gm_name(tr.program).into(),
                    };
                    ui.label(RichText::new(format!("now: {} {now}", kind_tag(ins))).color(TEXT_DIM));
                });
            });
            let s = ui.add_sized([ui.available_width(), row_h], egui::TextEdit::singleline(&mut search).hint_text("Search every sound (piano, bass, nes, kit…)"));
            if first && !touch {
                s.request_focus();
            }
            ui.add_space(4.0);
            let confirm_h = if confirm { row_h * 1.6 } else { 0.0 };
            let list_h = (ui.available_height() - row_h - 24.0 - confirm_h).max(row_h * 3.0);
            let cat_w = if touch { 170.0 } else { 120.0 };
            let searching = !search.trim().is_empty();
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(cat_w, list_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_min_size(Vec2::new(cat_w, list_h));
                    for c in Category::ALL {
                        let text = if searching { format!("{} ({})", c.label(), filter(&all, c, &search).iter().filter(|r| r.cat == c).count()) } else { c.label().to_string() };
                        if ui.add(egui::Button::selectable(!searching && c == cat, text).min_size(Vec2::new(cat_w, row_h))).clicked() {
                            acts.push(Act::Cat(c));
                        }
                    }
                });
                ui.separator();
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), list_h), egui::Layout::top_down(egui::Align::Min), |ui| {
                    egui::ScrollArea::vertical().id_salt("picker_list").max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
                        let shown = filter(&all, cat, &search);
                        if shown.is_empty() {
                            ui.label(RichText::new(if searching { "Nothing matches" } else if cat == Category::Presets { "No presets yet: Save preset in the Sound tab's editor" } else { "Nothing here yet" }).color(TEXT_DIM));
                        }
                        if !searching && cat == Category::Advanced {
                            let port = if port_open { "A MIDI port is open: the track plays on the synth behind it, not in the app." } else { "No MIDI port is open: a MIDI-out track is silent until you pick a port in Song tab > Output." };
                            ui.label(RichText::new(port).small().color(TEXT_DIM));
                        }
                        let mut header: Option<(Category, &str)> = None;
                        for r in shown {
                            if header != Some((r.cat, r.group.as_str())) {
                                header = Some((r.cat, r.group.as_str()));
                                let h = match (searching, r.group.is_empty()) {
                                    (true, true) => r.cat.label().to_string(),
                                    (true, false) => format!("{} · {}", r.cat.label(), r.group),
                                    (false, false) => r.group.clone(),
                                    (false, true) => String::new(),
                                };
                                if !h.is_empty() {
                                    ui.add_space(4.0);
                                    ui.label(RichText::new(h).small().color(TEXT_DIM));
                                }
                            }
                            let current = is_current(song, ti, &r.choice);
                            let label = if current { format!("● {}", r.label) } else { r.label.clone() };
                            let b = egui::Button::selectable(chosen.as_ref() == Some(&r.choice), RichText::new(label).color(if current { ACCENT } else { TEXT })).right_text(RichText::new(&r.detail).small().color(TEXT_DIM)).min_size(Vec2::new(ui.available_width(), row_h)).truncate();
                            let resp = ui.add(b);
                            if first && current {
                                resp.scroll_to_me(Some(egui::Align::Center));
                            }
                            if !touch && resp.double_clicked() {
                                acts.push(Act::ChooseAndUse(r.choice.clone()));
                            } else if resp.clicked() {
                                acts.push(Act::Choose(r.choice.clone(), touch && r.choice.can_audition()));
                            }
                            if r.cat == Category::Presets {
                                resp.context_menu(|ui| {
                                    if ui.button("Delete preset").clicked() {
                                        acts.push(Act::DeletePreset(r.label.clone()));
                                        ui.close();
                                    }
                                });
                            }
                        }
                    });
                });
            });
            ui.separator();
            if confirm {
                ui.label(RichText::new("No MIDI port is open: this track will be silent until you pick one in Song tab > Output. Use anyway?").color(WARN));
            }
            ui.horizontal(|ui| {
                let name = chosen.as_ref().map(|c| sound_name(song, c)).unwrap_or_else(|| if touch { "Tap a sound to hear it".into() } else { "Click a sound, then Audition or Use".into() });
                ui.label(RichText::new(name).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let bw = Vec2::new(if touch { 110.0 } else { 80.0 }, row_h);
                    if ui.add(egui::Button::new("Cancel").min_size(bw)).clicked() {
                        acts.push(Act::Cancel);
                    }
                    let use_text = if confirm { "Use anyway" } else { "Use" };
                    if ui.add_enabled(chosen.is_some(), egui::Button::new(RichText::new(use_text).strong()).min_size(bw)).clicked() {
                        acts.push(Act::Use);
                    }
                    let can = chosen.as_ref().map(Choice::can_audition).unwrap_or(false);
                    if ui.add_enabled(can, egui::Button::new("▶ Audition").min_size(bw)).clicked() {
                        acts.push(Act::Audition);
                    }
                });
            });
        });
        if modal.should_close() {
            acts.push(Act::Cancel);
        }
        if let Some(st) = self.picker.as_mut() {
            st.search = search;
        }
        for a in acts {
            match a {
                Act::Cat(c) => {
                    if let Some(st) = self.picker.as_mut() {
                        st.cat = c;
                        st.search.clear();
                    }
                }
                Act::Choose(c, audition) => self.picker_choose(c, audition),
                Act::ChooseAndUse(c) => {
                    self.picker_choose(c, false);
                    self.picker_use();
                }
                Act::Audition => self.picker_audition(),
                Act::Use => {
                    self.picker_use();
                }
                Act::Cancel => self.picker_cancel(),
                Act::DeletePreset(name) => {
                    let _ = crate::library::delete_preset(&name);
                    self.editor.presets_loaded = false;
                    if let Some(st) = self.picker.as_mut() {
                        st.presets = crate::library::list_presets();
                    }
                }
            }
            if self.picker.is_none() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gm_song() -> Song {
        score::parse_score("# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"pno\" sf2=gm program=0\n## INSTRUMENT 1 \"lead\" chip=nes voice=pulse duty=50\n## TRACK 0 \"Lead\" channel=0 program=80\n## TRACK 1 \"Keys\" channel=1 program=0 instrument=0\n## TRACK 2 \"Pad\" channel=2 program=0 instrument=0\n## TRACK 3 \"Drums\" channel=9 program=0\n").unwrap()
    }

    #[test]
    fn filter_shows_the_category_or_every_match() {
        let song = gm_song();
        let all = rows(&song, 0, &[("My bass".into(), owned(&[("chip", "c64"), ("wave", "saw")]))], false);
        let gm = filter(&all, Category::Gm, "");
        assert_eq!(gm.len(), 128, "no drum kit on a melodic track");
        assert!(filter(&all, Category::Gm, "").iter().all(|r| r.cat == Category::Gm));
        // a query searches every category, case-insensitively
        let bass = filter(&all, Category::Song, "BASS");
        assert!(bass.iter().any(|r| r.cat == Category::Gm && r.group == "Bass"));
        assert!(bass.iter().any(|r| r.cat == Category::Chips));
        assert!(bass.iter().any(|r| r.cat == Category::Presets && r.label == "My bass"));
        assert!(filter(&all, Category::Gm, "zzzz").is_empty());
        // the drum kit comes first on a drum track
        let drums = rows(&song, 3, &[], false);
        assert_eq!(filter(&drums, Category::Gm, "")[0].choice, Choice::GmDrums);
        // this song's sounds say who uses them
        let pno = all.iter().find(|r| r.choice == Choice::Existing(0)).unwrap();
        assert_eq!(pno.detail, "GM · Keys, Pad");
    }

    #[test]
    fn gm_program_sets_the_track_or_edits_or_copies_its_soundfont_sound() {
        // no instrument: the track program changes, no instrument is made
        let mut s = gm_song();
        let n = s.instruments.len();
        apply(&mut s, 0, &Choice::Gm(33));
        assert_eq!((s.tracks[0].program, s.tracks[0].instrument, s.instruments.len()), (33, None, n));
        // a shared sf2 instrument: a copy with the new program
        apply(&mut s, 1, &Choice::Gm(48));
        let id = s.tracks[1].instrument.unwrap();
        assert_ne!(id, 0);
        assert_eq!(s.instrument(id).unwrap().get("program"), Some("48"));
        assert_eq!(s.instrument(0).unwrap().get("program"), Some("0"), "Pad keeps the piano");
        assert_eq!(s.tracks[2].instrument, Some(0));
        // now unshared: edited in place, renamed after the program
        apply(&mut s, 2, &Choice::Gm(19));
        assert_eq!(s.tracks[2].instrument, Some(0));
        assert_eq!(s.instrument(0).unwrap().get("program"), Some("19"));
        assert_eq!(s.instrument(0).unwrap().name, score::notes::gm_name(19));
        assert!(is_current(&s, 2, &Choice::Gm(19)));
        // a melodic program on the drum track moves it off channel 10
        apply(&mut s, 3, &Choice::Gm(0));
        assert!(!s.tracks[3].is_percussion());
        assert!(s.tracks.iter().enumerate().all(|(j, t)| j == 3 || t.channel != s.tracks[3].channel));
        apply(&mut s, 3, &Choice::GmDrums);
        assert!(s.tracks[3].is_percussion() && is_current(&s, 3, &Choice::GmDrums));
        // a chip track picking GM drops the chip sound
        s.tracks[0].instrument = Some(1);
        apply(&mut s, 0, &Choice::Gm(81));
        assert_eq!((s.tracks[0].instrument, s.tracks[0].program), (None, 81));
    }

    #[test]
    fn midi_out_without_a_port_asks_first() {
        assert!(needs_confirm(&Choice::MidiOut, false));
        assert!(!needs_confirm(&Choice::MidiOut, true));
        assert!(!needs_confirm(&Choice::Gm(0), false));
        let mut s = gm_song();
        apply(&mut s, 0, &Choice::MidiOut);
        let ins = s.instrument_for_track(&s.tracks[0]).unwrap();
        assert_eq!((ins.get("midi"), ins.get("channel"), ins.get("program")), (Some("out"), Some("0"), Some("80")));
        assert_eq!(kind_tag(Some(ins)), "MIDI");
    }

    fn app() -> (engine::AudioEngine, App) {
        let (eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.load_song(gm_song(), None, String::new());
        (eng, app)
    }

    #[test]
    fn use_is_one_undo_step_named_after_track_and_sound() {
        let (mut eng, mut app) = app();
        app.open_picker(1);
        assert_eq!(app.selected, Some(1), "the edited track becomes the selected one");
        assert_eq!(app.picker.as_ref().unwrap().cat, Category::Song);
        assert_eq!(app.picker_use(), UseOutcome::Nothing, "nothing chosen yet");
        let lead = rows(app.doc.song(), 1, &[], false).into_iter().find(|r| r.cat == Category::Chips && r.label == "Lead 50%").unwrap();
        app.picker_choose(lead.choice, false);
        app.picker_audition(); // a preview, not an edit
        assert!(!app.doc.can_undo());
        // the preview is what plays: Keys has a SoundFont sound and no
        // SoundFont is loaded here, so only the chip preview can sound
        app.audition(1, 60);
        let mut buf = vec![0f32; 512];
        let mut peak = 0f32;
        for _ in 0..20 {
            eng.render(&mut buf);
            peak = buf.iter().fold(peak, |m, v| m.max(v.abs()));
        }
        assert!(peak > 0.01, "audition of the preview is silent: {peak}");
        assert_eq!(app.picker_use(), UseOutcome::Applied);
        assert!(app.picker.is_none());
        assert_eq!(app.doc.undo_labels().next(), Some("sound of Keys: Lead 50%"));
        assert_eq!(app.doc.undo_labels().count(), 1);
        assert_eq!(kind_tag(app.doc.song().instrument_for_track(&app.doc.song().tracks[1])), "NES");
        // cancel changes nothing
        app.open_picker(0);
        app.picker_choose(Choice::New { name: "Pluck".into(), params: owned(&[("chip", "nes"), ("voice", "pulse")]) }, true);
        app.picker_cancel();
        assert_eq!(app.doc.song().tracks[0].instrument, None);
        // the document's song is back in the engine: Lead is GM again, silent without a SoundFont
        app.handle.send(engine::Command::Panic);
        for _ in 0..40 {
            eng.render(&mut buf);
        }
        app.audition(0, 60);
        let mut peak = 0f32;
        for _ in 0..20 {
            eng.render(&mut buf);
            peak = buf.iter().fold(peak, |m, v| m.max(v.abs()));
        }
        assert!(peak < 0.001, "the preview outlived Cancel: {peak}");
        assert_eq!(app.doc.undo_labels().count(), 1);
    }

    #[test]
    fn ctrl_i_opens_the_picker_on_the_selected_track_and_escape_closes_it() {
        use egui_sdl2_gl::sdl2::keyboard::{Keycode, Mod, Scancode};
        let (_eng, mut app) = app();
        app.selected = Some(3);
        app.key_down(Scancode::I, Some(Keycode::I), Mod::LCTRLMOD, false);
        let st = app.picker.as_ref().expect("open");
        assert_eq!((st.track, st.cat), (3, Category::Gm), "a GM drum track opens on General MIDI");
        app.key_down(Scancode::Escape, Some(Keycode::Escape), Mod::NOMOD, false);
        assert!(app.picker.is_none());
    }

    #[test]
    fn midi_out_use_waits_for_the_confirmation() {
        let (_eng, mut app) = app();
        app.open_picker(0);
        app.picker_choose(Choice::MidiOut, false);
        assert_eq!(app.picker_use(), UseOutcome::Confirm);
        assert!(app.picker.as_ref().unwrap().confirm_silent);
        assert!(!app.doc.can_undo());
        // choosing something else drops the yes
        app.picker_choose(Choice::Gm(1), false);
        assert!(!app.picker.as_ref().unwrap().confirm_silent);
        app.picker_choose(Choice::MidiOut, false);
        assert_eq!(app.picker_use(), UseOutcome::Confirm);
        assert_eq!(app.picker_use(), UseOutcome::Applied);
        assert_eq!(app.doc.undo_labels().next(), Some("sound of Lead: MIDI out"));
    }
}
