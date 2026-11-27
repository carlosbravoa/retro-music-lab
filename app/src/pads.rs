//! Pad controller: 16 pads, laid out like the numeric keypad, that play a
//! sound each (a drum, a scale degree, a diatonic chord, a fixed note or one
//! of the song's samples)
//! rather than a pitch, so one layout works for drums and for notes in key.
//! The numeric keypad plays them on the desktop, fingers on the on-screen
//! pads (`pads_ui.rs`) on a tablet. Pure model here; `App::pad_down` /
//! `pad_up` in `lib.rs` play them through the keyboard path.
//!
//! Pad index = row * 4 + column, top row first:
//! `7 8 9 -` / `4 5 6 +` / `1 2 3 Enter` / `0 . * /`. Pads 3 (`-`) and 7
//! (`+`) are the soft and accent modifiers in every bank (the keypad has no
//! velocity); NumLock cycles the bank.

use egui_sdl2_gl::sdl2::keyboard::Scancode;
use engine::theory::{Key, Mode};

/// Pad held for soft notes (keypad `-`).
pub const SOFT_PAD: usize = 3;
/// Pad held for accented notes (keypad `+`).
pub const ACCENT_PAD: usize = 7;
pub const ACCENT_VEL: u8 = 127;
pub const SOFT_VEL: u8 = 55;

/// What one pad plays.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PadSound {
    /// GM drum pitch (36 kick, 38 snare, ...).
    Drum(u8),
    /// Scale degree offset from the key's tonic: 0 = I, 7 = I an octave up, -1 = VII below.
    Degree(i32),
    /// Diatonic triad on that degree.
    Chord(i32),
    /// Fixed MIDI pitch.
    Note(u8),
    /// A sample instrument of the song (its id), played at its root on the
    /// track that uses it.
    Sample(u32),
    Empty,
}

/// Which track the pads play on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PadTarget {
    /// Decided per press from the pad's sound: drum pads go to a drum track,
    /// the others to a melodic one, preferring the selected track
    /// ([`target_track`]). Drums on the pads and the lead on the keyboard at once.
    #[default]
    Auto,
    /// Every pad plays on this track.
    Track(usize),
}

impl PadTarget {
    /// Settings value: `auto` or the track index.
    pub fn to_setting(self) -> String {
        match self {
            PadTarget::Auto => "auto".into(),
            PadTarget::Track(n) => n.to_string(),
        }
    }

    /// Inverse of [`PadTarget::to_setting`]; anything else is Auto.
    pub fn from_setting(v: &str) -> PadTarget {
        v.trim().parse().map(PadTarget::Track).unwrap_or(PadTarget::Auto)
    }
}

/// The track a pad with `sound` plays on. Auto: a drum pad goes to the
/// selected track if it is a drum track, else to the song's first drum
/// track; a scale, chord or note pad to the selected track if it is melodic,
/// else to the first melodic track; with no such track, the selected one. A
/// sample pad goes to the selected track if it plays that sample, else to
/// the first track that does.
pub fn target_track(target: PadTarget, sound: PadSound, song: &score::Song, selected: Option<usize>) -> usize {
    let n = song.tracks.len();
    let sel = selected.filter(|s| *s < n);
    if let PadTarget::Track(t) = target {
        if t < n {
            return t;
        }
    }
    let want_perc = match sound {
        PadSound::Sample(id) => {
            if let Some(s) = sel.filter(|s| song.tracks[*s].instrument == Some(id)) {
                return s;
            }
            return song.tracks.iter().position(|t| t.instrument == Some(id)).or(sel).unwrap_or(0);
        }
        PadSound::Drum(_) => true,
        PadSound::Degree(_) | PadSound::Chord(_) | PadSound::Note(_) => false,
        PadSound::Empty => return sel.unwrap_or(0),
    };
    if let Some(s) = sel {
        if song.tracks[s].is_percussion() == want_perc {
            return s;
        }
    }
    song.tracks.iter().position(|t| t.is_percussion() == want_perc).or(sel).unwrap_or(0)
}

