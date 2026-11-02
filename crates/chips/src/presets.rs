//! Built-in instrument templates and drum kits per chip.

use crate::core::VoiceKind;
use crate::instrument::{Envelope, Kit, KitSound};

fn env(a: f32, d: f32, s: f32, r: f32) -> Envelope {
    Envelope { attack: a, decay: d, sustain: s, release: r, hardware: false }
}

fn snd(kind: VoiceKind, timbre: u8, hz: f32, hz_end: f32, sweep_frames: u8, decay: f32) -> KitSound {
    KitSound { kind, timbre, hz, hz_end, sweep_frames, env: env(0.0, decay, 0.0, 0.01), pulse_width: 0.5, params: Vec::new(), sample: None }
}

/// GM-style key layout shared by every kit: 36 kick, 38 snare, 40 snare 2,
/// 42/44/46 hats, 49 crash, 51 ride, 41-50 toms, 37 stick, 39 clap, 56 cowbell.
pub fn kit(chip: &str, name: &str) -> Option<Kit> {
    let name = name.strip_prefix(&format!("{chip}-")).unwrap_or(name);
    if name != "basic" {
        return None;
    }
    use VoiceKind::*;
    let sounds: Vec<(u8, KitSound)> = match chip {
        "nes" => vec![
            // kicks on the noise channel so the kit fits one chip next to a triangle bass
            (36, snd(Noise, 0, 3500.0, 900.0, 3, 0.12)),
            (35, snd(Noise, 1, 2400.0, 700.0, 4, 0.14)),
            (38, snd(Noise, 0, 22000.0, 7000.0, 6, 0.16)),
            (40, snd(Noise, 1, 14000.0, 14000.0, 1, 0.14)),
            (37, snd(Noise, 1, 60000.0, 60000.0, 1, 0.03)),
            (39, snd(Noise, 0, 16000.0, 12000.0, 3, 0.10)),
            (42, snd(Noise, 0, 110000.0, 110000.0, 1, 0.04)),
            (44, snd(Noise, 0, 110000.0, 110000.0, 1, 0.06)),
            (46, snd(Noise, 0, 110000.0, 110000.0, 1, 0.28)),
            (49, snd(Noise, 0, 60000.0, 60000.0, 1, 0.70)),
            (51, snd(Noise, 1, 220000.0, 220000.0, 1, 0.35)),
            // toms: periodic noise at rising pitches (triangle toms would cut the bass)
            (41, snd(Noise, 1, 1500.0, 900.0, 6, 0.22)),
            (43, snd(Noise, 1, 1900.0, 1100.0, 6, 0.22)),
            (45, snd(Noise, 1, 2400.0, 1400.0, 6, 0.20)),
            (47, snd(Noise, 1, 3000.0, 1800.0, 6, 0.18)),
            (48, snd(Noise, 1, 3800.0, 2300.0, 6, 0.16)),
            (50, snd(Noise, 1, 4800.0, 2900.0, 6, 0.14)),
            (56, snd(Pulse, 0, 820.0, 820.0, 1, 0.10)),
        ],
        "gameboy" => vec![
            (36, snd(Noise, 0, 4000.0, 1000.0, 3, 0.12)),
            (35, snd(Noise, 1, 2600.0, 800.0, 4, 0.14)),
            (38, snd(Noise, 0, 32000.0, 8000.0, 6, 0.16)),
            (40, snd(Noise, 1, 16000.0, 16000.0, 1, 0.14)),
            (37, snd(Noise, 1, 64000.0, 64000.0, 1, 0.03)),
            (39, snd(Noise, 0, 20000.0, 14000.0, 3, 0.10)),
            (42, snd(Noise, 0, 262000.0, 262000.0, 1, 0.04)),
            (44, snd(Noise, 0, 262000.0, 262000.0, 1, 0.06)),
            (46, snd(Noise, 0, 262000.0, 262000.0, 1, 0.28)),
            (49, snd(Noise, 0, 65000.0, 65000.0, 1, 0.70)),
            (51, snd(Noise, 1, 524000.0, 524000.0, 1, 0.35)),
            (41, snd(Noise, 1, 1800.0, 1000.0, 6, 0.22)),
            (43, snd(Noise, 1, 2300.0, 1300.0, 6, 0.22)),
            (45, snd(Noise, 1, 2900.0, 1700.0, 6, 0.20)),
            (47, snd(Noise, 1, 3600.0, 2100.0, 6, 0.18)),
            (48, snd(Noise, 1, 4500.0, 2700.0, 6, 0.16)),
            (50, snd(Noise, 1, 5600.0, 3400.0, 6, 0.14)),
            (56, snd(Pulse, 0, 820.0, 820.0, 1, 0.10)),
        ],
        "atari" => vec![
            (36, snd(Pokey, 5, 300.0, 128.0, 5, 0.18)),
            (35, snd(Pokey, 5, 250.0, 126.0, 6, 0.22)),
            (38, snd(Pokey, 0, 12000.0, 6000.0, 5, 0.16)),
            (40, snd(Pokey, 1, 8000.0, 8000.0, 1, 0.14)),
            (37, snd(Pokey, 6, 20000.0, 20000.0, 1, 0.03)),
            (39, snd(Pokey, 0, 9000.0, 7000.0, 3, 0.10)),
            (42, snd(Pokey, 4, 30000.0, 30000.0, 1, 0.04)),
            (44, snd(Pokey, 4, 30000.0, 30000.0, 1, 0.06)),
            (46, snd(Pokey, 4, 30000.0, 30000.0, 1, 0.28)),
            (49, snd(Pokey, 4, 16000.0, 16000.0, 1, 0.70)),
            (51, snd(Pokey, 2, 30000.0, 30000.0, 1, 0.35)),
            (41, snd(Pokey, 5, 220.0, 140.0, 6, 0.22)),
            (43, snd(Pokey, 5, 260.0, 160.0, 6, 0.22)),
            (45, snd(Pokey, 5, 300.0, 190.0, 6, 0.20)),
            (47, snd(Pokey, 5, 360.0, 230.0, 6, 0.18)),
            (48, snd(Pokey, 5, 440.0, 280.0, 6, 0.16)),
            (50, snd(Pokey, 5, 520.0, 340.0, 6, 0.14)),
            (56, snd(Pokey, 6, 900.0, 900.0, 1, 0.10)),
        ],
        "c64" => {
            let p = |mut s: KitSound| {
                s.params.push(("adsr".into(), "0,0,15,0".into()));
                s
            };
            vec![
                (36, p(snd(Sid, 1, 200.0, 42.0, 5, 0.22))),
                (35, p(snd(Sid, 1, 160.0, 38.0, 6, 0.26))),
                (38, p(snd(Sid, 8, 3000.0, 1500.0, 6, 0.16))),
                (40, p(snd(Sid, 8, 1800.0, 1800.0, 1, 0.14))),
                (37, p(snd(Sid, 8, 3800.0, 3800.0, 1, 0.03))),
                (39, p(snd(Sid, 8, 2200.0, 1600.0, 3, 0.10))),
                (42, p(snd(Sid, 8, 3800.0, 3800.0, 1, 0.04))),
                (44, p(snd(Sid, 8, 3800.0, 3800.0, 1, 0.06))),
                (46, p(snd(Sid, 8, 3800.0, 3800.0, 1, 0.28))),
                (49, p(snd(Sid, 8, 2600.0, 2600.0, 1, 0.70))),
                (51, p(snd(Sid, 8, 3600.0, 3600.0, 1, 0.35))),
                (41, p(snd(Sid, 1, 150.0, 80.0, 6, 0.22))),
                (43, p(snd(Sid, 1, 180.0, 95.0, 6, 0.22))),
                (45, p(snd(Sid, 1, 220.0, 120.0, 6, 0.20))),
                (47, p(snd(Sid, 1, 260.0, 150.0, 6, 0.18))),
                (48, p(snd(Sid, 1, 320.0, 190.0, 6, 0.16))),
                (50, p(snd(Sid, 1, 400.0, 240.0, 6, 0.14))),
                (56, p(snd(Sid, 4, 820.0, 820.0, 1, 0.10))),
            ]
        }
        _ => return None,
    };
    Some(Kit { name: format!("{chip}-basic"), sounds })
}

