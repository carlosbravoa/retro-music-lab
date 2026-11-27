//! Keys, scales and diatonic chords: the shared vocabulary of Snap key,
//! chord mode, the harmony helper and the accompaniment generator.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Major,
    /// Natural minor for the notes it draws and the chords it builds; for
    /// judging notes (the checker, Snap key, the out-of-key outline) the
    /// raised sixth and seventh of the harmonic and melodic minor are in key
    /// too ([`Mode::judged`]).
    Minor,
    HarmonicMinor,
    MelodicMinor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Locrian,
    PentatonicMajor,
    PentatonicMinor,
    Blues,
    /// No key constraint: every note is in key; the tonic still names
    /// notes and builds chords (on its major scale).
    Chromatic,
}

impl Mode {
    /// The scale's notes, semitones above the tonic.
    pub fn intervals(self) -> &'static [u8] {
        match self {
            Mode::Major => &[0, 2, 4, 5, 7, 9, 11],
            Mode::Minor => &[0, 2, 3, 5, 7, 8, 10],
            Mode::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            Mode::MelodicMinor => &[0, 2, 3, 5, 7, 9, 11],
            Mode::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            Mode::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            Mode::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            Mode::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            Mode::Locrian => &[0, 1, 3, 5, 6, 8, 10],
            Mode::PentatonicMajor => &[0, 2, 4, 7, 9],
            Mode::PentatonicMinor => &[0, 3, 5, 7, 10],
            Mode::Blues => &[0, 3, 5, 6, 7, 10],
            Mode::Chromatic => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
        }
    }

    /// Notes judged in key besides the scale's own: `minor` takes the raised
    /// sixth and seventh of its harmonic and melodic forms.
    pub fn also_in_key(self) -> &'static [u8] {
        match self {
            Mode::Minor => &[9, 11],
            _ => &[],
        }
    }

    /// Semitones above the tonic judged in key ([`Mode::intervals`] plus
    /// [`Mode::also_in_key`]).
    pub fn judged(self, rel: u8) -> bool {
        self.intervals().contains(&rel) || self.also_in_key().contains(&rel)
    }

    /// The `key:` word: "major", "minor pentatonic".
    pub fn name(self) -> &'static str {
        match self {
            Mode::Major => "major",
            Mode::Minor => "minor",
            Mode::HarmonicMinor => "harmonic minor",
            Mode::MelodicMinor => "melodic minor",
            Mode::Dorian => "dorian",
            Mode::Phrygian => "phrygian",
            Mode::Lydian => "lydian",
            Mode::Mixolydian => "mixolydian",
            Mode::Locrian => "locrian",
            Mode::PentatonicMajor => "major pentatonic",
            Mode::PentatonicMinor => "minor pentatonic",
            Mode::Blues => "blues",
            Mode::Chromatic => "chromatic",
        }
    }

    /// A minor third above the tonic and no major third (the minors,
    /// dorian, phrygian, locrian, minor pentatonic, blues).
    pub fn is_minor(self) -> bool {
        let iv = self.intervals();
        iv.contains(&3) && !iv.contains(&4)
    }

    /// The mode a `key:` word names (see `score::notes::mode_word`).
    pub fn from_word(word: &str) -> Option<Mode> {
        let w = score::notes::mode_word(word)?;
        Mode::ALL.iter().copied().find(|m| m.name() == w)
    }

    /// The mode whose chords this one uses: the parent major or minor of
    /// the pentatonic scales, the blues and chromatic; itself otherwise.
    pub fn harmony(self) -> Mode {
        match self {
            Mode::PentatonicMajor | Mode::Chromatic => Mode::Major,
            Mode::PentatonicMinor | Mode::Blues => Mode::Minor,
            m => m,
        }
    }

    pub const ALL: [Mode; 13] = [
        Mode::Major,
        Mode::Minor,
        Mode::HarmonicMinor,
        Mode::MelodicMinor,
        Mode::Dorian,
        Mode::Phrygian,
        Mode::Lydian,
        Mode::Mixolydian,
        Mode::Locrian,
        Mode::PentatonicMajor,
        Mode::PentatonicMinor,
        Mode::Blues,
        Mode::Chromatic,
    ];

    /// The key picker's groups: common, modes, pentatonic and blues, none.
    pub const GROUPS: [(&'static str, &'static [Mode]); 4] = [
        ("Common", &[Mode::Major, Mode::Minor, Mode::HarmonicMinor, Mode::MelodicMinor]),
        ("Modes", &[Mode::Dorian, Mode::Phrygian, Mode::Lydian, Mode::Mixolydian, Mode::Locrian]),
        ("Pentatonic and blues", &[Mode::PentatonicMajor, Mode::PentatonicMinor, Mode::Blues]),
        ("None", &[Mode::Chromatic]),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    /// Pitch class 0..11 (C = 0).
    pub tonic: u8,
    pub mode: Mode,
}

