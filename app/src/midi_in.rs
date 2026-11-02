//! What a MIDI controller's messages mean, as pure functions: decoding the
//! bytes midir delivers ([`parse_midi`]) and the sustain pedal
//! ([`SustainState`]). `App::midi_message` in `lib.rs` acts on them.

use std::collections::HashSet;

/// One decoded MIDI message (`ch` is 0-based: channel 10 is 9).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MidiEvent {
    /// A note-on with velocity 0 is reported as [`MidiEvent::NoteOff`].
    NoteOn { ch: u8, key: u8, vel: u8 },
    NoteOff { ch: u8, key: u8 },
    Control { ch: u8, cc: u8, value: u8 },
    ProgramChange { ch: u8, program: u8 },
    /// Pitch bend, -8192..=8191 (0 = centre).
    PitchBend { ch: u8, value: i16 },
    /// Channel pressure (aftertouch), 0..=127.
    Pressure { ch: u8, value: u8 },
    Start,
    Continue,
    Stop,
    /// Anything else (polyphonic aftertouch, clock...): ignored.
    Other,
}

impl MidiEvent {
    /// Short name for the CHIPSMITH_MIDI_LOG output.
    pub fn kind(&self) -> &'static str {
        match self {
            MidiEvent::NoteOn { .. } => "note-on",
            MidiEvent::NoteOff { .. } => "note-off",
            MidiEvent::Control { .. } => "control",
            MidiEvent::ProgramChange { .. } => "program",
            MidiEvent::PitchBend { .. } => "bend",
            MidiEvent::Pressure { .. } => "pressure",
            MidiEvent::Start => "start",
            MidiEvent::Continue => "continue",
            MidiEvent::Stop => "stop",
            MidiEvent::Other => "other",
        }
    }

    /// The channel (0-based) of a channel message.
    pub fn channel(&self) -> Option<u8> {
        match *self {
            MidiEvent::NoteOn { ch, .. } | MidiEvent::NoteOff { ch, .. } | MidiEvent::Control { ch, .. } | MidiEvent::ProgramChange { ch, .. } | MidiEvent::PitchBend { ch, .. } | MidiEvent::Pressure { ch, .. } => Some(ch),
            _ => None,
        }
    }
}

/// Decode one complete message (midir never hands over running status).
/// None for an empty or truncated message.
pub fn parse_midi(bytes: &[u8]) -> Option<MidiEvent> {
    let status = *bytes.first()?;
    let ch = status & 0x0F;
    let data = |i: usize| bytes.get(i).map(|b| b & 0x7F);
    Some(match status {
        0xFA => MidiEvent::Start,
        0xFB => MidiEvent::Continue,
        0xFC => MidiEvent::Stop,
        0x80..=0x8F => MidiEvent::NoteOff { ch, key: data(1)? },
        0x90..=0x9F => {
            let (key, vel) = (data(1)?, data(2)?);
            if vel == 0 {
                MidiEvent::NoteOff { ch, key }
            } else {
                MidiEvent::NoteOn { ch, key, vel }
            }
        }
        0xB0..=0xBF => MidiEvent::Control { ch, cc: data(1)?, value: data(2)? },
        0xC0..=0xCF => MidiEvent::ProgramChange { ch, program: data(1)? },
        0xD0..=0xDF => MidiEvent::Pressure { ch, value: data(1)? },
        0xE0..=0xEF => MidiEvent::PitchBend { ch, value: ((data(2)? as i16) << 7 | data(1)? as i16) - 8192 },
        _ => MidiEvent::Other,
    })
}

/// The sustain pedal (CC 64): while it is down, note-offs are deferred and
/// the keys keep sounding until it comes up.
#[derive(Default, Debug)]
pub struct SustainState {
    pub down: bool,
    /// Keys released while the pedal was down, still sounding.
    pub deferred: HashSet<u8>,
}

impl SustainState {
    /// A key went up: true if it should be released now, false if the pedal holds it.
    pub fn note_off(&mut self, key: u8) -> bool {
        if self.down {
            self.deferred.insert(key);
            false
        } else {
            true
        }
    }

    /// A key went down again: it is held by the finger now, not the pedal.
    pub fn note_on(&mut self, key: u8) {
        self.deferred.remove(&key);
    }

    /// The pedal moved (CC 64 `value`): returns the keys to release now.
    pub fn pedal(&mut self, value: u8) -> Vec<u8> {
        self.down = value >= 64;
        if self.down {
            return Vec::new();
        }
        let mut keys: Vec<u8> = self.deferred.drain().collect();
        keys.sort_unstable();
        keys
    }

    /// Forget everything (all notes off).
    pub fn clear(&mut self) {
        self.deferred.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_channel_and_realtime_messages() {
        assert_eq!(parse_midi(&[0x90, 60, 100]), Some(MidiEvent::NoteOn { ch: 0, key: 60, vel: 100 }));
        assert_eq!(parse_midi(&[0x99, 36, 1]), Some(MidiEvent::NoteOn { ch: 9, key: 36, vel: 1 }));
        assert_eq!(parse_midi(&[0x93, 64, 0]), Some(MidiEvent::NoteOff { ch: 3, key: 64 }), "velocity 0 is a note-off");
        assert_eq!(parse_midi(&[0x85, 62, 40]), Some(MidiEvent::NoteOff { ch: 5, key: 62 }));
        assert_eq!(parse_midi(&[0xB0, 64, 127]), Some(MidiEvent::Control { ch: 0, cc: 64, value: 127 }));
        assert_eq!(parse_midi(&[0xCF, 5]), Some(MidiEvent::ProgramChange { ch: 15, program: 5 }));
        assert_eq!(parse_midi(&[0xFA]), Some(MidiEvent::Start));
        assert_eq!(parse_midi(&[0xFB]), Some(MidiEvent::Continue));
        assert_eq!(parse_midi(&[0xFC]), Some(MidiEvent::Stop));
        assert_eq!(parse_midi(&[0xE0, 0, 64]), Some(MidiEvent::PitchBend { ch: 0, value: 0 }), "centre");
        assert_eq!(parse_midi(&[0xE1, 0x7F, 0x7F]), Some(MidiEvent::PitchBend { ch: 1, value: 8191 }));
        assert_eq!(parse_midi(&[0xE0, 0, 0]), Some(MidiEvent::PitchBend { ch: 0, value: -8192 }));
        assert_eq!(parse_midi(&[0xD2, 90]), Some(MidiEvent::Pressure { ch: 2, value: 90 }));
        assert_eq!(parse_midi(&[0xA0, 60, 90]), Some(MidiEvent::Other), "poly aftertouch is ignored");
        assert_eq!(parse_midi(&[0xF8]), Some(MidiEvent::Other));
        assert_eq!(parse_midi(&[0x90, 60]), None, "truncated");
        assert_eq!(parse_midi(&[]), None);
        assert_eq!(parse_midi(&[0x99, 36, 1]).unwrap().channel(), Some(9));
    }

    #[test]
    fn sustain_defers_note_offs_until_the_pedal_lifts() {
        let mut s = SustainState::default();
        assert!(s.note_off(60), "no pedal: release at once");
        assert!(s.pedal(127).is_empty());
        assert!(!s.note_off(60));
        assert!(!s.note_off(64));
        s.note_on(64); // played again while sustained: the finger holds it now
        assert_eq!(s.pedal(0), vec![60]);
        assert!(!s.down);
        assert!(s.note_off(64));
    }
}
