//! Static checks on a song: things the parser accepts but that will not sound
//! the way the author expects. Used by `retromusiclab --check` and the `song_check`
//! MCP tool so an agent writing `.score` files gets a fast feedback loop
//! without rendering audio.

use crate::assist;
use crate::theory::Key;
use chips::core::VoiceKind;
use chips::instrument::{Envelope, InstrumentDef, Vibrato};
use score::model::{Song, Track};
use score::notes::{drum_name, note_name};

/// A pitch named in the song's key (see `score::notes::spell`).
fn pitch_name(song: &Song, p: u8) -> String {
    score::notes::spell(p, song.key.as_deref())
}

fn drum_or_note(p: u8) -> String {
    drum_name(p).map(str::to_string).unwrap_or_else(|| note_name(p))
}
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Level {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub level: Level,
    pub text: String,
    /// Where the app's Check song panel jumps for this finding (any may be
    /// missing): the track, a tick to show, note indices in that track to
    /// select, and the instrument it is about.
    pub track: Option<usize>,
    pub tick: Option<score::model::Tick>,
    pub notes: Vec<usize>,
    pub instrument: Option<u32>,
    /// The text with every example listed, when `text` shows only the
    /// first few (`--check --all` prints this one).
    pub full: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub summary: String,
    pub findings: Vec<Finding>,
}

impl Report {
    pub fn errors(&self) -> usize {
        self.findings.iter().filter(|f| f.level == Level::Error).count()
    }
    pub fn warnings(&self) -> usize {
        self.findings.iter().filter(|f| f.level == Level::Warning).count()
    }
    fn push(&mut self, level: Level, text: impl Into<String>) {
        self.findings.push(Finding { level, text: text.into(), track: None, tick: None, notes: Vec::new(), instrument: None, full: None });
    }
    /// Give the last finding a place to jump to.
    fn at(&mut self, track: Option<usize>, tick: Option<score::model::Tick>, notes: Vec<usize>) {
        if let Some(f) = self.findings.last_mut() {
            f.track = track.or(f.track);
            f.tick = tick.or(f.tick);
            f.notes = notes;
        }
    }
    /// Plain-text rendering, one finding per line, ending with a verdict line.
    pub fn to_text(&self) -> String {
        self.text_with(false)
    }

    /// [`Report::to_text`] with every example of every finding (all the
    /// out-of-key notes, not the first four of each group).
    pub fn to_text_all(&self) -> String {
        self.text_with(true)
    }

    fn text_with(&self, all: bool) -> String {
        let mut out = String::new();
        out.push_str(&self.summary);
        out.push('\n');
        for f in &self.findings {
            let tag = match f.level {
                Level::Error => "error",
                Level::Warning => "warning",
                Level::Info => "info",
            };
            let text = if all { f.full.as_ref().unwrap_or(&f.text) } else { &f.text };
            out.push_str(&format!("{tag}: {text}\n"));
        }
        let (e, w) = (self.errors(), self.warnings());
        out.push_str(&if e > 0 {
            format!("FAIL: {e} error(s), {w} warning(s)")
        } else if w > 0 {
            format!("OK with {w} warning(s)")
        } else {
            "OK".to_string()
        });
        out
    }
}

/// Chip voice layouts as the rack sees them (one unit).
fn chip_voices(chip: &str) -> &'static [VoiceKind] {
    use VoiceKind::*;
    match chip {
        "nes" => &[Pulse, Pulse, Triangle, Noise, Dpcm],
        "gameboy" => &[Pulse, Pulse, Wave, Noise],
        "c64" => &[Sid, Sid, Sid],
        "atari" => &[Pokey, Pokey, Pokey, Pokey],
        _ => &[],
    }
}

fn canonical_chip(chip: &str) -> &str {
    match chip {
        "gb" => "gameboy",
        "sid" => "c64",
        "pokey" => "atari",
        c => c,
    }
}

const KNOWN_CHIPS: [&str; 5] = ["nes", "gameboy", "c64", "atari", "sampler"];

/// Instrument keys the engine understands, per chip. Anything else is passed to
/// the core, which ignores unknown keys silently, so we warn here.
fn known_keys(chip: &str) -> &'static [&'static str] {
    const COMMON: &[&str] = &["chip", "voice", "poly", "env", "vib", "arp", "arpspeed", "dutyseq", "dutyspeed", "transpose", "detune", "hz", "pitch", "gain", "kit", "timbre", "pan", "gm", "gmkey"];
    match chip {
        "nes" => &["chip", "voice", "poly", "env", "vib", "arp", "arpspeed", "dutyseq", "dutyspeed", "transpose", "detune", "hz", "pitch", "gain", "kit", "timbre", "pan", "gm", "gmkey", "duty", "sample", "root", "loop", "rate"],
        "gameboy" => &["chip", "voice", "poly", "env", "vib", "arp", "arpspeed", "dutyseq", "dutyspeed", "transpose", "detune", "hz", "pitch", "gain", "kit", "timbre", "pan", "gm", "gmkey", "duty", "wave"],
        "c64" => &["chip", "voice", "poly", "env", "vib", "arp", "arpspeed", "dutyseq", "dutyspeed", "transpose", "detune", "hz", "pitch", "gain", "kit", "timbre", "pan", "gm", "gmkey", "wave", "pw", "pulse_width", "adsr", "filter", "fmode", "cutoff", "res", "sync", "ring", "vol"],
        "atari" => &["chip", "voice", "poly", "env", "vib", "arp", "arpspeed", "dutyseq", "dutyspeed", "transpose", "detune", "hz", "pitch", "gain", "kit", "timbre", "pan", "gm", "gmkey", "dist", "clock", "pair", "poly9"],
        "sampler" => &["chip", "sample", "root", "loop", "poly", "env", "vib", "arp", "arpspeed", "transpose", "detune", "gain", "kit", "gm", "gmkey"],
        _ => COMMON,
    }
}

const NOTE_EFFECTS: [&str; 10] = ["arp", "slide", "duty", "wave", "dist", "timbre", "vib", "vol", "cut", "arpspeed"];

fn pos(song: &Song, tick: score::model::Tick) -> String {
    let (bar, beat) = song.bar_beat(tick);
    format!("{bar:03}:{beat:05.2}")
}

/// Lowest MIDI pitch each chip voice can reach (hardware period limits).
fn lowest_pitch(chip: &str, kind: VoiceKind) -> Option<u8> {
    match (chip, kind) {
        ("nes", VoiceKind::Pulse) => Some(33),    // A1 (period 0x7FF)
        ("nes", VoiceKind::Triangle) => Some(21), // A0
        ("gameboy", VoiceKind::Pulse) | ("gameboy", VoiceKind::Wave) => Some(36), // C2 (64 Hz)
        _ => None,
    }
}

/// [`check`] plus the files the song names: every sample WAV must exist
/// and decode. `base` is the score's folder (relative paths start there).
pub fn check_at(song: &Song, base: Option<&std::path::Path>) -> Report {
    let mut r = check(song);
    for inst in &song.instruments {
        for (key, path) in inst.sample_refs() {
            let full = score::resolve_sample_path(base, path);
            if let Err(e) = chips::sample::probe_wav(&full) {
                let what = key.map(|k| format!(" ({})", drum_or_note(k))).unwrap_or_default();
                r.push(Level::Warning, format!("instrument {} \"{}\"{what}: sample \"{path}\" will be silent: {e}", inst.id, inst.name));
                if let Some(f) = r.findings.last_mut() {
                    f.instrument = Some(inst.id);
                }
            }
        }
    }
    r
}

