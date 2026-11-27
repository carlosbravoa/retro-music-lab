//! Wave S: time signature changes in the app. Rendered audio against the
//! same notes in one signature, the bar-header and transport edits as
//! single undo steps, the pickup, the roll's bar lines, copy and paste
//! over bars of several lengths, and MCP.

use crate::*;

const HEAD: &str = "# SCORE v2\ntitle: Meters\ntempo: 120 bpm\ntime_signature: 4/4\nkey: C major\npreset: nes\n\
## INSTRUMENT 0 \"sq\" chip=nes voice=pulse duty=50\n## INSTRUMENT 1 \"tri\" chip=nes voice=tri\n";

/// 4/4 bars 1-2, a 2/4 bar 3, 6/8 bars 4-5, 4/4 from bar 6.
fn meters() -> score::Song {
    let text = format!(
        "{HEAD}## SECTION Verse bars=1-3\n## SECTION Bridge bars=4-6\n## TIME 3 2/4\n## TIME 4 6/8\n## TIME 6 4/4\n\
## TRACK 0 \"Lead\" channel=0 program=80 instrument=0\n\
001:01.00 C5 1 v100\n002:01.00 D5 1 v100\n003:01.00 E5 1 v100\n004:01.00 F5 1 v100\n004:03.50 G5 0.5 v100\n005:01.00 A5 1 v100\n005:03.50 B5 0.5 v100\n006:01.00 C6 2 v100\n\
## TRACK 1 \"Bass\" channel=1 program=33 instrument=1\n001:01.00 C3 4 v100\n004:01.00 F2 3 v100\n"
    );
    score::parse_score(&text).unwrap()
}

fn app_with(song: score::Song) -> App {
    app_and_engine(song).1
}

fn app_and_engine(song: score::Song) -> (engine::AudioEngine, App) {
    crate::state_tests::scratch_config();
    let (eng, handle) = engine::create(48000, 256, None);
    let mut app = App::new(handle, "none".into());
    app.load_song(song, None, String::new());
    (eng, app)
}

fn run(eng: &mut engine::AudioEngine) {
    let mut buf = vec![0f32; 512];
    for _ in 0..4 {
        eng.render(&mut buf);
    }
}

const Q: Tick = score::PPQ as Tick;

/// Item 8: the WAV render plays ticks; the bars do not change a sample.
#[test]
fn a_song_with_changes_renders_the_same_samples_as_its_notes_in_one_signature() {
    let s = meters();
    let mut flat = s.clone();
    flat.time_changes.clear();
    let a = crate::render::render_song(&s, None, None).unwrap();
    let b = crate::render::render_song(&flat, None, None).unwrap();
    assert_eq!(a.len(), b.len());
    assert!(a.iter().zip(&b).all(|(x, y)| x == y), "samples differ");
    assert!(a.iter().any(|x| x.abs() > 0.01));
}

#[test]
fn a_time_change_from_the_bar_menu_is_one_undo_step_and_says_what_moved() {
    let mut app = app_with(meters());
    let steps = app.doc.undo_labels().count();
    // bar 7 becomes 3/4: the notes keep their ticks
    let before: Vec<Tick> = app.doc.song().tracks[0].notes.iter().map(|n| n.start).collect();
    app.set_time_sig(7, score::TimeSig { num: 3, den: 4 });
    assert_eq!(app.doc.undo_labels().count(), steps + 1);
    assert_eq!(app.doc.undo_labels().next(), Some("time 3/4 at bar 7"));
    assert_eq!(app.doc.song().sig_at_bar(7).to_string(), "3/4");
    assert!(app.status_line.contains("Time signature 3/4 from bar 7"), "{}", app.status_line);
    assert_eq!(app.doc.song().tracks[0].notes.iter().map(|n| n.start).collect::<Vec<_>>(), before);
    // bars 4-5 as 3/4: 6/8 and 3/4 are the same length, nothing moves
    app.set_time_sig(4, score::TimeSig { num: 3, den: 4 });
    assert!(app.status_line.contains("notes keep their place"), "{}", app.status_line);
    // the 2/4 bar 3 becomes 3/4: bar 4 (10 q) is no bar line any more
    app.set_time_sig(3, score::TimeSig { num: 3, den: 4 });
    assert!(app.status_line.contains("moved"), "{}", app.status_line);
    app.remove_time_sig(7);
    assert!(app.doc.song().time_changes.iter().all(|c| c.bar != 7));
    app.undo_steps(4);
    assert_eq!(app.doc.song().time_changes, meters().time_changes);
}

