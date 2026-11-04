//! State-machine tests of the app without an audio device: live recording
//! (count-in, quantize, loop wrap, the take), step record (advance, chords,
//! rests), every tutorial walked to its end through the events each step
//! waits for, and the pad target rule. The MIDI dispatcher's tests are in
//! `input_tests.rs`.

use crate::*;
use egui_sdl2_gl::sdl2::keyboard::Scancode;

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
fn scratch_config() -> std::path::PathBuf {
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
    assert_eq!(app.take[0].1.start, PPQ as Tick / 2, "snapped to the eighth");
    assert_eq!(app.take[0].1.dur, PPQ as Tick / 2);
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
    assert_eq!(app.doc.song().tracks[0].notes.len(), 2);
    assert!(app.doc.undo_labels().next().unwrap().starts_with("record"));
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
        ("melody", 2) => app.scale_lock = true,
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
        app.start_tutorial(ti);
        for si in 0..t.steps.len() {
            assert_eq!(app.tut.active, Some((ti, si)), "tutorial {} out of step", t.id);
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