const PC_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

pub fn pitch_class_name(pc: u8) -> &'static str {
    PC_NAMES[(pc % 12) as usize]
}

impl Key {
    /// "A minor", "F# major", "Dm", "D min", "F# maj", "C", "Eb dorian",
    /// "A minor pentatonic", "E blues", "C chromatic" (see
    /// `score::notes::mode_word` for every spelling taken).
    pub fn parse(s: &str) -> Option<Key> {
        let s = s.trim();
        let mut chars = s.chars();
        let letter = chars.next()?.to_ascii_uppercase();
        let mut tonic: i32 = match letter {
            'C' => 0,
            'D' => 2,
            'E' => 4,
            'F' => 5,
            'G' => 7,
            'A' => 9,
            'B' => 11,
            _ => return None,
        };
        let rest = &s[1..];
        let rest = if let Some(r) = rest.strip_prefix('#') {
            tonic += 1;
            r
        } else if let Some(r) = rest.strip_prefix('b') {
            tonic -= 1;
            r
        } else {
            rest
        };
        let mode = Mode::from_word(rest)?;
        Some(Key { tonic: tonic.rem_euclid(12) as u8, mode })
    }

    /// "Bb major", "F# minor": the tonic as key signatures name it (flats
    /// for Db Eb Ab Bb, and Gb major; sharps for C# G# minor and F#), so
    /// the name spells the key's notes with its own letters.
    pub fn name(&self) -> String {
        let minorish = !matches!(self.mode, Mode::Major | Mode::Lydian | Mode::Mixolydian | Mode::PentatonicMajor | Mode::Chromatic);
        const MAJOR: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
        const MINOR: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "G#", "A", "Bb", "B"];
        let tonic = if minorish { MINOR } else { MAJOR }[(self.tonic % 12) as usize];
        format!("{tonic} {}", self.mode.name())
    }

    /// Pitch `pitch` named in this key (see `score::notes::spell`).
    pub fn spell(&self, pitch: u8) -> String {
        score::notes::spell(pitch, Some(&self.name()))
    }

    /// Pitch class `pc` named in this key, without an octave: "Bb".
    pub fn spell_pc(&self, pc: u8) -> String {
        score::notes::pc_name(pc, Some(&self.name()))
    }

    /// The pitch is one of the scale's notes (what the roll shades).
    pub fn in_scale(&self, pitch: u8) -> bool {
        let rel = (pitch as i32 - self.tonic as i32).rem_euclid(12) as u8;
        self.mode.intervals().contains(&rel)
    }

    /// The pitch is in key for judging notes: the scale, and in `minor`
    /// also the raised sixth and seventh (the checker, Snap key and the
    /// out-of-key outline use this).
    pub fn in_key(&self, pitch: u8) -> bool {
        let rel = (pitch as i32 - self.tonic as i32).rem_euclid(12) as u8;
        self.mode.judged(rel)
    }

    /// The same key with the mode its chords come from ([`Mode::harmony`]).
    pub fn harmony(&self) -> Key {
        Key { tonic: self.tonic, mode: self.mode.harmony() }
    }

    /// The key `semis` semitones up (a transposed section's sounding key).
    pub fn transposed(&self, semis: i32) -> Key {
        Key { tonic: (self.tonic as i32 + semis).rem_euclid(12) as u8, mode: self.mode }
    }

    /// The scale's notes as text: "A B C D E F G" ("A B C D E F G (+F# G#)"
    /// for minor, whose raised sixth and seventh are in key too).
    pub fn notes_text(&self) -> String {
        let names: Vec<String> = self.mode.intervals().iter().map(|i| self.spell_pc((self.tonic + i) % 12)).collect();
        let mut t = names.join(" ");
        let extra: Vec<String> = self.mode.also_in_key().iter().map(|i| self.spell_pc((self.tonic + i) % 12)).collect();
        if !extra.is_empty() {
            t.push_str(&format!(" (+{})", extra.join(" ")));
        }
        t
    }

    /// Scale degree (0-based) of a pitch, if it is in the scale.
    pub fn degree(&self, pitch: u8) -> Option<usize> {
        let rel = (pitch as i32 - self.tonic as i32).rem_euclid(12) as u8;
        self.mode.intervals().iter().position(|i| *i == rel)
    }

    /// Nearest pitch in key ([`Key::in_key`]); ties resolve upward.
    pub fn snap(&self, pitch: u8) -> u8 {
        if self.in_key(pitch) {
            return pitch;
        }
        for d in 1..=6u8 {
            if pitch + d <= 127 && self.in_key(pitch + d) {
                return pitch + d;
            }
            if pitch >= d && self.in_key(pitch - d) {
                return pitch - d;
            }
        }
        pitch
    }

    /// Scale steps in an octave for [`Key::step`] (5 for a pentatonic, 7
    /// for chromatic, which steps on its major scale).
    pub fn steps_per_octave(&self) -> usize {
        self.step_scale().mode.intervals().len()
    }

    /// The scale steps count in: the scale itself, the major scale for chromatic.
    fn step_scale(&self) -> Key {
        if self.mode == Mode::Chromatic { self.harmony() } else { *self }
    }

    /// Pitch `steps` scale degrees above `pitch` (a pitch outside the scale
    /// first moves to the nearest scale note).
    pub fn step(&self, pitch: u8, steps: i32) -> u8 {
        let k = self.step_scale();
        if k != *self {
            return k.step(k.snap_scale(pitch), steps);
        }
        let iv = self.mode.intervals();
        let n = iv.len() as i32;
        // a note outside the scale (minor's raised sixth or seventh) steps
        // from the scale note nearest it
        let pitch = if self.in_scale(pitch) { pitch } else { self.snap_scale(pitch) };
        let Some(deg) = self.degree(pitch) else { return pitch };
        let octave = (pitch as i32 - self.tonic as i32).div_euclid(12);
        let total = deg as i32 + steps;
        let new_deg = total.rem_euclid(n);
        let new_oct = octave + total.div_euclid(n);
        (self.tonic as i32 + new_oct * 12 + iv[new_deg as usize] as i32).clamp(0, 127) as u8
    }

    /// Move `pitch` from key `self` to key `to`, degree for degree: the tonic
    /// moves by the nearest interval (−6..+5 semitones) and each note keeps
    /// its scale degree (C major's E becomes G major's B). Notes outside the
    /// scale keep their distance from the degree below. Scales of different
    /// sizes move chromatically.
    pub fn modulate(&self, pitch: u8, to: &Key) -> u8 {
        let shift = (to.tonic as i32 - self.tonic as i32 + 6).rem_euclid(12) - 6;
        let rel = pitch as i32 - self.tonic as i32;
        let (oct, pc) = (rel.div_euclid(12), rel.rem_euclid(12));
        let (from_iv, to_iv) = (self.mode.intervals(), to.mode.intervals());
        let new_pc = if from_iv.len() == to_iv.len() {
            let d = from_iv.iter().rposition(|iv| (*iv as i32) <= pc).unwrap_or(0);
            to_iv[d] as i32 + pc - from_iv[d] as i32
        } else {
            pc
        };
        (self.tonic as i32 + shift + oct * 12 + new_pc).clamp(0, 127) as u8
    }

    /// Nearest pitch of the scale itself (in `minor` the natural notes).
    pub fn snap_scale(&self, pitch: u8) -> u8 {
        for d in 0..=6u8 {
            if pitch + d <= 127 && self.in_scale(pitch + d) {
                return pitch + d;
            }
            if pitch >= d && self.in_scale(pitch - d) {
                return pitch - d;
            }
        }
        pitch
    }

    /// Diatonic triad (or seventh) built on `root`, stacking scale thirds
    /// (of the parent major or minor for pentatonic, blues and chromatic).
    pub fn chord(&self, root: u8, seventh: bool) -> Vec<u8> {
        let h = self.harmony();
        if h != *self {
            return h.chord(root, seventh);
        }
        let root = self.snap_scale(root);
        let mut v = vec![root, self.step(root, 2), self.step(root, 4)];
        if seventh {
            v.push(self.step(root, 6));
        }
        v
    }

    /// Roman numeral + quality for a chord root in this key, e.g. "iv", "V", "vii°".
    pub fn roman(&self, root: u8) -> String {
        let h = self.harmony();
        if h != *self {
            return h.roman(root);
        }
        let Some(deg) = self.degree(root) else { return "?".into() };
        let chord = self.chord(root, false);
        let third = (chord[1] as i32 - chord[0] as i32).rem_euclid(12);
        let fifth = (chord[2] as i32 - chord[0] as i32).rem_euclid(12);
        let numerals = ["I", "II", "III", "IV", "V", "VI", "VII"];
        let base = numerals.get(deg).copied().unwrap_or("?");
        match (third, fifth) {
            (4, 7) => base.to_string(),
            (3, 7) => base.to_lowercase(),
            (3, 6) => format!("{}°", base.to_lowercase()),
            (4, 8) => format!("{base}+"),
            _ => format!("{base}?"),
        }
    }

    /// Chord roots that commonly follow `root` in this key (simple functional map).
    pub fn suggest_next(&self, root: u8) -> Vec<u8> {
        let h = self.harmony();
        if h != *self {
            return h.suggest_next(root);
        }
        let Some(deg) = self.degree(root) else { return vec![] };
        let n = self.mode.intervals().len();
        let next: &[i32] = match deg % n {
            0 => &[3, 4, 5, 1],
            1 => &[4, 6, 3],
            2 => &[5, 3, 1],
            3 => &[4, 0, 1],
            4 => &[0, 5, 3],
            5 => &[3, 1, 4],
            _ => &[0, 2],
        };
        next.iter().map(|d| self.step(root, *d)).collect()
    }
}

