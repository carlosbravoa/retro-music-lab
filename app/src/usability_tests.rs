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
    let bar = app.doc.song().bar_ticks(1);
    app.doc.edit("setup", |s| s.tracks[0].notes.extend([Note::new(q, q, 60, 100), Note::new(2 * q, q, 64, 90), Note::new(bar + q, q, 67, 80)]));
    app.selected = Some(0);
}

#[test]
fn copy_then_paste_at_a_later_bar_keeps_the_beats() {
    let mut app = app("nes");
    with_notes(&mut app);
    let q = PPQ as Tick;
    let bar = app.doc.song().bar_ticks(1);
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
    let bar = app.doc.song().bar_ticks(1);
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
    app.roll.hover_selected = true;
    assert_eq!(app.hint().as_deref(), Some("Drag moves the 3 selected notes · edge drag resizes them"));
    app.roll.hover_selected = false;
    app.roll.selection.clear();
    app.snap_key = true;
    app.doc.edit("set key", |s| s.key = None);
    assert!(app.hint().unwrap().starts_with("Snap key does nothing"));
    app.snap_key = false;
    app.looping = true;
    app.loop_custom = Some((0, app.doc.song().bar_ticks(1)));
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
    let bar = song.bar_ticks(1);
    assert!(drums.notes.iter().any(|n| n.start < bar) && drums.notes.iter().any(|n| n.start >= bar && n.start < 2 * bar));
    assert!(drums.notes.iter().all(|n| n.start < 2 * bar));
    let sel = app.selected.unwrap();
    assert!(!song.tracks[sel].is_percussion());
    assert!(app.looping);
    assert_eq!(app.loop_range(), (0, 2 * bar));
    assert!(!app.snap_key && app.snap_time && app.key().is_some(), "no snap is switched on: what is played sounds");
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
fn mcp_play_restores_follow_like_the_space_bar() {
    let mut app = app("nes");
    with_notes(&mut app);
    app.roll.follow = false; // as after a manual time scroll
    app.handle_mcp(mcp::Request::TransportPlay { bars: None }).unwrap();
    assert!(app.roll.follow, "an agent's transport_play follows the playhead again");
}

#[test]
fn follow_resumes_when_the_playhead_is_back_in_view() {
    let notes: Vec<Note> = (0..8).map(|i| Note::new(i as Tick * PPQ as Tick, PPQ as Tick / 2, 60, 100)).collect();
    let mut rig = RollRig::new(&notes);
    rig.roll.follow_pref = true;
    rig.roll.follow = false; // paused by a scroll
    rig.playing = true;
    let visible = (rig.roll.view.x / rig.roll.px_per_beat * PPQ as f32) as Tick;
    // the playhead far to the right of the view: Follow stays paused, the view stays
    rig.playhead = visible * 3;
    rig.frame(Vec::new());
    assert!(!rig.roll.follow, "out of view: still paused");
    assert_eq!(rig.roll.scroll_x, 0.0, "the view did not jump");
    // the playhead inside the view: Follow resumes and pages when it nears the right edge
    rig.playhead = visible / 2;
    rig.frame(Vec::new());
    assert!(rig.roll.follow, "in view: following again");
    rig.playhead = visible - 1;
    rig.frame(Vec::new());
    assert!(rig.roll.scroll_x > 0.0, "paged to keep the playhead in view");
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
    let bar = app.doc.song().bar_ticks(1);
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
    // GitHub's anchors: the heading (## or ###) in lower case, spaces as dashes
    let anchors: Vec<String> = manual.lines().filter_map(|l| l.strip_prefix("## ").or_else(|| l.strip_prefix("### "))).map(|h| h.to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-').collect::<String>().replace(' ', "-")).collect();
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

// --- the roll's mouse editing, driven through egui with raw pointer events

/// A piano roll in a bare egui context the size of a window: the roll fills
/// it from (0, 0), so its note area starts at the key column and the header.
struct RollRig {
    ctx: egui::Context,
    roll: crate::roll::RollView,
    song: score::Song,
    time: f64,
    mods: egui::Modifiers,
    pos: egui::Pos2,
    playhead: Tick,
    playing: bool,
    /// The window, in points.
    size: egui::Vec2,
}

const RIG_QUANT: Tick = PPQ as Tick / 4;

impl RollRig {
    fn new(notes: &[Note]) -> RollRig {
        let mut song = engine::presets::new_song("nes");
        song.tracks[0].notes = notes.to_vec();
        let mut rig = RollRig { ctx: egui::Context::default(), roll: crate::roll::RollView::default(), song, time: 0.0, mods: egui::Modifiers::NONE, pos: egui::pos2(600.0, 500.0), playhead: 0, playing: false, size: egui::vec2(1000.0, 600.0) };
        rig.roll.follow = false;
        rig.frame(vec![egui::Event::PointerMoved(rig.pos)]);
        rig.frame(Vec::new());
        rig
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> crate::roll::RollAction {
        self.time += 1.0 / 60.0;
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)), time: Some(self.time), modifiers: self.mods, events, ..Default::default() };
        let mut action = crate::roll::RollAction::None;
        let (roll, song, playhead, playing) = (&mut self.roll, &self.song, self.playhead, self.playing);
        let _ = self.ctx.run(raw, |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                action = roll.show(ui, song, Some(0), playhead, playing, RIG_QUANT, &[], None);
            });
        });
        action
    }

    /// Screen x of a tick and y of the middle of a pitch's row.
    fn x(&self, t: Tick) -> f32 {
        44.0 + (t as f32 - self.roll.scroll_x) * self.roll.px_per_beat / PPQ as f32
    }
    fn y(&self, pitch: u8) -> f32 {
        18.0 + (self.roll.scroll_pitch - pitch as f32 - 0.5) * self.roll.row_h
    }

    fn button(&mut self, pressed: bool) -> crate::roll::RollAction {
        let ev = egui::Event::PointerButton { pos: self.pos, button: egui::PointerButton::Primary, pressed, modifiers: self.mods };
        self.frame(vec![ev])
    }

    /// Press at `from`, move to `to` in 4-point steps, release; the action of
    /// the release frame (or of any frame that had one).
    fn drag(&mut self, from: egui::Pos2, to: egui::Pos2) -> crate::roll::RollAction {
        self.pos = from;
        self.frame(vec![egui::Event::PointerMoved(from)]);
        self.button(true);
        let steps = ((to - from).length() / 4.0).ceil().max(1.0) as i32;
        for k in 1..=steps {
            self.pos = from + (to - from) * (k as f32 / steps as f32);
            self.frame(vec![egui::Event::PointerMoved(self.pos)]);
        }
        let act = self.button(false);
        self.frame(Vec::new());
        act
    }

    fn click(&mut self, at: egui::Pos2) -> crate::roll::RollAction {
        self.pos = at;
        self.frame(vec![egui::Event::PointerMoved(at)]);
        self.button(true);
        let act = self.button(false);
        let after = self.frame(Vec::new());
        if matches!(act, crate::roll::RollAction::None) { after } else { act }
    }
}

