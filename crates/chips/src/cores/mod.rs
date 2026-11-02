//! One module per chip. Each exposes `pub struct X` with `X::new(sample_rate)`
//! implementing `ChipCore`.
pub mod gb;
pub mod nes;
pub mod pokey;
pub mod sampler;
pub mod sid;

use crate::core::ChipCore;

/// Instantiate a core by its `chip=` name.
pub fn new_core(name: &str, sample_rate: u32) -> Option<Box<dyn ChipCore>> {
    Some(match name {
        "nes" => Box::new(nes::Nes::new(sample_rate)),
        "gameboy" | "gb" => Box::new(gb::GameBoy::new(sample_rate)),
        "c64" | "sid" => Box::new(sid::Sid::new(sample_rate)),
        "atari" | "pokey" => Box::new(pokey::Pokey::new(sample_rate)),
        "sampler" => Box::new(sampler::Sampler::new(sample_rate)),
        _ => return None,
    })
}
