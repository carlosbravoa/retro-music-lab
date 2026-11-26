//! Audio files from a render: WAV (16 or 24-bit), FLAC (16 or 24-bit),
//! MP3 (LAME, VBR) and Ogg Vorbis (aoTuV), with the song's tags.
//!
//! The format follows the file's extension ([`AudioFormat::for_path`]). FLAC
//! and WAV are pure Rust and in every build; the MP3 and Vorbis encoders are
//! C libraries their crates build with `cc`, so they are left out of the
//! Android build (its CI check has no C cross compiler) and the formats this
//! build has are [`AudioFormat::available`].

use anyhow::{bail, Context, Result};
use std::path::Path;

/// One of the formats an audio export can write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AudioFormat {
    #[default]
    Wav,
    Flac,
    Mp3,
    Ogg,
}

impl AudioFormat {
    /// Every format, in the order the save dialog lists them.
    pub const ALL: [AudioFormat; 4] = [AudioFormat::Flac, AudioFormat::Mp3, AudioFormat::Ogg, AudioFormat::Wav];

    /// The file extension (no dot).
    pub fn ext(self) -> &'static str {
        match self {
            AudioFormat::Wav => "wav",
            AudioFormat::Flac => "flac",
            AudioFormat::Mp3 => "mp3",
            AudioFormat::Ogg => "ogg",
        }
    }

    /// The name the dialogs and the status line use.
    pub fn name(self) -> &'static str {
        match self {
            AudioFormat::Wav => "WAV",
            AudioFormat::Flac => "FLAC",
            AudioFormat::Mp3 => "MP3",
            AudioFormat::Ogg => "OGG Vorbis",
        }
    }

    /// A format from an extension or a name (`wav`, `.flac`, `MP3`, `oga`...).
    pub fn from_ext(ext: &str) -> Option<AudioFormat> {
        match ext.trim().trim_start_matches('.').to_ascii_lowercase().as_str() {
            "wav" | "wave" => Some(AudioFormat::Wav),
            "flac" => Some(AudioFormat::Flac),
            "mp3" => Some(AudioFormat::Mp3),
            "ogg" | "oga" | "vorbis" => Some(AudioFormat::Ogg),
            _ => None,
        }
    }

    /// This build has an encoder for the format.
    pub fn available(self) -> bool {
        match self {
            AudioFormat::Wav | AudioFormat::Flac => true,
            AudioFormat::Mp3 | AudioFormat::Ogg => cfg!(not(target_os = "android")),
        }
    }

    /// The formats this build can write, in dialog order.
    pub fn available_list() -> Vec<AudioFormat> {
        AudioFormat::ALL.into_iter().filter(|f| f.available()).collect()
    }

    /// The extensions this build can write, as `.flac, .mp3, .ogg, .wav`.
    pub fn known_text() -> String {
        AudioFormat::available_list().iter().map(|f| format!(".{}", f.ext())).collect::<Vec<_>>().join(", ")
    }

    /// A format by name or extension, as the command line and MCP give it:
    /// an error lists the known ones, or says the format is not in this build.
    pub fn parse(s: &str) -> Result<AudioFormat, String> {
        match AudioFormat::from_ext(s) {
            Some(f) if f.available() => Ok(f),
            Some(f) => Err(format!("{} export is not in this build (it writes {})", f.name(), AudioFormat::known_text())),
            None => Err(format!("unknown audio format '{s}': use {}", AudioFormat::known_text())),
        }
    }

    /// The format a file name asks for by its extension.
    pub fn for_path(p: &Path) -> Result<AudioFormat, String> {
        match p.extension().and_then(|e| e.to_str()) {
            Some(e) => AudioFormat::parse(e).map_err(|err| if AudioFormat::from_ext(e).is_none() { format!("unknown audio format '.{e}': use {}", AudioFormat::known_text()) } else { err }),
            None => Err(format!("{} has no extension: use {}", p.display(), AudioFormat::known_text())),
        }
    }

    /// The format is lossy (MP3, Vorbis): the Quality choice applies.
    pub fn lossy(self) -> bool {
        matches!(self, AudioFormat::Mp3 | AudioFormat::Ogg)
    }

    /// The format has a bit depth to choose (WAV, FLAC).
    pub fn has_bits(self) -> bool {
        matches!(self, AudioFormat::Wav | AudioFormat::Flac)
    }
}

