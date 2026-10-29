//! PC keyboard as a two-row piano, mapped by scancode so it works on any layout.
//! Lower row (Z S X D C V G B H N J M , L . ; /) = one octave from C3 up to A#3/B3...
//! Upper row (Q 2 W 3 E R 5 T 6 Y 7 U I 9 O 0 P [ = ]) = C4 upward.
//! On a drum track the Z row starts at the kick (36) instead, so Z X G J are
//! kick, snare, closed and open hat without shifting octaves.

use sdl2::keyboard::Scancode;

pub struct KeyMap {
    pub octave: i32,
    pub velocity: u8,
}

impl Default for KeyMap {
    fn default() -> Self {
        KeyMap { octave: 0, velocity: 100 }
    }
}

impl KeyMap {
    /// Lowest note of the Z row: C3 on melodic tracks, the kick on drum tracks,
    /// plus the octave shift.
    pub fn base(&self, percussion: bool) -> i32 {
        (if percussion { 36 } else { 48 }) + self.octave * 12
    }

    /// MIDI note for a scancode, if it is a piano key.
    pub fn note(&self, sc: Scancode, percussion: bool) -> Option<u8> {
        use Scancode::*;
        let lower = [Z, S, X, D, C, V, G, B, H, N, J, M, Comma, L, Period, Semicolon, Slash];
        let upper = [Q, Num2, W, Num3, E, R, Num5, T, Num6, Y, Num7, U, I, Num9, O, Num0, P, LeftBracket, Equals, RightBracket];
        let n = if let Some(i) = lower.iter().position(|k| *k == sc) {
            self.base(percussion) + i as i32
        } else {
            let i = upper.iter().position(|k| *k == sc)?;
            self.base(percussion) + 12 + i as i32
        };
        (0..=127).contains(&n).then_some(n as u8)
    }
}
