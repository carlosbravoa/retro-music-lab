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
