//! Offline rendering: the same engine, driven without an audio device. Used by
//! `chipsmith --render out.wav song.score` and later by the MCP preview tool.

use anyhow::{Context, Result};
use engine::Command;
use score::Song;
use std::path::Path;

pub const SAMPLE_RATE: u32 = 48000;

/// Render `seconds` of `song` (or its whole length + 1 s tail when None) to interleaved f32.
pub fn render_song(song: &Song, seconds: Option<f64>) -> Result<Vec<f32>> {
    let sf_path = sf2::find_soundfont().context("no SoundFont found (set CHIPSMITH_SF2)")?;
    let sf = sf2::load_soundfont(&sf_path)?;
    let gm = sf2::GmSynth::new(&sf, &sf_path, SAMPLE_RATE)?;
    let (mut eng, mut handle) = engine::create(SAMPLE_RATE, 512, Some(gm));
    let doc = engine::Document::new(song.clone(), None);
    handle.send(Command::SetSong(doc.playable()));
    handle.send(Command::Play);
    let secs = seconds.unwrap_or_else(|| song.duration_seconds() + 1.0);
    let frames = (secs * SAMPLE_RATE as f64) as usize;
    let mut out = vec![0f32; frames * 2];
    for chunk in out.chunks_mut(1024) {
        eng.render(chunk);
    }
    let units: Vec<String> = chips::presets::CHIPS
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let u = handle.status.chip_units[i].load(std::sync::atomic::Ordering::Relaxed);
            (u > 0).then(|| format!("{c} x{u}"))
        })
        .collect();
    if !units.is_empty() {
        println!("chip units used: {}", units.join(", "));
    }
    Ok(out)
}

pub fn write_wav(path: &Path, interleaved: &[f32], sample_rate: u32) -> Result<()> {
    let data_len = (interleaved.len() * 2) as u32;
    let mut b: Vec<u8> = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&sample_rate.to_le_bytes());
    b.extend_from_slice(&(sample_rate * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in interleaved {
        let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        b.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, b).with_context(|| format!("write {}", path.display()))
}

/// Peak and RMS of a buffer, for sanity checks and the test suite.
pub fn stats(buf: &[f32]) -> (f32, f32) {
    let peak = buf.iter().fold(0f32, |m, s| m.max(s.abs()));
    let rms = (buf.iter().map(|s| s * s).sum::<f32>() / buf.len().max(1) as f32).sqrt();
    (peak, rms)
}
