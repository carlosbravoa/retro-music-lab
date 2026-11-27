//! Interactive tutorials: a small window that walks the user through one
//! feature at a time. Every step has a `done` check against the live app
//! state, so the step ticks itself off when the user actually did it.

use crate::theme::{self, ACCENT, OK, TEXT_DIM};
use crate::ui::RightTab;
use crate::App;
use egui::{Align2, RichText, Vec2};
use score::Track;

pub struct Step {
    pub title: &'static str,
    pub text: &'static str,
    /// Runs once when the step becomes current (select a tab, note a baseline).
    pub prepare: fn(&mut App),
    pub done: fn(&App) -> bool,
}

pub struct Tutorial {
    pub id: &'static str,
    pub title: &'static str,
    pub blurb: &'static str,
    pub minutes: u8,
    /// Anchor of the matching section of `docs/manual.md`, linked from the
    /// last step.
    pub manual: &'static str,
    pub steps: Vec<Step>,
}

/// Where the manual lives online (the tutorials' last step links to it).
pub const MANUAL_URL: &str = "https://github.com/carlosbravoa/chipsmith/blob/main/docs/manual.md";

#[derive(Default)]
pub struct TutorialState {
    /// (tutorial index, step index)
    pub active: Option<(usize, usize)>,
    /// Numbers captured by `prepare` so `done` can detect a change.
    pub baseline: usize,
    pub baseline_str: String,
    /// The transport ran since the step started.
    pub played: bool,
    /// A piano key was pressed since the step started.
    pub keys_played: bool,
    /// An export dialog completed since the step started.
    pub exported: bool,
    pub completed: Vec<String>,
}

// ------------------------------------------------------------------ helpers

fn drums(app: &App) -> Option<&Track> {
    app.doc.song().tracks.iter().find(|t| t.is_percussion())
}

fn selected(app: &App) -> Option<&Track> {
    app.selected.and_then(|i| app.doc.song().tracks.get(i))
}

fn drum_notes(app: &App) -> usize {
    drums(app).map(|t| t.notes.len()).unwrap_or(0)
}

fn selected_notes(app: &App) -> usize {
    selected(app).map(|t| t.notes.len()).unwrap_or(0)
}

fn undo_depth(app: &App) -> usize {
    app.doc.undo_labels().count()
}

