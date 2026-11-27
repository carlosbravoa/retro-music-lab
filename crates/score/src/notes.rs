//! Pitch names, GM drum names and GM program names.

const NAMES_SHARP: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// MIDI note number -> scientific pitch name. 60 -> "C4".
pub fn note_name(midi: u8) -> String {
    let octave = (midi as i32) / 12 - 1;
    format!("{}{}", NAMES_SHARP[(midi % 12) as usize], octave)
}

/// "C4" / "F#5" / "Db3" / "F##4" / "Bbb3" / "n60" -> MIDI note number.
pub fn name_to_midi(name: &str) -> Option<u8> {
    let name = name.trim();
    if let Some(num) = name.strip_prefix('n') {
        return num.parse::<u8>().ok().filter(|n| *n <= 127);
    }
    let sp = parse_spelled(name)?;
    let midi = (sp.octave + 1) * 12 + LETTER_PC[sp.letter as usize] as i32 + sp.acc as i32;
    (0..=127).contains(&midi).then_some(midi as u8)
}

/// Pitch classes of the natural letters C D E F G A B.
const LETTER_PC: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
const LETTERS: [char; 7] = ['C', 'D', 'E', 'F', 'G', 'A', 'B'];

/// A pitch name taken apart: letter (0 = C .. 6 = B), accidental
/// (-2 = double flat .. +2 = double sharp) and octave as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spelled {
    pub letter: u8,
    pub acc: i8,
    pub octave: i32,
}

/// "F##4" -> letter F, +2, octave 4. Accidentals: `#`, `##`, `b`, `bb`.
pub fn parse_spelled(name: &str) -> Option<Spelled> {
    let mut chars = name.chars();
    let c = chars.next()?.to_ascii_uppercase();
    let letter = LETTERS.iter().position(|l| *l == c)? as u8;
    let rest = &name[1..];
    let (acc, oct) = if let Some(r) = rest.strip_prefix("##") {
        (2, r)
    } else if let Some(r) = rest.strip_prefix('#') {
        (1, r)
    } else if let Some(r) = rest.strip_prefix("bb") {
        (-2, r)
    } else if let Some(r) = rest.strip_prefix('b') {
        (-1, r)
    } else {
        (0, rest)
    };
    if oct.is_empty() || !oct.chars().enumerate().all(|(i, ch)| ch.is_ascii_digit() || (i == 0 && ch == '-')) {
        return None;
    }
    Some(Spelled { letter, acc, octave: oct.parse().ok()? })
}

/// The written form of a letter, accidental and MIDI pitch (the octave
/// follows the letter: B#3 is MIDI 60, Cb5 is MIDI 71).
fn format_spelled(letter: u8, acc: i8, midi: u8) -> String {
    let natural = midi as i32 - acc as i32;
    let octave = (natural - LETTER_PC[letter as usize] as i32).div_euclid(12) - 1;
    let a = match acc {
        2 => "##",
        1 => "#",
        -1 => "b",
        -2 => "bb",
        _ => "",
    };
    format!("{}{a}{octave}", LETTERS[letter as usize])
}

