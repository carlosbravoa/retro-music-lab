//! Wave R: the play order in the app. Rendered audio against a written-out
//! twin, recording into a later pass, seeking and looping inside the third
//! appearance of a section and the transport's text there, the Order row's
//! actions and MCP.

use crate::*;

const HEAD: &str = "# SCORE v2\ntitle: Order\ntempo: 120 bpm\ntime_signature: 4/4\nkey: C major\npreset: nes\n\
## INSTRUMENT 0 \"sq\" chip=nes voice=pulse duty=50\n## INSTRUMENT 1 \"tri\" chip=nes voice=tri\n";

pub(crate) fn ordered() -> score::Song {
    let text = format!(
        "{HEAD}## SECTION A bars=1-1\n## SECTION B bars=2-2\n## SECTION \"C part\" bars=3-3\n## PLAY  A  B  A+2  B x2\n\
## TRACK 0 \"Lead\" channel=0 program=80 instrument=0\n001:01.00 C5 1 v100\n001:03.00 E5 1 v100\n002:01.00 G5 2 v100\n003:01.00 C6 1 v100\n\
## TRACK 1 \"Bass\" channel=1 program=33 instrument=1\n001:01.00 C3 2 v100\n002:01.00 G2 2 v100\n\
## TRACK 2 \"Pad\" channel=2 program=89 reverb=30\n001:01.00 E4 4 v80\n002:01.00 D4 4 v80\n"
    );
    score::parse_score(&text).unwrap()
}

fn twin() -> score::Song {
    let text = format!(
        "{HEAD}## TRACK 0 \"Lead\" channel=0 program=80 instrument=0\n001:01.00 C5 1 v100\n001:03.00 E5 1 v100\n002:01.00 G5 2 v100\n\
003:01.00 D5 1 v100\n003:03.00 F#5 1 v100\n004:01.00 G5 2 v100\n005:01.00 G5 2 v100\n\
## TRACK 1 \"Bass\" channel=1 program=33 instrument=1\n001:01.00 C3 2 v100\n002:01.00 G2 2 v100\n003:01.00 D3 2 v100\n004:01.00 G2 2 v100\n005:01.00 G2 2 v100\n\
## TRACK 2 \"Pad\" channel=2 program=89 reverb=30\n001:01.00 E4 4 v80\n002:01.00 D4 4 v80\n003:01.00 F#4 4 v80\n004:01.00 D4 4 v80\n005:01.00 D4 4 v80\n"
    );
    score::parse_score(&text).unwrap()
}

fn app_with(song: score::Song) -> (engine::AudioEngine, App) {
    crate::state_tests::scratch_config();
    let (eng, handle) = engine::create(48000, 256, None);
    let mut app = App::new(handle, "none".into());
    app.load_song(song, None, String::new());
    (eng, app)
}

fn run(eng: &mut engine::AudioEngine, frames: usize) {
    let mut buf = vec![0f32; 512];
    for _ in 0..frames / 256 {
        eng.render(&mut buf);
    }
}

/// The audio of `A B A+2 B x2` is the audio of the song written out (chips,
/// a SoundFont pad with its reverb tail).
#[test]
fn the_order_renders_the_same_samples_as_its_twin() {
    if sf2::find_soundfont().is_none() {
        eprintln!("no SoundFont: skipped");
        return;
    }
    let a = crate::render::render_song(&ordered(), None, None).unwrap();
    let b = crate::render::render_song(&twin(), None, None).unwrap();
    assert_eq!(a.len(), b.len());
    assert!(a.iter().zip(&b).all(|(x, y)| x == y), "samples differ");
    assert!(a.iter().any(|x| x.abs() > 0.01));
}

#[test]
fn recording_in_a_later_pass_lands_in_the_written_bars() {
    let (_eng, mut app) = app_with(ordered());
    let bar = app.doc.song().ticks_per_bar();
    // the third time B plays (played bar 5), a note at its second beat
    app.add_to_take(0, 4 * bar + score::PPQ as Tick, 4 * bar + 2 * score::PPQ as Tick, 64, 90);
    let (t, n) = app.take.last().unwrap().clone();
    assert_eq!((t, n.start, n.dur), (0, bar + score::PPQ as Tick, score::PPQ as Tick), "in B's written bar");
}