/// Parameters of the selected track's instrument, as one string.
fn inst_sig(app: &App) -> String {
    let song = app.doc.song();
    selected(app)
        .and_then(|t| song.instrument_for_track(t))
        .map(|i| i.params.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

fn nop(_: &mut App) {}
fn always(_: &App) -> bool {
    true
}
fn note_drums(app: &mut App) {
    app.tut.baseline = drum_notes(app);
}
fn note_selected(app: &mut App) {
    app.tut.baseline = selected_notes(app);
}
fn note_undo(app: &mut App) {
    app.tut.baseline = undo_depth(app);
}
fn note_inst(app: &mut App) {
    app.tut.baseline_str = inst_sig(app);
    app.uist.tab = Some(RightTab::Sound);
}
fn assist_tab(app: &mut App) {
    app.uist.tab = Some(RightTab::Assist);
}

// ---------------------------------------------------------------- content

pub fn tutorials() -> Vec<Tutorial> {
    vec![
        Tutorial {
            id: "first-beat",
            title: "Your first beat",
            blurb: "Drums from a pattern, by hand and live; loop, fill, save.",
            minutes: 5,
            manual: "writing-drums-and-notes",
            steps: vec![
                Step {
                    title: "Start a song",
                    text: "Pick a chip on the start page (NES is a good first choice). Every new song comes with three tracks: Lead, Bass and Drums, each with a sound that fits the chip.",
                    prepare: nop,
                    done: |a| !a.doc.song().tracks.is_empty(),
                },
                Step {
                    title: "Select the Drums track",
                    text: "In the Tracks list on the left, click Drums. The selected track is the one you play with the keyboard and record into; the button under its name shows its kit and opens the sound picker. The keyboard at the bottom now plays drums: tap Z for the kick, X for the snare.",
                    prepare: nop,
                    done: |a| selected(a).map(|t| t.is_percussion()).unwrap_or(false),
                },
                Step {
                    title: "Hear the tempo",
                    text: "Turn on Click in the transport bar, then press Space to play. The metronome ticks at the song tempo; drag the bpm box to change it. Press Space again to stop.",
                    prepare: nop,
                    done: |a| a.metronome && a.tut.played,
                },
                Step {
                    title: "Write a drum pattern",
                    text: "Open the Assist tab on the right. Under Drums pick a style (rock to start), make sure Bars says 1 to 4, and click Write pattern. Kick, snare and hi-hats appear in the roll; the names are on the left edge.",
                    prepare: |a| {
                        assist_tab(a);
                        a.assist.bars = (1, 4);
                        note_drums(a);
                    },
                    done: |a| drum_notes(a) >= a.tut.baseline + 12,
                },
                Step {
                    title: "Loop it",
                    text: "Turn on Loop (Ctrl+L) and press Space. The four bars repeat so you can listen while you change things. Leave it looping if you like.",
                    prepare: nop,
                    done: |a| a.looping && a.tut.played,
                },
                Step {
                    title: "Add a hit by hand",
                    text: "Click an empty spot in the roll to add a note on the grid: the row is the drum, the column the time. Add an open hi-hat (HiHatO) on the last eighth of bar 4. Drag a note to move it, drag its right edge to stretch it, Delete removes it.",
                    prepare: note_drums,
                    done: |a| drum_notes(a) > a.tut.baseline,
                },
                Step {
                    title: "Fill before the repeat",
                    text: "Press End to put the playhead in the last bar, then in the Assist tab click Fill in: it writes a one-bar drum fill in the playhead's bar so the loop leads back into itself. Click again to try the next variant; Ctrl+Z undoes any of them.",
                    prepare: |a| {
                        assist_tab(a);
                        note_undo(a);
                    },
                    // the fill goes in the playhead's bar, wherever that is
                    done: |a| undo_depth(a) > a.tut.baseline && a.doc.undo_labels().next().map(|l| l.starts_with("fill in")).unwrap_or(false),
                },
                Step {
                    title: "Play hi-hats live",
                    text: "With Loop on, press the red ● (Ctrl+R). After one bar of count-in, tap G (closed hat) on every eighth, or J for the open hat; Z is the kick and X the snare. Each key on the keyboard at the bottom shows its drum; grey keys have no sound in this kit. Every pass over the loop adds what you played. Press ● again to stop.",
                    prepare: |a| {
                        a.keymap.octave = 0;
                        note_drums(a);
                    },
                    done: |a| !a.recording && drum_notes(a) > a.tut.baseline,
                },
                Step {
                    title: "Save",
                    text: "Press Ctrl+S and choose a name. Songs are .score files: plain text you can read, edit by hand or hand to a coding agent. That is a beat; next, record a melody over it.",
                    prepare: nop,
                    done: |a| a.doc.path.is_some() && !a.doc.dirty,
                },
            ],
        },
        Tutorial {
            id: "melody",
            title: "Record a melody",
            blurb: "Play in key, record, quantize, edit notes.",
            minutes: 5,
            manual: "recording",
            steps: vec![
                Step {
                    title: "Select the Lead track",
                    text: "Open or start a song and click Lead in the Tracks list. A melodic track is what you need for this tutorial.",
                    prepare: nop,
                    done: |a| selected(a).map(|t| !t.is_percussion()).unwrap_or(false),
                },
                Step {
                    title: "Play the keys",
                    text: "The computer keyboard is a piano: Z to M is one octave, Q to P the octave above, sharps on the row above each. The strip at the bottom shows which key is which. Press a few keys to hear the lead sound.",
                    prepare: |a| a.keymap.octave = 0,
                    done: |a| a.tut.keys_played,
                },
                Step {
                    title: "Stay in key",
                    text: "Turn on Snap key in the transport bar (Ctrl+K). The song key is shown next to it. What you hear is always the key you press; Snap key acts on what is written: a note you click in the roll or step in lands on the nearest note of the key, and a recording moves into the key when you stop it, the moved notes outlined for a few seconds (Ctrl+Z gives back what you played). Snap time, on by default, does the same for timing. Chord (Ctrl+H) goes further: one key plays a whole chord.",
                    prepare: nop,
                    done: |a| a.snap_key,
                },
                Step {
                    title: "Record",
                    text: "Turn Loop off (Ctrl+L) so the song can grow, press ● and play a short melody after the count-in. Press ● again to stop; the notes land in the Lead track, moved onto the grid (and into the key with Snap key on) right after you stop.",
                    prepare: |a| {
                        a.looping = false;
                        a.apply_loop();
                        note_selected(a);
                    },
                    done: |a| !a.recording && selected_notes(a) > a.tut.baseline,
                },
                Step {
                    title: "Tidy the timing",
                    text: "Open the Assist tab and click Quantize under Timing. Every note of the selected track moves onto the grid chosen in the transport bar (Grid 1/16), the same as Snap time does to a recording, for notes written with it off or before. Humanize does the opposite, Strict makes it sound like a real game soundtrack. Ctrl+Z if it was better before.",
                    prepare: assist_tab,
                    done: |a| {
                        let q = a.quant.ticks().max(1);
                        selected(a).map(|t| !t.notes.is_empty() && t.notes.iter().all(|n| n.start % q == 0)).unwrap_or(false)
                    },
                },
                Step {
                    title: "Edit in the roll",
                    text: "Drag a note up or down to change its pitch, its right edge to change its length. Drag a box on empty space (or Ctrl+click) to select several, then drag one of them to move them all; Ctrl+C and Ctrl+V copy and paste, Ctrl+D duplicates, Delete removes. Right-click a note for chip effects. Change at least one note.",
                    prepare: note_undo,
                    done: |a| undo_depth(a) > a.tut.baseline,
                },
                Step {
                    title: "Done",
                    text: "You can also enter notes without playing: Step (Ctrl+E) writes a note at the playhead for each key you press and advances by the grid. Next: Bass and chords with Assist.",
                    prepare: nop,
                    done: always,
                },
            ],
        },
        Tutorial {
            id: "accompany",
            title: "Bass and chords with Assist",
            blurb: "A chord progression becomes bass and comp tracks; harmony checks.",
            minutes: 4,
            manual: "assist",
            steps: vec![
                Step {
                    title: "Write a progression",
                    text: "Open the Assist tab. In the Accompaniment box type chords such as Am F C G, or roman numerals in the song key such as i VI III VII (use | to put two chords in one bar). Set Bars 1 to 8 and click Generate bass + comp.",
                    prepare: |a| {
                        assist_tab(a);
                        a.assist.bars = (1, 8);
                    },
                    done: |a| a.doc.song().tracks.iter().any(|t| t.name.to_lowercase().contains("comp") && !t.notes.is_empty()),
                },
                Step {
                    title: "Listen",
                    text: "Turn on Loop and press Space. Bass follows the chord roots, Comp plays the chords in the chip's way (an arpeggio on a chip with few voices).",
                    prepare: nop,
                    done: |a| a.tut.played,
                },
                Step {
                    title: "Change the feel",
                    text: "Pick another bass style (walking, octaves) or comp style (arp16, stabs, pad) and click Generate bass + comp again; the two tracks are rewritten for the same bars.",
                    prepare: |a| a.tut.baseline_str = format!("{}/{}", a.assist.bass_style, a.assist.comp_style),
                    done: |a| format!("{}/{}", a.assist.bass_style, a.assist.comp_style) != a.tut.baseline_str,
                },
                Step {
                    title: "Check the harmony",
                    text: "Under Harmony click Detect key. Retro Music Lab names the key, labels the chord of every bar above the roll and outlines notes that are outside the key. Snap strong beats moves notes on beats 1 and 3 of the selected track onto chord tones.",
                    prepare: nop,
                    done: |a| a.assist.harmony.is_some(),
                },
                Step {
                    title: "Done",
                    text: "The Vary menu in the Sections strip makes variations of any track or section: transpose, diatonic steps, octave, invert, thin, retrograde, accents. Counter-line writes a second melody that answers the first.",
                    prepare: nop,
                    done: always,
                },
            ],
        },
        Tutorial {
            id: "sound",
            title: "Shape a sound",
            blurb: "Templates, envelope, waveform, vibrato, your preset library.",
            minutes: 4,
            manual: "sounds",
            steps: vec![
                Step {
                    title: "Pick a melodic track",
                    text: "Click Lead (or any non-drum track) in the Tracks list, then open the Sound tab on the right. Everything on it changes the sound of the selected track.",
                    prepare: |a| a.uist.tab = Some(RightTab::Sound),
                    done: |a| a.tab() == RightTab::Sound && selected(a).map(|t| !t.is_percussion()).unwrap_or(false),
                },
                Step {
                    title: "Try a template",
                    text: "Click the sound button under the track's name (or Change sound… at the top of the Sound tab). Under Chips, click a template for the chip, for example Pluck or Arp chord, then Audition to hear it and Use to put it on the track; play a few keys.",
                    prepare: |a| a.tut.baseline = a.doc.song().instruments.len(),
                    done: |a| a.doc.song().instruments.len() > a.tut.baseline,
                },
                Step {
                    title: "Envelope",
                    text: "Drag the Attack, Decay, Sustain and Release sliders and watch the curve. Attack is how fast the note starts, Decay how fast it falls to the Sustain level, Release how long it rings after the key is up. Audition plays a note with the current settings.",
                    prepare: note_inst,
                    done: |a| inst_sig(a) != a.tut.baseline_str,
                },
                Step {
                    title: "Timbre",
                    text: "Change what the chip is actually doing: Duty on NES and Game Boy (12 is thin, 50 is hollow), the waveform and pulse width on the C64, the distortion on POKEY. Vibrato with rate 5 to 6 Hz and a small depth makes a lead sing.",
                    prepare: note_inst,
                    done: |a| inst_sig(a) != a.tut.baseline_str,
                },
                Step {
                    title: "Save it as a preset",
                    text: "Give the instrument a name in the name box and click Save preset. It goes to your library and appears in the sound picker under My presets in every song. File > Save as template keeps a whole set of instruments and tracks.",
                    prepare: |a| a.tut.baseline = crate::library::list_presets().len(),
                    done: |a| crate::library::list_presets().len() > a.tut.baseline,
                },
            ],
        },
        Tutorial {
            id: "arrange",
            title: "Arrange and export",
            blurb: "Sections, copies, variations, MIDI and WAV export.",
            minutes: 4,
            manual: "arranging",
            steps: vec![
                Step {
                    title: "Mark a section",
                    text: "In the Sections strip above the roll, type a name such as A and click + section. It covers the bar range shown in the Assist tab (set Bars 1 to 4 first if you want a shorter one). Sections label the roll and can be looped, moved and varied as a block.",
                    prepare: |a| a.tut.baseline = a.doc.song().sections.len(),
                    done: |a| a.doc.song().sections.len() > a.tut.baseline,
                },
                Step {
                    title: "Duplicate it",
                    text: "Click the section name, then Dup. The bars of every track are copied right after the section and later material moves to the right. The < > after bars move a section's bars earlier or later. To hear a section again later without copying it, use Play again: the Order row under the sections lists what plays when.",
                    prepare: |a| a.tut.baseline = a.doc.song().length_bars() as usize,
                    done: |a| a.doc.song().length_bars() as usize > a.tut.baseline,
                },
                Step {
                    title: "Make the copy different",
                    text: "Select the new section, select the Lead track, open Vary and pick a variation, for example an octave up or thin. Ctrl+Z undoes it if it does not work.",
                    prepare: note_undo,
                    done: |a| undo_depth(a) > a.tut.baseline,
                },
                Step {
                    title: "Export",
                    text: "File > Export MIDI writes a standard MIDI file for other programs or a hardware synth; File > Export > Audio renders the sound (FLAC, WAV and, on the desktop, MP3 and OGG). The .score file stays the master copy.",
                    prepare: nop,
                    done: |a| a.tut.exported,
                },
                Step {
                    title: "Done",
                    text: "With the app running, a coding agent can edit the same song through its MCP server (Help > About shows the address). Have fun.",
                    prepare: nop,
                    done: always,
                },
            ],
        },
    ]
}

/// A step's text on a touch screen, where it differs: the pads and the
/// on-screen piano instead of the PC keyboard, buttons instead of shortcuts.
pub fn touch_text(tutorial: &str, step: usize) -> Option<&'static str> {
    Some(match (tutorial, step) {
        ("first-beat", 1) => "In the Tracks list on the left, tap Drums. The selected track is the one you play and record into; the button under its name shows its kit (tap it to pick another). The pads above the piano play drums (Kick, Snare and the hats are on the bottom rows); the piano plays them too.",
        ("first-beat", 2) => "Turn on Click in the transport bar, then tap ▶. The metronome ticks at the song tempo; drag the bpm box to change it. Tap ■ to stop.",
        ("first-beat", 4) => "Turn on Loop and tap ▶. The four bars repeat so you can listen while you change things. Leave it looping if you like.",
        ("first-beat", 5) => "Tap an empty spot in the roll to add a note on the grid: the row is the drum, the column the time. Add an open hi-hat (HiHatO) on the last eighth of bar 4. Drag a note to move it, drag its right edge to stretch it; long-press it for Delete.",
        ("first-beat", 7) => "With Loop on, tap the red ●. After one bar of count-in, tap the closed hat pad on every eighth, with the Kick and Snare pads if you like; several fingers work at once. Every pass over the loop adds what you played. Tap ● again to stop.",
        ("first-beat", 8) => "Tap File > Save and choose a name. Songs are .score files: plain text you can read, edit by hand or hand to a coding agent. That is a beat; next, record a melody over it.",
        ("sound", 1) => "Tap the sound button under the track's name (or Change sound… at the top of the Sound tab). Under Chips, tap a template for the chip, for example Pluck or Arp chord: it plays at once. Tap Use to put it on the track, then play a few keys.",
        ("melody", 1) => "The strip at the bottom is a piano: tap keys to hear the lead sound, slide to glide, use several fingers for chords. ◀ ▶ at its ends move an octave.",
        ("melody", 2) => "Turn on Scale in the transport bar. The song key is shown next to it; the pads' Scale bank plays only notes of that key. Chord goes further: one key plays a whole chord.",
        ("melody", 3) => "Turn Loop off so the song can grow, tap ● and play a short melody on the piano after the count-in. Tap ● again to stop; the notes land in the Lead track.",
        _ => return None,
    })
}

/// The text a step shows on this device.
fn step_text(tutorial: &str, step: usize, s: &Step) -> &'static str {
    if crate::platform::touch_first() {
        touch_text(tutorial, step).unwrap_or(s.text)
    } else {
        s.text
    }
}