/// The scale a `key:` text names after its tonic, as the app writes it:
/// "major", "minor", "harmonic minor", "melodic minor", "dorian",
/// "phrygian", "lydian", "mixolydian", "locrian", "major pentatonic",
/// "minor pentatonic", "blues", "chromatic". Common spellings are forgiven:
/// nothing, `maj`, `ionian` for major; `m`, `min`, `aeolian`, `natural
/// minor` for minor; `harm`, `harmonic`, `melodic`, `pentatonic` (major),
/// either word order for the pentatonics, any case and spacing. None for
/// anything else (the text is then not a key).
pub fn mode_word(text: &str) -> Option<&'static str> {
    let w: Vec<String> = text.split_whitespace().map(|w| w.to_ascii_lowercase()).collect();
    let w: Vec<&str> = w.iter().map(String::as_str).collect();
    Some(match w.as_slice() {
        [] | ["major"] | ["maj"] | ["ionian"] => "major",
        ["m"] | ["minor"] | ["min"] | ["aeolian"] | ["natural", "minor"] | ["natural", "min"] => "minor",
        ["harmonic", "minor"] | ["harmonic", "min"] | ["harm"] | ["harmonic"] | ["harm", "minor"] => "harmonic minor",
        ["melodic", "minor"] | ["melodic", "min"] | ["melodic"] | ["mel", "minor"] => "melodic minor",
        ["dorian"] => "dorian",
        ["phrygian"] => "phrygian",
        ["lydian"] => "lydian",
        ["mixolydian"] | ["mixo"] => "mixolydian",
        ["locrian"] => "locrian",
        ["pentatonic"] | ["penta"] | ["major", "pentatonic"] | ["pentatonic", "major"] | ["maj", "pentatonic"] | ["major", "penta"] => "major pentatonic",
        ["minor", "pentatonic"] | ["pentatonic", "minor"] | ["m", "pentatonic"] | ["min", "pentatonic"] | ["minor", "penta"] => "minor pentatonic",
        ["blues"] | ["minor", "blues"] => "blues",
        ["chromatic"] | ["none"] => "chromatic",
        _ => return None,
    })
}

/// How a key spells its notes: its tonic letter and accidental as written
/// in `key:`, and the family that decides the chromatic notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeySpelling {
    pub letter: u8,
    pub acc: i8,
    pub family: KeyFamily,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyFamily {
    /// Major, and the modes with a major third (lydian, mixolydian, major pentatonic).
    Major,
    /// Minor (natural, harmonic, melodic), dorian, phrygian, minor pentatonic.
    Minor,
    /// The blues scale and locrian: minor, with the flat fifth as a flat.
    Blues,
}

/// Letter steps above the tonic for each of the 12 semitones above it.
///
/// Major family (in C): C C# D Eb E F F# G Ab A Bb B: the raised tonic and
/// fourth are sharps (secondary dominants of ii and V); the third, sixth
/// and seventh borrowed from the minor are flats. So C# rather than Db in C
/// major: the Neapolitan Db is rarer than V/ii's C#.
///
/// Minor family (in A): A Bb B C C# D D# E F F# G G#: the raised third,
/// fourth, sixth and seventh are sharps (or naturals in a flat key: B and E
/// natural, F# and C# in G minor), the lowered second (Neapolitan) a flat.
const MAJOR_STEPS: [u8; 12] = [0, 0, 1, 2, 2, 3, 3, 4, 5, 5, 6, 6];
const MINOR_STEPS: [u8; 12] = [0, 1, 1, 2, 2, 3, 3, 4, 5, 5, 6, 6];
const BLUES_STEPS: [u8; 12] = [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6];

impl KeySpelling {
    /// `key:` text as the app writes and reads it: "G minor", "Bb major",
    /// "F#m", "D dorian", "A blues". None for text that is not a key.
    pub fn parse(text: &str) -> Option<KeySpelling> {
        let s = text.trim();
        let c = s.chars().next()?.to_ascii_uppercase();
        let letter = LETTERS.iter().position(|l| *l == c)? as u8;
        let rest = &s[1..];
        let (acc, rest) = if let Some(r) = rest.strip_prefix('#') {
            (1, r)
        } else if let Some(r) = rest.strip_prefix('b') {
            (-1, r)
        } else {
            (0, rest)
        };
        let family = match mode_word(rest)? {
            "major" | "lydian" | "mixolydian" | "major pentatonic" | "chromatic" => KeyFamily::Major,
            "blues" | "locrian" => KeyFamily::Blues,
            _ => KeyFamily::Minor,
        };
        Some(KeySpelling { letter, acc, family })
    }

    fn tonic_pc(&self) -> i32 {
        LETTER_PC[self.letter as usize] as i32 + self.acc as i32
    }

