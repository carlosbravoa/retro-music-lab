//! State-level tests for live input: MIDI messages (channel 10 routing,
//! sustain, transport, recording with the message's velocity) and the pads
//! (keypad, fingers, accent). They drive `App` without an audio device, like
//! the tests in `lib.rs`.

use crate::*;

fn app(preset: &str) -> (engine::AudioEngine, App) {
    let (eng, handle) = engine::create(48000, 256, None);
    let mut app = App::new(handle, "none".into());
    app.load_song(engine::presets::new_song(preset), None, String::new());
    (eng, app)
}

fn run(eng: &mut engine::AudioEngine, frames: usize) {
    let mut buf = vec![0f32; 512];
    for _ in 0..frames / 256 {
        eng.render(&mut buf);
    }
}

fn msg(bytes: &[u8]) -> midi::MidiInMsg {
    let mut m = [0u8; 3];
    m[..bytes.len()].copy_from_slice(bytes);
    (m, bytes.len() as u8)
}

#[test]
fn channel_10_plays_the_drum_track() {
    let (_eng, mut app) = app("nes");
    let drums = app.doc.song().tracks.iter().position(|t| t.is_percussion()).unwrap();
    app.selected = Some(0);
    assert_ne!(drums, 0);
    app.midi_message(msg(&[0x99, 36, 110]));
    assert_eq!(app.held_track.get(&HeldKey::Midi(36)), Some(&drums));
    assert_eq!(app.held.get(&HeldKey::Midi(36)), Some(&vec![36]), "drums are not snapped to the scale");
    app.midi_message(msg(&[0x89, 36, 0]));
    assert!(app.held.is_empty());
    // option off: channel 10 plays the selected track
    app.midi_ch10_drums = false;
    app.midi_message(msg(&[0x99, 36, 110]));
    assert_eq!(app.held_track.get(&HeldKey::Midi(36)), Some(&0));
    app.midi_message(msg(&[0x99, 36, 0])); // velocity-0 note-on releases
    assert!(app.held.is_empty());
    // other channels follow the selection
    app.midi_ch10_drums = true;
    app.midi_message(msg(&[0x90, 60, 90]));
    assert_eq!(app.held_track.get(&HeldKey::Midi(60)), Some(&0));
}

#[test]
fn sustain_pedal_holds_released_keys() {
    let (_eng, mut app) = app("nes");
    app.midi_message(msg(&[0xB0, 64, 127]));
    app.midi_message(msg(&[0x90, 60, 90]));
    app.midi_message(msg(&[0x80, 60, 0]));
    assert!(app.held.contains_key(&HeldKey::Midi(60)), "the pedal keeps it sounding");
    app.midi_message(msg(&[0xB0, 64, 0]));
    assert!(app.held.is_empty());
    // all notes off releases everything
    app.midi_message(msg(&[0x90, 62, 90]));
    app.midi_message(msg(&[0x90, 64, 90]));
    app.midi_message(msg(&[0xB0, 123, 0]));
    assert!(app.held.is_empty());
}

#[test]
fn start_and_stop_drive_the_transport() {
    let (mut eng, mut app) = app("nes");
    app.midi_message(msg(&[0xFA]));
    run(&mut eng, 512);
    assert!(app.handle.status.is_playing());
    app.midi_message(msg(&[0xFC]));
    run(&mut eng, 512);
    assert!(!app.handle.status.is_playing());
    app.midi_message(msg(&[0xFB]));
    run(&mut eng, 512);
    assert!(app.handle.status.is_playing());
}

