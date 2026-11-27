//! Song-building actions on [`App`] (tempo changes, echo) and the small UI
//! pieces several places share. The actions stay out of `show()` so they can
//! be tested without a window.

use crate::roll::fmt_bpm;
use crate::theme::TEXT_DIM;
use crate::App;
use egui::{RichText, Vec2};
use score::expand::Echo;
use score::{Tick, TimeSig};

/// Beats as a short number: `1`, `1.5`.
fn fmt_beats(b: f64) -> String {
    if (b - b.round()).abs() < 1e-9 { format!("{b:.0}") } else { format!("{b}") }
}

/// Echo a new echo starts with: a dotted eighth, half as loud, once.
pub const DEFAULT_ECHO: Echo = Echo { beats: 0.75, vol: 50.0, repeats: 1 };

impl App {
    /// Place or change (`Some(bpm)`) or remove (`None`) the tempo change at
    /// `tick` as one undo step (`"tempo 170 at bar 13"`). Tick 0 sets the
    /// start tempo; it cannot be removed.
    pub fn set_tempo_change(&mut self, tick: Tick, bpm: Option<f64>) {
        let song = self.doc.song();
        let pos = score::write::fmt_pos(song, tick);
        let bar = song.bar_beat(tick).0;
        let at = if song.bar_beat(tick).1 == 1.0 { format!("bar {bar}") } else { pos };
        match bpm {
            Some(b) => {
                let b = b.clamp(20.0, 400.0);
                if song.tempos.iter().any(|t| t.tick == tick && (t.bpm - b).abs() < 1e-9) {
                    return;
                }
                let label = format!("tempo {} at {at}", fmt_bpm(b));
                self.doc.edit(label.clone(), |s| s.set_tempo_at(tick, b));
                self.set_status(format!("Tempo {} bpm from {at}", fmt_bpm(b)));
            }
            None => {
                if tick == 0 || !song.tempos.iter().any(|t| t.tick == tick) {
                    return;
                }
                self.doc.edit(format!("remove tempo at {at}"), |s| {
                    s.remove_tempo_at(tick);
                });
                self.set_status(format!("Tempo change at {at} removed"));
            }
        }
    }

    /// Bars from written bar `bar` on get signature `sig` (bar 1: the
    /// header's), as one undo step; the music keeps its ticks and the bar
    /// lines after it move. The status line says what moved.
    pub fn set_time_sig(&mut self, bar: u32, sig: TimeSig) {
        let bar = bar.max(1);
        let what = if bar == 1 { format!("Time signature {sig} from bar 1") } else { format!("Time signature {sig} from bar {bar}") };
        self.time_sig_edit(bar, sig, what);
    }

    /// [`App::set_time_sig`] with the status line's first words.
    fn time_sig_edit(&mut self, bar: u32, sig: TimeSig, what: String) {
        let song = self.doc.song();
        let mut probe = song.clone();
        let said = probe.set_time_sig_at(bar, sig);
        if probe.time_sig == song.time_sig && probe.time_changes == song.time_changes && probe.sections == song.sections {
            return;
        }
        let label = if bar == 1 { format!("time signature {sig}") } else { format!("time {sig} at bar {bar}") };
        let gone = bar > 1 && !probe.time_changes.iter().any(|c| c.bar == bar);
        self.doc.edit(label, |s| *s = probe);
        let what = if gone { format!("Bar {bar} continues the bars before it ({sig}): no change there now") } else { what };
        let rest = if said.is_empty() { " (notes keep their place, the bar lines after it move)".to_string() } else { format!("; {}", said.join("; ")) };
        self.set_status(format!("{what}{rest}"));
    }

    /// Remove the TIME line at written bar `bar`: its bars take the
    /// signature before it. One undo step.
    pub fn remove_time_sig(&mut self, bar: u32) {
        if bar < 2 || !self.doc.song().time_changes.iter().any(|c| c.bar == bar) {
            return;
        }
        let before = self.doc.song().sig_at_bar(bar - 1);
        let mut said = Vec::new();
        self.doc.edit(format!("remove time change at bar {bar}"), |s| said = s.remove_time_sig_at(bar).unwrap_or_default());
        let rest = if said.is_empty() { String::new() } else { format!("; {}", said.join("; ")) };
        self.set_status(format!("Time change at bar {bar} removed: it is {before} from there{rest}"));
    }

