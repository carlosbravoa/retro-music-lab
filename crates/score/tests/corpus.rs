//! Every file in tests/scores must parse, round-trip through text, and export to MIDI and back.
use score::*;

fn corpus() -> Vec<std::path::PathBuf> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/scores");
    let mut v: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "score").unwrap_or(false)).collect();
    v.sort();
    assert!(!v.is_empty(), "no corpus files");
    v
}

#[test]
fn corpus_roundtrips() {
    for p in corpus() {
        let song = load_path(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        assert!(!song.tracks.is_empty(), "{}", p.display());
        let text = write_score(&song);
        let again = parse_score(&text).unwrap_or_else(|e| panic!("{} rewrite: {e}", p.display()));
        assert_eq!(again, song, "{} text round-trip", p.display());
        let bytes = midi::export_midi(&song).unwrap();
        let back = midi::import_midi(&bytes).unwrap();
        let n1: usize = song.tracks.iter().map(|t| t.notes.len()).sum();
        let n2: usize = back.tracks.iter().map(|t| t.notes.len()).sum();
        assert_eq!(n1, n2, "{} midi note count", p.display());
        assert_eq!(back.tempos, song.tempos, "{} tempos", p.display());
    }
}

/// The skill's example songs (which use the playback settings: echo,
/// automation, section swaps and transpose, tempo changes) round-trip
/// through text, and the MIDI export carries at least every written note.
#[test]
fn skill_examples_roundtrip() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/retromusiclab-score/examples");
    let mut n = 0;
    for p in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().map(|e| e == "score").unwrap_or(false)) {
        let song = load_path(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let again = parse_score(&write_score(&song)).unwrap_or_else(|e| panic!("{} rewrite: {e}", p.display()));
        assert_eq!(again, song, "{} text round-trip", p.display());
        let back = midi::import_midi(&midi::export_midi(&song).unwrap()).unwrap();
        let written: usize = song.tracks.iter().map(|t| t.notes.len()).sum();
        let exported: usize = back.tracks.iter().map(|t| t.notes.len()).sum();
        assert!(exported >= written, "{}", p.display());
        n += 1;
    }
    assert!(n >= 6, "examples missing");
}

/// Flats in a flat key, an unusual spelling, double accidentals, header and
/// inline comments and 64th positions: a save writes the file back byte for byte.
#[test]
fn spellings_and_comments_round_trip_byte_for_byte() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/scores/spellings-and-comments.score");
    let text = std::fs::read_to_string(&path).unwrap();
    let song = load_path(&path).unwrap();
    assert_eq!(write_score(&song), text);
}

/// GM programs by name parse to their numbers (and are written as numbers);
/// unknown TEMPO and AUTOMATION keys are kept.
#[test]
fn program_names_and_kept_keys() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/scores/program-names-and-kept-keys.score");
    let song = load_path(&path).unwrap();
    assert_eq!(song.tracks[0].program, 68);
    assert_eq!(song.instruments[0].get("program"), Some("0"));
    let out = write_score(&song);
    assert!(out.contains("program=68") && !out.contains("program=Oboe"), "{out}");
    assert!(out.contains("90 bpm  ramp=2") && out.contains("param=volume  step=1"), "{out}");
}

/// Wave P: the sends and the song's room and level are read from the file,
/// kept byte for byte, and go out as CC 91 / CC 93.
#[test]
fn sends_room_and_master_round_trip() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/scores/reverb-chorus-master.score");
    let text = std::fs::read_to_string(&path).unwrap();
    let song = parse_score(&text).unwrap();
    assert_eq!(write_score(&song), text);
    assert_eq!((master_percent(&song), reverb_type(&song), reverb_time(&song)), (75.0, ReverbType::Plate, 1.2));
    assert_eq!((song.tracks[0].reverb(), song.tracks[0].chorus()), (0.6, 0.35));
    assert_eq!((song.tracks[2].reverb(), song.tracks[2].chorus()), (0.0, 0.0));
    let back = midi::import_midi(&midi::export_midi(&song).unwrap()).unwrap();
    assert_eq!(attr(&back.tracks[0].attrs, "reverb"), Some("60"));
    assert_eq!(attr(&back.tracks[0].attrs, "chorus"), Some("35"));
    assert_eq!(attr(&back.tracks[2].attrs, "reverb"), None);
}

/// `artist:` and `album:` (free text, for an audio export's tags) are read
/// and the file is written back byte for byte.
#[test]
fn artist_and_album_header_keys() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/scores/artist-and-album.score");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut song = parse_score(&text).unwrap();
    assert_eq!(artist(&song), "Carla Chip & the Blips");
    assert_eq!(album(&song), "Songs for Ñandú (2026)");
    assert_eq!(write_score(&song), text);
    set_header_text(&mut song, "artist", "  ");
    set_header_text(&mut song, "album", "Two\nlines");
    assert_eq!(artist(&song), "");
    assert_eq!(album(&song), "Two lines");
    assert!(!write_score(&song).contains("artist:"));
}