#[test]
fn recorded_midi_notes_keep_their_velocity_and_track() {
    let (mut eng, mut app) = app("nes");
    let drums = app.doc.song().tracks.iter().position(|t| t.is_percussion()).unwrap();
    app.selected = Some(0);
    app.looping = true;
    app.apply_loop();
    app.toggle_record();
    run(&mut eng, 48000 * 2); // count-in
    assert_eq!(app.handle.status.countin.load(Ordering::Relaxed), 0);
    app.midi_message(msg(&[0x90, 57, 42]));
    app.midi_message(msg(&[0x99, 38, 120]));
    assert_eq!(app.pending.get(&(0, 57)).map(|(_, v)| *v), Some(42));
    assert_eq!(app.pending.get(&(drums, 38)).map(|(_, v)| *v), Some(120));
    run(&mut eng, 24000);
    app.midi_message(msg(&[0x80, 57, 0]));
    app.midi_message(msg(&[0x89, 38, 0]));
    app.toggle_record();
    let song = app.doc.song();
    assert_eq!(song.tracks[0].notes.iter().map(|n| (n.pitch, n.vel)).collect::<Vec<_>>(), vec![(57, 42)]);
    assert_eq!(song.tracks[drums].notes.iter().map(|n| (n.pitch, n.vel)).collect::<Vec<_>>(), vec![(38, 120)]);
    assert!(app.status_line.starts_with("Recorded 2 notes"));
}

fn kp(app: &mut App, sc: Scancode, down: bool) {
    if down {
        app.key_down(sc, None, Mod::NOMOD, false);
    } else {
        app.key_up(sc);
    }
}

#[test]
fn keypad_plays_pads_with_accent_and_soft() {
    let (_eng, mut app) = app("nes");
    let drums = app.doc.song().tracks.iter().position(|t| t.is_percussion()).unwrap();
    app.selected = Some(drums);
    app.pads.follow_track(app.selected_is_percussion());
    assert_eq!(app.pads.bank, pads::DRUMS);
    kp(&mut app, Scancode::Kp1, true);
    assert_eq!(app.held.get(&HeldKey::Pad(8)), Some(&vec![36]), "Kp1 = kick");
    assert!(app.pad_lit(8));
    kp(&mut app, Scancode::Kp1, false);
    assert!(app.held.is_empty());
    // hold + for accent: the pad plays nothing itself
    kp(&mut app, Scancode::KpPlus, true);
    assert!(app.held.is_empty() && app.pads.accent);
    app.step_record = true;
    kp(&mut app, Scancode::Kp2, true);
    kp(&mut app, Scancode::Kp2, false);
    kp(&mut app, Scancode::KpPlus, false);
    let snare = app.doc.song().tracks[drums].notes.iter().find(|n| n.pitch == 38).cloned().unwrap();
    assert_eq!(snare.vel, pads::ACCENT_VEL, "step record writes the accented hit");
    kp(&mut app, Scancode::KpMinus, true);
    kp(&mut app, Scancode::Kp3, true);
    kp(&mut app, Scancode::Kp3, false);
    kp(&mut app, Scancode::KpMinus, false);
    assert!(app.doc.song().tracks[drums].notes.iter().any(|n| n.pitch == 42 && n.vel == pads::SOFT_VEL));
    // Ctrl+keypad stays the UI scale
    let scale = app.ui_scale;
    app.key_down(Scancode::KpPlus, Some(Keycode::KpPlus), Mod::LCTRLMOD, false);
    assert!(app.ui_scale > scale);
    assert!(!app.pads.accent);
    // NumLock picks the next bank, which then sticks
    kp(&mut app, Scancode::NumLockClear, true);
    assert_eq!(app.pads.bank, pads::SCALE);
    assert!(app.pads.user_bank);
    // Auto: with the drums selected, scale pads play on the first melodic track
    kp(&mut app, Scancode::Kp1, true);
    assert_eq!(app.held_track.get(&HeldKey::Pad(8)), Some(&0), "scale pad on Lead");
    kp(&mut app, Scancode::Kp1, false);
    // pinned to the drum track they are silent and say why
    app.pads.target = pads::PadTarget::Track(drums);
    kp(&mut app, Scancode::Kp1, true);
    assert!(app.held.is_empty(), "scale pads are silent on a drum track");
    assert!(app.status_line.starts_with("Pads: they play on Drums, a drum track"), "{}", app.status_line);
}

