//! Offline rendering: the same engine, driven without an audio device. Used by
//! `retromusiclab --render out.flac song.score`, the MCP `export_audio` and
//! `render_preview` tools and File > Export > Audio / Stems (on a worker
//! thread, see [`ExportJob`]). The files themselves are written by
//! [`crate::encode`].

use crate::encode::{AudioFormat, EncodeOptions, Tags};
use anyhow::{Context, Result};
use engine::Command;
use score::Song;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

pub const SAMPLE_RATE: u32 = 48000;

/// Longest reverb tail a render adds after the song's own length, seconds.
pub const TAIL_MAX_S: f64 = 6.0;
/// A tail ends when a block's peak falls under this (−80 dBFS).
pub const TAIL_FLOOR: f32 = 1e-4;

/// Render `seconds` of `song` (or its whole length + 1 s tail when None, and
/// with reverb or chorus sends the effects' tail until it falls under
/// −80 dBFS, at most [`TAIL_MAX_S`] more) to
/// interleaved f32. `score` is the song's file, where relative sample paths
/// start (None: the current directory).
pub fn render_song(song: &Song, seconds: Option<f64>, score: Option<&Path>) -> Result<Vec<f32>> {
    render_song_with(song, seconds, None, score)
}

/// Like [`render_song`], storing progress in permille into `progress`.
pub fn render_song_with(song: &Song, seconds: Option<f64>, progress: Option<&AtomicU32>, score: Option<&Path>) -> Result<Vec<f32>> {
    let sf = load_sf()?;
    let len = match seconds {
        Some(s) => Len::Seconds(s),
        None => Len::Song,
    };
    let report = |p: u32| {
        if let Some(a) = progress {
            a.store(p, Ordering::Relaxed);
        }
    };
    let buf = render_inner(song, len, &report, score, &sf, false)?;
    print_units(&buf.1);
    Ok(buf.0)
}

/// The SoundFont a render plays General MIDI tracks with.
pub struct LoadedSf {
    sf: Arc<sf2::SoundFont>,
    path: PathBuf,
}

/// Find and load the SoundFont (once per export, shared by the stems).
pub fn load_sf() -> Result<LoadedSf> {
    let path = sf2::find_soundfont().context("no SoundFont found (set RML_SF2)")?;
    let sf = sf2::load_soundfont(&path)?;
    Ok(LoadedSf { sf, path })
}

/// How long a render runs.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Len {
    /// The song's length + 1 s, then the effects' tail when it has sends.
    Song,
    /// Exactly this long (`--seconds`; no tail).
    Seconds(f64),
    /// The song's length + 1 s in the same blocks as [`Len::Song`], then
    /// more blocks up to exactly this many samples (a stem lines up with
    /// the full mix, tail included).
    Samples(usize),
}

/// Render `song` for `len`; `progress` gets 0..=1000. `unlimited` leaves the
/// master limiter and the clamp out (stems). Returns the samples and the
/// chip units used.
fn render_inner(song: &Song, len: Len, progress: &dyn Fn(u32), score: Option<&Path>, sf: &LoadedSf, unlimited: bool) -> Result<(Vec<f32>, Vec<String>)> {
    let gm = sf2::GmSynth::new(&sf.sf, &sf.path, SAMPLE_RATE)?;
    let (mut eng, mut handle) = engine::create(SAMPLE_RATE, 512, Some(gm));
    eng.set_unlimited(unlimited);
    let doc = engine::Document::new(song.clone(), score.map(Path::to_path_buf));
    handle.send(Command::SetSong(doc.playable()));
    handle.send(Command::Play);
    // repeated sections play written out, so the length comes from the played song
    let secs = match len {
        Len::Seconds(s) => s,
        Len::Song | Len::Samples(_) => engine::arrange::played_song(song).duration_seconds() + 1.0,
    };
    let frames = (secs * SAMPLE_RATE as f64) as usize;
    let mut out = vec![0f32; frames * 2];
    let total = match len {
        Len::Samples(n) => n.max(1),
        _ => out.len().max(1),
    };
    for (i, chunk) in out.chunks_mut(1024).enumerate() {
        eng.render(chunk);
        if i % 64 == 0 {
            progress((i * 1024 * 1000 / total).min(1000) as u32);
        }
    }
    match len {
        // a song with reverb or chorus sends: the whole length, then the
        // tail until it falls under -80 dBFS (at most TAIL_MAX_S more); a
        // song without sends keeps the length it always had
        Len::Song if eng.fx_enabled() => {
            let mut chunk = [0f32; 1024];
            let most = (TAIL_MAX_S * SAMPLE_RATE as f64) as usize * 2;
            let mut added = 0;
            while added < most {
                eng.render(&mut chunk);
                let peak = chunk.iter().fold(0f32, |m, s| m.max(s.abs()));
                if peak < TAIL_FLOOR {
                    break;
                }
                out.extend_from_slice(&chunk);
                added += chunk.len();
            }
        }
        Len::Samples(n) => {
            let mut chunk = [0f32; 1024];
            while out.len() < n {
                eng.render(&mut chunk);
                let take = (n - out.len()).min(chunk.len());
                out.extend_from_slice(&chunk[..take]);
            }
            out.truncate(n);
        }
        _ => {}
    }
    progress(1000);
    let units: Vec<String> = chips::presets::CHIPS
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let u = handle.status.chip_units[i].load(std::sync::atomic::Ordering::Relaxed);
            (u > 0).then(|| format!("{c} x{u}"))
        })
        .collect();
    Ok((out, units))
}

