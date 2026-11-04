//! Sample data for the sampler unit and the NES DPCM channel: a small WAV
//! reader (PCM 8/16/24/32-bit and float, any channel count mixed to mono),
//! a cache keyed by path, and the 2A03 delta-modulation encoder.
//!
//! Everything here runs on the main thread (song load, import). The audio
//! thread only ever sees the finished [`Sample`], shared as an `Arc<[f32]>`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Mono sample data at its own rate. Cloning shares the frames.
#[derive(Debug, Clone)]
pub struct Sample {
    /// Frames in -1..1.
    pub data: Arc<[f32]>,
    /// Frames per second of `data`.
    pub rate: u32,
}

impl PartialEq for Sample {
    fn eq(&self, other: &Self) -> bool {
        self.rate == other.rate && (Arc::ptr_eq(&self.data, &other.data) || self.data == other.data)
    }
}

impl Sample {
    pub fn new(data: Vec<f32>, rate: u32) -> Sample {
        Sample { data: data.into(), rate: rate.max(1) }
    }
    /// Length in seconds.
    pub fn seconds(&self) -> f32 {
        self.data.len() as f32 / self.rate as f32
    }
}

fn u16le(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32le(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// Decode a RIFF/WAVE file: PCM 8 (unsigned), 16, 24, 32-bit integer or
/// 32/64-bit float (also inside WAVE_FORMAT_EXTENSIBLE). Channels are
/// averaged to mono.
pub fn decode_wav(bytes: &[u8]) -> Result<Sample, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a WAV file (no RIFF/WAVE header)".into());
    }
    let mut fmt: Option<(u16, u16, u32, u16)> = None; // (format, channels, rate, bits)
    let mut data: Option<&[u8]> = None;
    let mut i = 12;
    while i + 8 <= bytes.len() {
        let id = &bytes[i..i + 4];
        let len = u32le(bytes, i + 4) as usize;
        let body = &bytes[i + 8..(i + 8 + len).min(bytes.len())];
        match id {
            b"fmt " if body.len() >= 16 => {
                let mut format = u16le(body, 0);
                if format == 0xFFFE && body.len() >= 26 {
                    format = u16le(body, 24); // first two bytes of the sub-format GUID
                }
                fmt = Some((format, u16le(body, 2), u32le(body, 4), u16le(body, 14)));
            }
            b"data" => data = Some(body),
            _ => {}
        }
        i += 8 + len + (len & 1);
    }
    let (format, channels, rate, bits) = fmt.ok_or("WAV file has no fmt chunk")?;
    let data = data.ok_or("WAV file has no data chunk")?;
    if channels == 0 || rate == 0 {
        return Err("WAV file has no channels or no sample rate".into());
    }
    let bytes_per = (bits as usize).div_ceil(8);
    let read: fn(&[u8]) -> f32 = match (format, bits) {
        (1, 8) => |b| (b[0] as f32 - 128.0) / 128.0,
        (1, 16) => |b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
        (1, 24) => |b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
        (1, 32) => |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
        (3, 32) => |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        (3, 64) => |b| f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32,
        _ => return Err(format!("unsupported WAV encoding (format {format}, {bits} bits); use PCM 8/16/24/32-bit or float")),
    };
    let frame = bytes_per * channels as usize;
    let mut out = Vec::with_capacity(data.len() / frame);
    for f in data.chunks_exact(frame) {
        let sum: f32 = f.chunks_exact(bytes_per).map(read).sum();
        let v = sum / channels as f32;
        out.push(if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 });
    }
    Ok(Sample::new(out, rate))
}