#[test]
fn pads_play_on_their_own_track() {
    let (_eng, mut app) = app("nes");
    let drums = app.doc.song().tracks.iter().position(|t| t.is_percussion()).unwrap();
    app.selected = Some(0); // Lead, melodic
    // Auto: a drum pad goes to the drum track, a scale pad to the lead
    app.pads.pick(pads::DRUMS);
    app.pad_down(8, HeldKey::Pad(8));
    assert_eq!(app.held_track.get(&HeldKey::Pad(8)), Some(&drums));
    assert_eq!(app.held.get(&HeldKey::Pad(8)), Some(&vec![36]));
    app.pad_up(8, HeldKey::Pad(8));
    app.pads.pick(pads::SCALE);
    app.pad_down(8, HeldKey::Pad(8));
    assert_eq!(app.held_track.get(&HeldKey::Pad(8)), Some(&0));
    app.pad_up(8, HeldKey::Pad(8));
    // the keyboard still plays the selected track meanwhile
    app.key_down(Scancode::Q, None, Mod::NOMOD, false);
    assert_eq!(app.held_track.get(&HeldKey::Key(Scancode::Q)), Some(&0));
    app.key_up(Scancode::Q);
    // Track(n): every pad goes there (a drum pad on the melodic Bass is silent)
    app.pads.target = pads::PadTarget::Track(1);
    for bank in [pads::DRUMS, pads::SCALE] {
        app.pads.pick(bank);
        assert_eq!(app.pad_track(9), 1, "bank {bank}");
    }
    app.pad_down(9, HeldKey::Pad(9));
    assert_eq!(app.held_track.get(&HeldKey::Pad(9)), Some(&1));
    app.pad_up(9, HeldKey::Pad(9));
    app.pads.target = pads::PadTarget::Track(drums);
    app.pads.pick(pads::DRUMS);
    app.pad_down(9, HeldKey::Pad(9));
    assert_eq!(app.held_track.get(&HeldKey::Pad(9)), Some(&drums));
    app.pad_up(9, HeldKey::Pad(9));
    // a target beyond the tracks of a newly loaded song falls back to Auto
    app.pads.target = pads::PadTarget::Track(7);
    app.load_song(engine::presets::new_song("nes"), None, String::new());
    assert_eq!(app.pads.target, pads::PadTarget::Auto);
    assert_eq!(pads::PadTarget::from_setting("2"), pads::PadTarget::Track(2));
    assert_eq!(pads::PadTarget::from_setting("auto"), pads::PadTarget::Auto);
    assert_eq!(pads::PadTarget::Track(3).to_setting(), "3");
}

#[test]
fn recording_commits_pad_hits_on_their_target_track() {
    let (mut eng, mut app) = app("nes");
    let drums = app.doc.song().tracks.iter().position(|t| t.is_percussion()).unwrap();
    app.selected = Some(0);
    app.pads.pick(pads::DRUMS);
    app.looping = true;
    app.apply_loop();
    app.toggle_record();
    run(&mut eng, 48000 * 2); // count-in
    // keypad 2 = snare, with note repeat (Shift) for a few steps
    app.key_down(Scancode::Kp2, None, Mod::LSHIFTMOD, false);
    assert_eq!(app.pending.keys().map(|k| k.0).collect::<Vec<_>>(), vec![drums]);
    for _ in 0..6 {
        run(&mut eng, 2048);
        app.poll_pads();
    }
    app.key_up(Scancode::Kp2);
    app.toggle_record();
    let song = app.doc.song();
    let snares: Vec<_> = song.tracks[drums].notes.iter().filter(|n| n.pitch == 38).collect();
    assert!(snares.len() >= 2, "repeated hits recorded on the drum track ({})", snares.len());
    assert!(song.tracks[0].notes.is_empty(), "nothing on the selected lead");
}

#[test]
fn scale_pads_play_in_key_and_ignore_chord_mode() {
    let (_eng, mut app) = app("nes");
    app.selected = Some(0);
    app.doc.edit("key", |s| s.key = Some("A minor".into()));
    app.pads.follow_track(false);
    app.chord_mode = true;
    app.snap_key = true;
    kp(&mut app, Scancode::Kp1, true);
    assert_eq!(app.held.get(&HeldKey::Pad(8)), Some(&vec![69]), "I = A4 above middle C");
    kp(&mut app, Scancode::Kp1, false);
    app.shift_octave(-1);
    kp(&mut app, Scancode::Kp3, true);
    assert_eq!(app.held.get(&HeldKey::Pad(10)), Some(&vec![60]), "III = C4 an octave down");
    kp(&mut app, Scancode::Kp3, false);
}

