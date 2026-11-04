//! Offline rendering: the same engine, driven without an audio device. Used by
//! `retromusiclab --render out.wav song.score`, the MCP `export_wav` tool and
//! File > Export > WAV audio (on a worker thread, see [`WavJob`]).

use anyhow::{Context, Result};
use engine::Command;
use score::Song;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

pub const SAMPLE_RATE: u32 = 48000;

/// Render `seconds` of `song` (or its whole length + 1 s tail when None) to
/// interleaved f32. `score` is the song's file, where relative sample paths
/// start (None: the current directory).
pub fn render_song(song: &Song, seconds: Option<f64>, score: Option<&Path>) -> Result<Vec<f32>> {
    render_song_with(song, seconds, None, score)
}

/// Like [`render_song`], storing progress in permille into `progress`.
pub fn render_song_with(song: &Song, seconds: Option<f64>, progress: Option<&AtomicU32>, score: Option<&Path>) -> Result<Vec<f32>> {
    let sf_path = sf2::find_soundfont().context("no SoundFont found (set RML_SF2)")?;
    let sf = sf2::load_soundfont(&sf_path)?;
    let gm = sf2::GmSynth::new(&sf, &sf_path, SAMPLE_RATE)?;
    let (mut eng, mut handle) = engine::create(SAMPLE_RATE, 512, Some(gm));
    let doc = engine::Document::new(song.clone(), score.map(Path::to_path_buf));
    handle.send(Command::SetSong(doc.playable()));
    handle.send(Command::Play);
    // repeated sections play written out, so the length comes from the played song
    let secs = seconds.unwrap_or_else(|| engine::arrange::played_song(song).duration_seconds() + 1.0);
    let frames = (secs * SAMPLE_RATE as f64) as usize;
    let mut out = vec![0f32; frames * 2];
    let chunks = out.len().div_ceil(1024).max(1);
    for (i, chunk) in out.chunks_mut(1024).enumerate() {
        eng.render(chunk);
        if let Some(p) = progress {
            if i % 64 == 0 {
                p.store((i * 1000 / chunks) as u32, Ordering::Relaxed);
            }
        }
    }
    if let Some(p) = progress {
        p.store(1000, Ordering::Relaxed);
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

/// A WAV export running on a worker thread: progress in permille while it
/// renders, then the result (path, seconds, peak) or an error.
pub struct WavJob {
    pub path: PathBuf,
    pub progress: Arc<AtomicU32>,
    rx: std::sync::mpsc::Receiver<std::result::Result<(f64, f32), String>>,
}

impl WavJob {
    /// Render `song` (saved at `score`, for its samples) and write it to
    /// `path` (16-bit stereo, as the engine renders) on a new thread.
    pub fn start(song: Song, path: PathBuf, score: Option<PathBuf>) -> WavJob {
        let progress = Arc::new(AtomicU32::new(0));
        let (tx, rx) = std::sync::mpsc::channel();
        let (p, out) = (progress.clone(), path.clone());
        std::thread::spawn(move || {
            let res = render_song_with(&song, None, Some(&p), score.as_deref()).and_then(|buf| {
                write_wav(&out, &buf, SAMPLE_RATE)?;
                Ok(((buf.len() / 2) as f64 / SAMPLE_RATE as f64, stats(&buf).0))
            });
            let _ = tx.send(res.map_err(|e| format!("{e:#}")));
        });
        WavJob { path, progress, rx }
    }

    /// Progress 0..=100 percent.
    pub fn percent(&self) -> u32 {
        self.progress.load(Ordering::Relaxed) / 10
    }

    /// The result once the thread is done: Ok((seconds, peak)).
    pub fn poll(&self) -> Option<std::result::Result<(f64, f32), String>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err("the render thread stopped".into())),
        }
    }
}

/// Peak and RMS of a buffer, for sanity checks and the test suite.
pub fn stats(buf: &[f32]) -> (f32, f32) {
    let peak = buf.iter().fold(0f32, |m, s| m.max(s.abs()));
    let rms = (buf.iter().map(|s| s * s).sum::<f32>() / buf.len().max(1) as f32).sqrt();
    (peak, rms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pan_lane_moves_a_soundfont_track_from_left_to_right() {
        if sf2::find_soundfont().is_none() {
            return; // no SoundFont on this machine: nothing to render with
        }
        // an organ held for two bars, hard left in bar 1, hard right in bar 2
        let text = "# SCORE v2\ntempo: 120 bpm\n## TRACK 0 \"O\" channel=0 program=16\n001:01.00 C4 8 v100\n## AUTOMATION track=0 param=pan\n001:01.00 -100\n001:04.75 -100\n002:01.00 100\n";
        let song = score::parse_score(text).unwrap();
        let buf = render_song(&song, Some(4.0), None).unwrap();
        let energy = |from: f64, to: f64| {
            let (a, b) = ((from * SAMPLE_RATE as f64) as usize, (to * SAMPLE_RATE as f64) as usize);
            buf[a * 2..b * 2].chunks_exact(2).fold((0f32, 0f32), |(l, r), f| (l + f[0] * f[0], r + f[1] * f[1]))
        };
        let (l1, r1) = energy(0.5, 1.8);
        let (l2, r2) = energy(2.3, 3.8);
        assert!(l1 > 3.0 * r1, "bar 1 on the left: {l1} / {r1}");
        assert!(r2 > 3.0 * l2, "bar 2 on the right: {l2} / {r2}");
    }

    #[test]
    fn wav_job_renders_in_the_background_and_reports_the_peak() {
        if sf2::find_soundfont().is_none() {
            return; // no SoundFont on this machine: nothing to render with
        }
        let mut song = engine::presets::new_song("nes");
        song.tracks[0].notes.push(score::Note::new(0, score::PPQ as score::Tick, 69, 100));
        let path = std::env::temp_dir().join(format!("retromusiclab-wavjob-{}.wav", std::process::id()));
        let job = WavJob::start(song, path.clone(), None);
        let t0 = std::time::Instant::now();
        let res = loop {
            if let Some(r) = job.poll() {
                break r;
            }
            assert!(t0.elapsed().as_secs() < 60, "render took too long");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let (secs, peak) = res.unwrap();
        assert_eq!(job.percent(), 100);
        assert!(secs > 1.0 && peak > 0.01, "{secs} s, peak {peak}");
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 2, "stereo");
        assert_eq!(u16::from_le_bytes([bytes[34], bytes[35]]), 16, "16-bit");
    }
}