/// Run every check. Parse errors are reported by the caller (they carry line
/// numbers); this takes a song that already parsed. Files are not read; see
/// [`check_at`].
pub fn check(song: &Song) -> Report {
    let mut r = Report::default();
    let bars = song.length_bars();
    let notes: usize = song.tracks.iter().map(|t| t.notes.len()).sum();
    // the signature, and its changes when it has them ("1/4, 4/4 at bar 2")
    let mut sigs = format!("{}/{}", song.time_sig.num, song.time_sig.den);
    for c in &song.time_changes {
        sigs.push_str(&format!(", {} at bar {}", c.sig, c.bar));
    }
    r.summary = format!(
        "{}: {} track(s), {} note(s), {} bar(s), {:.0} bpm, {}, key {}",
        if song.title.is_empty() { "untitled" } else { &song.title },
        song.tracks.len(),
        notes,
        bars,
        song.initial_bpm(),
        sigs,
        song.key.as_deref().unwrap_or("(none)")
    );
    for c in &song.time_changes {
        for (k, v) in &c.attrs {
            r.push(Level::Warning, format!("TIME at bar {}: {k}={v} is not a TIME attribute; kept in the file but ignored", c.bar));
        }
    }

    if song.tracks.is_empty() {
        r.push(Level::Error, "no ## TRACK blocks");
    }
    if song.initial_bpm() < 20.0 || song.initial_bpm() > 400.0 {
        r.push(Level::Warning, format!("tempo {:.0} bpm is outside 20..400", song.initial_bpm()));
    }

    // ---- instruments ---------------------------------------------------
    let mut defs: BTreeMap<u32, InstrumentDef> = BTreeMap::new();
    let mut seen_ids = Vec::new();
    for inst in &song.instruments {
        if seen_ids.contains(&inst.id) {
            r.push(Level::Error, format!("instrument {} \"{}\": duplicate id", inst.id, inst.name));
        }
        seen_ids.push(inst.id);
        let label = format!("instrument {} \"{}\"", inst.id, inst.name);
        if inst.get("midi") == Some("out") {
            // a MIDI-out sound names a channel and program on the MIDI
            // device; with the speakers as the output the SoundFont plays it
            r.push(Level::Info, format!("{label}: plays on its MIDI channel on the MIDI device when that is the sound output (Setup tab), on the SoundFont otherwise"));
            continue;
        }
        match (inst.chip(), inst.is_sf2()) {
            (None, false) => {
                r.push(Level::Error, format!("{label}: needs chip=nes|gameboy|c64|atari, sf2=gm, sample= or midi=out"));
                continue;
            }
            (Some(_), true) => r.push(Level::Warning, format!("{label}: has both chip= and sf2=; chip wins")),
            _ => {}
        }
        if let Some(chip_raw) = inst.chip() {
            let chip = canonical_chip(chip_raw);
            if !KNOWN_CHIPS.contains(&chip) {
                r.push(Level::Error, format!("{label}: unknown chip '{chip_raw}' (nes, gameboy, c64, atari)"));
                continue;
            }
            let keys = known_keys(chip);
            let sample_kit = inst.get("kit") == Some("sample");
            let dmc = chip == "nes" && matches!(inst.get("voice"), Some("dpcm") | Some("pcm"));
            if dmc && !inst.uses_samples() {
                r.push(Level::Warning, format!("{label}: voice={} needs sample=\"file.wav\" or kit=sample with drum keys; it is silent", inst.get("voice").unwrap_or("")));
            }
            if chip == "nes" && !dmc && inst.uses_samples() {
                r.push(Level::Warning, format!("{label}: samples play only on the DMC channel; add voice=dpcm (or voice=pcm)"));
            }
            if chip == "sampler" && !inst.uses_samples() {
                r.push(Level::Warning, format!("{label}: a sampler needs sample=\"file.wav\" or kit=sample with drum keys (Kick=\"kick.wav\"); it is silent"));
            }
            for (k, v) in &inst.params {
                if sample_kit && (score::model::sample_kit_key(k).is_some() || chips::instrument::kit_rate_key(k).is_some()) {
                    if chips::instrument::kit_rate_key(k).is_some() && v.parse::<u8>().map(|r| r > 15).unwrap_or(true) {
                        r.push(Level::Error, format!("{label}: {k} '{v}' must be a DPCM rate 0..15"));
                    }
                    continue; // a kit sound's file or DPCM rate
                }
                if !keys.contains(&k.as_str()) {
                    r.push(Level::Warning, format!("{label}: '{k}' is not a {chip} parameter and will be ignored"));
                }
                match k.as_str() {
                    "voice" => {
                        let ok = match chip {
                            "nes" => matches!(v.as_str(), "pulse" | "square" | "tri" | "triangle" | "noise" | "dpcm" | "pcm"),
                            "gameboy" => matches!(v.as_str(), "pulse" | "square" | "wave" | "noise"),
                            _ => true,
                        };
                        if !ok {
                            r.push(Level::Error, format!("{label}: voice '{v}' does not exist on {chip}"));
                        }
                    }
                    "duty" if chip == "nes" || chip == "gameboy" => {
                        if chips::instrument::parse_duty(chip, v).is_none() {
                            r.push(Level::Error, format!("{label}: duty '{v}' must be 12, 25, 50 or 75"));
                        }
                    }
                    "env" => {
                        if Envelope::parse(v).is_none() {
                            r.push(Level::Error, format!("{label}: env '{v}' is neither a named envelope (lead, pluck, bass, pad, organ, short, hit, hw) nor a,d,s,r seconds"));
                        }
                    }
                    "vib" => {
                        if Vibrato::parse(v).is_none() {
                            r.push(Level::Error, format!("{label}: vib '{v}' must be rateHz/depthSemis[/delaySeconds], e.g. 5/0.2/0.3"));
                        }
                    }
                    "adsr" => {
                        let parts: Vec<Option<u8>> = v.split(',').map(|x| x.trim().parse::<u8>().ok().filter(|n| *n <= 15)).collect();
                        if parts.len() != 4 || parts.iter().any(|p| p.is_none()) {
                            r.push(Level::Error, format!("{label}: adsr '{v}' must be four values 0..15, e.g. 0,8,10,8"));
                        }
                    }
                    "wave" if chip == "gameboy" => {
                        let named = matches!(v.as_str(), "saw" | "tri" | "sine" | "square" | "organ" | "pulse25" | "bass" | "custom");
                        let hex32 = v.len() == 32 && v.chars().all(|c| c.is_ascii_hexdigit());
                        if !named && !hex32 && v.parse::<u8>().is_err() {
                            r.push(Level::Error, format!("{label}: wave '{v}' must be saw|tri|sine|square|organ|pulse25|bass or 32 hex digits"));
                        }
                    }
                    "wave" if chip == "c64" => {
                        if chips::instrument::parse_timbre("c64", VoiceKind::Sid, v).is_none() {
                            r.push(Level::Error, format!("{label}: wave '{v}' must be tri|saw|pulse|noise (combine with +, e.g. tri+pulse)"));
                        }
                    }
                    "dist" if chip == "atari" => {
                        if chips::instrument::parse_timbre("atari", VoiceKind::Pokey, v).is_none() {
                            r.push(Level::Error, format!("{label}: dist '{v}' must be pure|poly4|poly5|poly17|poly5+4|poly5+17"));
                        }
                    }
                    "kit" if v == "sample" => {
                        if chip != "sampler" && !dmc {
                            r.push(Level::Error, format!("{label}: kit=sample is for sample instruments (no chip=) or the NES DMC (chip=nes voice=dpcm); drop chip={chip_raw}"));
                        } else if inst.sample_refs().is_empty() {
                            r.push(Level::Warning, format!("{label}: kit=sample maps no drum key; add Kick=\"kick.wav\" Snare=\"snare.wav\" ..."));
                        }
                    }
                    "rate" => {
                        if v.parse::<u8>().map(|r| r > 15).unwrap_or(true) {
                            r.push(Level::Error, format!("{label}: rate '{v}' must be a DPCM rate 0..15 (15 = 33.1 kHz, 0 = 4.2 kHz)"));
                        }
                    }
                    "loop" => {
                        if chips::instrument::SampleLoop::parse(v).is_none() {
                            r.push(Level::Error, format!("{label}: loop '{v}' must be 0, 1 or start-end in frames, e.g. 1200-4800"));
                        }
                    }
                    "root" => {
                        if v.parse::<u8>().ok().filter(|n| *n <= 127).or_else(|| score::notes::name_to_midi(v)).is_none() {
                            r.push(Level::Error, format!("{label}: root '{v}' must be a pitch like C4 or a MIDI number"));
                        }
                    }
                    "kit" => {
                        if chips::presets::kit(chip, v).is_none() {
                            r.push(Level::Error, format!("{label}: kit '{v}' unknown; use kit=basic"));
                        }
                    }
                    "gm" if v.trim().parse::<u8>().map(|p| p > 127).unwrap_or(true) => {
                        r.push(Level::Error, format!("{label}: gm '{v}' must be a General MIDI program 0..127"));
                    }
                    "gmkey" => match chips::instrument::parse_gm_key(v) {
                        None => r.push(Level::Error, format!("{label}: gmkey '{v}' must be a drum key 0..127 or a drum name such as Kick, Snare or HiHatC")),
                        Some(k) if !(27..=87).contains(&k) => r.push(Level::Warning, format!("{label}: gmkey {k} is outside the General MIDI drum map (27..87); most synths play nothing there")),
                        Some(_) => {}
                    },
                    "arp" if v.split(',').any(|x| x.trim().parse::<i8>().is_err()) => {
                        r.push(Level::Error, format!("{label}: arp '{v}' must be comma-separated semitone offsets, e.g. 0,4,7"));
                    }
                    _ => {}
                }
            }
            if let Some(def) = InstrumentDef::from_params(inst.id, &inst.name, &inst.params) {
                defs.insert(inst.id, def);
            }
        } else {
            // SoundFont instrument
            if let Some(p) = inst.get("program") {
                if p.parse::<u8>().map(|n| n > 127).unwrap_or(true) {
                    r.push(Level::Error, format!("{label}: program '{p}' must be 0..127"));
                }
            }
        }
    }

    // ---- tracks --------------------------------------------------------
    let key = song.key.as_deref().and_then(Key::parse);
    if let Some(k) = &song.key {
        if key.is_none() {
            r.push(Level::Warning, format!("key '{k}' not understood (use e.g. 'A minor', 'F# major', 'D dorian'); harmony checks skipped"));
        }
    } else if notes > 0 {
        if let Some((k, _)) = assist::detect_key(song) {
            r.push(Level::Info, format!("no key: header; detected {} (add 'key: {}' so Snap key and the harmony tools work)", k.name(), k.name()));
        }
    }

    // peak simultaneous voices per chip and voice kind
    #[derive(Default)]
    struct Usage {
        events: Vec<(score::model::Tick, i32, VoiceKind, String)>, // (tick, +1/-1, kind, source)
    }
    let mut usage: BTreeMap<String, Usage> = BTreeMap::new();

    for (ti, tr) in song.tracks.iter().enumerate() {
        let label = format!("track {ti} \"{}\"", tr.name);
        if tr.notes.is_empty() {
            r.push(Level::Info, format!("{label}: no notes"));
        }
        let inst = song.instrument_for_track(tr);
        if let Some(id) = tr.instrument {
            if inst.is_none() {
                r.push(Level::Error, format!("{label}: instrument={id} is not defined; the track will fall back to GM program {}", tr.program));
            }
        }
        let def = tr.instrument.and_then(|id| defs.get(&id));
        let is_kit = def.map(|d| d.kit.is_some()).unwrap_or(false);
        if tr.is_percussion() && inst.map(|i| i.chip().is_some()).unwrap_or(false) && !is_kit {
            r.push(Level::Warning, format!("{label}: channel=9 (percussion) with a chip instrument that has no kit=; drum names will play as pitches"));
        }
        if !tr.is_percussion() && is_kit {
            r.push(Level::Warning, format!("{label}: uses a drum kit but is not channel=9; add channel=9 Percussion so drum names and the drum tools apply"));
        }

        // out-of-key notes (melodic tracks only), grouped by section, each
        // judged in its section's key (written pitches, before transpose=)
        if !tr.is_percussion() && (key.is_some() || song.has_section_keys()) {
            let bad = assist::out_of_key_in(song, tr);
            // (section index or None for bars outside sections, notes)
            let mut groups: Vec<(Option<usize>, Vec<usize>)> = Vec::new();
            for &i in &bad {
                let si = if song.sections.is_empty() { None } else { song.sections.iter().position(|s| { let b = song.bar_beat(tr.notes[i].start).0; b >= s.start_bar && b <= s.end_bar }) };
                match groups.iter_mut().find(|g| g.0 == si) {
                    Some(g) => g.1.push(i),
                    None => groups.push((si, vec![i])),
                }
            }
            for (si, idx) in groups {
                let first = tr.notes[idx[0]].start;
                let kname = crate::theory::key_at(song, first).map(|k| k.name()).unwrap_or_default();
                let place = match (si, song.sections.is_empty()) {
                    (_, true) => String::new(),
                    (Some(si), false) => {
                        let sec = &song.sections[si];
                        format!(", section \"{}\" (bars {}-{})", sec.name, sec.start_bar, sec.end_bar)
                    }
                    (None, false) => ", bars outside sections".to_string(),
                };
                let ex = |n: usize| -> Vec<String> { idx.iter().take(n).map(|&i| format!("{} {}", pos(song, tr.notes[i].start), score::notes::note_text(&tr.notes[i], false, score::notes::key_at(song, tr.notes[i].start).as_ref()))).collect() };
                let head = format!("{label}{place}: {} note(s) outside {kname}: ", idx.len());
                let short = format!("{head}{}{}", ex(4).join(", "), if idx.len() > 4 { ", ... (--check --all lists every one)" } else { "" });
                r.push(Level::Warning, short);
                if idx.len() > 4 {
                    if let Some(f) = r.findings.last_mut() {
                        f.full = Some(format!("{head}{}", ex(idx.len()).join(", ")));
                    }
                }
                r.at(Some(ti), Some(first), idx);
            }
        }

        // note-level checks
        let mut bad_effects = Vec::new();
        let mut spans: Vec<(score::model::Tick, score::model::Tick, VoiceKind)> = Vec::new();
        // notes a section swaps to another chip sound use that sound's voices
        let mut swapped: Vec<(String, score::model::Tick, score::model::Tick, VoiceKind)> = Vec::new();
        let voice_of = |d: &InstrumentDef, pitch: u8| if let Some(kit) = &d.kit { kit.sound(pitch).map(|s| s.kind).unwrap_or(d.kind) } else { d.kind };
        for (ni, n) in tr.notes.iter().enumerate() {
            if n.dur == 0 {
                r.push(Level::Error, format!("{label}: zero-length note at {}", pos(song, n.start)));
                r.at(Some(ti), Some(n.start), vec![ni]);
            }
            for (k, _) in &n.effects {
                if !NOTE_EFFECTS.contains(&k.as_str()) && !bad_effects.contains(k) {
                    bad_effects.push(k.clone());
                }
            }
            if let Some(sd) = song.section_instrument(ti, n.start).and_then(|id| defs.get(&id)) {
                swapped.push((sd.chip.clone(), n.start, n.end().max(n.start + 1), voice_of(sd, n.pitch)));
                continue;
            }
            if let Some(d) = def {
                let kind = voice_of(d, n.pitch);
                if is_kit && d.kit.as_ref().unwrap().sound(n.pitch).is_none() {
                    r.push(Level::Warning, format!("{label}: {} at {} has no sound in the {} kit (use Kick Snare Snare2 Clap Stick HiHatC HiHatP HiHatO TomLo..TomHi Crash Ride Cowbell)", drum_or_note(n.pitch), pos(song, n.start), d.kit.as_ref().unwrap().name));
                    r.at(Some(ti), Some(n.start), vec![ni]);
                }
                if let Some(lo) = lowest_pitch(&d.chip, kind) {
                    if !is_kit && n.pitch < lo {
                        r.push(Level::Warning, format!("{label}: {} at {} is below the {} {:?} range (lowest {})", score::notes::note_text(n, false, score::notes::key_at(song, n.start).as_ref()), pos(song, n.start), d.chip, kind, pitch_name(song, lo)));
                        r.at(Some(ti), Some(n.start), vec![ni]);
                    }
                }
                spans.push((n.start, n.end().max(n.start + 1), kind));
            }
        }
        // echo copies take voices too (with their written note's sound)
        for e in score::expand::echo_notes(tr, song.end_tick()) {
            let n = &e.note;
            let src_start = tr.notes[e.src].start;
            if let Some(sd) = song.section_instrument(ti, src_start).and_then(|id| defs.get(&id)) {
                swapped.push((sd.chip.clone(), n.start, n.end().max(n.start + 1), voice_of(sd, n.pitch)));
            } else if let Some(d) = def {
                spans.push((n.start, n.end().max(n.start + 1), voice_of(d, n.pitch)));
            }
        }
        for (chip, start, end, kind) in swapped {
            usage.entry(chip).or_default().events.extend([(start, 1, kind, label.clone()), (end, -1, kind, label.clone())]);
        }
        if let Some(d) = def {
            if is_kit && score::is_strict(song) {
                // accurate: a kit hit cuts the previous hit of the same voice kind on
                // the same instrument, so a kit never needs more than one voice per kind
                spans.sort_by_key(|s| s.0);
                let mut last: BTreeMap<String, usize> = BTreeMap::new();
                for i in 0..spans.len() {
                    let k = format!("{:?}", spans[i].2);
                    if let Some(&prev) = last.get(&k) {
                        spans[prev].1 = spans[prev].1.min(spans[i].0);
                    }
                    last.insert(k, i);
                }
            }
            let u = usage.entry(d.chip.clone()).or_default();
            for (start, end, kind) in spans.iter().filter(|s| s.1 > s.0) {
                u.events.push((*start, 1, *kind, label.clone()));
                u.events.push((*end, -1, *kind, label.clone()));
            }
        }
        if !bad_effects.is_empty() {
            r.push(Level::Warning, format!("{label}: unknown note effect(s) {}; known: {}", bad_effects.join(", "), NOTE_EFFECTS.join(" ")));
        }

        // overlapping notes on a mono chip voice
        if let Some(d) = def {
            if d.poly_limit(score::is_strict(song)) <= 1 && !is_kit {
                let mut sorted: Vec<(usize, &score::model::Note)> = tr.notes.iter().enumerate().collect();
                sorted.sort_by_key(|(_, n)| n.start);
                let mut overlaps = 0;
                let mut first = None;
                let mut involved: Vec<usize> = Vec::new();
                for w in sorted.windows(2) {
                    if w[1].1.start < w[0].1.end() {
                        overlaps += 1;
                        first.get_or_insert(w[1].1.start);
                        for i in [w[0].0, w[1].0] {
                            if !involved.contains(&i) {
                                involved.push(i);
                            }
                        }
                    }
                }
                if overlaps > 0 {
                    r.push(Level::Warning, format!("{label}: {overlaps} overlapping note(s) on a mono instrument (first at {}); they steal each other: use arp= for chords, set poly=3, or turn Hardware accurate off", pos(song, first.unwrap())));
                    r.at(Some(ti), first, involved);
                }
            }
        }
    }

    // ---- chip voice budget ----------------------------------------------
    let strict = score::is_strict(song);
    for (chip, u) in &usage {
        if chip == "sampler" {
            continue; // not hardware: it takes as many voices as poly= allows (8 by default)
        }
        let layout = chip_voices(chip);
        let mut ev = u.events.clone();
        ev.sort_by_key(|e| (e.0, e.1)); // releases (-1) before attacks at the same tick
        let mut live: BTreeMap<String, i32> = BTreeMap::new();
        let mut worst: (usize, score::model::Tick) = (1, 0);
        for (tick, delta, kind, _) in &ev {
            let k = format!("{kind:?}");
            *live.entry(k).or_insert(0) += delta;
            // units needed = max over kinds of ceil(live / voices of that kind per unit)
            let mut need = 1usize;
            for (kname, cnt) in &live {
                if *cnt <= 0 {
                    continue;
                }
                let per_unit = layout.iter().filter(|v| format!("{v:?}") == *kname).count().max(1);
                need = need.max((*cnt as usize).div_ceil(per_unit));
            }
            if need > worst.0 {
                worst = (need, *tick);
            }
        }
        if worst.0 > 1 {
            let level = if strict { Level::Error } else { Level::Info };
            r.push(level, format!("chip {chip}: needs {} chips at {} (one {chip} has {} voices: {}); {}", worst.0, pos(song, worst.1), layout.len(), describe_layout(layout), if strict { "strict: 1 keeps one chip, so notes would be stolen" } else { "extra chips are added as needed (up to 16); 'strict: 1' in the header keeps one real chip" }));
            r.at(None, Some(worst.1), Vec::new());
        }
        if worst.0 > 16 && !strict {
            r.push(Level::Error, format!("chip {chip}: more than 16 chips needed; notes will be stolen"));
        }
    }

    // ---- chip tracks panned in strict mode ---------------------------------
    if strict {
        for (ti, tr) in song.tracks.iter().enumerate() {
            let chip = song.instrument_for_track(tr).is_some_and(|i| i.chip().is_some());
            let lane = song.automation_points(ti, "pan");
            let pan = crate::playable::track_pan(tr);
            let panned = if lane.is_empty() { pan != 0.0 } else { lane.iter().any(|(_, v)| *v != 0.0) };
            if chip && panned {
                r.push(Level::Info, format!("track {ti} \"{}\": strict: 1 plays one real chip with one mono mix, so its pan is not applied on the speakers (a MIDI device still gets it)", tr.name));
                r.at(Some(ti), None, Vec::new());
            }
        }
    }

    // ---- reverb, chorus and the master level ---------------------------------
    let percent = |v: &str| v.trim().trim_end_matches('%').trim().parse::<f32>().ok().filter(|x| x.is_finite());
    if let Some(v) = score::attr(&song.extra_header, "master") {
        match percent(v) {
            Some(x) if (0.0..=200.0).contains(&x) => {}
            Some(_) => r.push(Level::Warning, format!("master: {v} is out of range (0 to 200 percent); it plays clamped")),
            None => r.push(Level::Warning, format!("master: {v} is not a percentage (0 to 200); the song plays at 100")),
        }
    }
    if let Some(v) = score::attr(&song.extra_header, "reverb_type") {
        if score::ReverbType::parse(v).is_none() {
            r.push(Level::Warning, format!("reverb_type: {v} is not a room (room, hall or plate); hall is used"));
        }
    }
    if let Some(v) = score::attr(&song.extra_header, "reverb_time") {
        let (lo, hi) = score::REVERB_TIME_RANGE;
        match v.trim().trim_end_matches('s').trim().parse::<f32>().ok() {
            Some(x) if (lo..=hi).contains(&x) => {}
            Some(_) => r.push(Level::Warning, format!("reverb_time: {v} is out of range ({lo} to {hi} seconds); it plays clamped")),
            None => r.push(Level::Warning, format!("reverb_time: {v} is not a number of seconds; the room's own time is used")),
        }
    }
    let mut nes_send = false;
    for (ti, tr) in song.tracks.iter().enumerate() {
        for key in ["reverb", "chorus"] {
            let Some(v) = score::attr(&tr.attrs, key) else { continue };
            let bad = match percent(v) {
                Some(x) if (0.0..=100.0).contains(&x) => None,
                Some(_) => Some("is out of range (0 to 100); it plays clamped"),
                None => Some("is not a number (0 to 100); the track sends nothing"),
            };
            if let Some(why) = bad {
                r.push(Level::Warning, format!("track {ti} \"{}\": {key}={v} {why}", tr.name));
                r.at(Some(ti), None, Vec::new());
            }
        }
        let sends = tr.reverb() > 0.0 || tr.chorus() > 0.0;
        let chip = song.instrument_for_track(tr).and_then(|i| i.chip());
        if sends && strict && chip.is_some() {
            r.push(Level::Info, format!("track {ti} \"{}\": strict: 1 mixes the chips to one mono signal, so the whole chip mix goes to the reverb and chorus at the largest chip track's send", tr.name));
            r.at(Some(ti), None, Vec::new());
        }
        nes_send |= sends && chip.is_some_and(|c| c.eq_ignore_ascii_case("nes"));
    }
    if nes_send {
        r.push(Level::Info, "the NSF export cannot carry reverb or chorus: an NES track's sends are heard in the app, the WAV export and on a MIDI device only".to_string());
    }

    // ---- tracks sharing a MIDI device channel ----------------------------------
    let chans = crate::playable::device_channels(song);
    for (ti, (ch, shares)) in chans.iter().enumerate() {
        if !shares {
            continue;
        }
        let Some(first) = chans.iter().position(|(c, _)| c == ch) else { continue };
        let (tr, owner) = (&song.tracks[ti], &song.tracks[first]);
        let pan = if !song.automation_points(ti, "pan").is_empty() {
            " and its pan lane is not sent to the device"
        } else if crate::playable::track_pan(tr) != 0.0 {
            " and its pan= is not sent to the device"
        } else {
            ""
        };
        r.push(Level::Info, format!("{} shares device channel {} with {}: its volume goes into velocity{pan}", tr.name, ch + 1, owner.name));
        r.at(Some(ti), None, Vec::new());
    }

    // ---- section sound swaps -------------------------------------------------
    for s in &song.sections {
        for &(t, id) in &s.instruments {
            let what = format!("section \"{}\": inst={t}:{id}", s.name);
            let sec_tick = Some(song.tick_of_bar(s.start_bar));
            let Some(tr) = song.tracks.get(t as usize) else {
                r.push(Level::Warning, format!("{what}: there is no track {t} (tracks are numbered from 0)"));
                r.at(None, sec_tick, Vec::new());
                continue;
            };
            let Some(inst) = song.instrument(id) else {
                r.push(Level::Error, format!("{what}: instrument {id} is not defined"));
                r.at(Some(t as usize), sec_tick, Vec::new());
                continue;
            };
            let track_chip = song.instrument_for_track(tr).map(|i| i.chip().is_some()).unwrap_or(false);
            if inst.chip().is_none() && (track_chip || tr.is_percussion()) {
                r.push(Level::Warning, format!("{what}: a SoundFont sound only swaps on a General MIDI melodic track; track {t} keeps its own sound"));
                r.at(Some(t as usize), sec_tick, Vec::new());
            }
        }
    }

    // ---- automation ------------------------------------------------------
    for a in &song.automation {
        if a.track >= song.tracks.len() {
            r.push(Level::Warning, format!("automation track={} param={}: there is no track {} (tracks are numbered from 0)", a.track, a.param, a.track));
        }
        if !score::Automation::PARAMS.contains(&a.param.as_str()) {
            r.push(Level::Warning, format!("automation track={} param={}: unknown parameter, ignored (known: {})", a.track, a.param, score::Automation::PARAMS.join(" ")));
            r.at(Some(a.track).filter(|t| *t < song.tracks.len()), None, Vec::new());
        }
    }

    // ---- play order ------------------------------------------------------
    if !song.play.is_empty() {
        for (i, e) in song.play.iter().enumerate() {
            if !song.sections.iter().any(|s| s.name == e.name) {
                r.push(Level::Error, format!("PLAY entry {} \"{}\": no section has that name; the entry is skipped", i + 1, e.name));
            }
        }
        let order = song.play_order();
        if !order.is_empty() {
            for (si, s) in song.sections.iter().enumerate() {
                if !order.iter().any(|(i, _, _)| *i == si) {
                    r.push(Level::Info, format!("section \"{}\" (bars {}-{}) is not in the play order: it does not play", s.name, s.start_bar, s.end_bar));
                }
            }
            // notes in bars no section covers
            let mut loose: Vec<u32> = song.tracks.iter().flat_map(|t| t.notes.iter().map(|n| song.bar_at(n.start))).filter(|b| song.section_at_bar(*b).is_none()).collect();
            loose.sort_unstable();
            loose.dedup();
            if let (Some(a), Some(b)) = (loose.first(), loose.last()) {
                r.push(Level::Info, format!("{} bar(s) with notes outside every section (bars {a}-{b}) do not play: with a PLAY order only sections play", loose.len()));
            }
            let map = crate::arrange::RepeatMap::new(song);
            let played = crate::arrange::played_song(song);
            r.push(Level::Info, format!("play order: {} entries, {} bar(s) as it plays ({:.1} s)", song.play.len(), match map.played_end().unwrap_or(0) {
                0 => 0,
                end => played.bar_at(end - 1),
            }, played.duration_seconds()));
        }
    }

    // ---- sections --------------------------------------------------------
    for s in &song.sections {
        if let Some(k) = &s.key {
            if Key::parse(k).is_none() {
                r.push(Level::Warning, format!("section \"{}\": key=\"{k}\" not understood (use e.g. 'Bb major', 'D dorian', 'E blues'); its notes are judged in the song's key", s.name));
            }
        }
        if s.start_bar < 1 || s.end_bar < s.start_bar {
            r.push(Level::Error, format!("section \"{}\": bad range {}-{}", s.name, s.start_bar, s.end_bar));
        } else if s.end_bar > bars.max(1) {
            r.push(Level::Warning, format!("section \"{}\": ends at bar {} but the song has {} bar(s)", s.name, s.end_bar, bars));
            r.at(None, Some(song.tick_of_bar(s.start_bar.max(1))), Vec::new());
        }
        for (k, v) in &s.attrs {
            r.push(Level::Warning, format!("section \"{}\": {k}={v} is not a SECTION attribute (known: {}); kept in the file but ignored", s.name, score::known_keys::SECTION.join(" ")));
        }
    }

    // ---- attributes this build does not know --------------------------
    for (ti, tr) in song.tracks.iter().enumerate() {
        for (k, v) in tr.attrs.iter().filter(|(k, _)| !score::known_keys::TRACK.contains(&k.as_str())) {
            r.push(Level::Warning, format!("track {ti} \"{}\": {k}={v} is not a TRACK attribute (known: {}); kept in the file but ignored", tr.name, score::known_keys::TRACK.join(" ")));
            r.at(Some(ti), None, Vec::new());
        }
    }
    for (tick, attrs) in &song.tempo_attrs {
        for (k, v) in attrs.iter().filter(|(k, _)| !score::known_keys::TEMPO.contains(&k.as_str())) {
            r.push(Level::Warning, format!("TEMPO {}: {k}={v} is not a TEMPO attribute (a TEMPO line is a position and a bpm); kept in the file but ignored", pos(song, *tick)));
            r.at(None, Some(*tick), Vec::new());
        }
    }
    for a in &song.automation {
        for (k, v) in a.attrs.iter().filter(|(k, _)| !score::known_keys::AUTOMATION.contains(&k.as_str())) {
            r.push(Level::Warning, format!("automation track={} param={}: {k}={v} is not an AUTOMATION attribute (known: {}); kept in the file but ignored", a.track, a.param, score::known_keys::AUTOMATION.join(" ")));
        }
    }

    // ---- blocks from a newer build -------------------------------------
    for b in &song.extra_blocks {
        let head = b.lines().next().unwrap_or("");
        r.push(Level::Warning, format!("unknown block '{head}': kept in the file but ignored by this build"));
    }

    // findings about one track or instrument that were not given a place: by their label
    for f in &mut r.findings {
        if f.track.is_none() {
            if let Some(rest) = f.text.strip_prefix("track ") {
                f.track = rest.split(' ').next().and_then(|n| n.parse::<usize>().ok()).filter(|t| *t < song.tracks.len());
            }
        }
        if f.instrument.is_none() {
            if let Some(rest) = f.text.strip_prefix("instrument ") {
                f.instrument = rest.split(' ').next().and_then(|n| n.parse::<u32>().ok());
            }
        }
    }
    r
}

