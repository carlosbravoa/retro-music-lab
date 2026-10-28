//! Chip synth cores. M1 fills these in; M0 only defines the contract.

/// A monophonic-or-polyphonic sound source driven by note events, rendering
/// stereo float frames. Chips are polled per block at the output sample rate.
pub trait ChipSynth: Send {
    fn note_on(&mut self, voice: u8, key: u8, vel: u8);
    fn note_off(&mut self, voice: u8, key: u8);
    /// Set a named parameter (`duty`, `env`, `vib`...). Unknown keys are ignored.
    fn set_param(&mut self, voice: u8, key: &str, value: &str);
    fn all_notes_off(&mut self);
    /// Add `out.len()/2` stereo frames into `out` (interleaved).
    fn render_add(&mut self, out: &mut [f32]);
}