/// The lossy encoders' setting, three steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Quality {
    /// MP3 V5 (about 130 kbit/s), Vorbis q3 (about 112 kbit/s).
    Low,
    /// MP3 V2 (about 190 kbit/s), Vorbis q5 (about 160 kbit/s).
    #[default]
    Standard,
    /// MP3 V0 (about 245 kbit/s), Vorbis q8 (about 256 kbit/s).
    Best,
}

impl Quality {
    pub const ALL: [Quality; 3] = [Quality::Low, Quality::Standard, Quality::Best];

    /// The settings file's and the command line's word.
    pub fn key(self) -> &'static str {
        match self {
            Quality::Low => "low",
            Quality::Standard => "standard",
            Quality::Best => "best",
        }
    }

    /// The menu's word.
    pub fn label(self) -> &'static str {
        match self {
            Quality::Low => "Smaller",
            Quality::Standard => "Standard",
            Quality::Best => "Best",
        }
    }

    pub fn parse(s: &str) -> Option<Quality> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" | "smaller" | "small" => Some(Quality::Low),
            "standard" | "default" | "normal" => Some(Quality::Standard),
            "best" | "high" => Some(Quality::Best),
            _ => None,
        }
    }

    /// LAME's VBR level (`-V n`).
    pub fn lame_v(self) -> u8 {
        match self {
            Quality::Low => 5,
            Quality::Standard => 2,
            Quality::Best => 0,
        }
    }

    /// Vorbis quality (`-q n`).
    pub fn vorbis_q(self) -> f32 {
        match self {
            Quality::Low => 3.0,
            Quality::Standard => 5.0,
            Quality::Best => 8.0,
        }
    }

    /// What the menu says the step gives.
    pub fn hint(self) -> &'static str {
        match self {
            Quality::Low => "MP3 about 130 kbit/s (LAME V5), OGG about 112 kbit/s (q3)",
            Quality::Standard => "MP3 about 190 kbit/s (LAME V2), OGG about 160 kbit/s (q5)",
            Quality::Best => "MP3 about 245 kbit/s (LAME V0), OGG about 256 kbit/s (q8)",
        }
    }
}

/// How to write a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EncodeOptions {
    pub format: AudioFormat,
    /// 16 or 24 (WAV and FLAC).
    pub bits: u16,
    pub quality: Quality,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        EncodeOptions { format: AudioFormat::Wav, bits: 16, quality: Quality::Standard }
    }
}

/// The name every file says it was made with.
pub const ENCODER: &str = "Retro Music Lab";

/// The tags written into a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// The year of the export (`2026`).
    pub year: String,
}

impl Tags {
    /// The song's title, `artist:` and `album:`, and this year.
    pub fn from_song(song: &score::Song) -> Tags {
        Tags { title: song.title.trim().to_string(), artist: score::artist(song).to_string(), album: score::album(song).to_string(), year: current_year().to_string() }
    }

    /// No title, artist or album: a WAV gets no tag chunk then (so a
    /// render of an untitled song is the file it always was).
    pub fn is_empty(&self) -> bool {
        self.title.is_empty() && self.artist.is_empty() && self.album.is_empty()
    }

    /// The pairs Vorbis comments (FLAC and OGG) carry.
    fn vorbis_comments(&self) -> Vec<(&'static str, &str)> {
        let mut v = Vec::new();
        for (k, s) in [("TITLE", &self.title), ("ARTIST", &self.artist), ("ALBUM", &self.album), ("DATE", &self.year)] {
            if !s.is_empty() {
                v.push((k, s.as_str()));
            }
        }
        v.push(("ENCODER", ENCODER));
        v
    }
}

/// This year by the system clock (UTC), for the tags.
pub fn current_year() -> i64 {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    year_of_day(secs.div_euclid(86_400))
}

