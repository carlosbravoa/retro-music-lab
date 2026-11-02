//! Chip synth cores and the instrument layer that drives them.

pub mod core;
pub mod cores;
pub mod instrument;
pub mod nsf;
pub mod presets;
pub mod rack;
pub mod sample;

pub use core::{ChipCore, VoiceKind, VoiceState};
pub use rack::{LiveCtl, Rack, VoiceInfo, VoiceNote};

/// Legacy per-track synth contract (kept for the engine tests).
pub trait ChipSynth: Send {
    fn note_on(&mut self, voice: u8, key: u8, vel: u8);
    fn note_off(&mut self, voice: u8, key: u8);
    fn set_param(&mut self, voice: u8, key: &str, value: &str);
    fn all_notes_off(&mut self);
    fn render_add(&mut self, out: &mut [f32]);
}

/// MIDI key -> Hz (A4 = 440).
pub fn key_to_hz(key: f32) -> f32 {
    440.0 * 2f32.powf((key - 69.0) / 12.0)
}
