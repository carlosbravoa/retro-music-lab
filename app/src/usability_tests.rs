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

#[test]
fn undo_history_steps_several_at_once() {
    let mut app = app("nes");
    for i in 0..5u8 {
        app.doc.edit(format!("edit {i}"), |s| s.tracks[0].notes.push(Note::new(i as Tick * 10, 10, 60 + i, 100)));
    }
    assert_eq!(app.doc.undo_n(3).map(|(l, _)| l).as_deref(), Some("edit 2"));
    assert_eq!(app.doc.undo_labels().count(), 2);
    assert_eq!(app.doc.redo_labels().collect::<Vec<_>>(), vec!["edit 2", "edit 3", "edit 4"]);
    assert_eq!(app.doc.song().tracks[0].notes.len(), 2);
    app.redo_steps(2);
    assert_eq!(app.status_line, "Redid 2 steps up to \"edit 3\"");
    assert_eq!(app.doc.redo_labels().collect::<Vec<_>>(), vec!["edit 4"]);
    app.undo_steps(4);
    assert_eq!(app.status_line, "Undid 4 steps to before \"edit 0\"");
    assert!(!app.doc.can_undo());
    assert_eq!(app.doc.undo_n(1), None, "nothing left");
}

#[test]
fn undo_far_right_of_the_view_scrolls_the_roll_there() {
    let mut app = app("nes");
    let bar = app.doc.song().ticks_per_bar();
    // an edit on the bass in bar 40, low down, while the roll shows bar 1 of the lead
    let bass = 1;
    app.doc.edit("add note", |s| s.tracks[bass].notes.push(Note::new(39 * bar, PPQ as Tick, 30, 100)));
    app.selected = Some(0);
    app.roll.scroll_x = 0.0;
    app.roll.scroll_pitch = 84.0;
    app.undo_steps(1);
    assert!(app.roll.scroll_x > 30.0 * bar as f32, "scroll_x {} did not move to bar 40", app.roll.scroll_x);
    assert!(app.roll.scroll_x <= 39.0 * bar as f32, "the note is on screen");
    assert!(app.roll.scroll_pitch < 60.0, "pitch 30 brought into view (scroll_pitch {})", app.roll.scroll_pitch);
    assert_eq!(app.selected, Some(bass), "the track of the change is selected");
    assert_eq!(app.grid.col, bass);
    assert_eq!(app.grid.row, (39 * bar / app.quant.ticks()) as usize);
    // redo comes back to the same place; a tempo change moves nothing
    app.roll.scroll_x = 0.0;
    app.redo_steps(1);
    assert!(app.roll.scroll_x > 30.0 * bar as f32);
    let x = app.roll.scroll_x;
    app.doc.edit("tempo", |s| s.tempos[0].bpm = 99.0);
    app.undo_steps(1);
    assert_eq!(app.roll.scroll_x, x);
    // ◀◀ / Home reveal the playhead even with Follow off
    app.roll.follow = false;
    app.seek_reveal(0);
    assert_eq!(app.roll.reveal_at, Some(0));
}

#[test]
fn hints_follow_the_state() {
    let mut app = app("nes");
    app.selected = None;
    assert_eq!(app.hint().as_deref(), Some("Click a track on the left to edit it"));
    app.selected = Some(0);
    // an empty song: the hint points at the sound button first
    assert!(app.hint().unwrap().starts_with("The sound button under a track's name (Ctrl+I)"), "{:?}", app.hint());
    let mut s = app.doc.song().clone();
    s.tracks[1].notes.push(Note::new(0, 120, 40, 100));
    app.doc.replace("note on the bass", s);
    assert!(app.hint().unwrap().starts_with("Click in the roll to add a note"));
    with_notes(&mut app);
    assert_eq!(app.hint(), None, "nothing to suggest: the last message stays");
    app.recording = true;
    app.looping = false;
    assert!(app.hint().unwrap().starts_with("Loop is off"));
    app.recording = false;
    app.roll.selection = [0, 1, 2].into_iter().collect();
    assert!(app.hint().unwrap().starts_with("3 notes"), "{:?}", app.hint());
    app.roll.selection.clear();
    app.scale_lock = true;
    app.doc.edit("set key", |s| s.key = None);
    assert!(app.hint().unwrap().starts_with("Scale lock is on"));
    app.scale_lock = false;
    app.looping = true;
    app.loop_custom = Some((0, app.doc.song().ticks_per_bar()));
    assert!(app.hint().unwrap().starts_with("Looping bars 1-1"), "{:?}", app.hint());
    // a fresh message wins over the hint, an old one does not
    app.set_status("Saved x");
    assert_eq!(app.status_text(), ("Saved x".to_string(), false));
    app.status_set_at = std::time::Instant::now() - std::time::Duration::from_secs(9);
    assert!(app.status_text().1);
    app.uist.hints = false;
    assert_eq!(app.status_text().0, "Saved x");
}