/// The civil year of a day counted from 1970-01-01 (Howard Hinnant's days_from_civil, inverted).
fn year_of_day(days: i64) -> i64 {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    yoe + era * 400 + i64::from(month <= 2)
}

/// A float sample as a 16-bit one (the conversion WAV exports always used).
#[inline]
pub fn to_i16(s: f32) -> i16 {
    (s.clamp(-1.0, 1.0) * 32767.0) as i16
}

/// A float sample as a 24-bit one.
#[inline]
pub fn to_i24(s: f32) -> i32 {
    (s.clamp(-1.0, 1.0) * 8_388_607.0) as i32
}

/// Encode interleaved stereo `buf` at `sample_rate` and write it to `path`.
/// `progress` gets 0..=1000 as the encoder goes. Returns the file's size.
pub fn write_file(path: &Path, buf: &[f32], sample_rate: u32, opts: &EncodeOptions, tags: &Tags, progress: &dyn Fn(u32)) -> Result<u64> {
    let bytes = encode(buf, sample_rate, opts, tags, progress)?;
    std::fs::write(path, &bytes).with_context(|| format!("write {}", path.display()))?;
    Ok(bytes.len() as u64)
}

/// Encode interleaved stereo `buf` into the bytes of a file.
pub fn encode(buf: &[f32], sample_rate: u32, opts: &EncodeOptions, tags: &Tags, progress: &dyn Fn(u32)) -> Result<Vec<u8>> {
    if !opts.format.available() {
        bail!("{} export is not in this build (it writes {})", opts.format.name(), AudioFormat::known_text());
    }
    if opts.format.has_bits() && opts.bits != 16 && opts.bits != 24 {
        bail!("bit depth {} is not 16 or 24", opts.bits);
    }
    let out = match opts.format {
        AudioFormat::Wav => Ok(wav_bytes(buf, sample_rate, opts.bits, tags)),
        AudioFormat::Flac => flac_bytes(buf, sample_rate, opts.bits, tags),
        #[cfg(not(target_os = "android"))]
        AudioFormat::Mp3 => mp3_bytes(buf, sample_rate, opts.quality, tags, progress),
        #[cfg(not(target_os = "android"))]
        AudioFormat::Ogg => ogg_bytes(buf, sample_rate, opts.quality, tags, progress),
        #[cfg(target_os = "android")]
        AudioFormat::Mp3 | AudioFormat::Ogg => unreachable!("checked above"),
    };
    progress(1000);
    out
}

/// A WAV file: PCM, stereo, 16 or 24-bit. With a title, artist or album the
/// tags follow the samples as a LIST/INFO chunk (after the data, so a reader
/// that stops at the data chunk still finds it where it always was).
pub fn wav_bytes(buf: &[f32], sample_rate: u32, bits: u16, tags: &Tags) -> Vec<u8> {
    let bytes_per = (bits / 8) as u32;
    let data_len = buf.len() as u32 * bytes_per;
    let list = if tags.is_empty() { Vec::new() } else { wav_info_chunk(tags) };
    let mut b: Vec<u8> = Vec::with_capacity(44 + data_len as usize + list.len());
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len + list.len() as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&sample_rate.to_le_bytes());
    b.extend_from_slice(&(sample_rate * 2 * bytes_per).to_le_bytes());
    b.extend_from_slice(&((2 * bytes_per) as u16).to_le_bytes());
    b.extend_from_slice(&bits.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    if bits == 24 {
        for s in buf {
            b.extend_from_slice(&to_i24(*s).to_le_bytes()[..3]);
        }
    } else {
        for s in buf {
            b.extend_from_slice(&to_i16(*s).to_le_bytes());
        }
    }
    b.extend_from_slice(&list);
    b
}

