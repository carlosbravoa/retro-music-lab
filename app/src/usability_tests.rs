//! State-level tests for the editing basics: clipboard, marquee selection,
//! undo history, hints, Start jamming and follow. They drive `App` without an
//! audio device, like the tests in `lib.rs`.

use crate::*;

fn app(preset: &str) -> App {
    let (_eng, handle) = engine::create(48000, 256, None);
    let mut app = App::new(handle, "none".into());
    app.load_song(engine::presets::new_song(preset), None, String::new());
    app
}

/// Lead track with two notes in bar 1 (beats 2 and 3) and one in bar 2.
fn with_notes(app: &mut App) {
    let q = PPQ as Tick;
    let bar = app.doc.song().ticks_per_bar();
    app.doc.edit("setup", |s| s.tracks[0].notes.extend([Note::new(q, q, 60, 100), Note::new(2 * q, q, 64, 90), Note::new(bar + q, q, 67, 80)]));
    app.selected = Some(0);
}

#[test]
fn copy_then_paste_at_a_later_bar_keeps_the_beats() {
    let mut app = app("nes");
    with_notes(&mut app);
    let q = PPQ as Tick;
    let bar = app.doc.song().ticks_per_bar();
    assert!(!app.copy_selection(), "nothing selected yet");
    assert!(app.status_line.starts_with("Select notes first"));
    app.roll.selection = [0, 1].into_iter().collect();
    assert!(app.copy_selection());
    assert!(app.status_line.starts_with("Copied 2 notes"));
    assert!(app.clipboard_out.as_deref().unwrap().starts_with("001:02.00"));
    app.paste(Some(4 * bar)); // bar 5
    let t = &app.doc.song().tracks[0];
    assert_eq!(t.notes.len(), 5);
    let pasted: Vec<Tick> = t.notes.iter().filter(|n| n.start >= 4 * bar).map(|n| n.start).collect();
    assert_eq!(pasted, vec![4 * bar + q, 4 * bar + 2 * q]);
    assert_eq!(app.roll.selection.len(), 2, "pasted notes become the selection");
    assert!(app.roll.selection.iter().all(|i| t.notes[*i].start >= 4 * bar));
    assert_eq!(app.doc.undo_labels().next(), Some("paste 2 notes"));
    // default anchor: the playhead's bar (the playhead is at 0 here)
    app.paste(None);
    assert_eq!(app.doc.song().tracks[0].notes.len(), 7, "paste never removes notes");
    // append: after the last note (bar 5) -> bar 6
    app.paste_at_end();
    let t = &app.doc.song().tracks[0];
    assert!(t.notes.iter().any(|n| n.start == 5 * bar + q));
}

#[test]
fn cut_is_one_undo_step() {
    let mut app = app("nes");
    with_notes(&mut app);
    app.roll.selection = [0, 2].into_iter().collect();
    let depth = app.doc.undo_labels().count();
    app.cut_selection();
    assert_eq!(app.doc.song().tracks[0].notes.len(), 1);
    assert_eq!(app.doc.undo_labels().count(), depth + 1);
    assert_eq!(app.doc.undo_labels().next(), Some("cut 2 notes"));
    assert!(app.roll.selection.is_empty());
    app.doc.undo();
    assert_eq!(app.doc.song().tracks[0].notes.len(), 3);
    assert_eq!(app.clip.as_ref().unwrap().notes.len(), 2);
}

#[test]
fn paste_onto_another_track_keeps_pitches() {
    let mut app = app("nes");
    with_notes(&mut app);
    app.roll.selection = [0, 1, 2].into_iter().collect();
    app.copy_selection();
    app.selected = Some(2); // drums
    app.roll.selection.clear();
    app.paste(Some(0));
    let pitches: Vec<u8> = app.doc.song().tracks[2].notes.iter().map(|n| n.pitch).collect();
    assert_eq!(pitches, vec![60, 64, 67]);
    assert!(app.status_line.contains("pitches kept"), "{}", app.status_line);
    app.clip = None;
    app.paste(None);
    assert_eq!(app.status_line, "Nothing to paste");
}

#[test]
fn grid_copy_and_paste_use_the_cursor() {
    let mut app = app("nes");
    with_notes(&mut app);
    app.view = View::Grid;
    let step = app.quant.ticks();
    app.grid.col = 0;
    app.grid.row = (PPQ as Tick / step) as usize; // beat 2: the C
    assert!(app.copy_selection());
    assert_eq!(app.clip.as_ref().unwrap().notes.len(), 1);
    app.grid.col = 1;
    app.grid.row = 3;
    app.paste_in_grid();
    let t = &app.doc.song().tracks[1];
    assert_eq!(t.notes.len(), 1);
    assert_eq!(t.notes[0].start, 3 * step);
    assert_eq!(t.notes[0].pitch, 60);
}

#[test]
fn escape_clears_the_selection_when_nothing_is_held() {
    use sdl2::keyboard::{Keycode, Mod, Scancode};
    let mut app = app("nes");
    with_notes(&mut app);
    app.roll.selection = [0, 1].into_iter().collect();
    app.note_down(Scancode::Q);
    app.key_down(Scancode::Escape, Some(Keycode::Escape), Mod::NOMOD, false);
    assert_eq!(app.roll.selection.len(), 2, "a held key keeps the selection");
    app.note_up(Scancode::Q);
    app.key_down(Scancode::Escape, Some(Keycode::Escape), Mod::NOMOD, false);
    assert!(app.roll.selection.is_empty());
}