fn print_units(units: &[String]) {
    if !units.is_empty() {
        println!("chip units used: {}", units.join(", "));
    }
}

/// A plain 16-bit stereo WAV with no tags (the MCP preview).
pub fn write_wav(path: &Path, interleaved: &[f32], sample_rate: u32) -> Result<()> {
    let b = crate::encode::wav_bytes(interleaved, sample_rate, 16, &Tags::default());
    std::fs::write(path, b).with_context(|| format!("write {}", path.display()))
}

/// What an export writes: the format and its settings, and whether to
/// normalise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExportSettings {
    pub enc: EncodeOptions,
    pub normalize: bool,
}

/// Where an export goes.
#[derive(Clone, Debug, PartialEq)]
pub enum ExportTarget {
    /// One file of the whole mix.
    File(PathBuf),
    /// One file per unmuted track in this folder (`NN Track name.ext`).
    Stems(PathBuf),
}

/// A finished export: its length, its peak, the gain normalising applied
/// (None: not normalised, or silent), the bytes written, and for stems the
/// files written and the muted tracks skipped.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportDone {
    pub seconds: f64,
    pub peak: f32,
    pub gain_db: Option<f32>,
    pub bytes: u64,
    pub format: AudioFormat,
    /// Stems: the files written, in track order.
    pub files: Vec<PathBuf>,
    /// Stems: the names of the muted tracks left out.
    pub skipped: Vec<String>,
}

impl ExportDone {
    /// The status line after an export.
    pub fn summary(&self, target: &ExportTarget) -> String {
        let clip = if self.peak >= 0.999 { " (clipping)" } else { "" };
        let norm = self.gain_db.map(|g| format!(", normalised {}", db_text(g))).unwrap_or_default();
        match target {
            ExportTarget::File(p) => format!("Exported {} ({:.1} s, peak {:.2}{clip}{norm}, {})", p.display(), self.seconds, self.peak, size_text(self.bytes)),
            ExportTarget::Stems(dir) => {
                let skipped = match self.skipped.len() {
                    0 => String::new(),
                    1 => format!("; muted track {} skipped", self.skipped[0]),
                    _ => format!("; muted tracks {} skipped", self.skipped.join(", ")),
                };
                format!("Exported {} {} stem(s) to {} ({:.1} s each, mix peak {:.2}{norm}, {}){skipped}", self.files.len(), self.format.name(), dir.display(), self.seconds, self.peak, size_text(self.bytes))
            }
        }
    }
}

/// A file size as the status line shows it: `812 KB`, `24.4 MB`.
pub fn size_text(bytes: u64) -> String {
    if bytes < 1_000_000 {
        format!("{} KB", bytes.div_ceil(1000))
    } else {
        format!("{:.1} MB", bytes as f64 / 1e6)
    }
}

/// Progress shared by the parts of an export (renders and encodes), in
/// permille of the whole.
struct Progress<'a> {
    /// Done so far, in weight units x 1000 (the whole is in the job's `total`).
    done: &'a AtomicU32,
}