    /// The signature in force at the playhead becomes `sig`: the header's
    /// or the last TIME line before the playhead (the transport's control).
    pub fn set_time_sig_at_playhead(&mut self, sig: TimeSig) {
        let song = self.doc.song();
        let run = song.run_of_bar(song.bar_at(self.play_pos()));
        let what = if run.bar > 1 {
            format!("Time signature {sig} from bar {} (the change in force at the playhead)", run.bar)
        } else if song.has_time_changes() {
            format!("Time signature {sig} from bar 1 (the song's, in force at the playhead; later changes stay)")
        } else {
            format!("Time signature {sig}")
        };
        self.time_sig_edit(run.bar, sig, what);
    }

    /// Make bar 1 a pickup of `beats` quarter notes (0 removes it), one
    /// undo step; see [`engine::arrange::set_pickup`].
    pub fn set_pickup_beats(&mut self, beats: f64) {
        let ticks = (beats.max(0.0) * score::PPQ as f64).round() as Tick;
        let old = engine::arrange::pickup_ticks(self.doc.song());
        if ticks == old {
            return;
        }
        let mut probe = self.doc.song().clone();
        if let Err(e) = engine::arrange::set_pickup(&mut probe, ticks) {
            return self.set_status(format!("No pickup of {beats} beats: {e}"));
        }
        let label = if ticks == 0 { "remove pickup".to_string() } else { format!("pickup {}", probe.time_sig) };
        self.doc.edit(label, |s| *s = probe);
        self.set_status(match (old, ticks) {
            (_, 0) => "Pickup removed: the song starts on a full bar".to_string(),
            (0, _) => format!("Pickup of {} beats ({}) put in front: everything moved one bar on, the first full bar is bar 2", fmt_beats(beats), self.doc.song().time_sig),
            _ => format!("Pickup is {} beats ({}) now: the music after it moved with its end", fmt_beats(beats), self.doc.song().time_sig),
        });
    }

    /// Set (`Some`) or clear (`None`) track `ti`'s echo. Slider-like edits
    /// within a second share one undo step.
    pub fn set_echo(&mut self, ti: usize, echo: Option<Echo>) {
        if ti >= self.doc.song().tracks.len() {
            return;
        }
        self.doc.edit_coalesced("echo", |s| {
            let a = &mut s.tracks[ti].attrs;
            a.retain(|(k, _)| !matches!(k.as_str(), "echo" | "echo_vol" | "echo_n"));
            if let Some(e) = echo {
                a.push(("echo".into(), score::write::fmt_beats(e.beats).trim_end_matches('0').trim_end_matches('.').to_string()));
                if (e.vol - 50.0).abs() > 0.5 {
                    a.push(("echo_vol".into(), format!("{:.0}", e.vol)));
                }
                if e.repeats != 1 {
                    a.push(("echo_n".into(), e.repeats.to_string()));
                }
            }
        });
    }

    /// Write track `ti`'s echo into it as notes and clear the echo, as one
    /// undo step.
    pub fn freeze_echo(&mut self, ti: usize) {
        let Some(tr) = self.doc.song().tracks.get(ti) else { return };
        if Echo::of(tr).is_none() {
            self.set_status("This track has no echo to freeze");
            return;
        }
        let n = score::expand::echo_notes(tr, self.doc.song().end_tick()).len();
        self.doc.edit(format!("freeze echo ({n} notes)"), |s| {
            score::expand::freeze_echo(s, ti);
        });
        self.set_status(format!("Echo written as {n} notes; the echo setting is off"));
    }

    /// Replace the selected track's automation lane `param` (`volume`,
    /// `pan`) as one undo step.
    pub fn set_lane_points(&mut self, param: &str, points: Vec<(Tick, f32)>, label: &str) {
        let Some(ti) = self.selected.filter(|t| *t < self.doc.song().tracks.len()) else { return };
        if self.doc.song().automation_points(ti, param) == points.as_slice() {
            return;
        }
        self.doc.edit(label, |s| s.set_automation(ti, param, points));
    }

    /// Start of the bar the playhead is in.
    pub fn playhead_bar(&self) -> Tick {
        let song = self.doc.song();
        song.bar_start(self.play_pos())
    }
}