    /// The letter and accidental this key gives MIDI pitch `midi` (None
    /// when it would need more than a double accidental).
    pub fn letter_for(&self, midi: u8) -> Option<(u8, i8)> {
        let rel = (midi as i32 - self.tonic_pc()).rem_euclid(12) as usize;
        let steps = match self.family {
            KeyFamily::Major => MAJOR_STEPS,
            KeyFamily::Minor => MINOR_STEPS,
            KeyFamily::Blues => BLUES_STEPS,
        };
        let letter = (self.letter + steps[rel]) % 7;
        let acc = ((midi as i32 - LETTER_PC[letter as usize] as i32 + 6).rem_euclid(12) - 6) as i8;
        (-2..=2).contains(&acc).then_some((letter, acc))
    }

    /// Sharps (positive) or flats (negative) of the key signature and
    /// whether it is minor, within seven accidentals. The minors (natural,
    /// harmonic, melodic), minor pentatonic and blues take the minor key's
    /// signature; the church modes their parent major's (D dorian: none),
    /// written as a major key; major pentatonic and chromatic their
    /// tonic's major.
    pub fn signature(text: &str) -> Option<(i8, bool)> {
        let k = KeySpelling::parse(text)?;
        let mode = mode_word(text.trim()[1..].trim_start_matches(['#', 'b']))?;
        let (shift, minor) = match mode {
            "minor" | "harmonic minor" | "melodic minor" | "minor pentatonic" | "blues" => (-3, true),
            "dorian" => (-2, false),
            "phrygian" => (-4, false),
            "lydian" => (1, false),
            "mixolydian" => (-1, false),
            "locrian" => (-5, false),
            _ => (0, false),
        };
        // fifths above C of the natural letters C D E F G A B
        const FIFTHS: [i32; 7] = [0, 2, 4, -1, 1, 3, 5];
        let n = FIFTHS[k.letter as usize] + 7 * k.acc as i32 + shift;
        (-7..=7).contains(&n).then_some((n as i8, minor))
    }

    /// [`KeySpelling::signature`] of the key `semis` semitones up (a
    /// transposed section's sounding key), with the fewest accidentals.
    pub fn signature_transposed(text: &str, semis: i32) -> Option<(i8, bool)> {
        let (n, minor) = KeySpelling::signature(text)?;
        if semis.rem_euclid(12) == 0 {
            return Some((n, minor));
        }
        // a semitone up is seven fifths up; pick the spelling nearest C
        let base = n as i32 + 7 * semis;
        let best = (-3..=3).map(|k| base + 12 * k).filter(|x| (-7..=7).contains(x)).min_by_key(|x| (x.abs(), (*x - n as i32).abs()))?;
        Some((best as i8, minor))
    }

    /// The `key:` text for a key signature (`sharps` -7..7), the major or
    /// minor key with the fewest accidentals in its name: "Bb major", "G minor".
    pub fn from_signature(sharps: i8, minor: bool) -> Option<String> {
        if !(-7..=7).contains(&sharps) {
            return None;
        }
        // tonic as fifths above C
        let f = sharps as i32 + if minor { 3 } else { 0 };
        // letter: F C G D A E B are -1..5 fifths; each 7 fifths is a sharp
        let acc = (f + 1).div_euclid(7);
        let natural = f - 7 * acc;
        const BY_FIFTH: [char; 7] = ['F', 'C', 'G', 'D', 'A', 'E', 'B'];
        let letter = BY_FIFTH[(natural + 1) as usize];
        let a = match acc {
            1 => "#",
            -1 => "b",
            0 => "",
            _ => return None,
        };
        Some(format!("{letter}{a} {}", if minor { "minor" } else { "major" }))
    }
}

/// The name of MIDI pitch `midi` in key `key` (the song's `key:` text):
/// the key's notes take its letters (Bb and Eb in G minor) and chromatic
/// notes follow [`KeySpelling`]'s rules. No key, or text that is not a key,
/// spells with sharps as [`note_name`].
pub fn spell(midi: u8, key: Option<&str>) -> String {
    match key.and_then(KeySpelling::parse).and_then(|k| k.letter_for(midi)) {
        Some((letter, acc)) => format_spelled(letter, acc, midi),
        None => note_name(midi),
    }
}