impl Progress<'_> {
    /// A reporter for one part of `weight` units: it adds what the part did
    /// since its last report.
    fn part(&self, weight: u32) -> impl Fn(u32) + '_ {
        let last = AtomicU32::new(0);
        move |p: u32| {
            let p = p.min(1000);
            let before = last.swap(p, Ordering::Relaxed);
            if p > before {
                self.done.fetch_add((p - before) * weight, Ordering::Relaxed);
            }
        }
    }
    fn permille(done: &AtomicU32, total: u32) -> u32 {
        (done.load(Ordering::Relaxed) as u64 * 1000 / total.max(1) as u64).min(1000) as u32
    }
}

/// An export's progress in permille: `done` of `total` (the counters
/// [`export_file`] and [`export_stems`] keep).
pub fn progress_permille(done: &AtomicU32, total: &AtomicU32) -> u32 {
    Progress::permille(done, total.load(Ordering::Relaxed))
}

/// The whole song without the master limiter (what stems add up to).
#[cfg(test)]
pub(crate) fn render_unlimited(song: &Song, sf: &LoadedSf) -> Vec<f32> {
    render_inner(song, Len::Song, &|_| {}, None, sf, true).unwrap().0
}

/// Weight of a render against an encode in the progress bar.
const RENDER_W: u32 = 4;
const ENCODE_W: u32 = 1;

/// Render the whole song and write it to `path` in `set`'s format.
/// `done` counts progress (see [`ExportJob::percent`]).
pub fn export_file(song: &Song, path: &Path, score: Option<&Path>, set: &ExportSettings, done: &AtomicU32, total: &AtomicU32) -> Result<ExportDone> {
    total.store((RENDER_W + ENCODE_W) * 1000, Ordering::Relaxed);
    let prog = Progress { done };
    let sf = load_sf()?;
    let (mut buf, units) = render_inner(song, Len::Song, &prog.part(RENDER_W), score, &sf, false)?;
    print_units(&units);
    let gain_db = if set.normalize { normalize(&mut buf) } else { None };
    let bytes = crate::encode::write_file(path, &buf, SAMPLE_RATE, &set.enc, &Tags::from_song(song), &prog.part(ENCODE_W))?;
    Ok(ExportDone { seconds: (buf.len() / 2) as f64 / SAMPLE_RATE as f64, peak: stats(&buf).0, gain_db, bytes, format: set.enc.format, files: vec![path.to_path_buf()], skipped: vec![] })
}

/// A stem's file name: `NN Track name.ext` (NN the track's number from 01),
/// with the characters a file system refuses replaced by `_`.
pub fn stem_name(index: usize, name: &str, ext: &str) -> String {
    let clean: String = name.trim().chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '_' } else { c }).collect();
    let clean = clean.trim_matches('.').trim();
    let clean = if clean.is_empty() { format!("Track {}", index + 1) } else { clean.to_string() };
    format!("{:02} {clean}.{ext}", index + 1)
}

/// The song with only track `i` playing (solo on it alone).
fn soloed(song: &Song, i: usize) -> Song {
    let mut s = song.clone();
    for (j, t) in s.tracks.iter_mut().enumerate() {
        t.attrs.retain(|(k, _)| k != "solo");
        if j == i {
            t.attrs.push(("solo".into(), "1".into()));
        }
    }
    s
}