#[test]
fn start_jamming_sets_up_a_loop_to_play_over() {
    let (_eng, handle) = engine::create(48000, 256, None);
    let mut app = App::new(handle, "none".into());
    app.metronome = true;
    app.start_jamming();
    let song = app.doc.song();
    let drums = song.tracks.iter().find(|t| t.is_percussion()).unwrap();
    let bar = song.ticks_per_bar();
    assert!(drums.notes.iter().any(|n| n.start < bar) && drums.notes.iter().any(|n| n.start >= bar && n.start < 2 * bar));
    assert!(drums.notes.iter().all(|n| n.start < 2 * bar));
    let sel = app.selected.unwrap();
    assert!(!song.tracks[sel].is_percussion());
    assert!(app.looping);
    assert_eq!(app.loop_range(), (0, 2 * bar));
    assert!(app.scale_lock && app.key().is_some());
    assert!(app.uist.show_keys && !app.metronome);
    assert_eq!(app.doc.undo_labels().collect::<Vec<_>>(), vec!["start jamming"]);
}

#[test]
fn follow_comes_back_when_play_starts() {
    let mut app = app("nes");
    with_notes(&mut app);
    app.roll.follow = false; // as after a manual time scroll
    app.toggle_play();
    assert!(app.roll.follow, "play start restores the user's choice");
    app.roll.follow_pref = false;
    app.roll.follow = false;
    app.handle.send(engine::Command::Stop);
    app.toggle_play();
    assert!(!app.roll.follow, "Follow off stays off");
}