/// `LIST` / `INFO` with INAM (title), IART (artist), IPRD (album), ICRD
/// (year) and ISFT (the encoder), UTF-8, each zero-terminated and padded to
/// an even length.
fn wav_info_chunk(tags: &Tags) -> Vec<u8> {
    let mut body = b"INFO".to_vec();
    for (id, v) in [(b"INAM", tags.title.as_str()), (b"IART", tags.artist.as_str()), (b"IPRD", tags.album.as_str()), (b"ICRD", tags.year.as_str()), (b"ISFT", ENCODER)] {
        if v.is_empty() {
            continue;
        }
        let mut s = v.as_bytes().to_vec();
        s.push(0);
        body.extend_from_slice(id);
        body.extend_from_slice(&(s.len() as u32).to_le_bytes());
        body.extend_from_slice(&s);
        if s.len() % 2 == 1 {
            body.push(0);
        }
    }
    let mut c = b"LIST".to_vec();
    c.extend_from_slice(&(body.len() as u32).to_le_bytes());
    c.extend_from_slice(&body);
    c
}

/// A Vorbis comment block's body (FLAC's VORBIS_COMMENT metadata).
fn vorbis_comment_block(tags: &Tags) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&(ENCODER.len() as u32).to_le_bytes());
    b.extend_from_slice(ENCODER.as_bytes());
    let c = tags.vorbis_comments();
    b.extend_from_slice(&(c.len() as u32).to_le_bytes());
    for (k, v) in c {
        let s = format!("{k}={v}");
        b.extend_from_slice(&(s.len() as u32).to_le_bytes());
        b.extend_from_slice(s.as_bytes());
    }
    b
}

fn flac_bytes(buf: &[f32], sample_rate: u32, bits: u16, tags: &Tags) -> Result<Vec<u8>> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;
    let ints: Vec<i32> = if bits == 24 { buf.iter().map(|s| to_i24(*s)).collect() } else { buf.iter().map(|s| to_i16(*s) as i32).collect() };
    let cfg = flacenc::config::Encoder::default().into_verified().map_err(|(_, e)| anyhow::anyhow!("FLAC settings: {e:?}"))?;
    let src = flacenc::source::MemSource::from_samples(&ints, 2, bits as usize, sample_rate as usize);
    let mut stream = flacenc::encode_with_fixed_block_size(&cfg, src, cfg.block_size).map_err(|e| anyhow::anyhow!("FLAC encoder: {e:?}"))?;
    let comment = flacenc::component::MetadataBlockData::new_unknown(4, &vorbis_comment_block(tags)).map_err(|e| anyhow::anyhow!("FLAC tags: {e:?}"))?;
    stream.add_metadata_block(comment);
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).map_err(|e| anyhow::anyhow!("FLAC writer: {e:?}"))?;
    Ok(sink.as_slice().to_vec())
}

/// An ID3v2.3 tag (UTF-16 text frames: TIT2, TPE1, TALB, TYER, TSSE), the
/// version every player reads.
#[cfg_attr(target_os = "android", allow(dead_code))]
pub fn id3v2_tag(tags: &Tags) -> Vec<u8> {
    let mut frames = Vec::new();
    for (id, v) in [(b"TIT2", tags.title.as_str()), (b"TPE1", tags.artist.as_str()), (b"TALB", tags.album.as_str()), (b"TYER", tags.year.as_str()), (b"TSSE", ENCODER)] {
        if v.is_empty() {
            continue;
        }
        let mut body = vec![1u8, 0xFF, 0xFE]; // UTF-16 with a little-endian BOM
        for u in v.encode_utf16() {
            body.extend_from_slice(&u.to_le_bytes());
        }
        frames.extend_from_slice(id);
        frames.extend_from_slice(&(body.len() as u32).to_be_bytes());
        frames.extend_from_slice(&[0, 0]);
        frames.extend_from_slice(&body);
    }
    let n = frames.len() as u32;
    let mut t = b"ID3".to_vec();
    t.extend_from_slice(&[3, 0, 0]);
    // the size is syncsafe: 7 bits per byte
    t.extend_from_slice(&[((n >> 21) & 0x7F) as u8, ((n >> 14) & 0x7F) as u8, ((n >> 7) & 0x7F) as u8, (n & 0x7F) as u8]);
    t.extend_from_slice(&frames);
    t
}