#[test]
fn seeking_and_looping_in_the_third_appearance_and_the_transport_text() {
    let (mut eng, mut app) = app_with(ordered());
    let bar = app.doc.song().ticks_per_bar();
    app.handle.send(engine::Command::Seek(4 * bar + 10));
    run(&mut eng, 512);
    assert_eq!(app.play_pos(), bar + 10, "the written bar under the playhead");
    let map = app.repeats();
    assert_eq!(crate::ui::pass_text(app.doc.song(), &map, app.handle.status.position()).as_deref(), Some("B 3/3"));
    assert_eq!(crate::ui::pass_text(app.doc.song(), &map, 2 * bar + 5).as_deref(), Some("A 2/2 +2"));
    // a seek to a written tick of B stays in this pass
    assert_eq!(app.seek_src(bar + 300), Some(4 * bar + 300));
    run(&mut eng, 512);
    // selecting B loops this pass of it, not the first
    app.select_section(1);
    assert_eq!(app.loop_sent, Some((4 * bar, 5 * bar)));
    // C does not play: no seek, a status line
    assert_eq!(app.seek_src(2 * bar), None);
    // no custom loop: the whole played song
    app.loop_custom = None;
    app.apply_loop();
    assert_eq!(app.loop_sent, Some((0, 5 * bar)));
}

#[test]
fn the_order_row_actions_and_mcp() {
    let mut song = ordered();
    song.play.clear();
    let (_eng, mut app) = app_with(song);
    // the first Play again starts the order from the sections as they stand
    app.play_again(1, None);
    let names: Vec<String> = app.doc.song().play.iter().map(score::write::play_entry_text).collect();
    assert_eq!(names, vec!["A", "B", "\"C part\"", "B"]);
    app.play_again(0, Some(0));
    assert_eq!(app.doc.song().play[1].name, "A");
    app.edit_entry("t", |p| p[1].transpose = 2);
    app.edit_entry("x", |p| p[4].times = 2);
    // a rename follows into the order, a removed marker leaves it
    app.doc.edit("rename section", |s| engine::arrange::rename_section(s, 0, "Intro"));
    assert_eq!(app.doc.song().play[0].name, "Intro");
    assert_eq!(score::write::play_entry_text(&app.doc.song().play[1]), "Intro+2");
    app.use_written_order();
    assert!(app.doc.song().play.is_empty());
    // MCP: play_set and song_info
    let r = app.handle_mcp(mcp::Request::PlaySet { order: "Intro B Intro+2 B x2".into() }).unwrap();
    assert_eq!(r["play"], serde_json::json!(["Intro", "B", "Intro+2", "B x2"]));
    assert_eq!(r["played_bars"], serde_json::json!(5));
    assert!(app.handle_mcp(mcp::Request::PlaySet { order: "Intro Nowhere".into() }).is_err());
    let v = app.handle_mcp(mcp::Request::TransportLocate { bar: 2 }).unwrap();
    assert_eq!((v["section"].as_str(), v["pass"].as_u64(), v["passes"].as_u64()), (Some("B"), Some(1), Some(3)));
    let v = app.handle_mcp(mcp::Request::TransportLocate { bar: 3 }).unwrap();
    assert_eq!(v["played"], serde_json::json!(false), "C part does not play");
    // the checker: an unknown name is an error, an unplayed section info
    app.doc.edit("x", |s| s.play.push(score::PlayEntry::new("Nowhere")));
    let t = engine::check::check(app.doc.song()).to_text();
    assert!(t.contains("error: PLAY entry 5 \"Nowhere\": no section has that name"), "{t}");
    assert!(t.contains("info: section \"C part\" (bars 3-3) is not in the play order"), "{t}");
    // Unroll writes it out and drops the order
    app.doc.edit("unroll", engine::arrange::unroll_repeats);
    assert!(app.doc.song().play.is_empty());
    assert_eq!(app.doc.song().ticks_per_bar() * 5, engine::arrange::RepeatMap::new(app.doc.song()).to_played(app.doc.song().ticks_per_bar() * 5));
}