#[test]
fn nsf_export_writes_the_file_and_names_what_was_left_out() {
    let mut app = app("nes");
    let q = PPQ as Tick;
    app.doc.edit("setup", |s| {
        s.tracks[0].notes.push(Note::new(0, q, 69, 100));
        let mut piano = score::Track::new("Piano", 3, 0);
        piano.notes.push(Note::new(0, q, 60, 100));
        s.tracks.push(piano);
    });
    let path = std::env::temp_dir().join(format!("retromusiclab-nsf-ui-{}.nsf", std::process::id()));
    app.export_nsf_to(path.clone());
    let ctx = egui::Context::default();
    let t0 = std::time::Instant::now();
    while app.nsf_job.is_some() {
        app.poll_nsf_export(&ctx);
        assert!(t0.elapsed().as_secs() < 30, "the export never finished");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(app.status_line.starts_with("Exported"), "{}", app.status_line);
    assert!(app.status_line.contains("1 General MIDI track left out"), "{}", app.status_line);
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(&bytes[..5], b"NESM\x1a");
}

#[test]
fn repeats_map_the_playhead_recording_and_midi_export_to_written_bars() {
    let mut app = app("nes");
    with_notes(&mut app);
    let q = PPQ as Tick;
    let bar = app.doc.song().ticks_per_bar();
    app.doc.edit("repeat", |s| s.sections.push(score::Section { name: "A".into(), start_bar: 1, end_bar: 2, repeat: 2, ..Default::default() }));
    // the transport in the second pass of bar 1: the written bar 1
    app.handle.status.position.store(2 * bar + q, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(app.play_pos(), q);
    assert_eq!(app.playhead_bar(), 0);
    // after the repeat, written bar 3 plays at bar 5
    app.handle.status.position.store(4 * bar, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(app.play_pos(), 2 * bar);
    // a key played in the second pass is recorded into the written bar
    app.add_to_take(0, 2 * bar + 2 * q, 2 * bar + 3 * q, 72, 100);
    let (_, n) = app.take.last().unwrap().clone();
    assert_eq!((n.start, n.dur), (2 * q, q));
    // the MIDI export plays the repeat: two extra bars
    let path = std::env::temp_dir().join(format!("retromusiclab-repeat-{}.mid", std::process::id()));
    app.export_midi_to(path.clone());
    let back = score::midi::import_midi(&std::fs::read(&path).unwrap()).unwrap();
    let _ = std::fs::remove_file(&path);
    let count = |s: &score::Song| s.tracks.iter().map(|t| t.notes.len()).sum::<usize>();
    assert_eq!(count(&back), count(app.doc.song()) + 3, "the three notes of bars 1-2 play twice");
    assert_eq!(back.length_bars(), app.doc.song().length_bars() + 2);
}

#[test]
fn every_tutorial_links_to_a_manual_section_and_the_manual_images_exist() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let manual = std::fs::read_to_string(root.join("docs/manual.md")).unwrap();
    // GitHub's anchors: the heading in lower case, spaces as dashes
    let anchors: Vec<String> = manual.lines().filter_map(|l| l.strip_prefix("## ")).map(|h| h.to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-').collect::<String>().replace(' ', "-")).collect();
    for t in crate::tutorial::tutorials() {
        assert!(anchors.iter().any(|a| a == t.manual), "tutorial {} links to #{}, not a heading of docs/manual.md", t.id, t.manual);
    }
    for (doc, text) in [("docs", manual.as_str()), ("", &std::fs::read_to_string(root.join("README.md")).unwrap())] {
        for part in text.split("](").skip(1) {
            let link = part.split(')').next().unwrap();
            if link.starts_with("http") {
                continue;
            }
            let (file, anchor) = link.split_once('#').map(|(f, a)| (f, Some(a))).unwrap_or((link, None));
            if !file.is_empty() {
                let path = root.join(doc).join(file);
                assert!(path.exists(), "{doc}: broken link {link}");
                if file.ends_with(".png") {
                    assert!(std::fs::metadata(&path).unwrap().len() < 300 * 1024, "{file} is over 300 KB");
                }
            }
            if let (Some(a), true) = (anchor, file.is_empty() || file.ends_with("manual.md")) {
                assert!(anchors.iter().any(|x| x == a), "{doc}: no heading for #{a}");
            }
        }
    }
}

#[test]
fn the_transport_takes_two_rows_on_touch_or_when_one_does_not_fit() {
    use crate::ui::transport_two_rows;
    // measured at 1280 wide: about 700 + 450 points of controls
    assert!(!transport_two_rows(false, 1264.0, 700.0, 450.0, 8.0), "the desktop keeps one row");
    assert!(transport_two_rows(false, 1040.0, 700.0, 450.0, 8.0), "too narrow: two rows");
    assert!(transport_two_rows(true, 4000.0, 700.0, 450.0, 8.0), "touch: always two rows");
    assert!(!transport_two_rows(false, 1264.0, 0.0, 0.0, 8.0), "before the first frame: one row");
}

#[test]
fn song_info_reports_the_played_length_when_sections_repeat() {
    let (_eng, handle) = engine::create(48000, 256, None);
    let mut app = App::new(handle, "none".into());
    app.load_song(engine::presets::demo_song("nes"), None, String::new());
    let info = crate::bridge::song_info(&app);
    assert!(info.get("played_seconds").is_none(), "no repeats: only the written length");
    app.doc.edit("set repeat", |s| s.sections[0].repeat = 2);
    let info = crate::bridge::song_info(&app);
    let (written, played) = (info["duration_seconds"].as_f64().unwrap(), info["played_seconds"].as_f64().unwrap());
    // section A is 4 of the 8 bars: played twice, the song is half again as long
    assert!((played / written - 1.5).abs() < 0.01, "written {written} s, played {played} s");
}