/// The key at `tick` of `song`: its section's `key=`, else the song's
/// `key:` (a section key that is not a key falls back to the song's).
pub fn key_at(song: &score::Song, tick: score::Tick) -> Option<Key> {
    song.section_at_bar(song.bar_beat(tick).0).and_then(|s| s.key.as_deref()).and_then(Key::parse).or_else(|| song.key.as_deref().and_then(Key::parse))
}

#[cfg(test)]
mod tests {
    #[test]
    fn modulate_c_major_i_iv_v_to_g_major() {
        let c = Key::parse("C major").unwrap();
        let g = Key::parse("G major").unwrap();
        let chords = [[60u8, 64, 67], [65, 69, 72], [67, 71, 74]];
        let moved: Vec<Vec<u8>> = chords.iter().map(|ch| ch.iter().map(|p| c.modulate(*p, &g)).collect()).collect();
        // G B D, C E G, D F# A: a fourth down (the nearest G)
        assert_eq!(moved, vec![vec![55, 59, 62], vec![60, 64, 67], vec![62, 66, 69]]);
        // to A minor: degree for degree (C major's E -> A minor's C), a chromatic note keeps its offset
        let am = Key::parse("A minor").unwrap();
        assert_eq!(c.modulate(64, &am), 60);
        assert_eq!(c.modulate(61, &am), 58, "C# (C + 1) -> A# (A + 1)");
        assert_eq!(c.modulate(60, &c), 60);
    }

