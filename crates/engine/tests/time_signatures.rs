//! Wave S: bars of several signatures. Bar edits keep each bar's
//! signature, a section and a PLAY entry spanning a change play the right
//! length, the played song carries the bar map of what plays, and the
//! exports that play ticks do not care how the bars are drawn.

use engine::arrange::{delete_bars, duplicate_bars, insert_bars, pickup_ticks, played_song, set_pickup, RepeatMap};
use engine::playable::Playable;
use score::{parse_score, Song, Tick, TimeSig, PPQ};
use std::sync::Arc;

const Q: Tick = PPQ as Tick;

const HEAD: &str = "# SCORE v2\ntitle: Meters\ntempo: 120 bpm\ntime_signature: 4/4\nkey: C major\npreset: nes\n\
## INSTRUMENT 0 \"sq\" chip=nes voice=pulse duty=50\n## INSTRUMENT 1 \"tri\" chip=nes voice=tri\n";

/// 4/4 bars 1-2, a 2/4 bar 3, 6/8 bars 4-5, 4/4 from bar 6; a note on
/// every bar's first beat and one on the last eighth of each 6/8 bar.
fn meters() -> Song {
    let text = format!(
        "{HEAD}## SECTION Verse bars=1-3\n## SECTION Bridge bars=4-6\n## TIME 3 2/4\n## TIME 4 6/8\n## TIME 6 4/4\n\
## TRACK 0 \"Lead\" channel=0 program=80 instrument=0\n\
001:01.00 C5 1 v100\n002:01.00 D5 1 v100\n003:01.00 E5 1 v100\n004:01.00 F5 1 v100\n004:03.50 G5 0.5 v100\n005:01.00 A5 1 v100\n005:03.50 B5 0.5 v100\n006:01.00 C6 2 v100\n\
## TRACK 1 \"Bass\" channel=1 program=33 instrument=1\n001:01.00 C3 4 v100\n004:01.00 F2 3 v100\n"
    );
    parse_score(&text).unwrap()
}

fn starts(s: &Song) -> Vec<(u32, f64)> {
    s.tracks[0].notes.iter().map(|n| s.bar_beat(n.start)).collect()
}

fn sigs(s: &Song) -> Vec<String> {
    (1..=s.length_bars() + 1).map(|b| s.sig_at_bar(b).to_string()).collect()
}

#[test]
fn bar_edits_across_a_change_keep_each_bars_signature() {
    let s = meters();
    assert_eq!(sigs(&s), ["4/4", "4/4", "2/4", "6/8", "6/8", "4/4", "4/4"]);
    // two bars before bar 4: they continue the 2/4 bar, the 6/8 bars move on
    let mut a = s.clone();
    insert_bars(&mut a, 4, 2);
    assert_eq!(sigs(&a), ["4/4", "4/4", "2/4", "2/4", "2/4", "6/8", "6/8", "4/4", "4/4"]);
    assert_eq!(starts(&a)[3..], [(6, 1.0), (6, 3.5), (7, 1.0), (7, 3.5), (8, 1.0)]);
    assert_eq!((a.sections[1].start_bar, a.sections[1].end_bar), (6, 8));
    // delete the 2/4 bar and the first 6/8 bar
    let mut d = s.clone();
    delete_bars(&mut d, (3, 4));
    assert_eq!(sigs(&d), ["4/4", "4/4", "6/8", "4/4", "4/4"]);
    assert_eq!(starts(&d), [(1, 1.0), (2, 1.0), (3, 1.0), (3, 3.5), (4, 1.0)]);
    assert_eq!(d.sections.iter().map(|x| (x.start_bar, x.end_bar)).collect::<Vec<_>>(), [(1, 2), (3, 4)]);
    // duplicate the 2/4 and 6/8 bars after bar 5: the copies keep theirs
    let mut c = s.clone();
    duplicate_bars(&mut c, (3, 5), 6);
    assert_eq!(sigs(&c), ["4/4", "4/4", "2/4", "6/8", "6/8", "2/4", "6/8", "6/8", "4/4", "4/4"]);
    assert_eq!(starts(&c).iter().filter(|p| p.1 == 3.5).map(|p| p.0).collect::<Vec<_>>(), [4, 5, 7, 8]);
    assert_eq!(c.bar_beat(c.tracks[0].notes.last().unwrap().start), (9, 1.0));
    // the text round trip keeps the moved TIME lines
    for x in [&a, &d, &c] {
        assert_eq!(&parse_score(&score::write_score(x)).unwrap().time_changes, &x.time_changes);
    }
}