/// A named layout of 16 pads.
#[derive(Clone, PartialEq, Debug)]
pub struct PadBank {
    pub name: String,
    pub pads: [PadSound; 16],
}

/// The pad controller: its banks, the one in use and the modifiers.
#[derive(Debug)]
pub struct Pads {
    pub bank: usize,
    pub banks: Vec<PadBank>,
    /// Accent / soft modifier held (keypad) or latched (on-screen toggle).
    pub accent: bool,
    pub soft: bool,
    /// The user picked the bank: stop following the selected track's type.
    pub user_bank: bool,
    /// Which track the pads play on (the `plays:` menu in the panel header).
    pub target: PadTarget,
    /// The sample instruments the Samples bank was last filled with (None:
    /// not yet, so the first fill always happens).
    pub sample_ids: Option<Vec<u32>>,
}

/// Bank indices of the built-in layouts.
pub const DRUMS: usize = 0;
pub const SCALE: usize = 1;
pub const CHORDS: usize = 2;
/// Filled from the song's sample instruments ([`Pads::fill_samples`]).
pub const SAMPLES: usize = 3;
/// Pads a bank can fill, in order: every pad but the two modifiers, the
/// bottom-left of the keypad first (1 2 3 Enter, 4 5 6, 0 . * /, 7 8 9).
pub const FILL_ORDER: [usize; 14] = [8, 9, 10, 11, 4, 5, 6, 12, 13, 14, 15, 0, 1, 2];

/// The keypad label of each pad.
pub const PAD_KEYS: [&str; 16] = ["7", "8", "9", "−", "4", "5", "6", "+", "1", "2", "3", "Ent", "0", ".", "*", "/"];

const KEYPAD: [Scancode; 16] = [
    Scancode::Kp7, Scancode::Kp8, Scancode::Kp9, Scancode::KpMinus, Scancode::Kp4, Scancode::Kp5, Scancode::Kp6, Scancode::KpPlus, Scancode::Kp1, Scancode::Kp2, Scancode::Kp3, Scancode::KpEnter, Scancode::Kp0, Scancode::KpPeriod, Scancode::KpMultiply, Scancode::KpDivide,
];

/// Pad index of a keypad key.
pub fn pad_index(sc: Scancode) -> Option<usize> {
    KEYPAD.iter().position(|k| *k == sc)
}

/// The key that cycles the bank.
pub fn is_bank_key(sc: Scancode) -> bool {
    sc == Scancode::NumLockClear
}

/// Whether pad `i` is the accent or soft modifier rather than a sound.
pub fn is_modifier(i: usize) -> bool {
    i == SOFT_PAD || i == ACCENT_PAD
}

/// Built-in bank `i` (Drums, Scale, Chords).
pub fn builtin(i: usize) -> PadBank {
    use PadSound::*;
    // rows of the keypad: 7 8 9 - / 4 5 6 + / 1 2 3 Enter / 0 . * /
    let (name, pads) = match i {
        SCALE => ("Scale", [Degree(6), Degree(7), Degree(8), Empty, Degree(3), Degree(4), Degree(5), Empty, Degree(0), Degree(1), Degree(2), Degree(-3), Degree(-7), Degree(-1), Degree(9), Degree(11)]),
        CHORDS => ("Chords", [Chord(6), Chord(7), Chord(8), Empty, Chord(3), Chord(4), Chord(5), Empty, Chord(0), Chord(1), Chord(2), Chord(-3), Chord(-7), Chord(-1), Empty, Empty]),
        SAMPLES => ("Samples", [Empty; 16]),
        _ => ("Drums", [Drum(49), Drum(50), Drum(51), Empty, Drum(45), Drum(47), Drum(46), Empty, Drum(36), Drum(38), Drum(42), Drum(56), Drum(39), Drum(37), Drum(54), Drum(53)]),
    };
    PadBank { name: name.to_string(), pads }
}

impl Default for Pads {
    fn default() -> Self {
        Pads { bank: SCALE, banks: (0..4).map(builtin).collect(), accent: false, soft: false, user_bank: false, target: PadTarget::Auto, sample_ids: None }
    }
}

