//! State-machine tests of the app without an audio device: live recording
//! (count-in, quantize, loop wrap, the take), step record (advance, chords,
//! rests), every tutorial walked to its end through the events each step
//! waits for, and the pad target rule. The MIDI dispatcher's tests are in
//! `input_tests.rs`.

use crate::*;
use egui_sdl2_gl::sdl2::keyboard::{Keycode, Mod, Scancode};

fn app(preset: &str) -> (engine::AudioEngine, App) {
    let (eng, handle) = engine::create(48000, 256, None);
    let mut app = App::new(handle, "none".into());
    app.load_song(engine::presets::new_song(preset), None, String::new());
    (eng, app)
}

fn run(eng: &mut engine::AudioEngine, frames: usize) {
    let mut buf = vec![0f32; 512];
    for _ in 0..frames.div_ceil(256) {
        eng.render(&mut buf);
    }
}

/// Settings, presets and saved songs of these tests go to a scratch
/// directory, never to the user's.
pub(crate) fn scratch_config() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("retromusiclab-state-tests-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // set once for the whole test binary; every value is the same directory
    std::env::set_var("XDG_CONFIG_HOME", &dir);
    dir
}

#[test]
fn recording_counts_in_quantizes_and_commits_each_loop_pass() {
    let (mut eng, mut app) = app("nes");
    app.selected = Some(0);
    app.quant = Quant { div: 2, triplet: false }; // eighths (divisions of a beat)
    app.looping = true;
    app.loop_custom = Some((0, app.doc.song().tick_of_bar(2))); // a one-bar loop
    app.apply_loop();
    app.toggle_record();
    run(&mut eng, 256);
    assert!(app.handle.status.countin.load(Ordering::Relaxed) > 0, "a count-in bar first");
    // a key during the count-in sounds but is not recorded
    app.note_down(Scancode::Z);
    app.note_up(Scancode::Z);
    assert!(app.take.is_empty() && app.pending.is_empty());
    run(&mut eng, 48000 * 2);
    assert_eq!(app.handle.status.countin.load(Ordering::Relaxed), 0);
    // half a beat in (0.25 s at 120): a key a little after the second eighth
    run(&mut eng, 12000 + 1500);
    app.note_down(Scancode::X);
    run(&mut eng, 6000);
    app.note_up(Scancode::X);
    assert_eq!(app.take.len(), 1);
    let raw = app.take[0].1.clone();
    assert!(raw.start > PPQ as Tick / 2, "kept as played while recording: {}", raw.start);
    // the loop wraps (bar = 2 s): the pass is committed as one undo step
    let wraps = app.handle.status.loop_wraps.load(Ordering::Relaxed);
    run(&mut eng, 48000 * 2);
    assert!(app.handle.status.loop_wraps.load(Ordering::Relaxed) > wraps);
    app.poll_recording();
    assert!(app.take.is_empty());
    assert_eq!(app.doc.song().tracks[0].notes.len(), 1);
    // a second pass adds to the first; stopping commits the rest
    app.note_down(Scancode::C);
    run(&mut eng, 6000);
    app.note_up(Scancode::C);
    app.toggle_record();
    assert!(!app.recording);
    let notes = &app.doc.song().tracks[0].notes;
    assert_eq!(notes.len(), 2);
    // Stop snapped both passes to the eighth, as its own step after the record step
    assert_eq!((notes[0].start, notes[0].dur), (PPQ as Tick / 2, PPQ as Tick / 2), "snapped to the eighth");
    assert!(notes.iter().all(|n| n.start % (PPQ as Tick / 2) == 0 && n.dur % (PPQ as Tick / 2) == 0));
    let labels: Vec<&str> = app.doc.undo_labels().take(2).collect();
    assert_eq!(labels[0], "snap 2 notes");
    assert!(labels[1].starts_with("record"), "{labels:?}");
    assert!(app.status_line.starts_with("Recorded 2 notes into track 1 · 2 moved to 1/8"), "{}", app.status_line);
    assert_eq!(app.roll.marks.len(), 2, "the moved notes are highlighted");
    // one undo gives back the raw take
    app.undo_steps(1);
    assert!(app.doc.song().tracks[0].notes.contains(&raw));
}

#[test]
fn step_record_advances_writes_chords_and_leaves_rests() {
    let (mut eng, mut app) = app("gm");
    let lead = app.doc.song().tracks.iter().position(|t| !t.is_percussion()).unwrap();
    app.selected = Some(lead);
    app.quant = Quant { div: 4, triplet: false }; // sixteenths
    let step = PPQ as Tick / 4;
    app.step_record = true;
    let tap = |app: &mut App, eng: &mut engine::AudioEngine, sc: Scancode| {
        app.note_down(sc);
        app.note_up(sc);
        run(eng, 256); // the engine applies the seek
    };
    tap(&mut app, &mut eng, Scancode::Q); // C4 at 0
    tap(&mut app, &mut eng, Scancode::W); // D4 one step on
    app.step_rest(); // a rest
    run(&mut eng, 256);
    app.chord_mode = true;
    tap(&mut app, &mut eng, Scancode::Q); // a chord at step 3
    let notes = &app.doc.song().tracks[lead].notes;
    let at = |t: Tick| notes.iter().filter(|n| n.start == t).map(|n| n.pitch).collect::<Vec<_>>();
    assert_eq!(at(0), vec![60]);
    assert_eq!(at(step), vec![62]);
    assert!(at(2 * step).is_empty(), "the rest");
    assert_eq!(at(3 * step).len(), 3, "chord mode writes the triad: {:?}", at(3 * step));
    assert!(notes.iter().all(|n| n.dur == step));
    assert_eq!(app.play_pos(), 4 * step, "the playhead waits after the chord");
    // while playing, a rest does nothing
    app.handle.send(Command::Play);
    run(&mut eng, 256);
    let pos = app.play_pos();
    app.step_rest();
    run(&mut eng, 256);
    assert!(app.play_pos() >= pos && app.play_pos() < pos + step);
}