fn sel(rig: &RollRig) -> Vec<usize> {
    let mut v: Vec<usize> = rig.roll.selection.iter().copied().collect();
    v.sort();
    v
}

#[test]
fn roll_drag_on_a_notes_right_edge_resizes_it() {
    let q = PPQ as Tick;
    let mut rig = RollRig::new(&[Note::new(q, q, 60, 100)]);
    let y = rig.y(60);
    // 3 points inside the right end, 12 points to the right: one 16th longer
    let from = egui::pos2(rig.x(2 * q) - 3.0, y);
    let act = rig.drag(from, from + egui::vec2(12.0, 0.0));
    assert!(matches!(act, crate::roll::RollAction::ResizeSelected { ddur } if ddur == RIG_QUANT as i64), "{act:?}");
    assert_eq!(sel(&rig), vec![0]);
}

#[test]
fn roll_vertical_drag_moves_a_short_note() {
    let q = PPQ as Tick;
    // a 16th: 12 points wide at the default zoom
    let mut rig = RollRig::new(&[Note::new(q, q / 4, 60, 100)]);
    let from = egui::pos2(rig.x(q) + 3.0, rig.y(60));
    let act = rig.drag(from, from - egui::vec2(0.0, 2.0 * rig.roll.row_h));
    assert!(matches!(act, crate::roll::RollAction::MoveSelected { dt: 0, dp: 2 }), "{act:?}");
    // its right half is the edge, but never all of it: the middle-right still resizes
    let from = egui::pos2(rig.x(q + q / 4) - 2.0, rig.y(60));
    let act = rig.drag(from, from + egui::vec2(12.0, 0.0));
    assert!(matches!(act, crate::roll::RollAction::ResizeSelected { .. }), "{act:?}");
}

