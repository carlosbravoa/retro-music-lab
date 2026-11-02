//! General MIDI SoundFont synth. One instance renders all GM tracks; chips get
//! their own synths in the `chips` crate.

use anyhow::{Context, Result};
use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Candidate SoundFont locations, first match wins. `CHIPSMITH_SF2` overrides.
pub fn candidate_paths() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(p) = std::env::var("CHIPSMITH_SF2") {
        v.push(PathBuf::from(p));
    }
    for dir in ["assets", "../assets"] {
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut sf: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().map(|e| e.eq_ignore_ascii_case("sf2")).unwrap_or(false))
                .collect();
            sf.sort();
            v.extend(sf);
        }
    }
    if let Ok(snap) = std::env::var("SNAP") {
        for p in ["/usr/share/sounds/sf2/FluidR3_GM.sf2", "/usr/share/sounds/sf2/default-GM.sf2"] {
            v.push(PathBuf::from(format!("{snap}{p}")));
        }
    }
    for p in [
        "/usr/share/sounds/sf2/default-GM.sf2",
        "/usr/share/sounds/sf2/FluidR3_GM.sf2",
        "/usr/share/sounds/sf2/TimGM6mb.sf2",
        "/usr/share/soundfonts/default.sf2",
        "/usr/share/soundfonts/FluidR3_GM.sf2",
    ] {
        v.push(PathBuf::from(p));
    }
    v
}

pub fn find_soundfont() -> Option<PathBuf> {
    candidate_paths().into_iter().find(|p| p.is_file())
}

pub fn load_soundfont(path: &Path) -> Result<Arc<SoundFont>> {
    let mut f = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let sf = SoundFont::new(&mut f).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    Ok(Arc::new(sf))
}

/// Frames `GmSynth::render_add` renders per call into its scratch buffers.
const CHUNK: usize = 1024;

pub struct GmSynth {
    synth: Synthesizer,
    pub sample_rate: u32,
    pub path: PathBuf,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl GmSynth {
    pub fn new(sf: &Arc<SoundFont>, path: &Path, sample_rate: u32) -> Result<Self> {
        let mut settings = SynthesizerSettings::new(sample_rate as i32);
        settings.enable_reverb_and_chorus = false;
        settings.maximum_polyphony = 96;
        let synth = Synthesizer::new(sf, &settings).map_err(|e| anyhow::anyhow!("synth: {e}"))?;
        // scratch for one render call, sized here: `render_add` works in
        // chunks of this size and never grows it (the audio thread calls it)
        Ok(GmSynth { synth, sample_rate, path: path.to_path_buf(), left: vec![0.0; CHUNK], right: vec![0.0; CHUNK] })
    }

    pub fn note_on(&mut self, channel: u8, key: u8, vel: u8) {
        self.synth.note_on(channel as i32, key as i32, vel as i32);
    }
    pub fn note_off(&mut self, channel: u8, key: u8) {
        self.synth.note_off(channel as i32, key as i32);
    }
    pub fn program_change(&mut self, channel: u8, program: u8) {
        self.synth.process_midi_message(channel as i32, 0xC0, program as i32, 0);
    }
    /// Bank select MSB (CC0). Bank 128 = percussion on rustysynth for non-9 channels.
    pub fn bank_select(&mut self, channel: u8, bank: u8) {
        self.synth.process_midi_message(channel as i32, 0xB0, 0, bank as i32);
    }
    pub fn control_change(&mut self, channel: u8, cc: u8, value: u8) {
        self.synth.process_midi_message(channel as i32, 0xB0, cc as i32, value as i32);
    }
    pub fn pitch_bend(&mut self, channel: u8, bend14: u16) {
        self.synth.process_midi_message(channel as i32, 0xE0, (bend14 & 0x7f) as i32, (bend14 >> 7) as i32);
    }
    pub fn all_notes_off(&mut self) {
        self.synth.note_off_all(false);
    }
    pub fn reset(&mut self) {
        self.synth.reset();
    }

    /// Mix `frames` stereo frames into `out` (interleaved L/R, added, not replaced).
    pub fn render_add(&mut self, out: &mut [f32]) {
        for block in out.chunks_mut(CHUNK * 2) {
            let frames = block.len() / 2;
            self.synth.render(&mut self.left[..frames], &mut self.right[..frames]);
            for i in 0..frames {
                block[2 * i] += self.left[i];
                block[2 * i + 1] += self.right[i];
            }
        }
    }
}