/// Wave R: a section's `key=` is kept byte for byte, spells its notes (Bb
/// and Eb in B flat major, not A# and D#) and changes the MIDI export's key
/// signature at its start and back after it; the modes take their parent
/// major's signature.
#[test]
fn section_keys_round_trip_and_reach_the_key_signature() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/scores/scales-and-section-keys.score");
    let text = std::fs::read_to_string(&path).unwrap();
    let song = parse_score(&text).unwrap();
    assert_eq!(write_score(&song), text);
    assert_eq!(song.sections[1].key.as_deref(), Some("Bb major"));
    assert_eq!(song.sections[3].key.as_deref(), Some("E blues"));
    assert!(song.tracks[0].notes.iter().all(|n| n.written.is_none()), "every name is the default spelling of its section's key");
    let tpb = song.ticks_per_bar();
    assert_eq!(song.key_text_at(0), Some("G minor"));
    assert_eq!(song.key_text_at(tpb), Some("Bb major"));
    let bytes = midi::export_midi(&song).unwrap();
    let smf = midly::Smf::parse(&bytes).unwrap();
    let midly::Timing::Metrical(tpq) = smf.header.timing else { panic!("timing") };
    let file_bar = tpq.as_int() as u32 * 4;
    let mut t = 0u32;
    let sigs: Vec<(u32, i8, bool)> = smf.tracks[0].iter().filter_map(|e| {
        t += e.delta.as_int();
        match e.kind {
            midly::TrackEventKind::Meta(midly::MetaMessage::KeySignature(n, m)) => Some((t / file_bar, n, m)),
            _ => None,
        }
    }).collect();
    // G minor, Bb major (bar 2), D dorian = C major (bar 3), E blues +2 = F# minor (bar 4), back to G minor after
    assert_eq!(sigs, vec![(0, -2, true), (1, -2, false), (2, 0, false), (3, 3, true), (4, -2, true)]);
}

/// Wave R: a `## PLAY` order (quoted names, `+2 x2`, a name that ends in
/// digits, two PLAY lines joined) and section keys round-trip byte for byte.
#[test]
fn play_order_round_trips() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/scores/play-order-and-section-keys.score");
    let text = std::fs::read_to_string(&path).unwrap();
    let song = parse_score(&text).unwrap();
    assert_eq!(write_score(&song), text);
    let e = |n: &str, t: i8, x: u32| PlayEntry { name: n.into(), transpose: t, times: x };
    assert_eq!(song.play, vec![e("Verse 1", 0, 1), e("Chorus", 0, 1), e("Verse 1", 2, 1), e("Chorus", 2, 2), e("Mid-8", -1, 1), e("Verse-2", 0, 1), e("Chorus", 0, 3)]);
    assert_eq!(song.play_order().len(), 7);
    assert_eq!(song.sections[4].key.as_deref(), Some("A dorian"));
    // unknown names and bad tokens
    assert!(parse_score("## SECTION A bars=1-1\n## PLAY A x0\n").is_err());
    assert!(parse_score("## PLAY x2 A\n").is_err());
    let s = parse_score("## SECTION A bars=1-1\n## PLAY A Nowhere\n").unwrap();
    assert_eq!((s.play.len(), s.play_order().len()), (2, 1), "kept, skipped when playing");
}

/// Wave S: TIME lines (a pickup, a 2/4 bar, a 6/8 stretch, with a
/// comment) round-trip byte for byte, and positions count each bar in its
/// own signature.
#[test]
fn time_signatures_round_trip_and_count_their_bars() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/scores/time-signatures-and-pickup.score");
    let text = std::fs::read_to_string(&path).unwrap();
    let song = parse_score(&text).unwrap();
    assert_eq!(write_score(&song), text);
    let q = PPQ as Tick;
    assert_eq!(song.time_sig, TimeSig { num: 1, den: 4 });
    assert_eq!(song.time_changes.len(), 4);
    assert_eq!(song.time_changes[1].comments.trailing.as_deref(), Some("# the turn"));
    // pickup 1 q, bars 2-3 of 4 q, bar 4 of 2 q, bars 5-7 of 3 q
    assert_eq!([2, 4, 5, 8].map(|b| song.tick_of_bar(b)), [q, 9 * q, 11 * q, 20 * q]);
    assert_eq!(song.tempos[1].tick, 11 * q);
    assert_eq!(song.tracks[0].notes[1].start, q / 2);
    assert_eq!(song.automation[0].points[1].0, 17 * q + 2 * q);
    assert_eq!(song.length_bars(), 8);
}