#[test]
fn roll_box_then_drag_moves_and_resizes_every_selected_note() {
    let q = PPQ as Tick;
    let mut rig = RollRig::new(&[Note::new(q, q, 60, 100), Note::new(2 * q, q, 64, 100), Note::new(8 * q, q, 72, 100)]);
    // a box over the first two, from empty space above-left
    let (a, b) = (egui::pos2(rig.x(q / 2), rig.y(66)), egui::pos2(rig.x(3 * q) + 4.0, rig.y(59)));
    let act = rig.drag(a, b);
    assert!(matches!(act, crate::roll::RollAction::None), "{act:?}");
    assert_eq!(sel(&rig), vec![0, 1]);
    // resting on one of them: the status bar hint says what a drag does
    rig.pos = egui::pos2(rig.x(q + q / 2), rig.y(60));
    rig.frame(vec![egui::Event::PointerMoved(rig.pos)]);
    assert!(rig.roll.hover_selected);
    // a diagonal drag from the middle of one: both move, the box keeps them
    let from = egui::pos2(rig.x(q + q / 2), rig.y(60));
    let act = rig.drag(from, from + egui::vec2(24.0, -2.0 * rig.roll.row_h));
    assert!(matches!(act, crate::roll::RollAction::MoveSelected { dt, dp: 2 } if dt == 2 * RIG_QUANT as i64), "{act:?}");
    assert_eq!(sel(&rig), vec![0, 1]);
    // the right edge of one lengthens both
    let from = egui::pos2(rig.x(3 * q) - 2.0, rig.y(64));
    let act = rig.drag(from, from + egui::vec2(12.0, 0.0));
    assert!(matches!(act, crate::roll::RollAction::ResizeSelected { ddur } if ddur == RIG_QUANT as i64), "{act:?}");
    assert_eq!(sel(&rig), vec![0, 1]);
}

#[test]
fn roll_ctrl_click_toggles_and_ctrl_drag_adds_then_moves() {
    let q = PPQ as Tick;
    let mut rig = RollRig::new(&[Note::new(q, q, 60, 100), Note::new(2 * q, q, 64, 100), Note::new(4 * q, q, 67, 100)]);
    let mid = |rig: &RollRig, i: usize| {
        let n = &rig.song.tracks[0].notes[i];
        egui::pos2(rig.x(n.start + n.dur / 2), rig.y(n.pitch))
    };
    let p0 = mid(&rig, 0);
    rig.click(p0);
    assert_eq!(sel(&rig), vec![0]);
    rig.mods = egui::Modifiers::CTRL;
    let p1 = mid(&rig, 1);
    let act = rig.click(p1);
    assert!(matches!(act, crate::roll::RollAction::None), "{act:?}");
    assert_eq!(sel(&rig), vec![0, 1], "Ctrl+click adds");
    rig.click(p0);
    assert_eq!(sel(&rig), vec![1], "Ctrl+click again removes");
    // Ctrl+click on empty space adds no note and keeps the selection
    let empty = egui::pos2(rig.x(12 * q), rig.y(50));
    let act = rig.click(empty);
    assert!(matches!(act, crate::roll::RollAction::None), "{act:?}");
    assert_eq!(sel(&rig), vec![1]);
    // Ctrl+drag on an unselected note: it joins, and the whole selection moves
    let p2 = mid(&rig, 2);
    let act = rig.drag(p2, p2 + egui::vec2(0.0, -rig.roll.row_h * 2.0));
    assert!(matches!(act, crate::roll::RollAction::MoveSelected { dt: 0, dp: 2 }), "{act:?}");
    assert_eq!(sel(&rig), vec![1, 2]);
    // a plain drag on an unselected note replaces the selection
    rig.mods = egui::Modifiers::NONE;
    let act = rig.drag(p0, p0 + egui::vec2(0.0, -rig.roll.row_h));
    assert!(matches!(act, crate::roll::RollAction::MoveSelected { dt: 0, dp: 1 }), "{act:?}");
    assert_eq!(sel(&rig), vec![0]);
}

