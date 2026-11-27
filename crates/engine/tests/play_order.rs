//! Wave R: a `## PLAY` order plays, exports and unrolls exactly like the
//! same song written out by hand, and the map between written and played
//! time answers for every pass.

use engine::arrange::{played_song, unroll_repeats, RepeatMap};
use engine::playable::Playable;
use score::{parse_score, Song, Tick};
use std::sync::Arc;

const HEAD: &str = "# SCORE v2\ntitle: Order\ntempo: 120 bpm\ntime_signature: 4/4\nkey: C major\npreset: nes\n\
## INSTRUMENT 0 \"sq\" chip=nes voice=pulse duty=50\n## INSTRUMENT 1 \"tri\" chip=nes voice=tri\n";

/// A (bar 1), B (bar 2), C (bar 3, left out of the order) and a loose bar 4.
fn ordered() -> Song {
    let text = format!(
        "{HEAD}## SECTION A bars=1-1\n## SECTION B bars=2-2\n## SECTION \"C part\" bars=3-3\n## PLAY  A  B  A+2  B x2\n\
## TRACK 0 \"Lead\" channel=0 program=80 instrument=0\n001:01.00 C5 1 v100\n001:03.00 E5 1 v100\n002:01.00 G5 2 v100\n003:01.00 C6 1 v100\n004:01.00 B5 1 v100\n\
## TRACK 1 \"Bass\" channel=1 program=33 instrument=1\n001:01.00 C3 2 v100\n002:01.00 G2 2 v100\n\
## TRACK 2 \"Drums\" channel=9 program=0\n001:01.00 Kick 1 v100\n002:01.00 Snare 1 v100\n"
    );
    parse_score(&text).unwrap()
}

/// The same song written out by hand: A B A(+2, drums as written) B B.
fn twin() -> Song {
    let text = format!(
        "{HEAD}## TRACK 0 \"Lead\" channel=0 program=80 instrument=0\n001:01.00 C5 1 v100\n001:03.00 E5 1 v100\n002:01.00 G5 2 v100\n\
003:01.00 D5 1 v100\n003:03.00 F#5 1 v100\n004:01.00 G5 2 v100\n005:01.00 G5 2 v100\n\
## TRACK 1 \"Bass\" channel=1 program=33 instrument=1\n001:01.00 C3 2 v100\n002:01.00 G2 2 v100\n003:01.00 D3 2 v100\n004:01.00 G2 2 v100\n005:01.00 G2 2 v100\n\
## TRACK 2 \"Drums\" channel=9 program=0\n001:01.00 Kick 1 v100\n002:01.00 Snare 1 v100\n003:01.00 Kick 1 v100\n004:01.00 Snare 1 v100\n005:01.00 Snare 1 v100\n"
    );
    parse_score(&text).unwrap()
}

fn events(song: &Song) -> String {
    let p = Playable::new(Arc::new(song.clone()));
    format!("{:?}|{}", p.events, p.end_tick)
}

#[test]
fn a_play_order_plays_and_exports_as_its_written_out_twin() {
    let (s, t) = (ordered(), twin());
    assert_eq!(s.play.len(), 4);
    assert_eq!((s.play[2].name.as_str(), s.play[2].transpose, s.play[3].times), ("A", 2, 2));
    assert_eq!(events(&s), events(&t), "the playable song");
    assert_eq!(engine::export::export_midi(&s).unwrap(), engine::export::export_midi(&t).unwrap(), "MIDI export");
    let (a, b) = (engine::nsf::export(&s, None).unwrap(), engine::nsf::export(&t, None).unwrap());
    assert_eq!((a.frames, &a.nsf.bytes), (b.frames, &b.nsf.bytes), "NSF export");
    // Unroll writes the twin: what plays is the same and the order is gone
    let mut u = s.clone();
    unroll_repeats(&mut u);
    assert!(u.play.is_empty());
    assert_eq!(events(&u), events(&t), "Unroll");
    assert_eq!(u.sections.iter().map(|x| (x.name.as_str(), x.start_bar, x.transpose)).collect::<Vec<_>>(), vec![("A", 1, 0), ("B", 2, 0), ("A 2", 3, 2), ("B 2", 4, 0), ("B 3", 5, 0)]);
    // the round trip keeps the order as written
    let again = parse_score(&score::write_score(&s)).unwrap();
    assert_eq!(again.play, s.play);
    assert!(score::write_score(&s).contains("## PLAY  A  B  A+2  B x2\n"), "{}", score::write_score(&s));
}