/// [`spell`] with a parsed key (for loops over many notes).
pub fn spell_in(midi: u8, key: Option<&KeySpelling>) -> String {
    match key.and_then(|k| k.letter_for(midi)) {
        Some((letter, acc)) => format_spelled(letter, acc, midi),
        None => note_name(midi),
    }
}

/// The written name of a note: the spelling it was written with when that
/// still names its pitch, else the key's (see [`spell`]).
pub fn note_label(note: &crate::model::Note, key: Option<&KeySpelling>) -> String {
    match note.spelling() {
        Some(sp) => format_spelled(sp.letter, sp.acc, note.pitch),
        None => spell_in(note.pitch, key),
    }
}

/// The spelling to keep with a note written as `token` at pitch `midi`:
/// None when the token is the default spelling for the key (or not a
/// letter name: `n60`, a drum name).
pub fn written_spelling(token: &str, midi: u8, key: Option<&KeySpelling>) -> Option<crate::model::Spelling> {
    let sp = parse_spelled(token.trim())?;
    let default = key.and_then(|k| k.letter_for(midi)).unwrap_or_else(|| {
        let n = NAMES_SHARP[(midi % 12) as usize];
        let letter = LETTERS.iter().position(|l| n.starts_with(*l)).unwrap() as u8;
        (letter, if n.len() > 1 { 1 } else { 0 })
    });
    ((sp.letter, sp.acc) != default).then_some(crate::model::Spelling { letter: sp.letter, acc: sp.acc, pitch: midi })
}

/// A note's name as the writer prints it: a drum name on a percussion
/// track (`perc`), else [`note_label`].
pub fn note_text(note: &crate::model::Note, perc: bool, key: Option<&KeySpelling>) -> String {
    if perc {
        drum_name(note.pitch).map(str::to_string).unwrap_or_else(|| note_name(note.pitch))
    } else {
        note_label(note, key)
    }
}

/// A pitch class (0..11) named for `key` without an octave: "Bb" in G minor.
pub fn pc_name(pc: u8, key: Option<&str>) -> String {
    spell(60 + pc % 12, key).trim_end_matches(|c: char| c.is_ascii_digit() || c == '-').to_string()
}

/// The song's key as a spelling (None without a key, or when `key:` is not one).
pub fn song_key(song: &crate::model::Song) -> Option<KeySpelling> {
    song.key.as_deref().and_then(KeySpelling::parse)
}

/// The key a note starting at `tick` is spelled in: its section's `key=`,
/// else the song's.
pub fn key_at(song: &crate::model::Song, tick: crate::model::Tick) -> Option<KeySpelling> {
    song.section_at_bar(song.bar_beat(tick).0).and_then(|s| s.key.as_deref()).and_then(KeySpelling::parse).or_else(|| song_key(song))
}

/// [`format_spelled`] for a kept spelling.
pub fn format_spelling(sp: &crate::model::Spelling) -> String {
    format_spelled(sp.letter, sp.acc, sp.pitch)
}

/// Short GM percussion names, usable in the `note` column of a channel-9 track.
pub const DRUM_NAMES: &[(u8, &str)] = &[
    (35, "KickAc"),
    (36, "Kick"),
    (37, "Stick"),
    (38, "Snare"),
    (39, "Clap"),
    (40, "Snare2"),
    (41, "TomLo2"),
    (42, "HiHatC"),
    (43, "TomLo"),
    (44, "HiHatP"),
    (45, "TomMid2"),
    (46, "HiHatO"),
    (47, "TomMid"),
    (48, "TomHi2"),
    (49, "Crash"),
    (50, "TomHi"),
    (51, "Ride"),
    (52, "China"),
    (53, "RideBell"),
    (54, "Tamb"),
    (55, "Splash"),
    (56, "Cowbell"),
    (57, "Crash2"),
    (58, "Vibraslap"),
    (59, "Ride2"),
    (60, "BongoHi"),
    (61, "BongoLo"),
    (62, "CongaMute"),
    (63, "CongaHi"),
    (64, "CongaLo"),
    (65, "TimbaleHi"),
    (66, "TimbaleLo"),
    (67, "AgogoHi"),
    (68, "AgogoLo"),
    (69, "Cabasa"),
    (70, "Maracas"),
    (71, "WhistleS"),
    (72, "WhistleL"),
    (73, "GuiroS"),
    (74, "GuiroL"),
    (75, "Claves"),
    (76, "WoodHi"),
    (77, "WoodLo"),
    (78, "CuicaMute"),
    (79, "CuicaOpen"),
    (80, "TriMute"),
    (81, "TriOpen"),
];

