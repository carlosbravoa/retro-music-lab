//! Audio export: every format decoded back with a decoder of its own
//! (claxon, lewton, nanomp3) and compared with the render, the tags read
//! back, 24-bit files, and stems that add up to the mix.

use crate::encode::*;
use crate::render::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU32;

fn has_sf() -> bool {
    sf2::find_soundfont().is_some()
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("retromusiclab-export-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

/// Two bars: a SoundFont pad with reverb and chorus, a chip lead, a GM bass.
const TWO_BARS: &str = "# SCORE v2\ntitle: Two bars\nartist: Carla Chip\nalbum: Tests (Ñ)\ntempo: 120 bpm\n\
## INSTRUMENT 0 \"sq\" chip=nes voice=pulse duty=25 env=lead\n\
## TRACK 0 \"Pad\" channel=0 program=89 reverb=40 chorus=30\n001:01.00 C4 4 v80\n002:01.00 A3 4 v80\n\
## TRACK 1 \"Lead/1\" channel=1 program=80 instrument=0 pan=-30\n001:01.00 E5 1 v100\n001:03.00 G5 1 v100\n002:01.00 A5 2 v100\n\
## TRACK 2 \"Bass\" channel=2 program=33 chorus=20\n001:01.00 C2 2 v100\n002:01.00 A1 2 v100\n";

fn two_bars() -> score::Song {
    score::parse_score(TWO_BARS).unwrap()
}

fn rms(v: &[f32]) -> f32 {
    (v.iter().map(|s| s * s).sum::<f32>() / v.len().max(1) as f32).sqrt()
}

fn db(a: f32, b: f32) -> f32 {
    20.0 * (a / b).log10()
}

fn opts(format: AudioFormat, bits: u16) -> EncodeOptions {
    EncodeOptions { format, bits, quality: Quality::Standard }
}

fn flac_read(p: &Path) -> (u32, Vec<i32>, Vec<(String, String)>) {
    let mut r = claxon::FlacReader::open(p).unwrap();
    let info = r.streaminfo();
    assert_eq!((info.channels, info.sample_rate), (2, SAMPLE_RATE));
    let tags = r.tags().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let s = r.samples().map(|x| x.unwrap()).collect();
    (info.bits_per_sample, s, tags)
}

fn wav_chunks(b: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    assert_eq!(&b[..4], b"RIFF");
    assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize, b.len() - 8);
    let mut i = 12;
    let mut v = Vec::new();
    while i + 8 <= b.len() {
        let id: [u8; 4] = b[i..i + 4].try_into().unwrap();
        let n = u32::from_le_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        v.push((id, b[i + 8..i + 8 + n].to_vec()));
        i += 8 + n + (n & 1);
    }
    v
}

/// The text frames of an ID3v2.3 tag (UTF-16 with a BOM).
fn id3_frames(b: &[u8]) -> Vec<(String, String)> {
    assert_eq!(&b[..3], b"ID3");
    let size = ((b[6] as usize) << 21) | ((b[7] as usize) << 14) | ((b[8] as usize) << 7) | b[9] as usize;
    let mut i = 10;
    let mut out = Vec::new();
    while i + 10 <= 10 + size {
        let id = String::from_utf8_lossy(&b[i..i + 4]).into_owned();
        let n = u32::from_be_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        let body = &b[i + 10..i + 10 + n];
        assert_eq!(&body[..3], &[1, 0xFF, 0xFE]);
        let u: Vec<u16> = body[3..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        out.push((id, String::from_utf16(&u).unwrap()));
        i += 10 + n;
    }
    out
}

fn has(tags: &[(String, String)], k: &str, v: &str) -> bool {
    tags.iter().any(|(a, b)| a.eq_ignore_ascii_case(k) && b == v)
}

#[test]
fn each_format_decodes_back_to_the_render_and_carries_the_tags() {
    if !has_sf() {
        return;
    }
    let song = two_bars();
    let buf = render_song(&song, None, None).unwrap();
    let frames = buf.len() / 2;
    let tags = Tags::from_song(&song);
    let year = current_year().to_string();
    assert_eq!((tags.title.as_str(), tags.artist.as_str(), tags.album.as_str()), ("Two bars", "Carla Chip", "Tests (Ñ)"));
    let want_rms = rms(&buf);
    let ints: Vec<i32> = buf.iter().map(|s| to_i16(*s) as i32).collect();

    // WAV: the samples, then LIST/INFO
    let p = tmp("two.wav");
    write_file(&p, &buf, SAMPLE_RATE, &opts(AudioFormat::Wav, 16), &tags, &|_| {}).unwrap();
    let chunks = wav_chunks(&std::fs::read(&p).unwrap());
    let ids: Vec<&[u8; 4]> = chunks.iter().map(|(i, _)| i).collect();
    assert_eq!(ids, [b"fmt ", b"data", b"LIST"], "the tags follow the samples");
    let data: Vec<i32> = chunks[1].1.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as i32).collect();
    assert_eq!(data, ints);
    let list = &chunks[2].1;
    assert_eq!(&list[..4], b"INFO");
    let mut info = Vec::new();
    let mut i = 4;
    while i + 8 <= list.len() {
        let n = u32::from_le_bytes(list[i + 4..i + 8].try_into().unwrap()) as usize;
        let text = String::from_utf8(list[i + 8..i + 8 + n].to_vec()).unwrap();
        info.push((String::from_utf8_lossy(&list[i..i + 4]).into_owned(), text.trim_end_matches('\0').to_string()));
        i += 8 + n + (n & 1);
    }
    for (k, v) in [("INAM", "Two bars"), ("IART", "Carla Chip"), ("IPRD", "Tests (Ñ)"), ("ICRD", year.as_str()), ("ISFT", ENCODER)] {
        assert!(has(&info, k, v), "{k}={v} in {info:?}");
    }

    // FLAC: exactly the WAV's samples
    let p = tmp("two.flac");
    write_file(&p, &buf, SAMPLE_RATE, &opts(AudioFormat::Flac, 16), &tags, &|_| {}).unwrap();
    let (bits, samples, ftags) = flac_read(&p);
    assert_eq!(bits, 16);
    assert_eq!(samples, ints, "FLAC is lossless");
    for (k, v) in [("TITLE", "Two bars"), ("ARTIST", "Carla Chip"), ("ALBUM", "Tests (Ñ)"), ("DATE", year.as_str()), ("ENCODER", ENCODER)] {
        assert!(has(&ftags, k, v), "{k}={v} in {ftags:?}");
    }

    #[cfg(not(target_os = "android"))]
    {
        // MP3: as long as the render (LAME's delay and padding trimmed by
        // the Info frame) and as loud within 1 dB
        let p = tmp("two.mp3");
        write_file(&p, &buf, SAMPLE_RATE, &opts(AudioFormat::Mp3, 16), &tags, &|_| {}).unwrap();
        let bytes = std::fs::read(&p).unwrap();
        let id3 = id3_frames(&bytes);
        for (k, v) in [("TIT2", "Two bars"), ("TPE1", "Carla Chip"), ("TALB", "Tests (Ñ)"), ("TYER", year.as_str()), ("TSSE", ENCODER)] {
            assert!(has(&id3, k, v), "{k}={v} in {id3:?}");
        }
        let dec = nanomp3::decode_all::<f32>(&bytes);
        assert_eq!(dec.sample_rate, SAMPLE_RATE);
        let got = dec.samples.len() / 2;
        assert!(got.abs_diff(frames) <= 1152, "MP3 length {got} vs {frames} frames");
        let r = rms(&dec.samples);
        assert!(db(r, want_rms).abs() < 1.0, "MP3 rms {r} vs {want_rms}");
        let kbps = bytes.len() as f64 * 8.0 / (frames as f64 / SAMPLE_RATE as f64) / 1000.0;
        assert!((60.0..400.0).contains(&kbps), "{kbps} kbit/s");

        // OGG Vorbis
        let p = tmp("two.ogg");
        write_file(&p, &buf, SAMPLE_RATE, &opts(AudioFormat::Ogg, 16), &tags, &|_| {}).unwrap();
        let mut r = lewton::inside_ogg::OggStreamReader::new(std::fs::File::open(&p).unwrap()).unwrap();
        assert_eq!((r.ident_hdr.audio_channels, r.ident_hdr.audio_sample_rate), (2, SAMPLE_RATE));
        let c = r.comment_hdr.comment_list.clone();
        for (k, v) in [("TITLE", "Two bars"), ("ARTIST", "Carla Chip"), ("ALBUM", "Tests (Ñ)"), ("DATE", year.as_str()), ("ENCODER", ENCODER)] {
            assert!(has(&c, k, v), "{k}={v} in {c:?}");
        }
        let mut pcm: Vec<f32> = Vec::new();
        while let Some(p) = r.read_dec_packet_itl().unwrap() {
            pcm.extend(p.iter().map(|s| *s as f32 / 32768.0));
        }
        let got = pcm.len() / 2;
        assert!(got.abs_diff(frames) <= 2048, "OGG length {got} vs {frames} frames");
        let rr = rms(&pcm);
        assert!(db(rr, want_rms).abs() < 1.0, "OGG rms {rr} vs {want_rms}");
    }
}

#[test]
fn the_quality_steps_order_the_lossy_files_by_size() {
    if !has_sf() || !AudioFormat::Mp3.available() {
        return;
    }
    let buf = render_song(&two_bars(), None, None).unwrap();
    for f in [AudioFormat::Mp3, AudioFormat::Ogg] {
        let sizes: Vec<usize> = Quality::ALL.iter().map(|q| encode(&buf, SAMPLE_RATE, &EncodeOptions { format: f, bits: 16, quality: *q }, &Tags::default(), &|_| {}).unwrap().len()).collect();
        assert!(sizes[0] < sizes[1] && sizes[1] < sizes[2], "{f:?}: {sizes:?}");
    }
}

#[test]
fn twenty_four_bit_wav_and_flac_keep_the_low_byte_of_a_quiet_fade() {
    // a quiet sine fading out: 16-bit would round it to few steps
    let n = 48000;
    let buf: Vec<f32> = (0..n).flat_map(|i| {
        let s = (i as f32 * 0.0577).sin() * 0.002 * (1.0 - i as f32 / n as f32);
        [s, -s]
    }).collect();
    let expect: Vec<i32> = buf.iter().map(|s| to_i24(*s)).collect();
    let low_bytes_set = |v: &[i32]| v.iter().filter(|x| (**x & 0xFF) != 0).count();
    let wav = wav_bytes(&buf, SAMPLE_RATE, 24, &Tags::default());
    let chunks = wav_chunks(&wav);
    assert_eq!(u16::from_le_bytes([chunks[0].1[14], chunks[0].1[15]]), 24);
    let data: Vec<i32> = chunks[1].1.chunks_exact(3).map(|c| i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8).collect();
    assert_eq!(data, expect);
    assert!(low_bytes_set(&data) > data.len() / 2, "the low byte carries the fade");
    let p = tmp("fade24.flac");
    write_file(&p, &buf, SAMPLE_RATE, &opts(AudioFormat::Flac, 24), &Tags::default(), &|_| {}).unwrap();
    let (bits, samples, tags) = flac_read(&p);
    assert_eq!(bits, 24);
    assert_eq!(samples, expect, "24-bit FLAC is lossless");
    assert!(has(&tags, "ENCODER", ENCODER));
    // the same fade at 16 bits: the low byte is the whole sample
    let p16 = tmp("fade16.flac");
    write_file(&p16, &buf, SAMPLE_RATE, &opts(AudioFormat::Flac, 16), &Tags::default(), &|_| {}).unwrap();
    assert_eq!(flac_read(&p16).0, 16);
}

#[test]
fn stems_are_as_long_as_the_mix_and_add_up_to_it() {
    if !has_sf() {
        return;
    }
    let mut song = two_bars();
    // a fourth track, muted: skipped
    song.tracks.push(score::parse_score("# SCORE v2\n## TRACK 3 \"Drums\" channel=9 program=0 mute=1\n001:01.00 Kick 1 v100\n").unwrap().tracks.remove(0));
    let dir = tmp("stems");
    let _ = std::fs::remove_dir_all(&dir);
    let set = ExportSettings { enc: opts(AudioFormat::Wav, 16), normalize: false };
    let (d, t) = (AtomicU32::new(0), AtomicU32::new(1000));
    let done = export_stems(&song, &dir, None, &set, &d, &t).unwrap();
    assert_eq!(done.skipped, ["Drums"]);
    let names: Vec<String> = done.files.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["01 Pad.wav", "02 Lead_1.wav", "03 Bass.wav"]);
    assert!(done.summary(&ExportTarget::Stems(dir.clone())).contains("muted track Drums skipped"));
    let stems: Vec<Vec<i32>> = done.files.iter().map(|p| {
        let c = wav_chunks(&std::fs::read(p).unwrap());
        c[1].1.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]]) as i32).collect()
    }).collect();
    assert!(stems.iter().all(|s| s.len() == stems[0].len()), "equal lengths");
    assert!(stems.iter().all(|s| s.iter().any(|x| *x != 0)), "each stem sounds");
    // the full mix, unnormalised and without the limiter
    let sf = load_sf().unwrap();
    let mix = render_unlimited(&song, &sf);
    assert_eq!(mix.len(), stems[0].len(), "the stems are as long as the mix, tail included");
    let worst = (0..mix.len()).map(|i| (stems.iter().map(|s| s[i]).sum::<i32>() - to_i16(mix[i]) as i32).abs()).max().unwrap();
    assert!(worst <= stems.len() as i32, "the stems add up to the mix within rounding: {worst} LSB");
    assert!(progress_permille(&d, &t) >= 999, "the progress reaches the end");

    // normalised: one gain for all, the mix's
    let set = ExportSettings { enc: opts(AudioFormat::Flac, 16), normalize: true };
    let dir2 = tmp("stems-norm");
    let n = export_stems(&song, &dir2, None, &set, &AtomicU32::new(0), &AtomicU32::new(1000)).unwrap();
    let g = n.gain_db.unwrap();
    let peak = mix.iter().fold(0f32, |m, s| m.max(s.abs()));
    assert!((g - 20.0 * (NORMALIZE_PEAK / peak).log10()).abs() < 1e-3, "{g}");
    assert!((n.peak - NORMALIZE_PEAK).abs() < 1e-4);
    let sum: Vec<i32> = {
        let all: Vec<Vec<i32>> = n.files.iter().map(|p| flac_read(p).1).collect();
        (0..all[0].len()).map(|i| all.iter().map(|s| s[i]).sum()).collect()
    };
    let top = sum.iter().map(|x| x.abs()).max().unwrap() as f32 / 32767.0;
    assert!((top - NORMALIZE_PEAK).abs() < 0.002, "the stems sum to a -1 dBFS mix: {top}");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[test]