/// One file per track that plays (muted tracks, and with a solo the tracks
/// not soloed, are skipped), each the song with that track soloed, all as
/// long as the full mix (its reverb tail included) so they line up at zero.
/// The master limiter and the clamp are left out of the stems and of the
/// mix their length and normalising gain come from: normalising scales every
/// stem by the one gain that puts the unlimited mix's peak at -1 dBFS, so
/// the stems add up to that mix.
pub fn export_stems(song: &Song, dir: &Path, score: Option<&Path>, set: &ExportSettings, done: &AtomicU32, total: &AtomicU32) -> Result<ExportDone> {
    let mutes = engine::playable::effective_mutes(song);
    let playing: Vec<usize> = (0..song.tracks.len()).filter(|i| !mutes.get(*i).copied().unwrap_or(false)).collect();
    let skipped: Vec<String> = (0..song.tracks.len()).filter(|i| mutes.get(*i).copied().unwrap_or(false)).map(|i| song.tracks[i].name.clone()).collect();
    if playing.is_empty() {
        anyhow::bail!("no track plays (every track is muted)");
    }
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let units = RENDER_W + playing.len() as u32 * (RENDER_W + ENCODE_W);
    total.store(units * 1000, Ordering::Relaxed);
    let prog = Progress { done };
    let sf = load_sf()?;
    let (mix, _) = render_inner(song, Len::Song, &prog.part(RENDER_W), score, &sf, true)?;
    let n = mix.len();
    let peak = stats(&mix).0;
    let gain = if set.normalize && peak >= 1e-6 { Some(NORMALIZE_PEAK / peak) } else { None };
    drop(mix);
    let base = Tags::from_song(song);
    let ext = set.enc.format.ext();
    let jobs: Vec<(usize, PathBuf)> = playing.iter().map(|&i| (i, dir.join(stem_name(i, &song.tracks[i].name, ext)))).collect();
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(1, 8).min(jobs.len());
    let next = AtomicU32::new(0);
    let results: Vec<Result<u64>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let k = next.fetch_add(1, Ordering::Relaxed) as usize;
                        let Some((i, path)) = jobs.get(k) else { break };
                        let res = (|| {
                            let (mut buf, _) = render_inner(&soloed(song, *i), Len::Samples(n), &prog.part(RENDER_W), score, &sf, true)?;
                            if let Some(g) = gain {
                                for s in buf.iter_mut() {
                                    *s *= g;
                                }
                            }
                            let name = &song.tracks[*i].name;
                            let tags = Tags { title: if base.title.is_empty() { name.clone() } else { format!("{} - {name}", base.title) }, ..base.clone() };
                            crate::encode::write_file(path, &buf, SAMPLE_RATE, &set.enc, &tags, &prog.part(ENCODE_W))
                        })();
                        mine.push((k, res));
                    }
                    mine
                })
            })
            .collect();
        let mut all: Vec<(usize, Result<u64>)> = workers.into_iter().flat_map(|w| w.join().unwrap_or_else(|_| vec![(usize::MAX, Err(anyhow::anyhow!("a stem thread stopped")))])).collect();
        all.sort_by_key(|(k, _)| *k);
        all.into_iter().map(|(_, r)| r).collect()
    });
    let mut bytes = 0;
    for r in results {
        bytes += r?;
    }
    let peak_out = gain.map(|g| peak * g).unwrap_or(peak);
    Ok(ExportDone { seconds: (n / 2) as f64 / SAMPLE_RATE as f64, peak: peak_out, gain_db: gain.map(|g| 20.0 * g.log10()), bytes, format: set.enc.format, files: jobs.into_iter().map(|(_, p)| p).collect(), skipped })
}

/// An audio export running on a worker thread: progress while it renders
/// and encodes, then the result ([`ExportDone`]) or an error.
pub struct ExportJob {
    pub target: ExportTarget,
    done: Arc<AtomicU32>,
    total: Arc<AtomicU32>,
    rx: std::sync::mpsc::Receiver<std::result::Result<ExportDone, String>>,
}

impl ExportJob {
    /// Render `song` (saved at `score`, for its samples) and write it to
    /// `target` on a new thread.
    pub fn start(song: Song, target: ExportTarget, score: Option<PathBuf>, set: ExportSettings) -> ExportJob {
        let (done, total) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(1000)));
        let (tx, rx) = std::sync::mpsc::channel();
        let (d, t, tg) = (done.clone(), total.clone(), target.clone());
        std::thread::spawn(move || {
            let res = match &tg {
                ExportTarget::File(p) => export_file(&song, p, score.as_deref(), &set, &d, &t),
                ExportTarget::Stems(dir) => export_stems(&song, dir, score.as_deref(), &set, &d, &t),
            };
            let _ = tx.send(res.map_err(|e| format!("{e:#}")));
        });
        ExportJob { target, done, total, rx }
    }

    /// Progress 0..=100 percent.
    pub fn percent(&self) -> u32 {
        progress_permille(&self.done, &self.total) / 10
    }

    /// The file or folder name the status bar shows while it runs.
    pub fn name(&self) -> String {
        match &self.target {
            ExportTarget::File(p) | ExportTarget::Stems(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        }
    }

    /// The result once the thread is done.
    pub fn poll(&self) -> Option<std::result::Result<ExportDone, String>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err("the render thread stopped".into())),
        }
    }
}

/// The peak a normalised export reaches: −1 dBFS.
pub const NORMALIZE_PEAK: f32 = 0.891_250_9;

/// Scale `buf` so its peak is −1 dBFS; returns the gain in dB (None for
/// silence, which is left alone).
pub fn normalize(buf: &mut [f32]) -> Option<f32> {
    let peak = stats(buf).0;
    if peak < 1e-6 {
        return None;
    }
    let g = NORMALIZE_PEAK / peak;
    for s in buf.iter_mut() {
        *s *= g;
    }
    Some(20.0 * g.log10())
}