#[cfg(not(target_os = "android"))]
fn mp3_bytes(buf: &[f32], sample_rate: u32, quality: Quality, tags: &Tags, progress: &dyn Fn(u32)) -> Result<Vec<u8>> {
    use mp3lame_encoder::{Builder, FlushGap, InterleavedPcm, Quality as LameQ, VbrMode};
    let lame_err = |what: &str, e: &dyn std::fmt::Debug| anyhow::anyhow!("MP3 encoder ({what}): {e:?}");
    let q = |v: u8| match v {
        0 => LameQ::Best,
        1 => LameQ::SecondBest,
        2 => LameQ::NearBest,
        3 => LameQ::VeryNice,
        4 => LameQ::Nice,
        5 => LameQ::Good,
        6 => LameQ::Decent,
        7 => LameQ::Ok,
        8 => LameQ::SecondWorst,
        _ => LameQ::Worst,
    };
    let mut b = Builder::new().context("MP3 encoder: LAME did not start")?;
    b.set_num_channels(2).map_err(|e| lame_err("channels", &e))?;
    b.set_sample_rate(sample_rate).map_err(|e| lame_err("sample rate", &e))?;
    b.set_vbr_mode(VbrMode::Mtrh).map_err(|e| lame_err("VBR", &e))?;
    b.set_vbr_quality(q(quality.lame_v())).map_err(|e| lame_err("VBR quality", &e))?;
    b.set_quality(LameQ::NearBest).map_err(|e| lame_err("quality", &e))?;
    // the Info/LAME frame carries the length, the encoder delay and the
    // padding, so players trim the silence LAME adds and show the right time
    b.set_to_write_vbr_tag(true).map_err(|e| lame_err("VBR tag", &e))?;
    let mut enc = b.build().map_err(|e| lame_err("settings", &e))?;
    let pcm: Vec<i16> = buf.iter().map(|s| to_i16(*s)).collect();
    let mut out = Vec::with_capacity(buf.len() / 4);
    const BLOCK: usize = 1152 * 64 * 2;
    let n = pcm.len().div_ceil(BLOCK).max(1);
    for (i, chunk) in pcm.chunks(BLOCK).enumerate() {
        out.reserve(mp3lame_encoder::max_required_buffer_size(chunk.len() / 2));
        enc.encode_to_vec(InterleavedPcm(chunk), &mut out).map_err(|e| lame_err("encode", &e))?;
        progress((i * 1000 / n) as u32);
    }
    out.reserve(7200);
    enc.flush_to_vec::<FlushGap>(&mut out).map_err(|e| lame_err("flush", &e))?;
    // LAME left a placeholder frame at the start for the Info frame
    let mut tag = Vec::with_capacity(enc.lame_tag_size());
    if enc.lame_tag_encode_to_vec(&mut tag).is_some() && tag.len() <= out.len() {
        out[..tag.len()].copy_from_slice(&tag);
    }
    let mut file = id3v2_tag(tags);
    file.extend_from_slice(&out);
    Ok(file)
}