/// C major, for when the song has no key.
const C_MAJOR: Key = Key { tonic: 0, mode: Mode::Major };

impl Pads {
    pub fn current(&self) -> &PadBank {
        &self.banks[self.bank.min(self.banks.len() - 1)]
    }

    /// The sound of pad `i` in the current bank (modifier pads play nothing).
    pub fn sound(&self, i: usize) -> PadSound {
        if is_modifier(i) {
            return PadSound::Empty;
        }
        self.current().pads.get(i).copied().unwrap_or(PadSound::Empty)
    }

    /// Default bank for the selected track: Drums on a drum track, Scale
    /// otherwise, until the user picks one by hand.
    pub fn follow_track(&mut self, percussion: bool) {
        if !self.user_bank {
            self.bank = if percussion { DRUMS } else { SCALE };
        }
    }

    /// Pick a bank by hand (it then stays whatever track is selected).
    pub fn pick(&mut self, bank: usize) {
        self.bank = bank % self.banks.len();
        self.user_bank = true;
    }

    /// Next bank (NumLock).
    pub fn cycle(&mut self) {
        self.pick(self.bank + 1);
    }

    /// Velocity of a pad hit: accent 127, soft 55, otherwise `base`.
    pub fn velocity(&self, base: u8) -> u8 {
        if self.accent {
            ACCENT_VEL
        } else if self.soft {
            SOFT_VEL
        } else {
            base
        }
    }

    /// Pitches pad `pad` plays. `base_octave_pitch` is the C the tonic sits
    /// above; no key means C major. Degree and chord pads play nothing on a
    /// drum track, drum pads nothing on a melodic one.
    pub fn resolve(&self, pad: usize, key: Option<&Key>, base_octave_pitch: u8, percussion_track: bool) -> Vec<u8> {
        let key = key.copied().unwrap_or(C_MAJOR);
        let tonic = (base_octave_pitch as i32 + key.tonic as i32).clamp(0, 127) as u8;
        match self.sound(pad) {
            PadSound::Drum(d) if percussion_track => vec![d],
            PadSound::Degree(d) if !percussion_track => vec![key.step(tonic, d)],
            // chord pads walk the parent major or minor of a pentatonic or blues key
            PadSound::Chord(d) if !percussion_track => key.harmony().chord(key.harmony().step(tonic, d), false),
            PadSound::Note(n) => vec![n],
            // the root of the sample; `App::pad_down_with` asks the song for it
            PadSound::Sample(_) => vec![60],
            _ => Vec::new(),
        }
    }

    /// Text drawn on pad `pad`: the sound's name and a smaller second line.
    pub fn label(&self, pad: usize, key: Option<&Key>, base_octave_pitch: u8) -> (String, String) {
        if pad == ACCENT_PAD {
            return ("Accent".into(), format!("vel {ACCENT_VEL}"));
        }
        if pad == SOFT_PAD {
            return ("Soft".into(), format!("vel {SOFT_VEL}"));
        }
        let k = key.copied().unwrap_or(C_MAJOR);
        let tonic = (base_octave_pitch as i32 + k.tonic as i32).clamp(0, 127) as u8;
        match self.sound(pad) {
            PadSound::Drum(d) => (drum_short(d).to_string(), String::new()),
            PadSound::Degree(d) => {
                let n = k.steps_per_octave() as i32;
                (k.spell(k.step(tonic, d)), format!("{}", d.rem_euclid(n) + 1))
            }
            PadSound::Chord(d) => {
                let root = k.harmony().step(tonic, d);
                (k.roman(root), k.spell(root))
            }
            PadSound::Note(n) => (score::notes::note_name(n), String::new()),
            // the panel shows the sound's name (`pads_ui::draw_pad`)
            PadSound::Sample(id) => (format!("sample {id}"), "sample".into()),
            PadSound::Empty => (String::new(), String::new()),
        }
    }