#[test]
fn fingers_on_pads_win_over_the_piano() {
    use egui::{pos2, Rect, TouchPhase::*};
    let (_eng, mut app) = app("nes");
    app.selected = Some(0);
    app.doc.edit("no key", |s| s.key = None); // C major
    let r = |x0: f32, y0: f32| Rect::from_min_size(pos2(x0, y0), egui::vec2(60.0, 60.0));
    // a pad drawn over a piano key (they never overlap on screen; the pad must still win)
    app.key_hits = vec![(48, r(0.0, 0.0))];
    app.pad_hits = vec![(8, r(0.0, 0.0)), (9, r(70.0, 0.0)), (pads::ACCENT_PAD as u8, r(140.0, 0.0))];
    app.finger(Start, 1, pos2(10.0, 10.0));
    app.finger(Start, 2, pos2(80.0, 10.0));
    assert_eq!(app.held.len(), 2, "two pads at once");
    assert_eq!(app.held.get(&HeldKey::Finger(1)), Some(&vec![60]), "pad Kp1 = I, not the piano key");
    assert!(app.pad_lit(8) && app.pad_lit(9));
    app.finger(Move, 1, pos2(300.0, 300.0)); // sliding off does not drop the note
    assert_eq!(app.held.len(), 2);
    app.finger(End, 1, pos2(300.0, 300.0));
    app.finger(End, 2, pos2(80.0, 10.0));
    assert!(app.held.is_empty() && app.pad_fingers.is_empty());
    // the on-screen accent latches
    app.finger(Start, 3, pos2(150.0, 10.0));
    app.finger(End, 3, pos2(150.0, 10.0));
    assert!(app.pads.accent);
    // edit mode: a tap plays nothing (egui opens the sound menu)
    app.uist.pads_edit = true;
    app.finger(Start, 4, pos2(10.0, 10.0));
    assert!(app.held.is_empty());
    app.finger(End, 4, pos2(10.0, 10.0));
}

#[test]
fn held_pad_repeats_on_the_grid_while_stopped() {
    let (_eng, mut app) = app("nes");
    let drums = app.doc.song().tracks.iter().position(|t| t.is_percussion()).unwrap();
    app.selected = Some(drums);
    app.pads.follow_track(true);
    app.key_down(Scancode::Kp1, None, Mod::LSHIFTMOD, false);
    let id = HeldKey::Pad(8);
    let r = *app.pad_repeat.get(&id).expect("Shift+pad repeats");
    // one 1/16 step at the song tempo, in seconds
    let step_secs = app.quant.ticks() as f64 / PPQ as f64 * 60.0 / app.doc.song().initial_bpm();
    let at = |k: f64| r.since + std::time::Duration::from_secs_f64(step_secs * k);
    app.poll_pads_at(at(0.5));
    assert_eq!(app.pad_repeat[&id].hits, 0);
    app.poll_pads_at(at(1.1));
    assert_eq!(app.pad_repeat[&id].hits, 1);
    app.poll_pads_at(at(1.5));
    assert_eq!(app.pad_repeat[&id].hits, 1);
    app.poll_pads_at(at(3.2));
    assert_eq!(app.pad_repeat[&id].hits, 2, "a late frame retriggers once, not twice");
    app.key_up(Scancode::Kp1);
    app.poll_pads_at(at(5.0));
    assert!(app.pad_repeat.is_empty() && app.held.is_empty());
    // without Shift (and Repeat off) a pad plays once
    app.key_down(Scancode::Kp1, None, Mod::NOMOD, false);
    assert!(app.pad_repeat.is_empty());
}