pub fn drum_name(midi: u8) -> Option<&'static str> {
    DRUM_NAMES.iter().find(|(n, _)| *n == midi).map(|(_, s)| *s)
}

pub fn drum_to_midi(name: &str) -> Option<u8> {
    DRUM_NAMES
        .iter()
        .find(|(_, s)| s.eq_ignore_ascii_case(name))
        .map(|(n, _)| *n)
}

/// Note column -> MIDI: accepts pitch names, `nNN`, and (if `percussion`) drum names.
pub fn parse_note_token(tok: &str, percussion: bool) -> Option<u8> {
    name_to_midi(tok).or_else(|| if percussion { drum_to_midi(tok) } else { None })
}

pub const GM_PROGRAMS: [&str; 128] = [
    "Acoustic Grand Piano", "Bright Acoustic Piano", "Electric Grand Piano", "Honky-tonk Piano",
    "Electric Piano 1", "Electric Piano 2", "Harpsichord", "Clavi", "Celesta", "Glockenspiel",
    "Music Box", "Vibraphone", "Marimba", "Xylophone", "Tubular Bells", "Dulcimer",
    "Drawbar Organ", "Percussive Organ", "Rock Organ", "Church Organ", "Reed Organ", "Accordion",
    "Harmonica", "Tango Accordion", "Acoustic Guitar (nylon)", "Acoustic Guitar (steel)",
    "Electric Guitar (jazz)", "Electric Guitar (clean)", "Electric Guitar (muted)",
    "Overdriven Guitar", "Distortion Guitar", "Guitar Harmonics", "Acoustic Bass",
    "Electric Bass (finger)", "Electric Bass (pick)", "Fretless Bass", "Slap Bass 1",
    "Slap Bass 2", "Synth Bass 1", "Synth Bass 2", "Violin", "Viola", "Cello", "Contrabass",
    "Tremolo Strings", "Pizzicato Strings", "Orchestral Harp", "Timpani", "String Ensemble 1",
    "String Ensemble 2", "SynthStrings 1", "SynthStrings 2", "Choir Aahs", "Voice Oohs",
    "Synth Voice", "Orchestra Hit", "Trumpet", "Trombone", "Tuba", "Muted Trumpet",
    "French Horn", "Brass Section", "SynthBrass 1", "SynthBrass 2", "Soprano Sax", "Alto Sax",
    "Tenor Sax", "Baritone Sax", "Oboe", "English Horn", "Bassoon", "Clarinet", "Piccolo",
    "Flute", "Recorder", "Pan Flute", "Blown Bottle", "Shakuhachi", "Whistle", "Ocarina",
    "Lead 1 (square)", "Lead 2 (sawtooth)", "Lead 3 (calliope)", "Lead 4 (chiff)",
    "Lead 5 (charang)", "Lead 6 (voice)", "Lead 7 (fifths)", "Lead 8 (bass + lead)",
    "Pad 1 (new age)", "Pad 2 (warm)", "Pad 3 (polysynth)", "Pad 4 (choir)", "Pad 5 (bowed)",
    "Pad 6 (metallic)", "Pad 7 (halo)", "Pad 8 (sweep)", "FX 1 (rain)", "FX 2 (soundtrack)",
    "FX 3 (crystal)", "FX 4 (atmosphere)", "FX 5 (brightness)", "FX 6 (goblins)",
    "FX 7 (echoes)", "FX 8 (sci-fi)", "Sitar", "Banjo", "Shamisen", "Koto", "Kalimba",
    "Bagpipe", "Fiddle", "Shanai", "Tinkle Bell", "Agogo", "Steel Drums", "Woodblock",
    "Taiko Drum", "Melodic Tom", "Synth Drum", "Reverse Cymbal", "Guitar Fret Noise",
    "Breath Noise", "Seashore", "Bird Tweet", "Telephone Ring", "Helicopter", "Applause",
    "Gunshot",
];