fn describe_layout(layout: &[VoiceKind]) -> String {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for v in layout {
        let name = format!("{v:?}").to_lowercase();
        if let Some(c) = counts.iter_mut().find(|(n, _)| *n == name) {
            c.1 += 1;
        } else {
            counts.push((name, 1));
        }
    }
    counts.iter().map(|(n, c)| format!("{c} {n}")).collect::<Vec<_>>().join(", ")
}

/// Check a track in isolation (used by `track_replace` previews).
pub fn check_track(song: &Song, track: &Track) -> Report {
    let mut s = song.clone();
    s.tracks = vec![track.clone()];
    check(&s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::demo_song;

    #[test]
    fn demos_are_clean() {
        for chip in chips::presets::CHIPS.iter().chain(["gm"].iter()) {
            let r = check(&demo_song(chip));
            assert_eq!(r.errors(), 0, "{chip}: {}", r.to_text());
            assert_eq!(r.warnings(), 0, "{chip}: {}", r.to_text());
        }
    }

    #[test]
    fn the_sends_and_the_master_level_are_known_and_checked() {
        let ok = "master: 80\nreverb_type: plate\nreverb_time: 1.5\n## TRACK 0 \"Pad\" channel=0 program=89 reverb=40 chorus=20\n001:01.00 C4 1 v100\n";
        let t = check(&score::parse_score(ok).unwrap()).to_text();
        assert!(!t.contains("warning"), "{t}");
        let bad = "master: 300\nreverb_type: cave\nreverb_time: x\n## TRACK 0 \"Pad\" channel=0 program=89 reverb=140 chorus=lots\n001:01.00 C4 1 v100\n";
        let r = check(&score::parse_score(bad).unwrap());
        let t = r.to_text();
        assert_eq!(r.warnings(), 5, "{t}");
        assert!(t.contains("master: 300 is out of range") && t.contains("reverb_type: cave") && t.contains("reverb=140 is out of range") && t.contains("chorus=lots is not a number"), "{t}");
        let nes = "strict: 1\n## INSTRUMENT 0 \"sq\" chip=nes voice=pulse\n## TRACK 0 \"Lead\" channel=0 instrument=0 reverb=30\n001:01.00 C4 1 v100\n";
        let t = check(&score::parse_score(nes).unwrap()).to_text();
        assert!(t.contains("NSF export cannot carry reverb") && t.contains("the whole chip mix goes to the reverb"), "{t}");
    }

    /// Finding 3: unknown attributes on TRACK, TEMPO, SECTION and
    /// AUTOMATION lines are warnings naming the line and the key.
    #[test]
    fn unknown_block_attributes_are_warnings() {
        let text = "tempo: 120 bpm\n## SECTION A bars=1-1 colour=red\n## TEMPO 001:03.00 60 bpm ramp=2\n## TRACK 0 \"Oboe\" channel=0 program=68 glow=40 vol=90\n001:01.00 G4 1 v100\n## AUTOMATION track=0 param=volume step=1\n001:01.00 100\n";
        let song = score::parse_score(text).unwrap();
        let t = check(&song).to_text();
        assert!(t.contains("track 0 \"Oboe\": glow=40 is not a TRACK attribute"), "{t}");
        assert!(!t.contains("vol=90"), "{t}");
        assert!(t.contains("TEMPO 001:03.00: ramp=2 is not a TEMPO attribute"), "{t}");
        assert!(t.contains("section \"A\": colour=red"), "{t}");
        assert!(t.contains("automation track=0 param=volume: step=1"), "{t}");
        // and they survive a save
        let out = score::write_score(&song);
        assert!(out.contains("60 bpm  ramp=2") && out.contains("param=volume  step=1") && out.contains("glow=40"), "{out}");
        // a rest is still an error, saying why
        let e = score::parse_score("## TRACK \"a\" channel=0\n001:01.00 r 1 v100\n").unwrap_err();
        assert!(e.msg.contains("rests are not written"), "{}", e.msg);
    }

    /// Finding 4: the checker names notes in the song's key.
    #[test]
    fn notes_are_named_in_the_key() {
        let text = "key: G minor\n## TRACK 0 \"a\" channel=0\n001:01.00 G4 1 v100\n001:02.00 Ab4 1 v100\n";
        let t = check(&score::parse_score(text).unwrap()).to_text();
        assert!(t.contains("Ab4") && !t.contains("G#4"), "{t}");
    }

    #[test]
    fn catches_common_mistakes() {
        let text = "# SCORE v2\ntempo: 120 bpm\nkey: C major\n\n## INSTRUMENT 0 \"lead\" chip=nes voice=pulse duty=33 env=weird cutoff=0.5 poly=1\n## INSTRUMENT 1 \"bass\" chip=nes voice=tri\n\n## TRACK 0 \"Lead\" channel=0 program=80 instrument=0\n001:01.00 C4 1 v100\n001:01.00 E4 1 v100\n001:01.00 G4 1 v100\n001:02.00 F#4 1 v100 wobble=3\n## TRACK 1 \"Bass\" channel=1 program=33 instrument=7\n001:01.00 C2 1 v100\n";
        let song = score::parse_score(text).unwrap();
        let r = check(&song);
        let t = r.to_text();
        assert!(t.contains("duty '33'"), "{t}");
        assert!(t.contains("env 'weird'"), "{t}");
        assert!(t.contains("'cutoff' is not a nes parameter"), "{t}");
        assert!(t.contains("instrument=7 is not defined"), "{t}");
        assert!(t.contains("outside C major"), "{t}");
        assert!(t.contains("unknown note effect(s) wobble"), "{t}");
        assert!(t.contains("needs 2 chips"), "{t}");
        assert!(t.contains("overlapping"), "{t}");
        assert!(r.errors() >= 3, "{t}");
    }

    #[test]
    fn echo_notes_count_in_the_voice_budget() {
        // one long note per beat on a mono-per-note NES pulse: alone it fits a
        // chip; with an echo half a beat later two pulses overlap a third
        let base = "# SCORE v2\ntempo: 120 bpm\nstrict: 1\n\n## INSTRUMENT 0 \"lead\" chip=nes voice=pulse poly=3\n\n## TRACK 0 \"Lead\" channel=0 program=80 instrument=0{echo}\n001:01.00 C4 1 v100\n001:02.00 E4 1 v100\n001:03.00 G4 1 v100\n001:04.00 C5 1 v100\n";
        let plain = check(&score::parse_score(&base.replace("{echo}", "")).unwrap());
        assert_eq!(plain.errors(), 0, "{}", plain.to_text());
        let echoed = check(&score::parse_score(&base.replace("{echo}", " echo=0.5 echo_n=2")).unwrap());
        assert!(echoed.to_text().contains("needs 2 chips"), "{}", echoed.to_text());
    }

    #[test]
    fn section_swaps_are_checked_and_use_their_own_voices() {
        let text = "# SCORE v2\ntempo: 120 bpm\nstrict: 1\n\n## INSTRUMENT 0 \"lead\" chip=nes voice=pulse\n## INSTRUMENT 1 \"bass\" chip=nes voice=tri\n## SECTION \"B\" bars=2-2 inst=0:1,0:9,5:1\n\n## TRACK 0 \"Lead\" channel=0 program=80 instrument=0\n001:01.00 C4 1 v100\n002:01.00 C3 1 v100\n## TRACK 1 \"Bass\" channel=1 program=33 instrument=1\n002:01.00 C2 1 v100\n";
        let r = check(&score::parse_score(text).unwrap());
        let t = r.to_text();
        assert!(t.contains("there is no track 5"), "{t}");
        // two triangle notes at bar 2 (the lead swapped to the bass sound): one NES has one triangle
        assert!(t.contains("needs 2 chips"), "{t}");
    }

    #[test]
    fn findings_carry_where_to_jump() {
        let text = "# SCORE v2\ntempo: 120 bpm\nkey: C major\n\n## INSTRUMENT 0 \"lead\" chip=nes voice=pulse duty=33 poly=1\n\n## TRACK 0 \"Lead\" channel=0 program=80 instrument=0\n001:01.00 C4 1 v100\n002:01.00 F#4 1 v100\n002:03.00 C#4 1 v100\n## TRACK 1 \"Empty\" channel=1 program=1\n";
        let song = score::parse_score(text).unwrap();
        let r = check(&song);
        let ook = r.findings.iter().find(|f| f.text.contains("outside C major")).unwrap();
        assert_eq!((ook.track, ook.tick, ook.notes.clone()), (Some(0), Some(song.tick_of_bar(2)), vec![1, 2]));
        let duty = r.findings.iter().find(|f| f.text.contains("duty '33'")).unwrap();
        assert_eq!(duty.instrument, Some(0));
        let empty = r.findings.iter().find(|f| f.text.contains("no notes")).unwrap();
        assert_eq!((empty.track, empty.tick), (Some(1), None));
    }

    #[test]
    fn samplers_are_checked_and_missing_files_warn() {
        let text = "# SCORE v2\ntempo: 120 bpm\nstrict: 1\n\n## INSTRUMENT 0 \"pad\" sample=nothere.wav root=C4 loop=1\n## INSTRUMENT 1 \"kit\" kit=sample Kick=k.wav\n## INSTRUMENT 2 \"bad\" sample=a.wav loop=x root=Q\n## TRACK 0 \"Pad\" channel=0 program=0 instrument=0\n001:01.00 C4 1 v100\n001:01.00 E4 1 v100\n001:01.00 G4 1 v100\n## TRACK 1 \"Drums\" channel=9 program=0 instrument=1\n001:01.00 Kick 1 v100\n";
        let song = score::parse_score(text).unwrap();
        let r = check(&song);
        assert_eq!(r.errors(), 2, "loop and root: {}", r.to_text());
        assert!(!r.to_text().contains("overlapping"), "a sampler takes chords even when strict: {}", r.to_text());
        assert!(!r.to_text().contains("is not a sampler parameter"), "{}", r.to_text());
        let r = check_at(&song, Some(std::path::Path::new("/nonexistent")));
        let missing: Vec<_> = r.findings.iter().filter(|f| f.text.contains("will be silent")).collect();
        assert_eq!(missing.len(), 3, "{}", r.to_text());
        assert_eq!(missing[1].instrument, Some(1));
        assert!(missing[1].text.contains("(Kick)"));
    }

    #[test]
    fn dpcm_instruments_are_checked_and_use_the_fifth_channel() {
        let text = "# SCORE v2\ntempo: 120 bpm\nstrict: 1\n\n## INSTRUMENT 0 \"dmc\" chip=nes voice=dpcm kit=sample Kick=k.wav Snare=s.wav Snare_rate=12\n## INSTRUMENT 1 \"bad\" chip=nes voice=dpcm sample=a.wav rate=16\n## INSTRUMENT 2 \"pulse\" chip=nes sample=a.wav\n## INSTRUMENT 3 \"bass\" chip=nes voice=tri\n## TRACK 0 \"Drums\" channel=9 program=0 instrument=0\n001:01.00 Kick 1 v100\n001:01.00 Snare 1 v100\n## TRACK 1 \"Bass\" channel=1 program=0 instrument=3\n001:01.00 C3 1 v100\n";
        let r = check(&score::parse_score(text).unwrap());
        let t = r.to_text();
        assert_eq!(r.errors(), 1, "rate=16: {t}");
        assert!(t.contains("rate '16'"), "{t}");
        assert!(t.contains("only on the DMC channel"), "{t}");
        assert!(!t.contains("not a nes parameter"), "{t}");
        // a kit on the one DMC channel cuts itself, and does not take the triangle
        assert!(!t.contains("needs 2 chips"), "{t}");
    }

    #[test]
    fn gm_and_gmkey_are_known_and_range_checked() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"a\" chip=nes voice=pulse gm=81\n## INSTRUMENT 1 \"b\" chip=atari dist=noise gmkey=Snare\n## INSTRUMENT 2 \"c\" chip=gameboy voice=noise gm=200 gmkey=Banjo\n## INSTRUMENT 3 \"d\" chip=c64 wave=noise gmkey=100\n## INSTRUMENT 4 \"e\" sample=\"x.wav\" gm=0 gmkey=36\n## TRACK 0 \"L\" channel=0 program=80 instrument=0\n001:01.00 C4 1 v100\n## AUTOMATION track=0 param=pan\n001:01.00 -40\n";
        let r = check(&score::parse_score(text).unwrap());
        let t = r.to_text();
        assert!(!t.contains("not a"), "gm and gmkey are parameters of every chip sound: {t}");
        assert_eq!(r.errors(), 2, "{t}");
        assert!(t.contains("gm '200'") && t.contains("gmkey 'Banjo'"), "{t}");
        assert!(t.contains("gmkey 100 is outside"), "{t}");
        assert!(!t.contains("unknown parameter"), "pan is a lane: {t}");
    }

    #[test]
    fn unknown_blocks_only_warn() {
        let text = "# SCORE v2\ntempo: 120 bpm\n\n## SECTION A bars=1-1 colour=red\n## TRACK 0 \"Lead\" channel=0 program=80\n001:01.00 C4 1 v100\n## LYRICS\n001:01.00 la la\n";
        let r = check(&score::parse_score(text).unwrap());
        assert_eq!(r.errors(), 0, "{}", r.to_text());
        assert!(r.findings.iter().any(|f| f.text.contains("unknown block '## LYRICS'")), "{}", r.to_text());
        assert!(r.findings.iter().any(|f| f.text.contains("colour=red")), "{}", r.to_text());
    }

    #[test]
    fn a_panned_chip_track_in_a_strict_song_is_told_pan_is_not_heard() {
        let text = "# SCORE v2\ntempo: 120 bpm\nstrict: 1\n\n## INSTRUMENT 0 \"lead\" chip=nes voice=pulse\n## TRACK 0 \"Lead\" channel=0 program=80 instrument=0 pan=-40\n001:01.00 C4 1 v100\n## TRACK 1 \"Pad\" channel=1 program=89 pan=40\n001:01.00 C4 1 v100\n";
        let r = check(&score::parse_score(text).unwrap());
        let hits: Vec<&Finding> = r.findings.iter().filter(|f| f.text.contains("pan is not applied")).collect();
        assert_eq!(hits.len(), 1, "{}", r.to_text());
        assert_eq!((hits[0].level.clone(), hits[0].track), (Level::Info, Some(0)));
        let loose = check(&score::parse_score(&text.replace("strict: 1\n", "")).unwrap());
        assert!(!loose.to_text().contains("pan is not applied"));
    }

    #[test]
    fn tracks_sharing_a_device_channel_are_named() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## TRACK 0 \"Drums\" channel=9 program=0\n001:01.00 Kick 1 v100\n## TRACK 1 \"Drums 2\" channel=9 program=0\n001:01.00 Snare 1 v100\n## TRACK 2 \"Lead\" channel=0 program=80\n001:01.00 C4 1 v100\n## AUTOMATION track=1 param=pan\n001:01.00 -50\n";
        let r = check(&score::parse_score(text).unwrap());
        let hits: Vec<&Finding> = r.findings.iter().filter(|f| f.text.contains("shares device channel")).collect();
        assert_eq!(hits.len(), 1, "{}", r.to_text());
        assert!(hits[0].text.starts_with("Drums 2 shares device channel 10 with Drums: its volume goes into velocity and its pan lane is not sent to the device"), "{}", hits[0].text);
        assert_eq!((hits[0].level.clone(), hits[0].track), (Level::Info, Some(1)));
        let one = check(&score::parse_score(&text.replace("## TRACK 1 \"Drums 2\" channel=9 program=0\n001:01.00 Snare 1 v100\n", "").replace("track=1", "track=0")).unwrap());
        assert!(!one.to_text().contains("shares device channel"), "{}", one.to_text());
    }

    #[test]
    fn strict_makes_overflow_an_error() {
        let text = "# SCORE v2\ntempo: 120 bpm\nstrict: 1\n\n## INSTRUMENT 0 \"lead\" chip=gameboy voice=pulse poly=3\n\n## TRACK 0 \"Lead\" channel=0 program=80 instrument=0\n001:01.00 C4 1 v100\n001:01.00 E4 1 v100\n001:01.00 G4 1 v100\n";
        let song = score::parse_score(text).unwrap();
        let r = check(&song);
        assert_eq!(r.errors(), 1, "{}", r.to_text());
    }

    /// Wave R: minor takes its raised sixth and seventh; out-of-key notes
    /// are grouped per track and section, each in its section's key; the
    /// short text names four, `--all` every one; a section key that is no
    /// key is a warning and its notes are judged in the song's.
    #[test]
    fn the_key_check_is_per_section_and_complete_on_demand() {
        let mut text = String::from("key: A minor\n## SECTION A bars=1-2\n## SECTION B bars=3-3 key=\"Bb major\"\n## SECTION C bars=4-4 key=\"somewhere\"\n## TRACK 0 \"a\" channel=0\n");
        // bar 1: the raised sixth and seventh (in key) and six C#s (not)
        text.push_str("001:01.00 F#4 0.25 v100\n001:01.25 G#4 0.25 v100\n");
        for i in 0..6 {
            text.push_str(&format!("{:03}:{:05.2} C#4 0.25 v100\n", 1 + i / 4, 2.0 + (i % 4) as f64 * 0.5));
        }
        // bar 3 in Bb major: Bb and Eb in key, B natural not; bar 4 judged in A minor
        text.push_str("003:01.00 Bb4 1 v100\n003:02.00 Eb5 1 v100\n003:03.00 B4 1 v100\n004:01.00 Bb4 1 v100\n");
        let r = check(&score::parse_score(&text).unwrap());
        let t = r.to_text();
        assert!(!t.contains("F#4") && !t.contains("G#4"), "raised sixth and seventh are in key: {t}");
        assert!(t.contains("track 0 \"a\", section \"A\" (bars 1-2): 6 note(s) outside A minor: 001:02.00 C#4, 001:02.50 C#4, 001:03.00 C#4, 001:03.50 C#4, ... (--check --all lists every one)"), "{t}");
        assert!(t.contains("section \"B\" (bars 3-3): 1 note(s) outside Bb major: 003:03.00 B4"), "{t}");
        assert!(t.contains("section \"C\" (bars 4-4): 1 note(s) outside A minor: 004:01.00 A#4") || t.contains("section \"C\" (bars 4-4): 1 note(s) outside A minor: 004:01.00 Bb4"), "{t}");
        assert!(t.contains("section \"C\": key=\"somewhere\" not understood"), "{t}");
        let all = r.to_text_all();
        assert!(all.contains("002:02.50 C#4") && !all.contains("--check --all"), "{all}");
        let a = r.findings.iter().find(|f| f.text.contains("section \"A\" (bars")).unwrap();
        assert_eq!((a.track, a.notes.len()), (Some(0), 6), "Go to selects every note of the group");
        // without sections: one group per track, as before
        let plain = "key: C major\n## TRACK 0 \"a\" channel=0\n001:01.00 C#4 1 v100\n";
        assert!(check(&score::parse_score(plain).unwrap()).to_text().contains("track 0 \"a\": 1 note(s) outside C major: 001:01.00 C#4"));
    }
}