#[test]
fn wheels_and_controllers_reach_the_selected_track() {
    let (mut eng, mut app) = app("nes");
    app.selected = Some(0);
    app.midi_message(msg(&[0xE0, 0x7F, 0x7F])); // full bend up
    app.midi_message(msg(&[0xB0, 1, 127])); // mod wheel
    app.midi_message(msg(&[0xB0, 7, 50]));
    app.midi_message(msg(&[0xB0, 11, 127]));
    run(&mut eng, 256);
    let live = eng.rack_mut().live(0);
    assert!((live.bend - 1.0).abs() < 0.001 && live.modulation == 1.0 && (live.volume - 0.5).abs() < 0.001, "{live:?}");
    assert!((app.wheels.bend - 1.0).abs() < 0.001, "the on-screen ribbon follows the keyboard");
    // aftertouch adds to the mod depth only when it is deeper than the wheel
    app.midi_message(msg(&[0xB0, 1, 0]));
    app.midi_message(msg(&[0xD0, 64]));
    run(&mut eng, 256);
    assert!((eng.rack_mut().live(0).modulation - 64.0 / 127.0).abs() < 0.01);
    // the on-screen ribbon: a finger bends, lifting springs back
    app.wheels.hits = [egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(100.0, 100.0)), egui::Rect::from_min_max(egui::pos2(100.0, 0.0), egui::pos2(140.0, 100.0))];
    app.finger(egui::TouchPhase::Start, 7, egui::pos2(6.0, 50.0));
    run(&mut eng, 256);
    assert!((eng.rack_mut().live(0).bend + 1.0).abs() < 0.001, "left edge: full bend down");
    assert!(app.held.is_empty(), "a finger on the wheels plays no note");
    app.finger(egui::TouchPhase::End, 7, egui::pos2(6.0, 50.0));
    run(&mut eng, 256);
    assert_eq!(eng.rack_mut().live(0).bend, 0.0);
    // the mod slider keeps its value
    app.finger(egui::TouchPhase::Start, 8, egui::pos2(120.0, 6.0));
    app.finger(egui::TouchPhase::End, 8, egui::pos2(120.0, 6.0));
    assert_eq!(app.wheels.modulation, 1.0);
}

#[test]
fn program_change_sets_a_gm_track_program_as_one_undo_step() {
    let (_eng, mut app) = app("gm");
    let melodic = app.doc.song().tracks.iter().position(|t| !t.is_percussion()).unwrap();
    app.selected = Some(melodic);
    let before = app.doc.song().clone();
    app.midi_message(msg(&[0xC0, 40]));
    let song = app.doc.song();
    let tr = &song.tracks[melodic];
    let prog = match song.instrument_for_track(tr) {
        Some(i) => i.get("program").and_then(|p| p.parse::<u8>().ok()).unwrap(),
        None => tr.program,
    };
    assert_eq!(prog, 40);
    app.doc.undo();
    assert_eq!(*app.doc.song(), before);
    // a chip track ignores it
    let (_eng, mut app) = app_nes_chip();
    let before = app.doc.song().clone();
    app.midi_message(msg(&[0xC0, 40]));
    assert_eq!(*app.doc.song(), before);
}

fn app_nes_chip() -> (engine::AudioEngine, App) {
    let (eng, mut app) = app("nes");
    app.selected = app.doc.song().tracks.iter().position(|t| !t.is_percussion());
    (eng, app)
}

/// Carlos's black-key probe: with Snap key on in an A minor song, the S key
/// (C#) sounds C#, never D, and so do MIDI in and a finger on the piano.
/// Snapping is an edit when notes are written, never a change to the sound.
#[test]
fn snap_key_never_changes_what_sounds() {
    let (_eng, mut app) = app("nes");
    app.selected = Some(0);
    app.keymap.octave = 0;
    app.doc.edit("key", |s| s.key = Some("A minor".into()));
    app.snap_key = true;
    kp(&mut app, Scancode::S, true);
    assert_eq!(app.held.get(&HeldKey::Key(Scancode::S)), Some(&vec![49]), "S = C#3 sounds as C#3");
    kp(&mut app, Scancode::S, false);
    app.init_midi_in(Box::new(|| {}), false);
    let sink = app.midi_in_sink.clone().unwrap();
    sink.push(&[0x90, 61, 100]);
    app.poll_midi_in();
    assert_eq!(app.held.get(&HeldKey::Midi(61)), Some(&vec![61]), "MIDI C#4 sounds as C#4");
    sink.push(&[0x80, 61, 0]);
    app.poll_midi_in();
    app.touch_down(7, 61);
    assert_eq!(app.held.get(&HeldKey::Finger(7)), Some(&vec![61]));
    app.touch_up(7);
    assert!(app.held.is_empty());
    assert!(app.doc.undo_labels().all(|l| l == "key"), "playing wrote nothing");
}