    /// Put `sound` on pad `pad` of the current bank (modifier pads stay modifiers).
    pub fn assign(&mut self, pad: usize, sound: PadSound) {
        if is_modifier(pad) || pad >= 16 {
            return;
        }
        let b = self.bank.min(self.banks.len() - 1);
        self.banks[b].pads[pad] = sound;
    }

    /// Fill the Samples bank with these sample instruments (the first 14:
    /// two pads are the modifiers), when they differ from the last fill. Pads
    /// assigned by hand in that bank are kept until the song's samples change.
    pub fn fill_samples(&mut self, ids: &[u32]) {
        if self.sample_ids.as_deref() == Some(ids) && self.banks.len() > SAMPLES {
            return;
        }
        self.sample_ids = Some(ids.to_vec());
        while self.banks.len() <= SAMPLES {
            let n = self.banks.len();
            self.banks.push(builtin(n));
        }
        let mut pads = [PadSound::Empty; 16];
        for (slot, id) in FILL_ORDER.iter().zip(ids) {
            pads[*slot] = PadSound::Sample(*id);
        }
        self.banks[SAMPLES].pads = pads;
    }

    /// Restore the built-in layout of the current bank.
    pub fn reset_bank(&mut self) {
        let b = self.bank.min(self.banks.len() - 1);
        self.banks[b] = builtin(b);
        if b == SAMPLES {
            self.sample_ids = None; // refilled from the song on the next frame
        }
    }

    /// Settings line: `Drums:d49,d50,...|Scale:g6,...|Chords:...`.
    pub fn to_setting(&self) -> String {
        self.banks.iter().map(|b| format!("{}:{}", b.name, b.pads.iter().map(|p| token(*p)).collect::<Vec<_>>().join(","))).collect::<Vec<_>>().join("|")
    }

    /// Read the banks back from [`Pads::to_setting`]; a bank that does not
    /// parse keeps its built-in layout.
    pub fn load_setting(&mut self, line: &str) {
        for (i, part) in line.split('|').enumerate() {
            let Some((name, toks)) = part.split_once(':') else { continue };
            let sounds: Vec<PadSound> = toks.split(',').filter_map(parse_token).collect();
            let Ok(pads) = <[PadSound; 16]>::try_from(sounds) else { continue };
            let bank = PadBank { name: name.to_string(), pads };
            match self.banks.get_mut(i) {
                Some(b) => *b = bank,
                None => self.banks.push(bank),
            }
        }
    }
}

/// Whether a held repeating pad is due to retrigger: the clock `now`
/// crossed a grid-step boundary since the `last` hit (or the loop wrapped).
pub fn repeat_due(last: score::Tick, now: score::Tick, step: score::Tick) -> bool {
    step > 0 && (now < last || now / step != last / step)
}

/// Settings token for a sound: `d36`, `g0`, `c-1`, `n60`, `-`.
pub fn token(p: PadSound) -> String {
    match p {
        PadSound::Drum(d) => format!("d{d}"),
        PadSound::Degree(d) => format!("g{d}"),
        PadSound::Chord(d) => format!("c{d}"),
        PadSound::Note(n) => format!("n{n}"),
        PadSound::Sample(id) => format!("s{id}"),
        PadSound::Empty => "-".into(),
    }
}

/// Inverse of [`token`].
pub fn parse_token(t: &str) -> Option<PadSound> {
    let t = t.trim();
    if t == "-" {
        return Some(PadSound::Empty);
    }
    let (kind, num) = t.split_at_checked(1)?;
    Some(match kind {
        "d" => PadSound::Drum(num.parse::<u8>().ok().filter(|n| *n <= 127)?),
        "g" => PadSound::Degree(num.parse().ok()?),
        "c" => PadSound::Chord(num.parse().ok()?),
        "n" => PadSound::Note(num.parse::<u8>().ok().filter(|n| *n <= 127)?),
        "s" => PadSound::Sample(num.parse().ok()?),
        _ => return None,
    })
}