#[test]
fn roll_ctrl_wheel_notch_zooms_time_about_the_pointer() {
    let mut rig = RollRig::new(&[]);
    rig.roll.scroll_x = 4.0 * PPQ as f32;
    rig.pos = egui::pos2(344.0, 300.0);
    rig.frame(vec![egui::Event::PointerMoved(rig.pos)]);
    let tick_under = |rig: &RollRig| rig.roll.scroll_x + (rig.pos.x - 44.0) / rig.roll.px_per_beat * PPQ as f32;
    let (ppb, t0) = (rig.roll.px_per_beat, tick_under(&rig));
    rig.mods = egui::Modifiers::COMMAND;
    // SDL's notch as egui_sdl2_gl reports it: 8 points
    let wheel = |m| egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, 8.0), modifiers: m };
    rig.frame(vec![wheel(rig.mods)]);
    for _ in 0..40 {
        rig.frame(Vec::new());
    }
    let f = rig.roll.px_per_beat / ppb;
    assert!((f - crate::roll::WHEEL_ZOOM_STEP).abs() < 1e-3, "one notch scaled time by {f}");
    assert!((tick_under(&rig) - t0).abs() < 0.5, "the tick under the pointer moved from {t0} to {}", tick_under(&rig));
    // Ctrl+Shift+wheel: the rows, the pitch under the pointer stays
    let (rh, ppb) = (rig.roll.row_h, rig.roll.px_per_beat);
    let pitch_under = |rig: &RollRig| rig.roll.scroll_pitch - (rig.pos.y - 18.0) / rig.roll.row_h;
    let p0 = pitch_under(&rig);
    rig.mods = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
    rig.frame(vec![wheel(rig.mods)]);
    for _ in 0..40 {
        rig.frame(Vec::new());
    }
    assert!((rig.roll.row_h / rh - crate::roll::WHEEL_ZOOM_STEP).abs() < 1e-3, "rows scaled by {}", rig.roll.row_h / rh);
    assert_eq!(rig.roll.px_per_beat, ppb, "Ctrl+Shift leaves time alone");
    assert!((pitch_under(&rig) - p0).abs() < 0.05);
}

#[test]
fn roll_with_snap_time_off_places_and_moves_notes_at_the_pointer() {
    let q = PPQ as Tick;
    let mut rig = RollRig::new(&[Note::new(q, q, 60, 100)]);
    // on: a click 5 points into a 16th starts on its grid line
    let at = egui::pos2(rig.x(4 * q) + 5.0, rig.y(64));
    let act = rig.click(at);
    assert!(matches!(act, crate::roll::RollAction::AddNote { start, pitch: 64 } if start == 4 * q), "{act:?}");
    rig.roll.snap_time = false;
    let act = rig.click(at);
    assert!(matches!(act, crate::roll::RollAction::AddNote { start, pitch: 64 } if start > 4 * q && start < 4 * q + RIG_QUANT), "{act:?}");
    // a 9-point drag (three quarters of a 16th) moves by what it covers
    let from = egui::pos2(rig.x(q) + 20.0, rig.y(60));
    let act = rig.drag(from, from + egui::vec2(9.0, 0.0));
    assert!(matches!(act, crate::roll::RollAction::MoveSelected { dt, dp: 0 } if dt > 0 && dt < RIG_QUANT as i64), "{act:?}");
    // resizing keeps the grid
    let from = egui::pos2(rig.x(2 * q) - 3.0, rig.y(60));
    let act = rig.drag(from, from + egui::vec2(12.0, 0.0));
    assert!(matches!(act, crate::roll::RollAction::ResizeSelected { ddur } if ddur == RIG_QUANT as i64), "{act:?}");
    // a snap highlight is drawn while it fades and keeps the frames coming
    rig.roll.mark_moved(vec![(0, Note::new(q + 37, q, 61, 100), Note::new(q, q, 60, 100))], 0);
    rig.frame(Vec::new());
    assert_eq!(rig.roll.marks.len(), 1);
    assert!(rig.ctx.has_requested_repaint());
    rig.roll.marks[0].since -= crate::roll::MARK_FADE;
    rig.frame(Vec::new());
    assert!(rig.roll.marks.is_empty(), "gone after the fade");
}