// ----------------------------------------------------------------- driver

impl App {
    pub fn start_tutorial(&mut self, index: usize) {
        if index >= tutorials().len() {
            return;
        }
        self.tut.active = Some((index, 0));
        self.begin_step();
        self.uist.show_help = false;
    }

    pub fn start_tutorial_by_id(&mut self, id: &str) {
        if let Some(i) = tutorials().iter().position(|t| t.id == id) {
            self.start_tutorial(i);
        }
    }

    fn begin_step(&mut self) {
        let Some((ti, si)) = self.tut.active else { return };
        self.tut.played = false;
        self.tut.keys_played = false;
        self.tut.exported = false;
        let prepare = tutorials()[ti].steps[si].prepare;
        prepare(self);
    }

    /// Called every frame.
    pub fn poll_tutorial(&mut self) {
        if self.tut.active.is_none() {
            return;
        }
        if self.handle.status.is_playing() {
            self.tut.played = true;
        }
    }

    /// The current step's check passes.
    pub fn tutorial_done(&self) -> bool {
        let Some((ti, si)) = self.tut.active else { return false };
        (tutorials()[ti].steps[si].done)(self)
    }

    /// Next (or Finish on the last step); also what skip does.
    pub fn tutorial_next(&mut self) {
        let Some((ti, si)) = self.tut.active else { return };
        let tuts = tutorials();
        if si + 1 < tuts[ti].steps.len() {
            self.tut.active = Some((ti, si + 1));
            self.begin_step();
        } else {
            self.finish_tutorial(tuts[ti].id);
        }
    }

