//! NSF export: the song is played through the engine on the calling thread
//! (hardware accurate, one NES), and once per 60 Hz frame the NES core's
//! registers ([`chips::cores::nes::ApuShadow`]) are compared with the last
//! frame's. The changes become the register stream that
//! [`chips::nsf::build`] wraps in a driver and an NSF header. Everything the
//! engine plays goes in as heard: echoes, section sounds and transpose,
//! swing, volume automation and tempo changes (as frame counts).

use crate::playable::RouteKind;
use crate::{Command, Document};
use chips::nsf::{self, Nsf};
use score::Song;
use std::path::Path;
use std::sync::Arc;

/// Output rate of the render: 800 samples per 60 Hz frame, so the rack's
/// macro clock ticks exactly once per frame.
const RATE: u32 = 48000;
const FRAME: usize = (RATE / 60) as usize;

/// A finished export: the file, its length in frames, and what was left out.
#[derive(Debug, Clone)]
pub struct NsfExport {
    pub nsf: Nsf,
    pub frames: usize,
    /// One line per thing that does not play in the NSF (GM tracks, PCM
    /// samples, DPCM that did not fit).
    pub warnings: Vec<String>,
}

enum W {
    Reg(u8, u8),
    /// Start DPCM sample `n` with this `$4010` value.
    Dmc(usize, u8),
}

/// Registers diffed every frame, in write order (the length/high-timer
/// registers `$4003`, `$4007`, `$400B` only change with the high bits, so a
/// held note's phase is never reset).
const REGS: [u8; 15] = [0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x0a, 0x0b, 0x0c, 0x0e, 0x0f, 0x10];