/// Echo settings of track `ti` (Sound tab, track menu): on/off, delay with
/// note-value shortcuts, volume, repeats, and Freeze.
pub fn echo_controls(ui: &mut egui::Ui, app: &mut App, ti: usize) {
    let Some(tr) = app.doc.song().tracks.get(ti) else { return };
    let echo = Echo::of(tr);
    let h = if crate::platform::touch_first() { 30.0 } else { 0.0 };
    let mut on = echo.is_some();
    if ui.checkbox(&mut on, "Echo").on_hover_text("Delayed, quieter copies of every note, added at playback (the written notes do not change)").changed() {
        app.set_echo(ti, on.then_some(DEFAULT_ECHO));
    }
    let Some(mut e) = echo else { return };
    let before = e;
    ui.horizontal(|ui| {
        ui.label("delay");
        ui.add(egui::DragValue::new(&mut e.beats).range(0.0625..=8.0).speed(0.01).max_decimals(3).suffix(" beats"));
        for (label, beats, tip) in [("1/8", 0.5, "an eighth note"), ("1/8.", 0.75, "a dotted eighth"), ("1/4", 1.0, "a quarter note"), ("1/4T", 2.0 / 3.0, "a quarter-note triplet")] {
            if ui.add(egui::Button::selectable((e.beats - beats).abs() < 1e-6, label).min_size(Vec2::new(h, h))).on_hover_text(tip).clicked() {
                e.beats = beats;
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label("volume");
        ui.add(egui::DragValue::new(&mut e.vol).range(1.0..=100.0).speed(0.5).max_decimals(0).suffix(" %")).on_hover_text("Each repeat's velocity, in percent of the one before");
        ui.label("repeats");
        ui.add(egui::DragValue::new(&mut e.repeats).range(1..=Echo::MAX_REPEATS).speed(0.05));
    });
    if e != before {
        app.set_echo(ti, Some(e));
    }
    if ui.add(egui::Button::new("Freeze echo to notes").min_size(Vec2::new(0.0, h))).on_hover_text("Write the echo into the track as real notes you can edit, and turn the echo off").clicked() {
        app.freeze_echo(ti);
        ui.close();
    }
    ui.label(RichText::new("The roll shows echoes faintly; they cannot be selected").small().color(TEXT_DIM));
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn app(preset: &str) -> App {
        let (_eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.load_song(engine::presets::new_song(preset), None, String::new());
        app
    }

    #[test]
    fn tempo_changes_are_labelled_undo_steps_that_round_trip() {
        let mut app = app("nes");
        let bar13 = app.doc.song().tick_of_bar(13);
        app.set_tempo_change(bar13, Some(170.0));
        assert_eq!(app.doc.undo_labels().next(), Some("tempo 170 at bar 13"));
        assert_eq!(app.doc.song().bpm_at(bar13), 170.0);
        // writer and parser keep it
        let back = score::parse_score(&score::write_score(app.doc.song())).unwrap();
        assert_eq!(back.tempos, app.doc.song().tempos);
        app.set_tempo_change(bar13, Some(170.0));
        assert_eq!(app.doc.undo_labels().count(), 1, "the same value is not a new step");
        app.set_tempo_change(bar13, None);
        assert_eq!(app.doc.undo_labels().next(), Some("remove tempo at bar 13"));
        assert_eq!(app.doc.song().tempos.len(), 1);
        app.set_tempo_change(0, None);
        assert_eq!(app.doc.song().tempos.len(), 1, "the start tempo stays");
        app.undo_steps(1);
        assert_eq!(app.doc.song().bpm_at(bar13), 170.0);
    }

    #[test]
    fn volume_points_are_undoable_and_reach_the_playable() {
        let mut app = app("nes");
        app.selected = Some(1);
        let bar = app.doc.song().bar_ticks(1);
        app.set_lane_points("volume", vec![(0, 100.0), (4 * bar, 60.0)], "volume point");
        assert_eq!(app.doc.undo_labels().next(), Some("volume point"));
        assert_eq!(app.doc.playable().volume_at(1, 2 * bar), 0.8);
        app.set_lane_points("volume", vec![(0, 100.0), (4 * bar, 60.0)], "volume point");
        assert_eq!(app.doc.undo_labels().count(), 1, "no change, no step");
        app.set_lane_points("volume", Vec::new(), "clear volume lane");
        assert!(app.doc.song().automation.is_empty());
        app.undo_steps(1);
        assert_eq!(app.doc.song().automation_points(1, "volume").len(), 2);
        // the pan lane is its own lane, with its own undo steps
        app.set_lane_points("pan", vec![(0, -100.0), (4 * bar, 100.0)], "pan point");
        assert_eq!(app.doc.undo_labels().next(), Some("pan point"));
        assert_eq!(app.doc.playable().pan_at(1, 2 * bar), 0.0);
        assert_eq!(app.doc.playable().pan_at(1, 0), -1.0);
        assert_eq!(app.doc.song().automation_points(1, "volume").len(), 2, "the volume lane is untouched");
        app.undo_steps(1);
        assert!(app.doc.song().automation_points(1, "pan").is_empty());
    }

    #[test]
    fn section_sound_swap_is_one_undo_step_and_round_trips() {
        let mut app = app("nes");
        app.load_song(engine::presets::demo_song("nes"), None, String::new());
        let bass = app.doc.song().tracks[1].instrument.unwrap();
        app.set_section_sound(1, 0, Some(bass));
        assert_eq!(app.doc.song().sections[1].instruments, vec![(0, bass)]);
        assert!(app.doc.undo_labels().next().unwrap().starts_with("section B: "));
        let back = score::parse_score(&score::write_score(app.doc.song())).unwrap();
        assert_eq!(back.sections, app.doc.song().sections);
        app.set_section_sound(1, 0, None);
        assert!(app.doc.song().sections[1].instruments.is_empty());
    }

    #[test]
    fn section_transpose_and_modulate() {
        let mut app = app("nes");
        app.load_song(engine::presets::demo_song("nes"), None, String::new());
        app.set_section_transpose(1, 2);
        assert_eq!(app.doc.song().sections[1].transpose, 2);
        let drums = app.doc.song().tracks.iter().position(|t| t.is_percussion()).unwrap();
        let drum_notes = app.doc.song().tracks[drums].notes.clone();
        let lead_before = app.doc.song().tracks[0].notes.clone();
        app.doc.edit("key", |s| s.key = Some("C major".into()));
        app.modulate_section(1, engine::theory::Key::parse("G major").unwrap());
        assert_eq!(app.doc.undo_labels().next(), Some("modulate B to G major"));
        assert_eq!(app.doc.song().tracks[drums].notes, drum_notes, "drums untouched");
        let lo = app.doc.song().tick_of_bar(5);
        let c = engine::theory::Key::parse("C major").unwrap();
        let g = engine::theory::Key::parse("G major").unwrap();
        for (a, b) in lead_before.iter().zip(&app.doc.song().tracks[0].notes) {
            assert_eq!(b.pitch, if a.start >= lo { c.modulate(a.pitch, &g) } else { a.pitch });
        }
        app.transpose_section_notes(0, 12);
        assert_eq!(app.doc.undo_labels().next(), Some("transpose A +12"));
    }

    #[test]
    fn recording_takes_the_swing_out_before_quantizing() {
        let mut app = app("nes");
        app.doc.edit("swing", |s| s.swing = 60.0);
        app.quant = Quant { div: 4, triplet: false };
        let u = PPQ as Tick / 4;
        let swung = score::expand::swing_tick(app.doc.song(), u);
        // a little after the swung off-beat sixteenth: plain rounding would say beat 2
        app.add_to_take(0, swung + u / 5, swung + u / 5 + u, 60, 100);
        assert_eq!(app.take[0].1.start, swung + u / 5, "kept as played until Stop");
        let n = app.take[0].1.clone();
        assert_eq!(app.snap_recorded_note(0, &n).start, u);
        // 0% swing: plain quantizing
        app.doc.edit("swing", |s| s.swing = 0.0);
        app.add_to_take(0, u + u / 5, 2 * u + u / 5, 60, 100);
        let n = app.take[1].1.clone();
        assert_eq!(app.snap_recorded_note(0, &n).start, u);
        // Snap time off: the note stays where it was played
        app.snap_time = false;
        assert_eq!(app.snap_recorded_note(0, &n), n);
    }

    #[test]
    fn echo_set_and_freeze_is_one_undo_step() {
        let mut app = app("nes");
        let q = PPQ as Tick;
        app.doc.edit("setup", |s| s.tracks[0].notes = vec![Note::new(0, q, 60, 100), Note::new(4 * q, q, 62, 100)]);
        app.set_echo(0, Some(score::expand::Echo { beats: 0.5, vol: 50.0, repeats: 2 }));
        let attrs = &app.doc.song().tracks[0].attrs;
        assert_eq!(score::attr(attrs, "echo"), Some("0.5"));
        assert_eq!(score::attr(attrs, "echo_vol"), None, "the default is not written");
        assert_eq!(score::attr(attrs, "echo_n"), Some("2"));
        let sounding: Vec<Note> = score::expand::sounding_notes(app.doc.song(), 0).into_iter().map(|s| s.note).collect();
        app.freeze_echo(0);
        assert!(app.doc.undo_labels().next().unwrap().starts_with("freeze echo"));
        assert_eq!(app.doc.song().tracks[0].notes, sounding);
        assert!(score::expand::Echo::of(&app.doc.song().tracks[0]).is_none());
        app.undo_steps(1);
        assert_eq!(app.doc.song().tracks[0].notes.len(), 2);
        assert!(score::expand::Echo::of(&app.doc.song().tracks[0]).is_some());
    }

    /// Wave R: a section's own key (the picker, Same as the song), Snap key
    /// in it, Modulate to… setting it, Detect key offering rather than
    /// overwriting, and the pads' Scale bank on a pentatonic key.
    #[test]
    fn section_keys_snap_modulate_and_detect() {
        crate::state_tests::scratch_config();
        use crate::key_ui::KeyPick;
        use engine::theory::Key;
        let mut app = app("gm");
        app.load_song(engine::presets::demo_song("nes"), None, String::new());
        app.doc.edit("key", |s| s.key = Some("C major".into()));
        app.apply_key_pick(Some(1), KeyPick::Set(Key::parse("E blues").unwrap()));
        assert_eq!(app.doc.song().sections[1].key.as_deref(), Some("E blues"));
        let b = app.doc.song().tick_of_bar(app.doc.song().sections[1].start_bar);
        assert_eq!(app.key_at(b).map(|k| k.name()), Some("E blues".into()));
        assert_eq!(app.key_at(0).map(|k| k.name()), Some("C major".into()));
        // Snap key writes into the section's key: Bb stays there, not in bar 1
        app.snap_key = true;
        app.selected = Some(0);
        app.roll_add_note(b, 70);
        assert!(app.doc.song().tracks[0].notes.iter().any(|n| n.start == b && n.pitch == 70), "the blue note stays");
        app.roll_add_note(0, 70);
        assert!(app.doc.song().tracks[0].notes.iter().any(|n| n.start == 0 && n.pitch == 71), "Bb -> B in C major");
        // the song key is no key of its own
        app.apply_key_pick(Some(1), KeyPick::Set(Key::parse("C major").unwrap()));
        assert_eq!(app.doc.song().sections[1].key, None);
        app.apply_key_pick(Some(1), KeyPick::Text("D dorian".into()));
        app.apply_key_pick(Some(1), KeyPick::Clear);
        assert_eq!(app.doc.song().sections[1].key, None);
        // Modulate to… sets key= when the target is not the song key, as one undo step
        let undo_before = app.doc.undo_labels().count();
        app.modulate_section(1, Key::parse("G major").unwrap());
        assert_eq!(app.doc.song().sections[1].key.as_deref(), Some("G major"));
        assert_eq!(app.doc.undo_labels().count(), undo_before + 1);
        app.modulate_section(1, Key::parse("C major").unwrap());
        assert_eq!(app.doc.song().sections[1].key, None, "back in the song key");
        // Detect key offers its answer when the song has a key of its own choosing
        app.doc.edit("key", |s| s.key = Some("D dorian".into()));
        app.detect_key();
        assert_eq!(app.doc.song().key.as_deref(), Some("D dorian"), "kept");
        assert!(app.assist.key_offer.is_some());
        app.doc.edit("key", |s| s.key = None);
        app.detect_key();
        assert!(app.doc.song().key.is_some(), "no key: written");
        // the Scale bank in A minor pentatonic: five pads to the octave
        let k = Key::parse("A minor pentatonic").unwrap();
        let pads = crate::pads::Pads::default();
        let degree_pads = [8usize, 9, 10, 4, 5, 6];
        let got: Vec<u8> = degree_pads.iter().map(|&p| pads.resolve(p, Some(&k), 48, false)[0]).collect();
        assert_eq!(got, vec![57, 60, 62, 64, 67, 69], "A C D E G, then the octave");
    }
}