fn stems_of_a_song_whose_tracks_are_all_muted_fail_and_names_are_safe() {
    let mut song = two_bars();
    for t in &mut song.tracks {
        t.attrs.push(("mute".into(), "1".into()));
    }
    let e = export_stems(&song, &tmp("none"), None, &ExportSettings { enc: EncodeOptions::default(), normalize: false }, &AtomicU32::new(0), &AtomicU32::new(1)).unwrap_err();
    assert!(e.to_string().contains("muted"), "{e}");
    assert_eq!(stem_name(0, "Lead: a/b?", "flac"), "01 Lead_ a_b_.flac");
    assert_eq!(stem_name(11, "  ", "wav"), "12 Track 12.wav");
    assert_eq!(stem_name(2, "..", "mp3"), "03 Track 3.mp3");
}

fn app_with(song: score::Song) -> crate::App {
    // the export choices are saved: into a scratch settings folder
    crate::state_tests::scratch_config();
    let (_eng, handle) = engine::create(48000, 256, None);
    let mut app = crate::App::new(handle, "none".into());
    app.load_song(song, None, String::new());
    app
}

#[test]
fn mcp_export_audio_writes_the_mix_and_the_stems() {
    if !has_sf() {
        return;
    }
    let mut app = app_with(two_bars());
    let p = tmp("mcp.flac");
    let dir = tmp("mcp-stems");
    let _ = std::fs::remove_dir_all(&dir);
    let v = app
        .handle_mcp(mcp::Request::ExportAudio { path: Some(p.display().to_string()), stems: Some(dir.display().to_string()), format: None, normalize: Some(false), bits: Some(24), quality: None })
        .unwrap();
    assert_eq!(v["format"], "FLAC");
    assert!(v["normalised_db"].is_null());
    assert_eq!(flac_read(&p).0, 24);
    let files = v["stems"]["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    assert!(files.iter().all(|f| f.as_str().unwrap().ends_with(".flac")), "the stems follow the path's format: {files:?}");
    assert_eq!(v["stems"]["seconds"], v["seconds"]);
    let e = app.handle_mcp(mcp::Request::ExportAudio { path: Some(tmp("x.aiff").display().to_string()), stems: None, format: None, normalize: None, bits: None, quality: None }).unwrap_err();
    assert!(e.contains("unknown audio format") && e.contains(".flac"), "{e}");
    let e = app.handle_mcp(mcp::Request::ExportAudio { path: None, stems: None, format: None, normalize: None, bits: None, quality: None }).unwrap_err();
    assert!(e.contains("path") && e.contains("stems"), "{e}");
    let e = app.handle_mcp(mcp::Request::ExportAudio { path: Some(tmp("x.wav").display().to_string()), stems: None, format: None, normalize: None, bits: Some(8), quality: None }).unwrap_err();
    assert!(e.contains("16 or 24"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_export_menu_path_picks_the_format_and_remembers_it() {
    if !has_sf() {
        return;
    }
    let mut app = app_with(two_bars());
    app.settings.normalize_exports = true;
    let ctx = egui::Context::default();
    let wait = |app: &mut crate::App| {
        let t0 = std::time::Instant::now();
        while app.export_job.is_some() {
            app.poll_export(&ctx);
            assert!(t0.elapsed().as_secs() < 60);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    // an unknown extension: nothing starts, the status line lists the formats
    app.export_audio_to(tmp("song.aiff"));
    assert!(app.export_job.is_none());
    assert!(app.status_line.contains("unknown audio format") && app.status_line.contains(".wav"), "{}", app.status_line);
    // FLAC: remembered; the status line gives the length, peak, gain and size
    app.export_audio_to(tmp("song.flac"));
    wait(&mut app);
    assert_eq!(app.settings.audio_format, AudioFormat::Flac);
    assert!(app.status_line.starts_with("Exported ") && app.status_line.contains(" s, peak ") && app.status_line.contains("normalised") && app.status_line.contains("KB"), "{}", app.status_line);
    // no extension: the remembered format's
    let _ = std::fs::remove_file(tmp("plain.flac"));
    app.export_audio_to(tmp("plain"));
    wait(&mut app);
    assert!(tmp("plain.flac").exists(), "{}", app.status_line);
    // stems in the remembered format, the muted track named
    app.doc.edit("mute", |s| s.tracks[2].attrs.push(("mute".into(), "1".into())));
    let dir = tmp("menu-stems");
    let _ = std::fs::remove_dir_all(&dir);
    app.export_stems_to(dir.clone());
    wait(&mut app);
    assert!(app.status_line.contains("2 FLAC stem(s)") && app.status_line.contains("muted track Bass skipped"), "{}", app.status_line);
    assert!(dir.join("01 Pad.flac").exists() && dir.join("02 Lead_1.flac").exists() && !dir.join("03 Bass.flac").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