/// Wave R: with a play order the roll draws a later pass transposed by its
/// entry (`A+2`); a click on a ghost note there selects the written note, a
/// drag moves the written note, and a click on empty space in it writes the
/// pitch with the transpose taken out.
#[test]
fn a_transposed_ghost_pass_edits_the_written_notes() {
    let song = crate::play_order_tests::ordered();
    let bar = song.bar_ticks(1);
    let lead = song.tracks[0].notes.clone();
    let mut rig = RollRig { ctx: egui::Context::default(), roll: crate::roll::RollView::default(), song, time: 0.0, mods: egui::Modifiers::NONE, pos: egui::pos2(600.0, 500.0), playhead: 0, playing: false, size: egui::vec2(1000.0, 600.0) };
    rig.roll.follow = false;
    rig.roll.repeats = engine::arrange::RepeatMap::new(&rig.song);
    rig.roll.scroll_pitch = 84.0;
    rig.frame(vec![egui::Event::PointerMoved(rig.pos)]);
    rig.frame(Vec::new());
    // A's C5 (72) plays again at played bar 3, two up: D5 (74)
    let c5 = lead.iter().position(|n| n.pitch == 72).unwrap();
    let at = egui::pos2(rig.x(2 * bar + 20), rig.y(74));
    rig.click(at);
    assert_eq!(sel(&rig), vec![c5], "the ghost is the written note");
    // a click on empty space in the pass writes into A, the transpose taken out
    rig.roll.selection.clear();
    let act = rig.click(egui::pos2(rig.x(2 * bar + 3 * score::PPQ as Tick / 2), rig.y(79)));
    match act {
        crate::roll::RollAction::AddNote { start, pitch } => {
            assert!(start < bar, "written in A's bar: {start}");
            assert_eq!(pitch, 77, "drawn G5 (79) in the +2 pass is a written F5");
        }
        other => panic!("{other:?}"),
    }
    // dragging the ghost up a row moves the written note up a semitone
    let act = rig.drag(at, egui::pos2(at.x, at.y - rig.roll.row_h));
    assert!(matches!(act, crate::roll::RollAction::MoveSelected { dt: 0, dp: 1 }), "{act:?}");
}

/// Wave T: a click inside a guide note's outline (anywhere along it) adds
/// exactly that note; a click a row away adds a normal note at the pointer.
#[test]
fn a_click_inside_a_guide_outline_adds_exactly_that_note() {
    let q = PPQ as Tick;
    let mut rig = RollRig::new(&[]);
    let g = Note::new(4 * q, 2 * q, 64, 100);
    rig.roll.guide = vec![g.clone()];
    rig.frame(Vec::new());
    let act = rig.click(egui::pos2(rig.x(5 * q) + 3.0, rig.y(64)));
    assert!(matches!(&act, crate::roll::RollAction::AddGuide(n) if *n == g), "{act:?}");
    let act = rig.click(egui::pos2(rig.x(5 * q) + 3.0, rig.y(65)));
    assert!(matches!(act, crate::roll::RollAction::AddNote { start, pitch: 65 } if start == 5 * q), "{act:?}");
    // matched (no longer passed in): a click there is a normal one
    rig.roll.guide.clear();
    let act = rig.click(egui::pos2(rig.x(5 * q) + 3.0, rig.y(64)));
    assert!(matches!(act, crate::roll::RollAction::AddNote { start, pitch: 64 } if start == 5 * q), "{act:?}");
}