/// A Ctrl shortcut, as the keyboard delivers it.
fn ctrl_key(app: &mut App, sc: Scancode, k: Keycode) {
    app.key_down(sc, Some(k), Mod::LCTRLMOD, false);
}

/// Render up to output frame `t` (`at` counts what was rendered), so a
/// sequence of key presses keeps its timing over many calls.
fn run_until(eng: &mut engine::AudioEngine, t: usize, at: &mut usize) {
    if t > *at {
        let n = (t - *at).div_ceil(256) * 256;
        run(eng, n);
        *at += n;
    }
}

/// Satisfy the current tutorial step the way a user would, check it ticks
/// off, then press Next.
fn do_step(app: &mut App, eng: &mut engine::AudioEngine, tut: &str, si: usize, dir: &std::path::Path) {
    let play = |app: &mut App, eng: &mut engine::AudioEngine| {
        app.handle.send(Command::Play);
        run(eng, 1024);
        app.poll_tutorial();
        app.stop();
        run(eng, 256);
    };
    let record = |app: &mut App, eng: &mut engine::AudioEngine, sc: Scancode| {
        app.toggle_record();
        run(eng, 48000 * 2 + 4800);
        app.note_down(sc);
        run(eng, 4800);
        app.note_up(sc);
        app.toggle_record();
        run(eng, 256);
    };
    let drums = app.doc.song().tracks.iter().position(|t| t.is_percussion()).unwrap_or(0);
    match (tut, si) {
        ("first-beat", 0) => {}
        ("first-beat", 1) => app.selected = Some(drums),
        ("first-beat", 2) => {
            app.metronome = true;
            play(app, eng);
        }
        ("first-beat", 3) => app.write_drums(),
        ("first-beat", 4) => {
            app.looping = true;
            app.apply_loop();
            play(app, eng);
        }
        ("first-beat", 5) => {
            let t = app.doc.song().tick_of_bar(4) + 7 * PPQ as Tick / 2;
            app.doc.edit("add note", |s| s.tracks[drums].notes.push(Note::new(t, PPQ as Tick / 2, 46, 90)));
        }
        ("first-beat", 6) => app.fill_in(),
        ("first-beat", 7) => record(app, eng, Scancode::G),
        ("first-beat", 8) => {
            app.doc.path = Some(dir.join("beat.score"));
            app.save();
        }
        ("melody", 0) => app.selected = app.doc.song().tracks.iter().position(|t| !t.is_percussion()),
        ("melody", 1) => {
            app.note_down(Scancode::Q);
            app.note_up(Scancode::Q);
        }
        ("melody", 2) => app.toggle_snap_key(),
        ("melody", 3) => record(app, eng, Scancode::W),
        ("melody", 4) => {
            app.assist.strength = 1.0;
            app.quantize_target();
        }
        ("melody", 5) => {
            let ti = app.selected.unwrap();
            app.doc.edit("move note", |s| s.tracks[ti].notes[0].pitch += 2);
        }
        ("accompany", 0) => {
            app.assist.progression = "Am F C G".into();
            app.generate_accompaniment();
        }
        ("accompany", 1) => play(app, eng),
        ("accompany", 2) => app.assist.bass_style = format!("{}x", app.assist.bass_style),
        ("accompany", 3) => app.refresh_harmony(),
        ("sound", 0) => app.selected = app.doc.song().tracks.iter().position(|t| !t.is_percussion()),
        ("sound", 1) => {
            let ti = app.selected.unwrap();
            let id = app.doc.song().next_instrument_id();
            let params = vec![("chip".to_string(), "nes".to_string()), ("voice".to_string(), "pulse".to_string())];
            app.doc.edit("add sound", |s| {
                s.instruments.push(score::Instrument { id, name: "pluck".into(), params });
                s.tracks[ti].instrument = Some(id);
            });
        }
        ("sound", 2) | ("sound", 3) => {
            let id = app.doc.song().tracks[app.selected.unwrap()].instrument.unwrap();
            app.set_inst_param(id, if si == 2 { "env" } else { "duty" }, Some(if si == 2 { "pluck" } else { "12" }.into()));
        }
        ("sound", 4) => {
            crate::library::save_preset(&format!("state test {}", std::process::id()), &[("chip".into(), "nes".into())]).unwrap();
        }
        ("arrange", 0) => app.doc.edit("add section A", |s| s.sections.push(score::Section { name: "A".into(), start_bar: 1, end_bar: 2, repeat: 1, ..Default::default() })),
        ("arrange", 1) => app.doc.edit("duplicate section", |s| {
            engine::arrange::duplicate_bars(s, (1, 2), 3);
            s.sort_all();
        }),
        ("arrange", 2) => {
            app.select_section(0);
            app.selected = Some(0);
            app.apply_variation(engine::arrange::Variation::Octave(1), "Octave up");
        }
        ("arrange", 3) => app.export_midi_to(dir.join("arrange.mid")),
        // wave T: the three new tutorials, through the app's own actions
        ("jam", 0) => {
            ctrl_key(app, Scancode::L, Keycode::L);
            if !app.metronome {
                ctrl_key(app, Scancode::M, Keycode::M);
            }
        }
        ("jam", 1) => {
            // a click inside each outline (the roll's AddGuide)
            let d = drums;
            for n in app.open_guide(Some(d)) {
                assert!(!app.tutorial_done());
                app.add_guide_note(d, &n);
            }
        }
        ("jam", 2) => {
            // Select all in this bar (only bar 1 has notes), Ctrl+D three times
            app.select_all();
            assert_eq!(app.roll.selection.len(), 4);
            for _ in 0..3 {
                ctrl_key(app, Scancode::D, Keycode::D);
            }
        }
        ("jam", 3) => {
            // live hats on the eighths, a 64th late, over a loop pass
            let beat = (48000.0 * 60.0 / app.doc.song().tempos[0].bpm) as usize;
            let mut at = 0usize;
            app.toggle_record();
            run_until(eng, 4 * beat, &mut at); // the count-in bar
            for k in 0..18 {
                let t = 4 * beat + k * beat / 2 + beat / 16;
                run_until(eng, t, &mut at);
                app.note_down(Scancode::G);
                run_until(eng, t + beat / 8, &mut at);
                app.note_up(Scancode::G);
                if k == 4 {
                    assert!(!app.tutorial_done(), "not while recording");
                }
            }
            app.toggle_record();
            run(eng, 256);
        }
        ("jam", 4) => {
            app.assist.strength = 1.0;
            app.quantize_target();
        }
        ("jam", 5) => {
            assert_eq!(app.selected, app.doc.song().tracks.iter().position(|t| t.name == "Bass"));
            let open = app.open_guide(app.selected);
            assert_eq!(open.iter().map(|n| n.pitch).collect::<Vec<_>>(), vec![45, 45, 41, 43], "A A F G in A minor");
            app.fill_guide();
        }
        ("jam", 6) => {
            ctrl_key(app, Scancode::H, Keycode::H);
            app.note_down(Scancode::Q);
            app.note_up(Scancode::Q);
        }
        ("jam", 7) => {
            ctrl_key(app, Scancode::H, Keycode::H);
            ctrl_key(app, Scancode::K, Keycode::K);
            app.handle.send(Command::Play);
            run(eng, 1024);
            app.poll_tutorial();
            app.note_down(Scancode::E);
            app.note_up(Scancode::E);
            app.stop();
            run(eng, 256);
        }
        ("jam", 8) => record(app, eng, Scancode::W),
        ("jam", 9) => {
            app.doc.path = Some(dir.join("jam.score"));
            app.save();
        }
        ("form", 0) => app.take_offer(tutorial::Offer::Demo { chip: "nes", bare: true }),
        ("form", 1) => {
            for (name, bars) in [("Verse", (1, 4)), ("Chorus", (5, 8))] {
                app.assist.bars = bars;
                app.arr.new_name = name.into();
                app.add_section_from_bars();
            }
        }
        ("form", 2) => {
            app.select_section(0);
            app.play_again(0, app.arr.entry);
            app.select_section(1);
            app.play_again(1, app.arr.entry);
            let names: Vec<String> = app.doc.song().play.iter().map(|e| e.name.clone()).collect();
            assert_eq!(names, ["Verse", "Chorus", "Verse", "Chorus"]);
        }
        ("form", 3) => app.edit_entry("entry 4 x2", |p| p[3].times = 2),
        ("form", 4) => {
            app.edit_entry("entry 4 transpose +1", |p| p[3].transpose = 1);
            app.edit_entry("entry 4 transpose +2", |p| p[3].transpose = 2);
        }
        ("form", 5) => app.apply_key_pick(Some(1), key_ui::KeyPick::Set(engine::theory::Key::parse("C major").unwrap())),
        ("form", 6) => play(app, eng),
        ("mix", 0) => app.take_offer(tutorial::Offer::Demo { chip: "gm", bare: false }),
        ("mix", 1) => app.uist.dock_set_shown(dock::Tab::Mixer, true),
        ("mix", 2) => {
            app.mixer_set(0, mixer_ui::Ctl::Vol, 80.0, true);
            app.mixer_set(1, mixer_ui::Ctl::Vol, 120.0, true);
            play(app, eng);
        }
        ("mix", 3) => {
            app.mixer_set(0, mixer_ui::Ctl::Pan, -40.0, true);
            app.mixer_set(1, mixer_ui::Ctl::Pan, 40.0, true);
        }
        ("mix", 4) => app.mixer_set(0, mixer_ui::Ctl::Reverb, 40.0, true),
        ("mix", 5) => {
            // the Song tab's Reverb room box
            let room = score::reverb_type(app.doc.song());
            let pick = *score::ReverbType::ALL.iter().find(|t| **t != room).unwrap();
            app.doc.edit("reverb room", |s| score::set_reverb_type(s, pick));
            app.push_mix();
        }
        ("mix", 6) => app.master_set(80.0, true),
        ("mix", 7) => {
            if sf2::find_soundfont().is_some() {
                app.export_audio_to(dir.join("mix.wav"));
                let ctx = egui::Context::default();
                for _ in 0..600 {
                    app.poll_export(&ctx);
                    if app.export_job.is_none() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            } else {
                // no SoundFont to render with here: the MIDI export sets the same flag
                app.export_midi_to(dir.join("mix.mid"));
            }
        }
        _ => {}
    }
    assert!(app.tutorial_done(), "tutorial {tut}: step {} did not tick off", si + 1);
    app.tutorial_next();
}

#[test]
fn every_tutorial_reaches_its_last_step_through_what_it_waits_for() {
    let dir = scratch_config();
    for (ti, t) in tutorial::tutorials().iter().enumerate() {
        let (mut eng, mut app) = app("nes");
        app.selected = Some(0);
        // the melodic tutorials want a few notes to work on
        app.doc.edit("seed", |s| s.tracks[0].notes.push(Note::new(0, PPQ as Tick, 69, 100)));
        if t.id == "mix" {
            // no song yet: the first step offers the General MIDI demo
            app.load_song(score::Song::default(), None, String::new());
        }
        let new = ["jam", "form", "mix"].contains(&t.id);
        app.start_tutorial(ti);
        for si in 0..t.steps.len() {
            assert_eq!(app.tut.active, Some((ti, si)), "tutorial {} out of step", t.id);
            // the new tutorials' steps all start undone (but the optional last one of Song form)
            if new && (t.id, si) != ("form", 7) {
                assert!(!app.tutorial_done(), "tutorial {}: step {} is done before it was done", t.id, si + 1);
            }
            do_step(&mut app, &mut eng, t.id, si, &dir);
        }
        assert_eq!(app.tut.active, None, "tutorial {} finished", t.id);
        assert!(app.tut.completed.iter().any(|c| c == t.id));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pad_target_rule() {
    use pads::{target_track, PadSound, PadTarget};
    let song = engine::presets::new_song("nes"); // Lead, Bass, Drums
    let drums = song.tracks.iter().position(|t| t.is_percussion()).unwrap();
    // Auto: drums to the drum track, notes to the selected melodic track
    assert_eq!(target_track(PadTarget::Auto, PadSound::Drum(36), &song, Some(1)), drums);
    assert_eq!(target_track(PadTarget::Auto, PadSound::Degree(0), &song, Some(1)), 1);
    assert_eq!(target_track(PadTarget::Auto, PadSound::Chord(0), &song, Some(drums)), 0, "drums selected: the first melodic track");
    assert_eq!(target_track(PadTarget::Auto, PadSound::Drum(36), &song, Some(drums)), drums);
    // a fixed track wins while it exists
    assert_eq!(target_track(PadTarget::Track(1), PadSound::Drum(36), &song, Some(0)), 1);
    assert_eq!(target_track(PadTarget::Track(9), PadSound::Drum(36), &song, Some(0)), drums, "gone: Auto again");
    // a song with no drum track: the selected one
    let mut melodic = song.clone();
    melodic.tracks.remove(drums);
    assert_eq!(target_track(PadTarget::Auto, PadSound::Drum(36), &melodic, Some(1)), 1);
    assert_eq!(target_track(PadTarget::Auto, PadSound::Empty, &song, None), 0);
}

#[test]
fn touch_texts_point_at_the_pads_and_buttons() {
    let tuts = tutorial::tutorials();
    for (id, si) in [("first-beat", 1), ("first-beat", 7), ("melody", 1)] {
        let t = tuts.iter().find(|t| t.id == id).unwrap();
        assert!(si < t.steps.len());
        let text = tutorial::touch_text(id, si).unwrap();
        assert!(!text.contains("Ctrl+") && !text.contains("Space"), "{id} {si}: {text}");
    }
    assert!(tutorial::touch_text("first-beat", 1).unwrap().contains("pads"));
    assert!(tutorial::touch_text("first-beat", 7).unwrap().contains("pad"));
}

#[test]
fn the_dock_switches_tabs_and_collapses_to_its_tab_row() {
    use crate::dock::Tab;
    let (_eng, mut app) = app("nes");
    let u = &mut app.uist;
    (u.show_pads, u.show_channels, u.show_check) = (true, true, true);
    u.dock_tab = Tab::Pads;
    assert!(u.dock_open, "a new app shows the dock open");
    assert_eq!(u.dock_tabs(), vec![Tab::Pads, Tab::Channels, Tab::Check]);
    // another tab switches the body
    u.dock_click(Tab::Channels);
    assert!(u.dock_showing(Tab::Channels) && !u.dock_showing(Tab::Pads));
    // the active tab collapses the dock
    u.dock_click(Tab::Channels);
    assert!(!u.dock_open && u.dock_tab == Tab::Channels);
    // any tab opens it again, on that tab
    u.dock_click(Tab::Check);
    assert!(u.dock_showing(Tab::Check));
    u.dock_click(Tab::Check);
    u.dock_click(Tab::Check);
    assert!(u.dock_showing(Tab::Check));
}

#[test]
fn hiding_the_active_tab_picks_the_next_and_the_last_one_hides_the_dock() {
    use crate::dock::Tab;
    let (_eng, mut app) = app("nes");
    let u = &mut app.uist;
    (u.show_pads, u.show_channels, u.show_check) = (true, true, true);
    u.dock_tab = Tab::Channels;
    // View > Channels off: the next tab
    u.dock_set_shown(Tab::Channels, false);
    assert_eq!((u.dock_tab, u.dock_tabs()), (Tab::Check, vec![Tab::Pads, Tab::Check]));
    // ✕ on the last tab of the row wraps round to the first
    u.dock_hide();
    assert_eq!((u.dock_tab, u.dock_tabs()), (Tab::Pads, vec![Tab::Pads]));
    // hiding a tab that is not active leaves the active one
    u.dock_set_shown(Tab::Check, true);
    u.dock_click(Tab::Pads);
    u.dock_set_shown(Tab::Check, false);
    assert_eq!(u.dock_tab, Tab::Pads);
    // the last tab: no dock
    u.dock_hide();
    assert!(u.dock_tabs().is_empty());
    assert!(!u.dock_showing(Tab::Pads));
    // View brings a tab back open
    u.dock_open = false;
    u.dock_set_shown(Tab::Channels, true);
    assert!(u.dock_showing(Tab::Channels));
}

#[test]
fn the_status_bar_verdict_shows_check_song_and_collapses_it_again() {
    use crate::dock::Tab;
    let (_eng, mut app) = app("nes");
    let u = &mut app.uist;
    (u.show_pads, u.show_channels, u.show_check) = (true, false, false);
    u.dock_tab = Tab::Pads;
    // Check song off in View: the click turns it on, open
    u.verdict_click();
    assert!(u.show_check && u.dock_showing(Tab::Check));
    // a second click collapses the dock (the tab stays)
    u.verdict_click();
    assert!(u.show_check && !u.dock_open && u.dock_tab == Tab::Check);
    // from the collapsed dock, or from another tab, it shows Check song again
    u.verdict_click();
    assert!(u.dock_showing(Tab::Check));
    u.dock_click(Tab::Pads);
    u.verdict_click();
    assert!(u.dock_showing(Tab::Check));
}

#[test]
fn the_default_dock_tab_is_the_first_shown_one() {
    use crate::dock::Tab;
    let (_eng, mut app) = app("nes");
    // desktop defaults: no pads, Check song on
    let mut s = settings::Settings::defaults();
    (s.show_pads, s.show_channels, s.show_check) = (false, false, true);
    app.settings = s;
    app.apply_settings();
    assert_eq!((app.uist.dock_tab, app.uist.dock_open), (Tab::Check, true));
    // a saved tab comes back
    app.uist.show_channels = true;
    app.uist.dock_click(Tab::Channels);
    app.uist.dock_click(Tab::Channels);
    app.snapshot_settings();
    assert_eq!((app.settings.dock_tab, app.settings.dock_open), (Tab::Channels, false));
}

// ------------------------------------------------------------- autosave

/// An app whose autosave slots go to a folder of this test alone (removed
/// first), and a song file `tune.score` (a new NES song) next to it.
fn autosave_app(name: &str) -> (engine::AudioEngine, App, std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("retromusiclab-autosave-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (eng, handle) = engine::create(48000, 256, None);
    let mut app = App::new(handle, "none".into());
    app.autosave.dir = Some(dir.join("autosave"));
    let file = dir.join("tune.score");
    std::fs::write(&file, score::write_score(&engine::presets::new_song("nes"))).unwrap();
    (eng, app, dir, file)
}

fn slots(dir: &std::path::Path) -> Vec<crate::autosave::Slot> {
    crate::autosave::list(&dir.join("autosave"))
}

fn tempo_edit(app: &mut App, bpm: f64) {
    app.doc.edit("tempo", |s| s.set_tempo_at(0, bpm));
}

#[test]
fn an_edit_is_autosaved_three_seconds_later_and_a_clean_song_never() {
    let (_eng, mut app, dir, _) = autosave_app("debounce");
    app.load_song(engine::presets::new_song("nes"), None, String::new());
    let t0 = Instant::now();
    app.poll_autosave_at(t0 + std::time::Duration::from_secs(10));
    assert!(slots(&dir).is_empty(), "a clean song writes nothing");
    tempo_edit(&mut app, 99.0);
    app.poll_autosave_at(t0);
    app.poll_autosave_at(t0 + std::time::Duration::from_millis(2900));
    assert!(slots(&dir).is_empty(), "not before three quiet seconds");
    app.poll_autosave_at(t0 + std::time::Duration::from_secs(3));
    let s = slots(&dir);
    assert_eq!(s.len(), 1);
    assert!(s[0].origin.is_none());
    assert!(s[0].path.file_name().unwrap().to_string_lossy().starts_with("untitled-"));
    assert_eq!(score::parse_score(&std::fs::read_to_string(&s[0].path).unwrap()).unwrap().bpm_at(0).round(), 99.0);
    // a later edit goes to the same untitled slot
    tempo_edit(&mut app, 101.0);
    app.poll_autosave_at(t0 + std::time::Duration::from_secs(4));
    app.poll_autosave_at(t0 + std::time::Duration::from_secs(7));
    let s2 = slots(&dir);
    assert_eq!(s2.len(), 1);
    assert_eq!(s2[0].path, s[0].path);
    assert_eq!(score::parse_score(&std::fs::read_to_string(&s2[0].path).unwrap()).unwrap().bpm_at(0).round(), 101.0);
    // edits that never pause are written after two minutes anyway
    let t1 = t0 + std::time::Duration::from_secs(10);
    for i in 0..=121u64 {
        tempo_edit(&mut app, 60.0 + i as f64);
        app.poll_autosave_at(t1 + std::time::Duration::from_secs(i));
    }
    let bpm = score::parse_score(&std::fs::read_to_string(&s[0].path).unwrap()).unwrap().bpm_at(0).round();
    assert!(bpm >= 170.0, "the fallback wrote a recent revision, got {bpm}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_and_save_as_delete_the_slot() {
    let (_eng, mut app, dir, file) = autosave_app("save");
    app.open(file.clone());
    tempo_edit(&mut app, 99.0);
    app.autosave_now();
    assert_eq!(slots(&dir).len(), 1);
    app.save();
    assert!(slots(&dir).is_empty(), "Save deletes the slot");
    assert!(!app.doc.dirty);
    // Save as from an untitled song deletes the untitled slot
    app.load_song(engine::presets::new_song("nes"), None, String::new());
    tempo_edit(&mut app, 98.0);
    app.autosave_now();
    assert_eq!(slots(&dir).len(), 1);
    app.save_to(dir.join("other.score"));
    assert!(slots(&dir).is_empty(), "Save as deletes the untitled slot");
    // Save as from a song with a path deletes its slot too
    tempo_edit(&mut app, 97.0);
    app.autosave_now();
    assert_eq!(slots(&dir).len(), 1);
    app.save_to(dir.join("third.score"));
    assert!(slots(&dir).is_empty(), "Save as deletes the old path's slot");
    assert!(!dir.join("autosave").read_dir().unwrap().any(|e| e.unwrap().path().extension().is_some_and(|x| x == "origin")), "sidecars go with their slots");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn opening_a_song_with_a_differing_slot_restores_the_changes() {
    let (_eng, mut app, dir, file) = autosave_app("open");
    let saved = std::fs::read_to_string(&file).unwrap();
    app.open(file.clone());
    tempo_edit(&mut app, 99.0);
    // replacing the document writes the slot first
    app.load_song(engine::presets::new_song("gameboy"), None, String::new());
    assert_eq!(slots(&dir).len(), 1, "the replaced song's work is in its slot");
    app.open(file.clone());
    assert!(app.doc.dirty, "restored work is unsaved");
    assert_eq!(app.doc.path.as_deref(), Some(file.as_path()));
    assert_eq!(app.doc.song().bpm_at(0).round(), 99.0);
    assert!(app.status_line.starts_with("Restored unsaved tune.score from "), "{}", app.status_line);
    assert!(!app.status_line.contains("…"), "{}", app.status_line);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), saved, "the file itself is untouched");
    // a slot identical to its file is deleted and the file opens clean
    let slot = crate::autosave::slot_for(&dir.join("autosave"), &file);
    std::fs::write(&slot, &saved).unwrap();
    app.doc.dirty = false;
    app.open(file.clone());
    assert!(!app.doc.dirty);
    assert!(!slot.exists(), "an identical slot is deleted");
    assert!(app.status_line.starts_with("Loaded "), "{}", app.status_line);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn startup_restores_the_newest_differing_slot_and_skips_identical_ones() {
    let (_eng, mut app, dir, file) = autosave_app("startup");
    let adir = dir.join("autosave");
    let other = dir.join("other.score");
    let saved = score::write_score(&engine::presets::new_song("nes"));
    std::fs::write(&other, &saved).unwrap();
    let mut changed = engine::presets::new_song("nes");
    changed.set_tempo_at(0, 133.0);
    let mut untitled = engine::presets::new_song("c64");
    untitled.set_tempo_at(0, 77.0);
    // oldest: an untitled song; middle: tune.score changed; newest: other.score unchanged
    let now = std::time::SystemTime::now();
    let at = |p: &std::path::Path, ago: u64| {
        let f = std::fs::File::options().write(true).open(p).unwrap();
        f.set_modified(now - std::time::Duration::from_secs(ago)).unwrap();
    };
    let u = adir.join("untitled-1000.score");
    crate::autosave::write(&u, None, &score::write_score(&untitled)).unwrap();
    at(&u, 300);
    let t = crate::autosave::slot_for(&adir, &file);
    crate::autosave::write(&t, Some(&file), &score::write_score(&changed)).unwrap();
    at(&t, 200);
    let o = crate::autosave::slot_for(&adir, &other);
    crate::autosave::write(&o, Some(&other), &saved).unwrap();
    at(&o, 100);
    assert!(app.restore_newest());
    assert_eq!(app.doc.path.as_deref(), Some(file.canonicalize().unwrap().as_path()));
    assert!(app.doc.dirty);
    assert_eq!(app.doc.song().bpm_at(0).round(), 133.0);
    assert!(app.status_line.starts_with("Restored unsaved tune.score from "), "{}", app.status_line);
    assert!(!o.exists(), "the identical slot was deleted on the way");
    assert!(u.exists(), "other slots stay for later");
    // the start page and Open recent offer the one left
    let left = app.leftover_slots();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].path, u);
    assert!(left[0].label().starts_with("Unsaved: untitled song, "), "{}", left[0].label());
    app.open_slot(&left[0]);
    assert!(app.doc.path.is_none());
    assert_eq!(app.doc.song().bpm_at(0).round(), 77.0);
    assert!(app.status_line.starts_with("Restored unsaved untitled song from "), "{}", app.status_line);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn revert_to_saved_reloads_the_file_and_drops_the_slot() {
    let (_eng, mut app, dir, file) = autosave_app("revert");
    app.open(file.clone());
    let bpm = app.doc.song().bpm_at(0);
    tempo_edit(&mut app, 99.0);
    app.autosave_now();
    assert_eq!(slots(&dir).len(), 1);
    app.revert_to_saved();
    assert!(!app.doc.dirty);
    assert_eq!(app.doc.song().bpm_at(0), bpm);
    assert!(slots(&dir).is_empty());
    assert_eq!(app.status_line, "Reverted to the saved file");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn old_single_autosave_moves_into_the_folder_and_untitled_slots_are_capped() {
    let dir = std::env::temp_dir().join(format!("retromusiclab-autosave-{}-migrate", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("autosave.score"), "# SCORE v2\n").unwrap();
    let adir = dir.join("autosave");
    crate::autosave::migrate_old(&dir, &adir);
    assert!(!dir.join("autosave.score").exists());
    let s = crate::autosave::list(&adir);
    assert_eq!(s.len(), 1);
    assert!(s[0].origin.is_none());
    for i in 0..7 {
        let p = crate::autosave::new_untitled(&adir);
        crate::autosave::write(&p, None, &format!("# SCORE v2\n# {i}\n")).unwrap();
    }
    assert_eq!(crate::autosave::list(&adir).len(), crate::autosave::MAX_UNTITLED);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Record two notes by hand (as `press_to` and `release` would) on `ti`
/// while recording, then Stop.
fn record_by_hand(app: &mut App, notes: &[(usize, Tick, Tick, u8)]) {
    app.recording = true;
    app.recorded.clear();
    for &(ti, s, e, p) in notes {
        app.add_to_take(ti, s, e, p, 100);
    }
    app.toggle_record(); // recording: this is Stop
    assert!(!app.recording);
}

#[test]
fn snap_time_off_keeps_recorded_notes_where_they_were_played() {
    let (_eng, mut app) = app("nes");
    app.selected = Some(0);
    app.snap_time = false;
    let q = PPQ as Tick / 4;
    record_by_hand(&mut app, &[(0, q + 37, 2 * q + 5, 60)]);
    let n = &app.doc.song().tracks[0].notes[0];
    assert_eq!((n.start, n.dur), (q + 37, q - 32));
    assert!(app.doc.undo_labels().next().unwrap().starts_with("record"));
    assert_eq!(app.status_line, "Recorded 1 notes into track 1 (Snap time and Snap key are off)");
    // with Snap key on but nothing out of key, the status says there was nothing to snap
    app.snap_key = true;
    record_by_hand(&mut app, &[(0, 12 * q + 3, 13 * q, 60)]);
    assert_eq!(app.status_line, "Recorded 1 notes into track 1 (nothing to snap)");
    // a tap shorter than a 1/64 note keeps a visible length
    record_by_hand(&mut app, &[(0, 8 * q, 8 * q + 3, 62)]);
    let n = app.doc.song().tracks[0].notes.iter().find(|n| n.pitch == 62).unwrap();
    assert_eq!((n.start, n.dur), (8 * q, PPQ as Tick / 16));
}

#[test]
fn snap_key_moves_a_recorded_c_sharp_to_d_on_stop_and_leaves_drums_alone() {
    let (_eng, mut app) = app("nes");
    app.doc.edit("key", |s| s.key = Some("A minor".into()));
    app.selected = Some(0);
    app.snap_key = true;
    let drums = app.doc.song().tracks.iter().position(|t| t.is_percussion()).unwrap();
    let q = PPQ as Tick / 4;
    // both on the grid already: only the pitch can move
    record_by_hand(&mut app, &[(0, 0, q, 49), (drums, 0, q, 49), (0, q, 2 * q, 57)]);
    let song = app.doc.song();
    assert_eq!(song.tracks[0].notes.iter().map(|n| n.pitch).collect::<Vec<_>>(), vec![50, 57], "C# became D, A stayed");
    assert_eq!(song.tracks[drums].notes[0].pitch, 49, "the crash cymbal is not a wrong note");
    assert_eq!(app.doc.undo_labels().next(), Some("snap 1 notes"));
    assert_eq!(app.status_line, "Recorded 3 notes into track 1 · 1 moved into A minor (Ctrl+Z undoes the snap)");
    let m = &app.roll.marks[0];
    assert_eq!((m.track, m.old.pitch, m.new.pitch), (0, 49, 50));
    // both snaps at once
    record_by_hand(&mut app, &[(0, 4 * q + 30, 5 * q + 30, 61)]);
    assert!(app.doc.song().tracks[0].notes.iter().any(|n| n.start == 4 * q && n.pitch == 62));
    assert_eq!(app.status_line, "Recorded 1 notes into track 1 · 1 moved to 1/16, 1 into A minor (Ctrl+Z undoes the snap)");
    // any other edit drops the highlight
    app.doc.edit("other", |s| s.title = "x".into());
    app.roll.expire_marks(app.doc.revision);
    assert!(app.roll.marks.is_empty());
}

#[test]
fn both_snaps_off_edit_nothing_after_the_record_step() {
    let (_eng, mut app) = app("nes");
    app.doc.edit("key", |s| s.key = Some("A minor".into()));
    app.selected = Some(0);
    app.snap_time = false;
    app.snap_key = false;
    record_by_hand(&mut app, &[(0, 37, 400, 49)]);
    assert!(app.doc.undo_labels().next().unwrap().starts_with("record (1 notes)"));
    assert_eq!(app.doc.song().tracks[0].notes[0], Note::new(37, 363, 49, 100));
    assert_eq!(app.status_line, "Recorded 1 notes into track 1 (Snap time and Snap key are off)");
    assert!(app.roll.marks.is_empty());
    // nothing played: the old message
    record_by_hand(&mut app, &[]);
    assert!(app.status_line.starts_with("Nothing recorded"));
}

#[test]
fn a_note_drawn_or_stepped_on_a_c_sharp_row_lands_on_d_with_snap_key() {
    let (_eng, mut app) = app("nes");
    app.doc.edit("key", |s| s.key = Some("A minor".into()));
    app.selected = Some(0);
    app.roll_add_note(0, 61);
    assert_eq!(app.doc.song().tracks[0].notes[0].pitch, 61, "Snap key off: where it was drawn");
    app.snap_key = true;
    app.roll_add_note(PPQ as Tick, 61);
    let t = &app.doc.song().tracks[0];
    assert_eq!(t.notes[1].pitch, 62);
    assert_eq!(app.status_line, "C#4 → D4 (Snap key)");
    assert_eq!(app.roll.marks.len(), 1);
    assert!(app.roll.selection.contains(&1), "the new note is selected");
    // a drawn note on a drum track keeps its row
    let drums = app.doc.song().tracks.iter().position(|t| t.is_percussion()).unwrap();
    app.selected = Some(drums);
    app.roll_add_note(0, 49);
    assert_eq!(app.doc.song().tracks[drums].notes.iter().filter(|n| n.pitch == 49).count(), 1);
    // step entry: S (C#3) writes D3; Snap time off writes at the playhead exactly
    app.selected = Some(0);
    app.step_record = true;
    app.note_down(Scancode::S);
    app.note_up(Scancode::S);
    assert!(app.doc.song().tracks[0].notes.iter().any(|n| n.start == 0 && n.pitch == 50));
    assert_eq!(app.status_line, "C#3 → D3 (Snap key)");
}

#[test]
fn tutorials_have_unique_ids_texts_touch_texts_and_levels() {
    let tuts = tutorial::tutorials();
    assert_eq!(tuts.len(), 8);
    let mut ids: Vec<&str> = tuts.iter().map(|t| t.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), tuts.len(), "ids are unique");
    for t in &tuts {
        assert!(!t.title.is_empty() && !t.blurb.is_empty() && t.minutes > 0);
        for (si, s) in t.steps.iter().enumerate() {
            assert!(!s.title.is_empty() && !s.text.trim().is_empty(), "{} step {}", t.id, si + 1);
            // a step that names a shortcut has tablet wording (the new ones)
            if ["jam", "form", "mix"].contains(&t.id) && (s.text.contains("Ctrl+") || s.text.contains("Space")) {
                assert!(tutorial::touch_text(t.id, si).is_some(), "{} step {} needs a touch text", t.id, si + 1);
            }
        }
        for si in 0..64 {
            if let Some(text) = tutorial::touch_text(t.id, si) {
                assert!(si < t.steps.len(), "touch text for {} step {} that does not exist", t.id, si + 1);
                assert!(!text.contains("Ctrl+"), "{} {si}: {text}", t.id);
            }
        }
    }
    let idx = |id: &str| tuts.iter().position(|t| t.id == id).unwrap();
    let order: Vec<&str> = tutorial::list_order().iter().map(|i| tuts[*i].id).collect();
    assert_eq!(order, ["first-beat", "melody", "jam", "accompany", "arrange", "form", "sound", "mix"]);
    let done = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    // the suggested one: the first unfinished in list order
    assert_eq!(tutorial::suggested(&[]), Some(idx("first-beat")));
    assert_eq!(tutorial::suggested(&done(&["first-beat", "melody"])), Some(idx("jam")));
    assert_eq!(tutorial::suggested(&done(&order)), None);
    // after one: the next unfinished in its group, else the first unfinished anywhere
    assert_eq!(tutorial::next_after(&done(&["first-beat"]), idx("first-beat")), Some(idx("melody")));
    assert_eq!(tutorial::next_after(&done(&["first-beat", "melody"]), idx("first-beat")), Some(idx("jam")));
    assert_eq!(tutorial::next_after(&done(&["first-beat", "melody", "jam"]), idx("jam")), Some(idx("accompany")));
    assert_eq!(tutorial::next_after(&done(&["sound", "mix"]), idx("mix")), Some(idx("first-beat")));
    assert_eq!(tutorial::next_after(&done(&order), idx("mix")), None);
}

#[test]
fn the_bass_guide_follows_the_key() {
    use engine::theory::Key;
    let k = |s: &str| tutorial::bass_roots(&Key::parse(s).unwrap());
    assert_eq!(k("A minor"), [45, 45, 41, 43], "A A F G");
    assert_eq!(k("C major"), [48, 48, 41, 43], "C C F G");
    assert_eq!(k("E minor"), [40, 40, 48, 50], "E E C D");
    assert_eq!(k("D dorian"), [50, 50, 46, 48], "a minor mode: i VI VII");
}

#[test]
fn guide_notes_match_click_fill_and_stay_out_of_the_song() {
    use tutorial::guide_matches;
    let q = PPQ as Tick / 4; // a 16th
    let g = Note::new(PPQ as Tick, PPQ as Tick / 2, 36, 100);
    assert!(guide_matches(&Note::new(PPQ as Tick + q / 2, 10, 36, 90), &g, q), "half a step late");
    assert!(guide_matches(&Note::new(PPQ as Tick - q / 2, 10, 36, 90), &g, q), "half a step early");
    assert!(!guide_matches(&Note::new(PPQ as Tick + q / 2 + 1, 10, 36, 90), &g, q), "more than half a step");
    assert!(!guide_matches(&Note::new(PPQ as Tick, 10, 38, 90), &g, q), "another drum");

    let _dir = scratch_config();
    let (_eng, mut app) = app("nes");
    let d = app.doc.song().tracks.iter().position(|t| t.is_percussion()).unwrap();
    app.doc.edit("seed", |s| s.tracks[0].notes.push(Note::new(0, PPQ as Tick, 69, 100)));
    let text = score::write::write_score(app.doc.song());
    let info = crate::bridge::song_info(&app).to_string();
    let render = |app: &App| crate::render::render_song(app.doc.song(), Some(1.0), None).unwrap();
    let audio = render(&app);
    app.start_tutorial_by_id("jam");
    app.tutorial_jump(1);
    assert_eq!(app.tut.active.map(|a| a.1), Some(1), "Kick and snare by hand");
    assert_eq!(app.selected, Some(d), "the step selects the drums");
    // view state only: not in the song, its text, the agent's view, the audio
    assert_eq!(score::write::write_score(app.doc.song()), text);
    assert_eq!(crate::bridge::song_info(&app).to_string(), info);
    assert!(render(&app) == audio, "a render with a guide step on is the render without");
    let open = app.open_guide(Some(d));
    assert_eq!(open.iter().map(|n| (n.pitch, n.start)).collect::<Vec<_>>(), vec![(36, 0), (38, PPQ as Tick), (36, 2 * PPQ as Tick), (38, 3 * PPQ as Tick)]);
    assert!(app.open_guide(Some(0)).is_empty(), "only on their track");
    // a click inside an outline: exactly that note, one undo step
    let depth = app.doc.undo_labels().count();
    let g = open[1].clone();
    app.add_guide_note(d, &g);
    assert_eq!(app.doc.undo_labels().count(), depth + 1);
    let added = app.doc.song().tracks[d].notes.iter().find(|n| n.start == g.start).unwrap();
    assert_eq!((added.start, added.dur, added.pitch), (g.start, g.dur, g.pitch));
    assert_eq!(app.open_guide(Some(d)).len(), 3);
    // a note more than half a step off does not count
    let q = app.quant.ticks();
    app.add_note_on(d, open[0].start + q, 36, q);
    assert_eq!(app.open_guide(Some(d)).len(), 3);
    // Fill it in for me: the missing three, one undo step; then nothing more
    let (before, depth) = (app.doc.song().tracks[d].notes.len(), app.doc.undo_labels().count());
    app.fill_guide();
    assert_eq!(app.doc.undo_labels().count(), depth + 1);
    assert_eq!(app.doc.song().tracks[d].notes.len(), before + 3);
    assert!(app.open_guide(Some(d)).is_empty() && app.tutorial_done());
    app.fill_guide();
    assert_eq!(app.doc.undo_labels().count(), depth + 1, "nothing missing, no step");
    // leaving the step or closing the tutorial takes them away
    app.tutorial_next();
    assert_ne!(app.guide_marks().map(|g| g.1.len()), Some(4));
    app.close_tutorial();
    assert!(app.guide_marks().is_none() && app.tut.guide.is_none());
    // a step without guide notes has none
    app.start_tutorial_by_id("melody");
    assert!(app.guide_marks().is_none());
}