/// Instrument templates: (display name, params) for the "add instrument" menu
/// and the demo songs. Params are exactly what goes on the `## INSTRUMENT` line.
pub fn templates(chip: &str) -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    match chip {
        "nes" => vec![
            ("Lead 50%", vec![("chip", "nes"), ("voice", "pulse"), ("duty", "50"), ("env", "lead"), ("vib", "5/0.15/0.25")]),
            ("Lead 25%", vec![("chip", "nes"), ("voice", "pulse"), ("duty", "25"), ("env", "lead"), ("vib", "5/0.15/0.25")]),
            ("Lead 12.5%", vec![("chip", "nes"), ("voice", "pulse"), ("duty", "12"), ("env", "lead")]),
            ("Pluck", vec![("chip", "nes"), ("voice", "pulse"), ("duty", "25"), ("env", "pluck"), ("dutyseq", "50,25,12"), ("dutyspeed", "2")]),
            ("Arp chord", vec![("chip", "nes"), ("voice", "pulse"), ("duty", "50"), ("env", "organ"), ("arp", "0,4,7")]),
            ("Bass (triangle)", vec![("chip", "nes"), ("voice", "tri"), ("env", "bass")]),
            ("Noise", vec![("chip", "nes"), ("voice", "noise"), ("env", "short")]),
            ("Drum kit", vec![("chip", "nes"), ("voice", "noise"), ("kit", "basic")]),
        ],
        "gameboy" => vec![
            ("Lead 50%", vec![("chip", "gameboy"), ("voice", "pulse"), ("duty", "50"), ("env", "lead"), ("vib", "5/0.15/0.25")]),
            ("Lead 25%", vec![("chip", "gameboy"), ("voice", "pulse"), ("duty", "25"), ("env", "lead")]),
            ("Pluck 12.5%", vec![("chip", "gameboy"), ("voice", "pulse"), ("duty", "12"), ("env", "pluck")]),
            ("Wave bass", vec![("chip", "gameboy"), ("voice", "wave"), ("wave", "bass"), ("env", "bass")]),
            ("Wave organ", vec![("chip", "gameboy"), ("voice", "wave"), ("wave", "organ"), ("env", "organ")]),
            ("Arp chord", vec![("chip", "gameboy"), ("voice", "pulse"), ("duty", "50"), ("env", "organ"), ("arp", "0,4,7")]),
            ("Noise", vec![("chip", "gameboy"), ("voice", "noise"), ("env", "short")]),
            ("Drum kit", vec![("chip", "gameboy"), ("voice", "noise"), ("kit", "basic")]),
        ],
        "c64" => vec![
            ("Pulse lead", vec![("chip", "c64"), ("wave", "pulse"), ("pw", "0.3"), ("adsr", "0,8,10,8"), ("vib", "6/0.15/0.3")]),
            ("Saw bass", vec![("chip", "c64"), ("wave", "saw"), ("adsr", "0,6,8,6"), ("filter", "1"), ("fmode", "lp"), ("cutoff", "0.35"), ("res", "0.3")]),
            ("Tri pad", vec![("chip", "c64"), ("wave", "tri"), ("adsr", "8,8,12,10")]),
            ("Arp chord", vec![("chip", "c64"), ("wave", "pulse"), ("pw", "0.5"), ("adsr", "0,6,10,6"), ("arp", "0,4,7")]),
            ("Sync lead", vec![("chip", "c64"), ("wave", "saw"), ("sync", "1"), ("adsr", "0,9,8,8")]),
            ("Noise", vec![("chip", "c64"), ("wave", "noise"), ("adsr", "0,6,0,6")]),
            ("Drum kit", vec![("chip", "c64"), ("wave", "noise"), ("kit", "basic")]),
        ],
        "atari" => vec![
            ("Pure lead", vec![("chip", "atari"), ("dist", "pure"), ("env", "lead"), ("vib", "5/0.15/0.25")]),
            ("Pure 16-bit lead", vec![("chip", "atari"), ("dist", "pure"), ("clock", "1.79m"), ("pair", "1"), ("env", "lead")]),
            ("Buzz bass", vec![("chip", "atari"), ("dist", "poly4"), ("env", "bass")]),
            ("Gritty lead", vec![("chip", "atari"), ("dist", "poly5"), ("env", "lead")]),
            ("Arp chord", vec![("chip", "atari"), ("dist", "pure"), ("env", "organ"), ("arp", "0,4,7")]),
            ("Noise", vec![("chip", "atari"), ("dist", "poly17"), ("env", "short")]),
            ("Drum kit", vec![("chip", "atari"), ("dist", "poly17"), ("kit", "basic")]),
        ],
        _ => Vec::new(),
    }
}

pub const CHIPS: [&str; 4] = ["nes", "gameboy", "c64", "atari"];

pub fn chip_display_name(chip: &str) -> &'static str {
    match chip {
        "nes" => "NES (2A03)",
        "gameboy" => "Game Boy",
        "c64" => "C64 (SID)",
        "atari" => "Atari (POKEY)",
        "sampler" => "Sampler",
        _ => "General MIDI",
    }
}
