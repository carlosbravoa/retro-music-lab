//! Pokey core. Placeholder: silent until the real core lands.
use crate::core::{ChipCore, VoiceKind, VoiceState};

pub struct Pokey {
    sample_rate: u32,
    voices: Vec<VoiceKind>,
}

impl Pokey {
    pub fn new(sample_rate: u32) -> Self {
        Pokey { sample_rate, voices: vec![VoiceKind::Pulse, VoiceKind::Pulse, VoiceKind::Noise] }
    }
}

impl ChipCore for Pokey {
    fn name(&self) -> &'static str { "atari" }
    fn sample_rate(&self) -> u32 { self.sample_rate }
    fn voices(&self) -> &[VoiceKind] { &self.voices }
    fn set_voice(&mut self, _voice: usize, _state: &VoiceState) {}
    fn set_param(&mut self, _voice: usize, _key: &str, _value: &str) {}
    fn reset(&mut self) {}
    fn render_add(&mut self, _out: &mut [f32]) {}
}