    use super::*;

    #[test]
    fn keys_and_chords() {
        let k = Key::parse("A minor").unwrap();
        assert_eq!(k.tonic, 9);
        assert!(k.in_scale(60));
        assert!(!k.in_scale(61));
        assert_eq!(k.snap(61), 62);
        assert_eq!(k.chord(57, false), vec![57, 60, 64]);
        assert_eq!(k.roman(57), "i");
        assert_eq!(k.roman(60), "III");
        assert_eq!(k.roman(59), "ii°");
        let c = Key::parse("C").unwrap();
        assert_eq!(c.chord(67, true), vec![67, 71, 74, 77]);
        assert_eq!(c.roman(67), "V");
        assert_eq!(Key::parse("F#m").unwrap().name(), "F# minor");
        assert_eq!(Key::parse("A# major").unwrap().name(), "Bb major");
        assert_eq!(Key::parse("G minor").unwrap().spell(70), "Bb4");
        assert_eq!(Key::parse("Eb dorian").unwrap().name(), "Eb dorian");
        assert_eq!(Key::parse("Eb dorian").unwrap().tonic, 3);
        assert!(Key::parse("H major").is_none());
    }

    fn pcs(k: &str) -> Vec<String> {
        let k = Key::parse(k).unwrap();
        (0..12u8).filter(|pc| k.in_scale(60 + pc)).map(|pc| k.spell_pc(pc)).collect()
    }