#[test]
fn a_section_and_a_play_entry_spanning_a_change_play_their_length() {
    let mut s = meters();
    // Bridge (bars 4-6: 3 + 3 + 4 quarters) twice, then the Verse (4 + 4 + 2)
    s.sections[1].repeat = 2;
    let p = played_song(&s);
    assert_eq!(p.tick_of_bar(10), (10 + 10 + 10) * Q);
    assert_eq!(sigs(&p)[..10], ["4/4", "4/4", "2/4", "6/8", "6/8", "4/4", "6/8", "6/8", "4/4", "4/4"]);
    assert_eq!((p.sections[1].start_bar, p.sections[1].end_bar), (4, 9));
    s.sections[1].repeat = 1;
    s.play = vec![score::PlayEntry { name: "Bridge".into(), transpose: 0, times: 2 }, score::PlayEntry::new("Verse")];
    let m = RepeatMap::new(&s);
    assert_eq!(m.played_end(), Some(30 * Q));
    let p = played_song(&s);
    assert_eq!(sigs(&p)[..9], ["6/8", "6/8", "4/4", "6/8", "6/8", "4/4", "4/4", "4/4", "2/4"]);
    assert_eq!(p.sections.iter().map(|x| (x.name.as_str(), x.start_bar, x.end_bar)).collect::<Vec<_>>(), [("Bridge", 1, 3), ("Bridge 2", 4, 6), ("Verse", 7, 9)]);
    // the second pass's last eighth of its first 6/8 bar
    assert!(p.tracks[0].notes.iter().any(|n| p.bar_beat(n.start) == (4, 3.5)));
    // the MIDI export says 6/8 at both passes, 4/4 between and at the Verse, 2/4 at its end
    let bytes = engine::export::export_midi(&s).unwrap();
    let back = score::midi::import_midi(&bytes).unwrap();
    assert_eq!(back.time_sig, TimeSig { num: 6, den: 8 });
    assert_eq!(back.time_changes.iter().map(|c| (c.bar, c.sig.to_string())).collect::<Vec<_>>(), [(3, "4/4".to_string()), (4, "6/8".into()), (6, "4/4".into()), (9, "2/4".into())]);
}

/// The same notes written in one signature play, render to NSF and
/// export to MIDI the same: only the bar lines differ (and the MIDI
/// file's time signature events).
#[test]
fn exports_play_ticks_whatever_the_bars() {
    let s = meters();
    let mut flat = s.clone();
    flat.time_changes.clear();
    flat.sections.clear();
    let mut s2 = s.clone();
    s2.sections.clear();
    let ev = |x: &Song| format!("{:?}|{}", Playable::new(Arc::new(x.clone())).events, Playable::new(Arc::new(x.clone())).end_tick);
    assert_eq!(ev(&s2), ev(&flat));
    let (a, b) = (engine::nsf::export(&s2, None).unwrap(), engine::nsf::export(&flat, None).unwrap());
    assert_eq!((a.frames, &a.nsf.bytes), (b.frames, &b.nsf.bytes), "NSF");
    let (ma, mb) = (score::midi::import_midi(&engine::export::export_midi(&s2).unwrap()).unwrap(), score::midi::import_midi(&engine::export::export_midi(&flat).unwrap()).unwrap());
    assert_eq!(ma.tracks, mb.tracks, "MIDI notes");
    assert_eq!(ma.tempos, mb.tempos);
}

#[test]
fn a_pickup_is_put_in_resized_and_removed() {
    let mut s = meters();
    assert_eq!(pickup_ticks(&s), 0);
    set_pickup(&mut s, Q).unwrap();
    assert_eq!(pickup_ticks(&s), Q);
    assert_eq!(s.time_sig, TimeSig { num: 1, den: 4 });
    assert_eq!(sigs(&s)[..5], ["1/4", "4/4", "4/4", "2/4", "6/8"]);
    assert_eq!(starts(&s)[0], (2, 1.0), "the music starts on the first full bar");
    assert_eq!((s.sections[0].start_bar, s.sections[0].end_bar), (2, 4));
    // an upbeat note, then a longer pickup: the upbeat stays at the bar's end
    s.tracks[0].notes.push(score::Note::new(Q / 2, Q / 2, 67, 90));
    s.sort_all();
    set_pickup(&mut s, 2 * Q).unwrap();
    assert_eq!(s.time_sig, TimeSig { num: 2, den: 4 });
    assert_eq!(s.bar_beat(s.tracks[0].notes[0].start), (1, 2.5));
    assert_eq!(starts(&s)[1], (2, 1.0));
    // half a beat: x/8
    set_pickup(&mut s, Q / 2).unwrap();
    assert_eq!(s.time_sig, TimeSig { num: 1, den: 8 });
    assert_eq!(s.bar_beat(s.tracks[0].notes[0].start), (1, 1.0));
    assert!(set_pickup(&mut s, 4 * Q).is_err(), "a whole bar is no pickup");
    set_pickup(&mut s, 0).unwrap();
    assert_eq!(pickup_ticks(&s), 0);
    assert_eq!(s.time_sig, TimeSig::default());
    assert_eq!(starts(&s)[0], (1, 1.0));
    assert_eq!(sigs(&s), sigs(&meters()));
}

#[test]
fn the_checker_names_the_changes() {
    let r = engine::check::check(&meters());
    assert!(r.summary.contains("4/4, 2/4 at bar 3, 6/8 at bar 4, 4/4 at bar 6"), "{}", r.summary);
}