#[test]
fn the_map_answers_for_every_pass_and_shows_what_does_not_play() {
    let s = ordered();
    let bar = s.ticks_per_bar();
    let m = RepeatMap::new(&s);
    assert!(m.has_order() && !m.is_identity());
    assert_eq!(m.played_end(), Some(5 * bar));
    // A at 0 and 2; B at 1, 3, 4; then C and the loose bar 4 drawn after the end
    assert_eq!(m.copies(bar / 2).collect::<Vec<Tick>>(), vec![bar / 2, 2 * bar + bar / 2]);
    assert_eq!(m.copies(bar + 7).collect::<Vec<Tick>>(), vec![bar + 7, 3 * bar + 7, 4 * bar + 7]);
    assert_eq!(m.copies(2 * bar).collect::<Vec<Tick>>(), vec![5 * bar], "C: after the end");
    assert_eq!(m.copies(3 * bar).collect::<Vec<Tick>>(), vec![6 * bar], "the loose bar: after C");
    assert_eq!((m.passes(bar), m.passes(2 * bar), m.passes(3 * bar)), (3, 0, 0));
    let segs = m.segments();
    assert_eq!(segs.iter().filter(|x| x.played).count(), 5);
    assert_eq!(segs.iter().filter(|x| !x.played).count(), 2);
    let third_b = segs.iter().find(|x| x.played && x.section == Some(1) && x.pass == 2).unwrap();
    assert_eq!((third_b.at, third_b.passes, third_b.entry), (4 * bar, 3, Some(3)));
    assert_eq!(segs[2].transpose, 2, "the third segment is A+2");
    // to_source, both ways, for every played tick
    for p in (0..5 * bar).step_by(97) {
        let (src, pass) = m.to_source(p);
        let seg = m.segment_at(p).unwrap();
        assert_eq!(seg.pass, pass);
        assert_eq!(seg.played_at(src), p);
    }
    // seek near: inside the third B, a written tick of B lands in that pass
    assert_eq!(m.to_played_near(bar + 100, 4 * bar + 5), Some(4 * bar + 100));
    // from A's second pass the next B is the second
    assert_eq!(m.to_played_near(bar, 2 * bar + 5), Some(3 * bar));
    assert_eq!(m.to_played_near(2 * bar, 0), None, "C does not play");
    // a loop over B from inside its third pass loops that pass
    assert_eq!(m.loop_range(bar, 2 * bar, 4 * bar + 10), Some((4 * bar, 5 * bar)));
    // a loop over A..B from the start runs on through B (A then B are back to back)
    assert_eq!(m.loop_range(0, 2 * bar, 0), Some((0, 2 * bar)));
    // the played song: five bars, C and bar 4 gone, a section per pass
    let p = played_song(&s);
    assert!(p.play.is_empty());
    assert_eq!(p.end_tick(), 4 * bar + bar / 2, "the last B's two-beat notes");
    assert!(!p.tracks[0].notes.iter().any(|n| n.pitch == 84 || n.pitch == 83), "C6 (in C) and B5 (bar 4) do not play");
}

#[test]
fn a_tempo_change_and_a_lane_follow_the_jumps() {
    // B is slower and fades; A after B starts again at A's tempo and level
    let text = format!(
        "{HEAD}## SECTION A bars=1-1\n## SECTION B bars=2-2\n## PLAY A B A\n## TEMPO 002:01.00 90 bpm\n\
## TRACK 0 \"Lead\" channel=0 program=80 instrument=0\n001:01.00 C5 1 v100\n002:01.00 D5 1 v100\n\
## AUTOMATION track=0 param=volume\n001:01.00 100\n002:01.00 100\n002:04.00 20\n"
    );
    let s = parse_score(&text).unwrap();
    let bar = s.ticks_per_bar();
    let p = played_song(&s);
    assert_eq!(p.tempos.iter().map(|t| (t.tick / bar, t.bpm)).collect::<Vec<_>>(), vec![(0, 120.0), (1, 90.0), (2, 120.0)]);
    let lane = p.automation_points(0, "volume");
    assert_eq!(score::Automation::value_at(lane, 2 * bar), Some(100.0), "back to A's level at A: {lane:?}");
    assert_eq!(score::Automation::value_at(lane, 2 * bar - 1), Some(20.0), "B ends faded: {lane:?}");
}

#[test]
fn a_file_without_play_maps_as_before() {
    let mut s = ordered();
    s.play.clear();
    let m = RepeatMap::new(&s);
    assert!(m.is_identity());
    assert_eq!(events(&s), events(&played_song(&s)));
    // an order naming nothing known plays as written
    s.play = vec![score::PlayEntry::new("Nowhere")];
    assert!(RepeatMap::new(&s).is_identity());
}
