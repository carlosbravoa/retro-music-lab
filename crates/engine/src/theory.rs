//! Keys, scales and diatonic chords: the shared vocabulary of Snap key,
//! chord mode, the harmony helper and the accompaniment generator.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Major,
    Minor,
    HarmonicMinor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    PentatonicMajor,
    PentatonicMinor,
    Blues,
}

impl Mode {
    pub fn intervals(self) -> &'static [u8] {
        match self {
            Mode::Major => &[0, 2, 4, 5, 7, 9, 11],
            Mode::Minor => &[0, 2, 3, 5, 7, 8, 10],
            Mode::HarmonicMinor => &[0, 2, 3, 5, 7, 8, 11],
            Mode::Dorian => &[0, 2, 3, 5, 7, 9, 10],
            Mode::Phrygian => &[0, 1, 3, 5, 7, 8, 10],
            Mode::Lydian => &[0, 2, 4, 6, 7, 9, 11],
            Mode::Mixolydian => &[0, 2, 4, 5, 7, 9, 10],
            Mode::PentatonicMajor => &[0, 2, 4, 7, 9],
            Mode::PentatonicMinor => &[0, 3, 5, 7, 10],
            Mode::Blues => &[0, 3, 5, 6, 7, 10],
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Mode::Major => "major",
            Mode::Minor => "minor",
            Mode::HarmonicMinor => "harmonic minor",
            Mode::Dorian => "dorian",
            Mode::Phrygian => "phrygian",
            Mode::Lydian => "lydian",
            Mode::Mixolydian => "mixolydian",
            Mode::PentatonicMajor => "pentatonic major",
            Mode::PentatonicMinor => "pentatonic minor",
            Mode::Blues => "blues",
        }
    }
    pub const ALL: [Mode; 10] = [Mode::Major, Mode::Minor, Mode::HarmonicMinor, Mode::Dorian, Mode::Phrygian, Mode::Lydian, Mode::Mixolydian, Mode::PentatonicMajor, Mode::PentatonicMinor, Mode::Blues];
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
    /// "A minor", "F# major", "Dm", "C", "Eb dorian", "G pentatonic minor".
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
        let rest = rest.trim().to_ascii_lowercase();
        let mode = match rest.as_str() {
            "" | "major" | "maj" | "ionian" => Mode::Major,
            "m" | "minor" | "min" | "aeolian" => Mode::Minor,
            "harmonic minor" | "harm" => Mode::HarmonicMinor,
            "dorian" => Mode::Dorian,
            "phrygian" => Mode::Phrygian,
            "lydian" => Mode::Lydian,
            "mixolydian" => Mode::Mixolydian,
            "pentatonic major" | "pentatonic" | "penta" => Mode::PentatonicMajor,
            "pentatonic minor" | "minor pentatonic" => Mode::PentatonicMinor,
            "blues" => Mode::Blues,
            _ => return None,
        };
        Some(Key { tonic: tonic.rem_euclid(12) as u8, mode })
    }

    /// "Bb major", "F# minor": the tonic as key signatures name it (flats
    /// for Db Eb Ab Bb, and Gb major; sharps for C# G# minor and F#), so
    /// the name spells the key's notes with its own letters.
    pub fn name(&self) -> String {
        let minorish = !matches!(self.mode, Mode::Major | Mode::Lydian | Mode::Mixolydian | Mode::PentatonicMajor);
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

    pub fn in_scale(&self, pitch: u8) -> bool {
        let rel = (pitch as i32 - self.tonic as i32).rem_euclid(12) as u8;
        self.mode.intervals().contains(&rel)
    }

    /// Scale degree (0-based) of a pitch, if it is in the scale.
    pub fn degree(&self, pitch: u8) -> Option<usize> {
        let rel = (pitch as i32 - self.tonic as i32).rem_euclid(12) as u8;
        self.mode.intervals().iter().position(|i| *i == rel)
    }

    /// Nearest in-scale pitch; ties resolve upward.
    pub fn snap(&self, pitch: u8) -> u8 {
        if self.in_scale(pitch) {
            return pitch;
        }
        for d in 1..=6u8 {
            if pitch + d <= 127 && self.in_scale(pitch + d) {
                return pitch + d;
            }
            if pitch >= d && self.in_scale(pitch - d) {
                return pitch - d;
            }
        }
        pitch
    }

    /// Pitch `steps` scale degrees above `pitch` (which should be in scale).
    pub fn step(&self, pitch: u8, steps: i32) -> u8 {
        let iv = self.mode.intervals();
        let n = iv.len() as i32;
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

    /// Diatonic triad (or seventh) built on `root`, stacking scale thirds.
    pub fn chord(&self, root: u8, seventh: bool) -> Vec<u8> {
        let root = self.snap(root);
        let mut v = vec![root, self.step(root, 2), self.step(root, 4)];
        if seventh {
            v.push(self.step(root, 6));
        }
        v
    }

    /// Roman numeral + quality for a chord root in this key, e.g. "iv", "V", "vii°".
    pub fn roman(&self, root: u8) -> String {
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
}