/// Wave T review: guide notes revealed when a step starts stay in view
/// when the roll gets its real (small) size only afterwards, and again
/// after the window shrinks; a scroll of the user's ends that.
#[test]
fn revealed_guide_notes_stay_in_the_visible_roll_at_a_small_size() {
    let q = PPQ as Tick;
    let mut rig = RollRig::new(&[]);
    // closed hats on the eighths of bars 1-2, far below the default view (rows 84 down)
    rig.roll.guide = (0..16).map(|k| Note::new(k * q / 2, q / 2, 42, 100)).collect();
    // the step starts before the roll is laid out at its real size
    rig.roll.reveal_keep(0, 8 * q, 42, 42);
    for size in [egui::vec2(520.0, 260.0), egui::vec2(420.0, 200.0)] {
        rig.size = size;
        rig.frame(Vec::new());
        rig.frame(Vec::new());
        let area = rig.roll.note_area;
        assert!(area.height() < 240.0, "a small roll: {area:?}");
        assert_eq!(rig.roll.guide_rects.len(), 16);
        let first = rig.roll.guide_rects[0];
        assert!(area.contains_rect(first), "the first guide note {first:?} is in the note area {area:?}");
        let seen = rig.roll.guide_rects.iter().filter(|r| area.contains_rect(**r)).count();
        assert!(seen >= 4, "only {seen} guide notes in view at {size:?}");
        assert!(rig.roll.guide_span.is_some());
    }
    // the user scrolls away: the roll stays where they put it
    rig.roll.scroll_pitch = 100.0;
    rig.frame(Vec::new());
    rig.size = egui::vec2(500.0, 240.0);
    rig.frame(Vec::new());
    assert_eq!(rig.roll.scroll_pitch, 100.0);
}

/// Wave T review: a click on a guide cell of the pattern grid returns that
/// note; a click on another cell only moves the cursor.
#[test]
fn a_click_on_a_guide_cell_in_the_grid_adds_exactly_that_note() {
    let song = engine::presets::new_song("nes");
    let drums = song.tracks.iter().position(|t| t.is_percussion()).unwrap();
    let q = PPQ as Tick;
    let g = Note::new(q, q / 2, 38, 100);
    let mut grid = crate::grid::GridView::default();
    grid.guide = Some((drums, vec![g.clone()]));
    let ctx = egui::Context::default();
    let mut time = 0.0;
    let mut frame = |grid: &mut crate::grid::GridView, events: Vec<egui::Event>| {
        time += 1.0 / 60.0;
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 500.0))), time: Some(time), events, ..Default::default() };
        let mut action = crate::grid::GridAction::None;
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| action = grid.show(ui, &song, 0, q / 4, Some(0)));
        });
        action
    };
    frame(&mut grid, Vec::new());
    frame(&mut grid, Vec::new());
    assert_eq!(grid.guide_cells.len(), 1, "one guide cell drawn");
    let (cell, n) = grid.guide_cells[0].clone();
    assert_eq!(n, g);
    let span = grid.guide_span.unwrap();
    assert!(cell.min.x >= span.0 - 1.0 && cell.max.x <= span.1 + 1.0, "the cell is in the drums column");
    let mut click = |grid: &mut crate::grid::GridView, at: egui::Pos2| {
        frame(grid, vec![egui::Event::PointerMoved(at)]);
        let ev = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let a = frame(grid, vec![ev(true)]);
        let b = frame(grid, vec![ev(false)]);
        if matches!(b, crate::grid::GridAction::None) { a } else { b }
    };
    match click(&mut grid, cell.center()) {
        crate::grid::GridAction::AddGuide(r, c, n) => {
            assert_eq!((r, c), ((q / (q / 4)) as usize, drums), "row of beat 2, the drums column");
            assert_eq!(n, g);
        }
        _ => panic!("a click on the guide cell must add the guide note"),
    }
    // the cell under it (another row): only the cursor
    let below = cell.center() + egui::vec2(0.0, cell.height());
    assert!(matches!(click(&mut grid, below), crate::grid::GridAction::SetCursor(_, c) if c == drums));
}