    fn finish_tutorial(&mut self, id: &str) {
        if !self.tut.completed.iter().any(|c| c == id) {
            self.tut.completed.push(id.to_string());
            self.settings.tutorials_done = self.tut.completed.clone();
            self.settings.save();
        }
        self.tut.active = None;
        self.set_status("Tutorial complete. Help > Tutorials has the others.");
    }

    pub fn tutorial_window(&mut self, ctx: &egui::Context) {
        let Some((ti, si)) = self.tut.active else { return };
        let tuts = tutorials();
        let t = &tuts[ti];
        let step = &t.steps[si];
        let n = t.steps.len();
        let done = (step.done)(self);
        let mut open = true;
        let mut next = false;
        let mut back = false;
        let mut skip = false;
        egui::Window::new(RichText::new(format!("Tutorial: {}", t.title)).strong())
            .id(egui::Id::new("tutorial"))
            .open(&mut open)
            .collapsible(true)
            .resizable(false)
            .default_width(330.0)
            .anchor(Align2::LEFT_BOTTOM, Vec2::new(12.0, if self.uist.show_keys && !self.doc.song().tracks.is_empty() { -(46.0 + crate::keyboard_strip::height(self)) } else { -36.0 }))
            .show(ctx, |ui| {
                ui.set_width(330.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Step {} of {n}", si + 1)).small().color(TEXT_DIM));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (r, p) = ui.allocate_painter(Vec2::new(120.0, 6.0), egui::Sense::hover());
                        p.rect_filled(r.rect, 3, theme::BORDER);
                        let w = r.rect.width() * (si as f32 + if done { 1.0 } else { 0.0 }) / n as f32;
                        p.rect_filled(egui::Rect::from_min_size(r.rect.min, Vec2::new(w, r.rect.height())), 3, ACCENT);
                    });
                });
                ui.add_space(6.0);
                ui.label(RichText::new(step.title).size(16.0).strong());
                ui.add_space(4.0);
                ui.label(RichText::new(step_text(t.id, si, step)).color(theme::TEXT));
                if si + 1 == n {
                    // the last step: where to read more (opens the browser)
                    ui.add_space(4.0);
                    let section = t.manual.replace('-', " ");
                    ui.hyperlink_to(RichText::new(format!("Manual: {section}")).small(), format!("{MANUAL_URL}#{}", t.manual)).on_hover_text("docs/manual.md in the source; opens in the browser");
                }
                ui.add_space(10.0);
                if done {
                    ui.label(RichText::new("✓ Done").color(OK).strong());
                } else {
                    ui.label(RichText::new("○ Waiting for you...").color(TEXT_DIM));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(si > 0, egui::Button::new("Back")).clicked() {
                        back = true;
                    }
                    let last = si + 1 == n;
                    let label = if last { "Finish" } else { "Next" };
                    if ui.add_enabled(done, egui::Button::new(RichText::new(label).strong()).fill(if done { theme::faint(ACCENT, 90) } else { theme::PANEL_2 })).clicked() {
                        next = true;
                    }
                    if !done && !last && ui.small_button("skip").on_hover_text("Go on without doing this step").clicked() {
                        skip = true;
                    }
                });
            });
        drop(tuts);
        if !open {
            self.tut.active = None;
            self.set_status("Tutorial closed (Help > Tutorials to resume)");
            return;
        }
        if back && si > 0 {
            self.tut.active = Some((ti, si - 1));
            self.begin_step();
        } else if next || skip {
            self.tutorial_next();
        }
    }

    /// Menu entries (Help > Tutorials) and the welcome page list share this.
    pub fn tutorial_list(&mut self, ui: &mut egui::Ui, big: bool) {
        let tuts = tutorials();
        let mut start = None;
        for (i, t) in tuts.iter().enumerate() {
            let done = self.tut.completed.iter().any(|c| c == t.id);
            let mark = if done { "✓ " } else { "" };
            if big {
                ui.horizontal(|ui| {
                    let w = 440.0_f32.min(ui.available_width());
                    ui.add_space((ui.available_width() - w).max(0.0) / 2.0);
                    if ui.link(RichText::new(format!("{mark}{}", t.title)).size(14.0).color(if done { OK } else { theme::ACCENT_2 })).on_hover_text(t.blurb).clicked() {
                        start = Some(i);
                    }
                    ui.label(RichText::new(format!("{} min · {}", t.minutes, t.blurb)).small().color(TEXT_DIM));
                });
            } else if ui.button(format!("{mark}{}   ({} min)", t.title, t.minutes)).on_hover_text(t.blurb).clicked() {
                start = Some(i);
                ui.close();
            }
        }
        if let Some(i) = start {
            self.start_tutorial(i);
        }
    }
}
