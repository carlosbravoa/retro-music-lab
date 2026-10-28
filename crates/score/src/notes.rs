//! Pitch names, GM drum names and GM program names.

const NAMES_SHARP: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// MIDI note number -> scientific pitch name. 60 -> "C4".
pub fn note_name(midi: u8) -> String {
    let octave = (midi as i32) / 12 - 1;
    format!("{}{}", NAMES_SHARP[(midi % 12) as usize], octave)
}

/// "C4" / "F#5" / "Db3" / "n60" -> MIDI note number.
pub fn name_to_midi(name: &str) -> Option<u8> {
    let name = name.trim();
    if let Some(num) = name.strip_prefix('n') {
        return num.parse::<u8>().ok().filter(|n| *n <= 127);
    }
    let mut chars = name.chars();
    let letter = chars.next()?.to_ascii_uppercase();
    let mut base: i32 = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest: &str = &name[1..];
    let (acc, oct_str) = match rest.chars().next()? {
        '#' => (1, &rest[1..]),
        'b' => (-1, &rest[1..]),
        _ => (0, rest),
    };
    base += acc;
    let octave: i32 = oct_str.parse().ok()?;
    let midi = (octave + 1) * 12 + base;
    (0..=127).contains(&midi).then_some(midi as u8)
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
    }
}