/// Drum name short enough for a pad.
pub fn drum_short(d: u8) -> &'static str {
    match d {
        36 => "Kick",
        37 => "Rimshot",
        38 => "Snare",
        39 => "Clap",
        42 => "Closed hat",
        45 => "Low tom",
        46 => "Open hat",
        47 => "Mid tom",
        49 => "Crash",
        50 => "High tom",
        51 => "Ride",
        53 => "Ride bell",
        54 => "Tambourine",
        56 => "Cowbell",
        _ => score::notes::drum_name(d).unwrap_or("?"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keypad_maps_like_the_physical_layout() {
        use Scancode::*;
        let order = [Kp7, Kp8, Kp9, KpMinus, Kp4, Kp5, Kp6, KpPlus, Kp1, Kp2, Kp3, KpEnter, Kp0, KpPeriod, KpMultiply, KpDivide];
        for (i, sc) in order.iter().enumerate() {
            assert_eq!(pad_index(*sc), Some(i), "{sc:?}");
        }
        assert_eq!(pad_index(Scancode::Z), None);
        assert_eq!(pad_index(NumLockClear), None);
        assert!(is_bank_key(NumLockClear));
        assert!(is_modifier(pad_index(KpPlus).unwrap()) && is_modifier(pad_index(KpMinus).unwrap()));
    }

    #[test]
    fn drum_bank_plays_gm_drums() {
        let mut p = Pads::default();
        p.follow_track(true);
        assert_eq!(p.bank, DRUMS);
        let at = |sc| p.resolve(pad_index(sc).unwrap(), None, 60, true);
        assert_eq!(at(Scancode::Kp1), vec![36]);
        assert_eq!(at(Scancode::Kp2), vec![38]);
        assert_eq!(at(Scancode::Kp3), vec![42]);
        assert_eq!(at(Scancode::Kp6), vec![46]);
        assert_eq!(at(Scancode::Kp7), vec![49]);
        assert_eq!(at(Scancode::Kp0), vec![39]);
        assert_eq!(at(Scancode::KpEnter), vec![56]);
        assert_eq!(at(Scancode::KpDivide), vec![53]);
        assert!(at(Scancode::KpPlus).is_empty(), "the accent pad is no sound");
        assert!(p.resolve(pad_index(Scancode::Kp1).unwrap(), None, 60, false).is_empty(), "drum pads are silent on a melodic track");
    }

    #[test]
    fn scale_and_chord_banks_follow_the_key() {
        let p = Pads { bank: SCALE, ..Pads::default() };
        let am = Key::parse("A minor").unwrap();
        let at = |sc| p.resolve(pad_index(sc).unwrap(), Some(&am), 48, false);
        assert_eq!(at(Scancode::Kp1), vec![57], "I = A3");
        assert_eq!(at(Scancode::Kp3), vec![60], "III = C4");
        assert_eq!(at(Scancode::Kp8), vec![69], "an octave up");
        assert_eq!(at(Scancode::Kp0), vec![45], "an octave below");
        assert_eq!(at(Scancode::KpPeriod), vec![55], "VII below = G3");
        assert!(p.resolve(pad_index(Scancode::Kp1).unwrap(), Some(&am), 48, true).is_empty(), "degrees are silent on a drum track");
        let c = Pads { bank: CHORDS, ..Pads::default() };
        assert_eq!(c.resolve(pad_index(Scancode::Kp1).unwrap(), None, 60, false), vec![60, 64, 67]);
        assert_eq!(c.resolve(pad_index(Scancode::Kp5).unwrap(), None, 60, false), vec![67, 71, 74]);
        assert_eq!(c.label(pad_index(Scancode::Kp2).unwrap(), None, 60).0, "ii");
        assert_eq!(c.label(pad_index(Scancode::Kp7).unwrap(), None, 60).0, "vii°");
    }

    #[test]
    fn accent_and_soft_velocities() {
        let mut p = Pads::default();
        assert_eq!(p.velocity(100), 100);
        p.soft = true;
        assert_eq!(p.velocity(100), SOFT_VEL);
        p.accent = true;
        assert_eq!(p.velocity(100), ACCENT_VEL, "accent wins");
    }

    #[test]
    fn default_bank_follows_the_track_until_picked() {
        let mut p = Pads::default();
        p.follow_track(true);
        assert_eq!(p.bank, DRUMS);
        p.follow_track(false);
        assert_eq!(p.bank, SCALE);
        p.pick(CHORDS);
        p.follow_track(true);
        assert_eq!(p.bank, CHORDS);
        p.cycle();
        assert_eq!(p.bank, SAMPLES);
        p.cycle();
        assert_eq!(p.bank, DRUMS);
    }

    #[test]
    fn sample_pads_fill_their_bank_and_play_on_their_track() {
        let mut p = Pads::default();
        assert_eq!(p.banks[SAMPLES].name, "Samples");
        p.fill_samples(&[4, 9]);
        assert_eq!(p.banks[SAMPLES].pads[pad_index(Scancode::Kp1).unwrap()], PadSound::Sample(4));
        assert_eq!(p.banks[SAMPLES].pads[pad_index(Scancode::Kp2).unwrap()], PadSound::Sample(9));
        assert!(FILL_ORDER.iter().all(|i| !is_modifier(*i)));
        // a hand assignment stays until the samples change
        p.pick(SAMPLES);
        p.assign(0, PadSound::Note(72));
        p.fill_samples(&[4, 9]);
        assert_eq!(p.sound(0), PadSound::Note(72));
        p.fill_samples(&[4]);
        assert_eq!(p.sound(0), PadSound::Empty);
        assert_eq!(p.sound(pad_index(Scancode::Kp2).unwrap()), PadSound::Empty);
        // target: the track that plays the sample, the selected one first
        let mut song = score::Song::default();
        for (name, inst) in [("lead", Some(1)), ("a", Some(4)), ("drums", None), ("b", Some(4))] {
            let mut t = score::Track::new(name, if name == "drums" { 9 } else { 0 }, 0);
            t.instrument = inst;
            song.tracks.push(t);
        }
        assert_eq!(target_track(PadTarget::Auto, PadSound::Sample(4), &song, Some(0)), 1);
        assert_eq!(target_track(PadTarget::Auto, PadSound::Sample(4), &song, Some(3)), 3);
        assert_eq!(target_track(PadTarget::Auto, PadSound::Sample(77), &song, Some(2)), 2, "no track plays it");
        assert_eq!(target_track(PadTarget::Track(0), PadSound::Sample(4), &song, None), 0, "an explicit target wins");
    }

    #[test]
    fn repeat_fires_on_step_boundaries() {
        assert!(!repeat_due(0, 119, 120));
        assert!(repeat_due(0, 120, 120));
        assert!(repeat_due(100, 130, 120), "hit just before a boundary: retrigger on it");
        assert!(!repeat_due(130, 200, 120));
        assert!(repeat_due(1900, 10, 120), "the loop wrapped");
        assert!(!repeat_due(0, 500, 0));
    }

    #[test]
    fn banks_round_trip_through_settings() {
        let mut p = Pads::default();
        p.pick(DRUMS);
        p.assign(pad_index(Scancode::Kp1).unwrap(), PadSound::Note(60));
        p.assign(pad_index(Scancode::Kp2).unwrap(), PadSound::Degree(-3));
        p.assign(pad_index(Scancode::KpPlus).unwrap(), PadSound::Drum(36)); // modifiers stay modifiers
        let line = p.to_setting();
        assert!(line.starts_with("Drums:d49,d50,d51,-,d45,"));
        let mut q = Pads::default();
        q.load_setting(&line);
        assert_eq!(q.banks, p.banks);
        q.bank = DRUMS;
        q.reset_bank();
        assert_eq!(q.banks[DRUMS], builtin(DRUMS));
        // a damaged line keeps the built-ins
        let mut r = Pads::default();
        r.load_setting("Drums:d36,x|nonsense");
        assert_eq!(r.banks[DRUMS], builtin(DRUMS));
        for t in ["d36", "g-7", "c4", "n60", "s7", "-"] {
            assert_eq!(token(parse_token(t).unwrap()), t);
        }
    }
}