/// Export `song` (saved at `score`, where its samples are found) as an NSF.
pub fn export(song: &Song, score: Option<&Path>) -> Result<NsfExport, String> {
    let mut s = song.clone();
    score::set_attr(&mut s.extra_header, "strict", "1");
    let doc = Document::new(s, score.map(Path::to_path_buf));
    let p = doc.playable();
    let mut warnings = Vec::new();

    let (mut gm, mut other, mut sends) = (0, 0, 0);
    for (ti, r) in p.routes.iter().enumerate() {
        if r.muted || p.song.tracks[ti].notes.is_empty() {
            continue;
        }
        match r.kind {
            RouteKind::Inst(id) if p.defs.iter().any(|d| d.id == id && d.chip == "nes") => sends += usize::from(r.sends != [0.0; 2]),
            RouteKind::Inst(_) | RouteKind::Chip(_) => other += 1,
            RouteKind::Gm | RouteKind::Midi => gm += 1,
        }
    }
    if gm > 0 {
        warnings.push(format!("{gm} General MIDI track{} left out", if gm == 1 { "" } else { "s" }));
    }
    if other > 0 {
        warnings.push(format!("{other} track{} on other chips left out", if other == 1 { "" } else { "s" }));
    }
    if sends > 0 {
        warnings.push(format!("reverb and chorus left out ({sends} NES track{} send{}; an NSF has no effects)", if sends == 1 { "" } else { "s" }, if sends == 1 { "s" } else { "" }));
    }

    // the length: whole bars, so the loop comes round on the beat
    let song = &p.song;
    let end = song.tick_of_bar(song.length_bars() + 1).max(p.end_tick);
    let frames = (song.tick_to_seconds(end) * 60.0).ceil().max(1.0) as usize;

    let (mut eng, mut handle) = crate::create(RATE, FRAME as u32, None);
    match eng.rack_mut().core_mut("nes", 0).and_then(|c| c.as_nes()) {
        Some(n) => n.set_logging(true),
        None => return Err("no NES core".into()),
    }
    handle.send(Command::SetSong(p.clone()));
    handle.send(Command::Play);

    let mut buf = vec![0f32; FRAME * 2];
    let mut prev = [None::<u8>; 0x11];
    let mut was_playing = false;
    let mut samples: Vec<Arc<[u8]>> = Vec::new();
    let mut pcm = false;
    let mut out: Vec<Vec<W>> = Vec::with_capacity(frames);
    for f in 0..frames {
        eng.render(&mut buf);
        let Some(nes) = eng.rack_mut().core_mut("nes", 0).and_then(|c| c.as_nes()) else { break };
        let sh = nes.apu_shadow();
        let mut w = Vec::new();
        if f == 0 {
            // channels on, frame IRQ off, the DMC's resting level
            w.push(W::Reg(0x15, 0x0f));
            w.push(W::Reg(0x17, 0x40));
            w.push(W::Reg(0x11, sh.dmc_level));
        }
        pcm |= sh.pcm_used;
        if let Some(bytes) = &sh.dmc_start {
            let i = match samples.iter().position(|b| Arc::ptr_eq(b, bytes) || **b == **bytes) {
                Some(i) => i,
                None => {
                    samples.push(bytes.clone());
                    samples.len() - 1
                }
            };
            w.push(W::Dmc(i, sh.regs[0x10]));
            prev[0x10] = Some(sh.regs[0x10]);
        } else if was_playing && !sh.dmc_playing {
            w.push(W::Reg(0x15, 0x0f));
        }
        was_playing = sh.dmc_playing;
        for &r in &REGS {
            let v = sh.regs[r as usize];
            if prev[r as usize] != Some(v) {
                prev[r as usize] = Some(v);
                w.push(W::Reg(r, v));
            }
        }
        out.push(w);
    }
    if pcm {
        warnings.push("7-bit PCM samples left out (an NSF writes registers 60 times a second)".into());
    }

    let refs: Vec<&[u8]> = samples.iter().map(|b| &b[..]).collect();
    let lay = nsf::place_samples(&refs);
    let dropped = lay.regs.iter().filter(|r| r.is_none()).count();
    if dropped > 0 {
        warnings.push(format!("{dropped} DPCM sample{} did not fit in 16 KB and stay silent", if dropped == 1 { "" } else { "s" }));
    }
    if lay.truncated > 0 {
        warnings.push(format!("{} DPCM sample{} cut to 4081 bytes", lay.truncated, if lay.truncated == 1 { "" } else { "s" }));
    }
    let frames_w: Vec<Vec<(u8, u8)>> = out
        .into_iter()
        .map(|ws| {
            let mut v = Vec::with_capacity(ws.len());
            for w in ws {
                match w {
                    W::Reg(r, x) => v.push((r, x)),
                    W::Dmc(i, rate) => {
                        if let Some((addr, len)) = lay.regs[i] {
                            // restart: off then on, so a sample still playing starts over
                            v.extend_from_slice(&[(0x15, 0x0f), (0x10, rate), (0x11, chips::sample::DPCM_START), (0x12, addr), (0x13, len), (0x15, 0x1f)]);
                        }
                    }
                }
            }
            v
        })
        .collect();
    let title = if song.title.trim().is_empty() { score.and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Untitled".into()) } else { song.title.clone() };
    let nsf = nsf::build(&title, "Retro Music Lab", &frames_w, &lay.blob)?;
    Ok(NsfExport { nsf, frames, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;
    use score::{Note, PPQ};

    /// The writes of the export, decoded back from the stream (frame index, offset, value).
    fn writes(e: &NsfExport) -> Vec<(usize, u8, u8)> {
        let b = &e.nsf.bytes[0x80..];
        // the driver's INIT starts with lda #<stream / sta / lda #>stream
        let start = (b[1] as usize | (b[5] as usize) << 8) - 0x8000;
        let mut out = Vec::new();
        let (mut i, mut f) = (start, 0usize);
        loop {
            let c = b[i];
            i += 1;
            match c {
                0 => break,
                0x40.. => f += (c - 0x3f) as usize,
                n => {
                    for _ in 0..n {
                        out.push((f, b[i], b[i + 1]));
                        i += 2;
                    }
                    f += 1;
                }
            }
        }
        out
    }

    fn song_with(notes: &[(u64, u8)]) -> Song {
        let mut song = crate::presets::new_song("nes");
        for &(beat, key) in notes {
            song.tracks[0].notes.push(Note::new(beat * PPQ as u64, PPQ as u64 / 2, key, 100));
        }
        song
    }

    #[test]
    fn a_note_sets_the_pulse_timer_and_volume_on_its_frame() {
        let e = export(&song_with(&[(1, 69)]), None).unwrap();
        assert!(!e.nsf.bankswitched);
        let w = writes(&e);
        // 120 bpm: beat 1 is 0.5 s = frame 30; A4 on pulse 1 is t = 253 ($FD)
        let t = w.iter().find(|x| x.1 == 0x02 && x.2 == 0xfd).expect("timer write");
        assert!((29..=31).contains(&t.0), "timer at frame {}", t.0);
        let vol = w.iter().find(|x| x.1 == 0x00 && x.2 & 15 > 0).expect("volume write");
        assert!((29..=31).contains(&vol.0));
        // and it goes quiet again within the half beat plus the release
        assert!(w.iter().any(|x| x.1 == 0x00 && x.2 & 15 == 0 && x.0 > vol.0 && x.0 < vol.0 + 40));
        assert!(e.warnings.is_empty(), "{:?}", e.warnings);
        // rounded up to the end of the bar: 4 beats at 120 bpm = 2 s
        assert_eq!(e.frames, 120);
    }

    #[test]
    fn tempo_changes_and_echo_play_as_heard() {
        let mut song = song_with(&[(0, 60), (8, 62)]);
        song.set_tempo_at(4 * PPQ as u64, 240.0);
        let e = export(&song, None).unwrap();
        // 4 beats at 120 (2 s) + 4 beats at 240 (1 s): the D at 3 s = frame 180
        let d = writes(&e).into_iter().find(|x| x.1 == 0x02 && x.2 == (chips_timer(293.66) & 0xff) as u8).expect("D4 timer");
        assert!((179..=181).contains(&d.0), "D4 at frame {}", d.0);

        // (a later note: echoes past the song's end are dropped)
        let mut song = song_with(&[(0, 69), (3, 57)]);
        score::set_attr(&mut song.tracks[0].attrs, "echo", "1");
        let e = export(&song, None).unwrap();
        let ons: Vec<usize> = writes(&e).iter().filter(|x| x.1 == 0x00 && x.2 & 15 > 0).map(|x| x.0).collect();
        assert!(ons.iter().any(|f| (29..=32).contains(f)), "the echo a beat later: {ons:?}");
    }

    fn chips_timer(hz: f64) -> u16 {
        ((chips::cores::nes::CPU_HZ / (16.0 * hz)).round() - 1.0) as u16
    }

    #[test]
    fn dpcm_hits_start_the_dmc_on_a_sample_at_c000_and_pcm_is_left_out() {
        let dir = std::env::temp_dir().join(format!("retromusiclab-nsf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wave: Vec<i16> = (0..3000).map(|i| ((i as f32 * 0.05).sin() * 20000.0) as i16).collect();
        std::fs::write(dir.join("k.wav"), crate::document::tests::wav_bytes(&wave, 22050)).unwrap();
        let text = "# SCORE v2\ntempo: 120 bpm\n\n## INSTRUMENT 0 \"dmc\" chip=nes voice=dpcm kit=sample Kick=k.wav rate=12\n## INSTRUMENT 1 \"pcm\" chip=nes voice=pcm sample=k.wav\n## TRACK 0 \"Drums\" channel=9 program=0 instrument=0\n001:01.00 Kick 0.25 v100\n001:03.00 Kick 0.25 v100\n";
        let song = score::parse_score(text).unwrap();
        let score_path = dir.join("song.score");
        let e = export(&song, Some(&score_path)).unwrap();
        let w = writes(&e);
        let starts: Vec<usize> = w.iter().filter(|x| x.1 == 0x15 && x.2 == 0x1f).map(|x| x.0).collect();
        assert_eq!(starts.len(), 2, "two kicks: {w:?}");
        assert!((59..=61).contains(&starts[1]), "the second kick on beat 3: frame {}", starts[1]);
        assert!(w.iter().any(|x| x.1 == 0x10 && x.2 == 12), "rate 12");
        assert!(w.iter().any(|x| x.1 == 0x12 && x.2 == 0), "the sample at $C000");
        let at = 0x80 + 0x4000;
        assert!(e.nsf.bytes.len() > at + 17 && e.nsf.bytes[at..at + 16].iter().any(|b| *b != 0), "DPCM bytes at $C000");
        assert!(e.warnings.is_empty(), "{:?}", e.warnings);

        let pcm = text.replace("instrument=0\n", "instrument=1\n").replace("Kick 0.25", "C4 0.25");
        let e = export(&score::parse_score(&pcm).unwrap(), Some(&score_path)).unwrap();
        assert!(e.warnings.iter().any(|w| w.contains("PCM")), "{:?}", e.warnings);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gm_tracks_are_left_out_with_a_warning() {
        let mut song = song_with(&[(0, 60)]);
        let mut t = score::Track::new("piano", 0, 0);
        t.notes.push(Note::new(0, PPQ as u64, 60, 100));
        song.tracks.push(t);
        let e = export(&song, None).unwrap();
        assert_eq!(e.warnings, vec!["1 General MIDI track left out".to_string()]);
    }

    #[test]
    fn a_nes_track_with_a_send_is_told_the_nsf_has_no_reverb() {
        let mut song = song_with(&[(0, 60)]);
        score::set_attr(&mut song.tracks[0].attrs, "reverb", "40");
        let e = export(&song, None).unwrap();
        assert!(e.warnings.iter().any(|w| w.starts_with("reverb and chorus left out (1 NES track sends")), "{:?}", e.warnings);
    }
}