    #[test]
    fn every_scale_has_its_pitch_classes() {
        let cases: [(&str, &str); 13] = [
            ("C major", "C D E F G A B"),
            ("A minor", "C D E F G A B"),
            ("A harmonic minor", "C D E F G# A B"),
            ("A melodic minor", "C D E F# G# A B"),
            ("D dorian", "C D E F G A B"),
            ("E phrygian", "C D E F G A B"),
            ("F lydian", "C D E F G A B"),
            ("G mixolydian", "C D E F G A B"),
            ("B locrian", "C D E F G A B"),
            ("C major pentatonic", "C D E G A"),
            ("A minor pentatonic", "C D E G A"),
            ("E blues", "C# D E G A Bb B"),
            ("C chromatic", "C C# D Eb E F F# G Ab A Bb B"),
        ];
        for (k, want) in cases {
            let got = pcs(k).join(" ");
            let mut a: Vec<&str> = got.split(' ').collect();
            let mut b: Vec<&str> = want.split(' ').collect();
            a.sort();
            b.sort();
            if k != "E blues" {
                assert_eq!(a, b, "{k}");
            }
        }
        let blues = Key::parse("E blues").unwrap();
        let pcs: Vec<u8> = (0..12u8).filter(|p| blues.in_scale(*p)).collect();
        assert_eq!(pcs, vec![2, 4, 7, 9, 10, 11], "E G A Bb B D");
        assert_eq!(blues.notes_text(), "E G A Bb B D");
        assert_eq!(Key::parse("D dorian").unwrap().notes_text(), "D E F G A B C");
        assert_eq!(Key::parse("A minor").unwrap().notes_text(), "A B C D E F G (+F# G#)");
        for m in Mode::ALL {
            assert_eq!(Mode::from_word(m.name()), Some(m), "{m:?}");
            assert_eq!(Key::parse(&Key { tonic: 2, mode: m }.name()).map(|k| k.mode), Some(m));
        }
    }

    #[test]
    fn common_spellings_are_forgiven() {
        let k = |s: &str| Key::parse(s).map(|k| (k.tonic, k.mode));
        assert_eq!(k("Dm"), Some((2, Mode::Minor)));
        assert_eq!(k("D min"), Some((2, Mode::Minor)));
        assert_eq!(k("F# maj"), Some((6, Mode::Major)));
        assert_eq!(k("D dorian"), Some((2, Mode::Dorian)));
        assert_eq!(k("A minor pentatonic"), Some((9, Mode::PentatonicMinor)));
        assert_eq!(k("A pentatonic minor"), Some((9, Mode::PentatonicMinor)));
        assert_eq!(k("C major pentatonic"), Some((0, Mode::PentatonicMajor)));
        assert_eq!(k("E blues"), Some((4, Mode::Blues)));
        assert_eq!(k("Bb Major"), Some((10, Mode::Major)));
        assert_eq!(k("g HARMONIC minor"), Some((7, Mode::HarmonicMinor)));
        assert_eq!(k("C chromatic"), Some((0, Mode::Chromatic)));
        assert_eq!(k("B locrian"), Some((11, Mode::Locrian)));
        assert_eq!(k("F melodic minor"), Some((5, Mode::MelodicMinor)));
        assert_eq!(k("somewhere in D"), None);
        assert_eq!(k("D bebop"), None);
    }

    #[test]
    fn minor_takes_the_raised_sixth_and_seventh() {
        let am = Key::parse("A minor").unwrap();
        for p in [69, 71, 72, 74, 76, 77, 79, 78, 80] {
            assert!(am.in_key(p), "{p}");
        }
        assert!(!am.in_scale(80) && !am.in_scale(78), "the roll shades the natural scale");
        assert!(!am.in_key(70) && !am.in_key(73) && !am.in_key(75));
        assert_eq!(am.snap(80), 80, "a played G# stays");
        assert_eq!(am.snap(78), 78, "F# too");
        // chords keep the natural minor triads
        assert_eq!(am.chord(64, false), vec![64, 67, 71], "v is minor");
        let hm = Key::parse("A harmonic minor").unwrap();
        assert!(hm.in_key(80) && !hm.in_key(79), "named explicitly: exactly that scale");
        assert_eq!(hm.chord(64, false), vec![64, 68, 71], "V major in harmonic minor");
    }

    #[test]
    fn snap_in_e_blues_keeps_the_blue_note() {
        let k = Key::parse("E blues").unwrap();
        assert_eq!(k.snap(70), 70, "Bb, the blue note, stays");
        // F lies a semitone from E and from F#? (F# is not in the blues): E below, G two above
        assert_eq!(k.snap(65), 64, "F -> E (G is two away)");
        assert_eq!(k.snap(66), 67, "F# -> G (ties go up)");
        assert_eq!(k.snap(61), 62, "C# -> D");
        // chords from the parent minor
        assert_eq!(k.chord(64, false), vec![64, 67, 71]);
        assert_eq!(k.roman(64), "i");
        // pentatonic steps: five per octave
        let p = Key::parse("A minor pentatonic").unwrap();
        assert_eq!(p.step(57, 5), 69);
        assert_eq!(p.step(57, 1), 60);
        // chromatic: everything in key, steps on the major scale
        let c = Key::parse("C chromatic").unwrap();
        assert!((0..12).all(|p| c.in_key(60 + p)));
        assert_eq!(c.snap(61), 61);
        assert_eq!(c.step(60, 2), 64);
        assert_eq!(c.chord(62, false), vec![62, 65, 69]);
    }
}