#[cfg(not(target_os = "android"))]
fn ogg_bytes(buf: &[f32], sample_rate: u32, quality: Quality, tags: &Tags, progress: &dyn Fn(u32)) -> Result<Vec<u8>> {
    use std::num::{NonZeroU32, NonZeroU8};
    use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};
    let mut out = Vec::with_capacity(buf.len() / 4);
    {
        let rate = NonZeroU32::new(sample_rate).context("sample rate 0")?;
        // a fixed stream serial: the same song encodes to the same file
        let mut b = VorbisEncoderBuilder::new_with_serial(rate, NonZeroU8::new(2).expect("2"), &mut out, 0x524D_4C31);
        b.bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr { target_quality: quality.vorbis_q() / 10.0 });
        b.comment_tags(tags.vorbis_comments()).map_err(|e| anyhow::anyhow!("OGG tags: {e}"))?;
        let mut enc = b.build().map_err(|e| anyhow::anyhow!("OGG encoder: {e}"))?;
        const FRAMES: usize = 4096;
        let (mut l, mut r) = (vec![0f32; FRAMES], vec![0f32; FRAMES]);
        let n = (buf.len() / 2).div_ceil(FRAMES).max(1);
        for (i, chunk) in buf.chunks(FRAMES * 2).enumerate() {
            let f = chunk.len() / 2;
            for (j, fr) in chunk.chunks_exact(2).enumerate() {
                l[j] = fr[0].clamp(-1.0, 1.0);
                r[j] = fr[1].clamp(-1.0, 1.0);
            }
            enc.encode_audio_block([&l[..f], &r[..f]]).map_err(|e| anyhow::anyhow!("OGG encoder: {e}"))?;
            if i % 16 == 0 {
                progress((i * 1000 / n) as u32);
            }
        }
        enc.finish().map_err(|e| anyhow::anyhow!("OGG encoder: {e}"))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn years_from_days() {
        assert_eq!(year_of_day(0), 1970);
        assert_eq!(year_of_day(364), 1970);
        assert_eq!(year_of_day(365), 1971);
        // 2026-11-26 is day 20_783; 2024-02-29 is day 19_782
        assert_eq!(year_of_day(20_783), 2026);
        assert_eq!(year_of_day(19_782), 2024);
        assert_eq!(year_of_day(19_722), 2023); // 2023-12-31
        assert!(current_year() >= 2026);
    }

    #[test]
    fn formats_by_extension_and_their_errors() {
        assert_eq!(AudioFormat::for_path(Path::new("a/b.FLAC")), Ok(AudioFormat::Flac));
        assert_eq!(AudioFormat::for_path(Path::new("x.wav")), Ok(AudioFormat::Wav));
        let e = AudioFormat::for_path(Path::new("x.aiff")).unwrap_err();
        assert!(e.contains("unknown audio format '.aiff'") && e.contains(".wav") && e.contains(".flac"), "{e}");
        assert!(AudioFormat::for_path(Path::new("song")).unwrap_err().contains("no extension"));
        assert_eq!(Quality::parse("smaller"), Some(Quality::Low));
        assert_eq!(Quality::parse("best"), Some(Quality::Best));
        assert_eq!(Quality::parse("x"), None);
        #[cfg(not(target_os = "android"))]
        assert_eq!(AudioFormat::available_list(), AudioFormat::ALL.to_vec());
    }

    #[test]
    fn a_wav_without_tags_is_the_plain_file_and_one_with_tags_ends_with_list_info() {
        let buf: Vec<f32> = (0..200).map(|i| ((i as f32) * 0.05).sin() * 0.5).collect();
        let plain = wav_bytes(&buf, 48000, 16, &Tags::default());
        assert_eq!(plain.len(), 44 + 400);
        assert_eq!(&plain[36..40], b"data");
        let tags = Tags { title: "Tune".into(), artist: "Ñu".into(), album: String::new(), year: "2026".into() };
        let tagged = wav_bytes(&buf, 48000, 16, &tags);
        assert_eq!(&tagged[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(tagged[4..8].try_into().unwrap()) as usize, tagged.len() - 8, "RIFF size covers the tags");
        assert_eq!(&tagged[44..444], &plain[44..444], "the samples are the same");
        assert_eq!(&tagged[444..448], b"LIST");
        let rest = &tagged[452..];
        assert_eq!(&rest[..4], b"INFO");
        let text = String::from_utf8_lossy(rest);
        assert!(text.contains("INAM") && text.contains("Tune") && text.contains("IART") && text.contains("Ñu") && text.contains("ISFT") && text.contains(ENCODER) && !text.contains("IPRD"), "{text}");
        let b24 = wav_bytes(&buf, 48000, 24, &Tags::default());
        assert_eq!(u16::from_le_bytes([b24[34], b24[35]]), 24);
        assert_eq!(u16::from_le_bytes([b24[32], b24[33]]), 6, "block align");
        assert_eq!(b24.len(), 44 + 600);
    }

    #[test]
    fn id3_sizes_are_syncsafe() {
        let t = id3v2_tag(&Tags { title: "x".repeat(200), ..Default::default() });
        let n = ((t[6] as usize) << 21) | ((t[7] as usize) << 14) | ((t[8] as usize) << 7) | t[9] as usize;
        assert_eq!(n, t.len() - 10);
        assert!(t[6..10].iter().all(|b| *b < 0x80));
    }
}