/// A gain in dB as the status line shows it: `+9.4 dB`, `-0.6 dB`.
pub fn db_text(db: f32) -> String {
    format!("{}{:.1} dB", if db >= 0.0 { "+" } else { "" }, db)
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
    fn an_export_job_renders_in_the_background_and_reports_the_peak() {
        if sf2::find_soundfont().is_none() {
            return; // no SoundFont on this machine: nothing to render with
        }
        let mut song = engine::presets::new_song("nes");
        song.tracks[0].notes.push(score::Note::new(0, score::PPQ as score::Tick, 69, 100));
        let path = std::env::temp_dir().join(format!("retromusiclab-wavjob-{}.wav", std::process::id()));
        let set = ExportSettings { enc: EncodeOptions::default(), normalize: true };
        let job = ExportJob::start(song, ExportTarget::File(path.clone()), None, set);
        let t0 = std::time::Instant::now();
        let res = loop {
            if let Some(r) = job.poll() {
                break r;
            }
            assert!(t0.elapsed().as_secs() < 60, "render took too long");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let ExportDone { seconds: secs, peak, gain_db, bytes: size, .. } = res.unwrap();
        assert_eq!(job.percent(), 100);
        assert!(secs > 1.0 && peak > 0.01, "{secs} s, peak {peak}");
        assert!((peak - NORMALIZE_PEAK).abs() < 1e-3, "normalised to -1 dBFS: {peak}");
        assert!(gain_db.is_some_and(|g| g > 0.0), "{gain_db:?}");
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(size, bytes.len() as u64);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 2, "stereo");
        assert_eq!(u16::from_le_bytes([bytes[34], bytes[35]]), 16, "16-bit");
    }

    #[test]
    fn normalising_scales_the_peak_to_minus_one_db_and_leaves_silence_alone() {
        let mut buf: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.1).sin() * 0.25).collect();
        let db = normalize(&mut buf).unwrap();
        assert!((stats(&buf).0 - NORMALIZE_PEAK).abs() < 1e-6);
        assert!((db - (20.0 * (NORMALIZE_PEAK / 0.25f32).log10())).abs() < 0.05, "{db}");
        assert_eq!(db_text(9.44), "+9.4 dB");
        assert_eq!(db_text(-0.6), "-0.6 dB");
        let mut silent = vec![0f32; 100];
        assert_eq!(normalize(&mut silent), None);
        assert!(silent.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn a_render_with_a_send_adds_its_tail_and_one_without_keeps_its_length() {
        if sf2::find_soundfont().is_none() {
            return;
        }
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"sq\" chip=nes voice=pulse env=pluck\n## TRACK 0 \"Lead\" channel=0 program=80 instrument=0{k}\n001:01.00 C5 1 v110\n";
        let dry = render_song(&score::parse_score(&text.replace("{k}", "")).unwrap(), None, None).unwrap();
        let wet = render_song(&score::parse_score(&text.replace("{k}", " reverb=80")).unwrap(), None, None).unwrap();
        assert!(wet.len() > dry.len(), "the tail is added: {} vs {} samples", wet.len(), dry.len());
        assert!(wet.len() <= dry.len() + (TAIL_MAX_S * SAMPLE_RATE as f64) as usize * 2 + 2048);
        let last = &wet[wet.len() - 2048..];
        assert!(last.iter().all(|s| s.abs() < 1e-3), "it ends quiet");
    }

    #[test]
    fn master_50_halves_the_render_and_normalise_peaks_at_minus_one_db() {
        if sf2::find_soundfont().is_none() {
            return;
        }
        let text = "# SCORE v2\ntempo: 120 bpm\n{m}## INSTRUMENT 0 \"sq\" chip=nes voice=pulse\n## TRACK 0 \"Lead\" channel=0 program=80 instrument=0\n001:01.00 C5 1 v110\n";
        let full = render_song(&score::parse_score(&text.replace("{m}", "")).unwrap(), Some(1.0), None).unwrap();
        let mut half = render_song(&score::parse_score(&text.replace("{m}", "master: 50\n")).unwrap(), Some(1.0), None).unwrap();
        assert!((stats(&half).0 / stats(&full).0 - 0.5).abs() < 1e-4);
        normalize(&mut half);
        assert!((stats(&half).0 - NORMALIZE_PEAK).abs() < 1e-6);
    }
}

