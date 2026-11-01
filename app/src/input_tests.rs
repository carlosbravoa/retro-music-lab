//! State-level tests for live input: MIDI messages (channel 10 routing,
//! sustain, transport, recording with the message's velocity). They drive
//! `App` without an audio device, like the tests in `lib.rs`.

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