#[test]
fn the_transport_changes_the_signature_in_force_at_the_playhead() {
    let (mut eng, mut app) = app_and_engine(meters());
    // the playhead in bar 5 (6/8 from bar 4): the change at bar 4 is edited
    app.seek_src(app.doc.song().tick_of_bar(5) + Q);
    run(&mut eng);
    assert_eq!(app.doc.song().sig_at(app.play_pos()).to_string(), "6/8");
    app.set_time_sig_at_playhead(score::TimeSig { num: 9, den: 8 });
    assert_eq!(app.doc.song().sig_at_bar(4).to_string(), "9/8");
    assert_eq!(app.doc.song().sig_at_bar(1).to_string(), "4/4");
    assert!(app.status_line.contains("from bar 4 (the change in force at the playhead)"), "{}", app.status_line);
    // at bar 1 the header's
    app.seek_src(0);
    run(&mut eng);
    app.set_time_sig_at_playhead(score::TimeSig { num: 3, den: 4 });
    assert_eq!(app.doc.song().time_sig.to_string(), "3/4");
    assert!(app.status_line.contains("from bar 1"), "{}", app.status_line);
}

#[test]
fn a_pickup_from_the_song_tab_moves_the_music_and_undoes_in_one_step() {
    let mut app = app_with(meters());
    let steps = app.doc.undo_labels().count();
    app.set_pickup_beats(1.0);
    assert_eq!(app.doc.undo_labels().count(), steps + 1);
    assert_eq!(app.doc.song().time_sig.to_string(), "1/4");
    assert_eq!(app.doc.song().bar_beat(app.doc.song().tracks[0].notes[0].start), (2, 1.0));
    assert!(app.status_line.contains("first full bar is bar 2"), "{}", app.status_line);
    app.set_pickup_beats(1.5);
    assert_eq!(app.doc.song().time_sig.to_string(), "3/8");
    app.set_pickup_beats(5.0);
    assert!(app.status_line.contains("No pickup"), "{}", app.status_line);
    app.undo_steps(2);
    assert_eq!(app.doc.song().time_changes, meters().time_changes);
    assert_eq!(app.doc.song().time_sig, score::TimeSig::default());
}

#[test]
fn the_roll_draws_each_bar_in_its_signature_and_every_pass() {
    let s = meters();
    let rm = engine::arrange::RepeatMap::new(&s);
    let bars = crate::roll::drawn_bars(&s, &rm, 0, 21 * Q);
    assert_eq!(bars.iter().map(|b| (b.0 / (Q / 2), b.1)).collect::<Vec<_>>(), vec![(0, 1), (8, 2), (16, 3), (20, 4), (26, 5), (32, 6), (40, 7)]);
    assert_eq!(bars[3].3.beat_offsets().collect::<Vec<_>>(), vec![3 * Q / 2], "6/8: a line at the dotted quarter");
    // Bridge, Verse: the 6/8 bars first, then the Verse's 4/4 4/4 2/4
    let mut o = s.clone();
    o.play = vec![score::PlayEntry::new("Bridge"), score::PlayEntry::new("Verse")];
    let rm = engine::arrange::RepeatMap::new(&o);
    let bars = crate::roll::drawn_bars(&o, &rm, 0, 20 * Q);
    assert_eq!(bars.iter().map(|b| (b.0 / (Q / 2), b.1)).collect::<Vec<_>>(), vec![(0, 4), (6, 5), (12, 6), (20, 1), (28, 2), (36, 3)]);
}

#[test]
fn copy_and_ctrl_d_use_whole_bars_of_their_own_length() {
    let mut app = app_with(meters());
    app.selected = Some(0);
    // the two notes of bar 4 (6/8): a clip one 6/8 bar long
    let s = app.doc.song();
    let notes: Vec<score::Note> = s.tracks[0].notes.iter().filter(|n| s.bar_at(n.start) == 4).cloned().collect();
    let clip = crate::clipboard::Clip::from_notes(s, &notes, false).unwrap();
    assert_eq!(clip.span_ticks, 3 * Q);
    // Ctrl+D on them: one 6/8 bar later, onto bar 5
    app.roll.selection = app.doc.song().tracks[0].notes.iter().enumerate().filter(|(_, n)| app.doc.song().bar_at(n.start) == 4).map(|(i, _)| i).collect();
    app.duplicate_selection();
    let s = app.doc.song();
    let in5: Vec<(u32, f64)> = s.tracks[0].notes.iter().filter(|n| s.bar_at(n.start) == 5).map(|n| s.bar_beat(n.start)).collect();
    assert!(in5.contains(&(5, 1.0)) && in5.contains(&(5, 3.5)), "{in5:?}");
}

#[test]
fn song_info_lists_the_changes_and_the_pickup() {
    let mut app = app_with(meters());
    let v = app.handle_mcp(mcp::Request::SongInfo).unwrap();
    assert_eq!(v["time_signature"], "4/4");
    assert_eq!(v["time_changes"][1]["bar"], 4);
    assert_eq!(v["time_changes"][1]["time_signature"], "6/8");
    assert!(v.get("pickup_beats").is_none());
    app.set_pickup_beats(1.0);
    let v = app.handle_mcp(mcp::Request::SongInfo).unwrap();
    assert_eq!(v["pickup_beats"], 1.0);
    assert_eq!(v["time_signature"], "1/4");
    // a song without changes says nothing new
    let mut plain = app_with(engine::presets::new_song("nes"));
    assert!(plain.handle_mcp(mcp::Request::SongInfo).unwrap().get("time_changes").is_none());
}