/// Check that `path` is a WAV this reader can decode, reading only its
/// first few kilobytes (the checker runs on every edit).
/// `sample` encoded for the NES DPCM channel at `rate`, encoded once per
/// sample and rate for the whole run. Every playable built from the same
/// loaded sample then shares the bytes, so a song swap never leaves the
/// audio thread holding the last reference (and freeing it). Main thread only.
pub fn dpcm_cached(sample: &Sample, rate: u8) -> Arc<[u8]> {
    type Cache = Vec<(Sample, u8, Arc<[u8]>)>;
    static CACHE: std::sync::Mutex<Cache> = std::sync::Mutex::new(Vec::new());
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, _, bytes)) = cache.iter().find(|(s, r, _)| *r == rate && Arc::ptr_eq(&s.data, &sample.data)) {
        return bytes.clone();
    }
    let at = resample(&sample.data, sample.rate, dpcm_rate_hz(rate).round() as u32);
    let bytes: Arc<[u8]> = encode_dpcm(&at).into();
    cache.push((sample.clone(), rate, bytes.clone()));
    bytes
}

pub fn probe_wav(path: &Path) -> Result<(), String> {
    use std::io::Read;
    let mut head = Vec::with_capacity(4096);
    std::fs::File::open(path)
        .and_then(|f| f.take(4096).read_to_end(&mut head))
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    // cut the prefix to whole chunks up to fmt, with an empty data chunk
    if head.len() < 12 || &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return Err(format!("{}: not a WAV file (no RIFF/WAVE header)", path.display()));
    }
    let mut i = 12;
    while i + 8 <= head.len() {
        let len = u32le(&head, i + 4) as usize;
        if &head[i..i + 4] == b"fmt " && i + 8 + len <= head.len() {
            let mut probe = head[..12].to_vec();
            probe.extend_from_slice(&head[i..i + 8 + len]);
            probe.extend_from_slice(b"data\0\0\0\0");
            return decode_wav(&probe).map(|_| ()).map_err(|e| format!("{}: {e}", path.display()));
        }
        i += 8 + len + (len & 1);
    }
    Ok(()) // fmt beyond the first 4 KB: let the loader decide
}

/// Read and decode a WAV file.
pub fn load_wav(path: &Path) -> Result<Sample, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    decode_wav(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Linear-interpolation resample of mono `data` from `from` Hz to `to` Hz.
pub fn resample(data: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || data.is_empty() || from == 0 || to == 0 {
        return data.to_vec();
    }
    let n = ((data.len() as u64 * to as u64) / from as u64).max(1) as usize;
    let step = from as f64 / to as f64;
    (0..n)
        .map(|i| {
            let p = i as f64 * step;
            let j = p as usize;
            let f = (p - j as f64) as f32;
            let a = data[j.min(data.len() - 1)];
            let b = data[(j + 1).min(data.len() - 1)];
            a + (b - a) * f
        })
        .collect()
}

/// Loaded samples by absolute path, so editing a song does not re-read its
/// WAVs. It also keeps every sample alive on the main thread: when the
/// audio thread drops an old song, it is never the last owner of the data.
#[derive(Default)]
pub struct SampleBank {
    cache: HashMap<PathBuf, Result<Sample, String>>,
}

impl SampleBank {
    pub fn new() -> Self {
        Self::default()
    }
    /// The sample at `path`, read on first use. A missing or broken file is
    /// remembered as an error until [`SampleBank::forget`].
    pub fn get(&mut self, path: &Path) -> Result<Sample, String> {
        self.cache.entry(path.to_path_buf()).or_insert_with(|| load_wav(path)).clone()
    }
    /// Drop a cached file (it was replaced or has just been copied there).
    pub fn forget(&mut self, path: &Path) {
        self.cache.remove(path);
    }
    /// Drop everything that failed to load, so a file that appeared since is read.
    pub fn retry_missing(&mut self) {
        self.cache.retain(|_, v| v.is_ok());
    }
}

/// NTSC 2A03 DPCM timer periods in CPU cycles, rate index 0..15.
pub const DPCM_PERIODS: [u16; 16] = [428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54];

/// Output bit rate of DPCM rate index `rate` (0..15) in Hz: 4181.7 .. 33143.9.
pub fn dpcm_rate_hz(rate: u8) -> f32 {
    (crate::cores::nes::CPU_HZ / DPCM_PERIODS[(rate & 15) as usize] as f64) as f32
}

/// The DPCM rate index whose bit rate is nearest to `hz` (in pitch terms).
pub fn nearest_dpcm_rate(hz: f32) -> u8 {
    let lf = hz.max(1.0).ln();
    (0..16u8).min_by(|a, b| (dpcm_rate_hz(*a).ln() - lf).abs().total_cmp(&(dpcm_rate_hz(*b).ln() - lf).abs())).unwrap_or(15)
}

/// Level the DPCM counter is set to before a sample plays (a `$4011` write).
pub const DPCM_START: u8 = 64;

/// Encode mono `data` (already at the DPCM bit rate) the way the hardware
/// will decode it: one bit per output step, 1 moves the 7-bit counter up by
/// 2 and 0 down by 2, clamped to 0..127. Greedy: each bit moves towards the
/// target. Bits are packed LSB first, padded to a hardware length (16n + 1
/// bytes) with alternating bits that hold the last level.
pub fn encode_dpcm(data: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 8 + 17);
    let mut level = DPCM_START as i32;
    let mut byte = 0u8;
    let mut nbit = 0;
    for &x in data {
        let target = (x.clamp(-1.0, 1.0) * 63.5 + 64.0) as i32;
        let up = target > level;
        if up {
            if level <= 125 {
                level += 2;
            }
            byte |= 1 << nbit;
        } else if level >= 2 {
            level -= 2;
        }
        nbit += 1;
        if nbit == 8 {
            out.push(byte);
            byte = 0;
            nbit = 0;
        }
    }
    if nbit > 0 {
        // finish the byte alternating, so the level does not drift
        for b in nbit..8 {
            if (b - nbit) % 2 == 0 {
                byte |= 1 << b;
            }
        }
        out.push(byte);
    }
    while out.len() % 16 != 1 {
        out.push(0x55);
    }
    out
}