pub fn gm_name(program: u8) -> &'static str {
    GM_PROGRAMS[(program & 127) as usize]
}

/// The 16 General MIDI families, one per 8 programs (the sound picker's groups).
pub const GM_FAMILIES: [&str; 16] = ["Piano", "Chromatic percussion", "Organ", "Guitar", "Bass", "Strings", "Ensemble", "Brass", "Reed", "Pipe", "Synth lead", "Synth pad", "Synth effects", "Ethnic", "Percussive", "Sound effects"];

/// The GM program table as Markdown, one row per family (the list in
/// `skills/retromusiclab-score/chips.md`, which a test keeps in step).
pub fn gm_program_table_md() -> String {
    let mut o = String::from("| programs | family | number and name |\n|---|---|---|\n");
    for (f, fam) in GM_FAMILIES.iter().enumerate() {
        let names: Vec<String> = (0..8).map(|i| f * 8 + i).map(|p| format!("{p} {}", GM_PROGRAMS[p])).collect();
        o.push_str(&format!("| {}–{} | {fam} | {} |\n", f * 8, f * 8 + 7, names.join(" · ")));
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_names() {
        for m in 0..128u8 {
            assert_eq!(name_to_midi(&note_name(m)), Some(m));
        }
        assert_eq!(name_to_midi("C4"), Some(60));
        assert_eq!(name_to_midi("Db3"), Some(49));
        assert_eq!(name_to_midi("n36"), Some(36));
        assert_eq!(drum_to_midi("kick"), Some(36));
        assert_eq!(name_to_midi("H4"), None);
        assert_eq!(name_to_midi("F##4"), Some(67));
        assert_eq!(name_to_midi("Bbb3"), Some(57));
        assert_eq!(name_to_midi("Cb5"), Some(71));
        assert_eq!(name_to_midi("B#3"), Some(60));
        assert_eq!(name_to_midi("E#4"), Some(65));
        assert_eq!(name_to_midi("C#"), None);
        assert_eq!(name_to_midi("C-1"), Some(0));
        assert_eq!(name_to_midi("Cbbb4"), None);
    }

    fn names(key: &str, pitches: &[u8]) -> Vec<String> {
        pitches.iter().map(|p| spell(*p, Some(key))).collect()
    }

    #[test]
    fn keys_spell_their_own_notes_and_chromatic_ones_by_practice() {
        // G minor: Bb and Eb from the key, F# and C# raised, B and E natural
        assert_eq!(names("G minor", &[67, 69, 70, 72, 74, 75, 77]), ["G4", "A4", "Bb4", "C5", "D5", "Eb5", "F5"]);
        assert_eq!(names("G minor", &[66, 73, 71, 76, 68]), ["F#4", "C#5", "B4", "E5", "Ab4"]);
        // C major: C# (V/ii), Eb, F#, Ab, Bb
        assert_eq!(names("C major", &[61, 63, 66, 68, 70]), ["C#4", "Eb4", "F#4", "Ab4", "Bb4"]);
        assert_eq!(names("Bb major", &[70, 75, 63, 64]), ["Bb4", "Eb5", "Eb4", "E4"]);
        assert_eq!(names("F# major", &[65, 70]), ["E#4", "A#4"]);
        assert_eq!(names("Gb major", &[71, 66]), ["Cb5", "Gb4"]);
        // C# major's raised tonic is a double sharp; B#3 is MIDI 60
        assert_eq!(names("C# major", &[62, 60]), ["C##4", "B#3"]);
        assert_eq!(names("D dorian", &[71, 72]), ["B4", "C5"]);
        assert_eq!(names("A blues", &[63]), ["Eb4"]);
        assert_eq!(spell(70, None), "A#4", "no key: sharps");
        assert_eq!(spell(70, Some("weird")), "A#4");
        for key in ["C major", "G minor", "F# major", "Gb major", "C# major", "Eb minor", "A blues", "D dorian"] {
            for m in 0..128u8 {
                assert_eq!(name_to_midi(&spell(m, Some(key))), Some(m), "{key} {m}");
            }
        }
    }

    #[test]
    fn gm_names_parse_and_the_skill_lists_them_all() {
        use crate::parse::parse_program;
        assert_eq!(parse_program("Oboe"), Some(68));
        assert_eq!(parse_program("acoustic grand piano"), Some(0));
        assert_eq!(parse_program("AcousticGrandPiano"), Some(0));
        assert_eq!(parse_program("Lead 2 (sawtooth)"), Some(81));
        assert_eq!(parse_program("electric guitar jazz"), Some(26));
        assert_eq!(parse_program("Kazoo"), None);
        assert_eq!(parse_program("128"), None);
        for (i, n) in GM_PROGRAMS.iter().enumerate() {
            assert_eq!(parse_program(n), Some(i as u8), "{n}: names are unique once normalised");
        }
        let md = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../skills/retromusiclab-score/chips.md")).unwrap();
        let table = gm_program_table_md();
        assert!(md.contains(&table), "chips.md should contain this table (regenerate it):\n{table}");
    }

    #[test]
    fn key_signatures() {
        assert_eq!(KeySpelling::signature("G minor"), Some((-2, true)));
        assert_eq!(KeySpelling::signature("A minor"), Some((0, true)));
        assert_eq!(KeySpelling::signature("F# major"), Some((6, false)));
        assert_eq!(KeySpelling::signature("Cb major"), Some((-7, false)));
        assert_eq!(KeySpelling::signature("Dm"), Some((-1, true)));
        assert_eq!(KeySpelling::signature("D dorian"), Some((0, false)), "parent major: C");
        assert_eq!(KeySpelling::signature("E phrygian"), Some((0, false)));
        assert_eq!(KeySpelling::signature("F lydian"), Some((0, false)));
        assert_eq!(KeySpelling::signature("G mixolydian"), Some((0, false)));
        assert_eq!(KeySpelling::signature("B locrian"), Some((0, false)));
        assert_eq!(KeySpelling::signature("A dorian"), Some((1, false)), "G major");
        assert_eq!(KeySpelling::signature("G harmonic minor"), Some((-2, true)));
        assert_eq!(KeySpelling::signature("E blues"), Some((1, true)));
        assert_eq!(KeySpelling::signature("A minor pentatonic"), Some((0, true)));
        assert_eq!(KeySpelling::signature("D major pentatonic"), Some((2, false)));
        assert_eq!(KeySpelling::signature("E minor"), Some((1, true)));
        assert_eq!(KeySpelling::signature_transposed("E minor", 2), Some((3, true)), "F# minor");
        assert_eq!(KeySpelling::signature_transposed("C major", 1), Some((-5, false)), "Db major");
        assert_eq!(KeySpelling::signature("Fm7"), None);
        assert_eq!(KeySpelling::signature("G# major"), None, "eight sharps");
        for minor in [false, true] {
            for n in -7..=7i8 {
                let name = KeySpelling::from_signature(n, minor).unwrap();
                assert_eq!(KeySpelling::signature(&name), Some((n, minor)), "{name}");
            }
        }
        assert_eq!(KeySpelling::from_signature(-2, true).as_deref(), Some("G minor"));
        assert_eq!(KeySpelling::from_signature(-1, false).as_deref(), Some("F major"));
    }
}