/// Decode DPCM bytes to the 7-bit levels the counter goes through.
pub fn decode_dpcm(bytes: &[u8]) -> Vec<u8> {
    let mut level = DPCM_START as i32;
    let mut out = Vec::with_capacity(bytes.len() * 8);
    for &b in bytes {
        for bit in 0..8 {
            if b >> bit & 1 == 1 {
                if level <= 125 {
                    level += 2;
                }
            } else if level >= 2 {
                level -= 2;
            }
            out.push(level as u8);
        }
    }
    out
}


#[cfg(test)]
mod tests {
    use super::*;

    /// A RIFF/WAVE file with one fmt chunk and one data chunk.
    pub fn wav(format: u16, channels: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&format.to_le_bytes());
        b.extend_from_slice(&channels.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        let align = channels * bits.div_ceil(8);
        b.extend_from_slice(&(rate * align as u32).to_le_bytes());
        b.extend_from_slice(&align.to_le_bytes());
        b.extend_from_slice(&bits.to_le_bytes());
        // an unknown chunk with an odd length, padded, must be skipped
        b.extend_from_slice(b"LIST");
        b.extend_from_slice(&3u32.to_le_bytes());
        b.extend_from_slice(&[1, 2, 3, 0]);
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(data.len() as u32).to_le_bytes());
        b.extend_from_slice(data);
        b
    }

    fn close(a: &[f32], b: &[f32]) {
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b) {
            assert!((x - y).abs() < 1e-3, "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn reads_every_pcm_width_and_float() {
        let s = decode_wav(&wav(1, 1, 22050, 8, &[128, 255, 0])).unwrap();
        assert_eq!(s.rate, 22050);
        close(&s.data, &[0.0, 127.0 / 128.0, -1.0]);
        let d16: Vec<u8> = [0i16, 16384, -32768].iter().flat_map(|v| v.to_le_bytes()).collect();
        close(&decode_wav(&wav(1, 1, 48000, 16, &d16)).unwrap().data, &[0.0, 0.5, -1.0]);
        let d24 = [0, 0, 0x40, 0, 0, 0xC0];
        close(&decode_wav(&wav(1, 1, 48000, 24, &d24)).unwrap().data, &[0.5, -0.5]);
        let d32: Vec<u8> = [i32::MIN / 2].iter().flat_map(|v| v.to_le_bytes()).collect();
        close(&decode_wav(&wav(1, 1, 48000, 32, &d32)).unwrap().data, &[-0.5]);
        let f32s: Vec<u8> = [0.25f32, -0.75].iter().flat_map(|v| v.to_le_bytes()).collect();
        close(&decode_wav(&wav(3, 1, 44100, 32, &f32s)).unwrap().data, &[0.25, -0.75]);
        let f64s: Vec<u8> = [0.125f64].iter().flat_map(|v| v.to_le_bytes()).collect();
        close(&decode_wav(&wav(3, 1, 44100, 64, &f64s)).unwrap().data, &[0.125]);
    }

    #[test]
    fn stereo_is_mixed_to_mono() {
        let d: Vec<u8> = [16384i16, 0, -16384, -16384].iter().flat_map(|v| v.to_le_bytes()).collect();
        let s = decode_wav(&wav(1, 2, 48000, 16, &d)).unwrap();
        close(&s.data, &[0.25, -0.5]);
    }

    #[test]
    fn rejects_what_it_cannot_read() {
        assert!(decode_wav(b"not a wav").is_err());
        assert!(decode_wav(&wav(2, 1, 48000, 4, &[0, 0])).unwrap_err().contains("unsupported"));
    }

    #[test]
    fn missing_file_is_an_error_not_a_panic() {
        let mut bank = SampleBank::new();
        let e = bank.get(Path::new("/nonexistent/retromusiclab/kick.wav")).unwrap_err();
        assert!(e.contains("cannot read"), "{e}");
    }

    #[test]
    fn probe_reads_only_the_header() {
        let dir = std::env::temp_dir().join(format!("retromusiclab-probe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ok = dir.join("ok.wav");
        std::fs::write(&ok, wav(1, 1, 8000, 16, &[0; 20000])).unwrap();
        assert!(probe_wav(&ok).is_ok());
        let bad = dir.join("bad.wav");
        std::fs::write(&bad, wav(1, 1, 8000, 12, &[0; 8])).unwrap();
        assert!(probe_wav(&bad).unwrap_err().contains("unsupported"));
        assert!(probe_wav(&dir.join("none.wav")).unwrap_err().contains("cannot read"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resample_keeps_duration() {
        let x: Vec<f32> = (0..441).map(|i| (i as f32 / 10.0).sin()).collect();
        let y = resample(&x, 44100, 48000);
        assert_eq!(y.len(), 480);
        assert!((y[240] - x[(240.0 * 44100.0 / 48000.0) as usize]).abs() < 0.1);
    }

    #[test]
    fn dpcm_round_trip_tracks_the_signal_within_a_step() {
        // a slow sine the delta coder can follow (slope below 2 levels per step)
        let rate = dpcm_rate_hz(15);
        let x: Vec<f32> = (0..4000).map(|i| 0.6 * (i as f32 * 220.0 * std::f32::consts::TAU / rate).sin()).collect();
        let bytes = encode_dpcm(&x);
        assert_eq!(bytes.len() % 16, 1, "hardware sample length");
        let levels = decode_dpcm(&bytes);
        assert!(levels.len() >= x.len());
        for (i, (&l, &v)) in levels.iter().zip(&x).enumerate().skip(64) {
            let target = v * 63.5 + 64.0;
            assert!((l as f32 - target).abs() <= 3.0, "step {i}: level {l} vs target {target}");
        }
        // the padding holds the last level
        let last = levels[x.len() - 1] as i32;
        assert!(levels[x.len()..].iter().all(|&l| (l as i32 - last).abs() <= 2));
    }

    #[test]
    fn dpcm_rate_table_is_the_ntsc_one() {
        assert!((dpcm_rate_hz(0) - 4181.7).abs() < 0.1);
        assert!((dpcm_rate_hz(15) - 33143.9).abs() < 0.1);
        for r in 0..15 {
            assert!(dpcm_rate_hz(r) < dpcm_rate_hz(r + 1));
        }
        assert_eq!(nearest_dpcm_rate(33000.0), 15);
        assert_eq!(nearest_dpcm_rate(4000.0), 0);
        assert_eq!(nearest_dpcm_rate(dpcm_rate_hz(9)), 9);
    }
}
