//! Instrument definitions parsed from `## INSTRUMENT` params, and the software
//! envelope/macro state that drives a chip voice at 60 Hz, tracker style.

use crate::core::{VoiceKind, VoiceState};
use crate::sample::Sample;

pub const FRAME_HZ: f32 = 60.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Envelope {
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    /// Hardware envelope (SID): software env is bypassed, gate drives the chip.
    pub hardware: bool,
}

impl Envelope {
    pub fn named(name: &str) -> Option<Envelope> {
        let e = |a, d, s, r| Some(Envelope { attack: a, decay: d, sustain: s, release: r, hardware: false });
        match name {
            "hw" | "hardware" => Some(Envelope { attack: 0.0, decay: 0.0, sustain: 1.0, release: 0.0, hardware: true }),
            "organ" | "flat" => e(0.0, 0.0, 1.0, 0.02),
            "pluck" => e(0.0, 0.25, 0.0, 0.05),
            "short" | "fast-decay" => e(0.0, 0.12, 0.0, 0.02),
            "lead" => e(0.0, 0.08, 0.7, 0.06),
            "pad" => e(0.25, 0.3, 0.8, 0.4),
            "bass" => e(0.0, 0.15, 0.5, 0.05),
            "hit" => e(0.0, 0.05, 0.0, 0.01),
            _ => None,
        }
    }

    /// `env=a,d,s,r` (seconds, seconds, 0..1, seconds) or a named preset.
    pub fn parse(s: &str) -> Option<Envelope> {
        if let Some(e) = Envelope::named(s) {
            return Some(e);
        }
        let v: Vec<f32> = s.split(',').map(|x| x.trim().parse().ok()).collect::<Option<Vec<_>>>()?;
        if v.len() != 4 {
            return None;
        }
        Some(Envelope { attack: v[0].max(0.0), decay: v[1].max(0.0), sustain: v[2].clamp(0.0, 1.0), release: v[3].max(0.0), hardware: false })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vibrato {
    pub rate_hz: f32,
    pub depth_semis: f32,
    pub delay_s: f32,
}

impl Vibrato {
    /// `vib=rate/depth[/delay]`.
    pub fn parse(s: &str) -> Option<Vibrato> {
        let p: Vec<f32> = s.split('/').map(|x| x.trim().parse().ok()).collect::<Option<Vec<_>>>()?;
        match p.as_slice() {
            [r, d] => Some(Vibrato { rate_hz: *r, depth_semis: *d, delay_s: 0.0 }),
            [r, d, dl] => Some(Vibrato { rate_hz: *r, depth_semis: *d, delay_s: *dl }),
            _ => None,
        }
    }
}

/// One drum sound of a kit: a pitched or noise burst with a pitch sweep.
#[derive(Debug, Clone, PartialEq)]
pub struct KitSound {
    pub kind: VoiceKind,
    pub timbre: u8,
    pub hz: f32,
    pub hz_end: f32,
    /// Frames (1/60 s) over which the sweep runs.
    pub sweep_frames: u8,
    pub env: Envelope,
    pub pulse_width: f32,
    /// Extra chip params applied to the voice (e.g. SID adsr).
    pub params: Vec<(String, String)>,
    /// A sample kit's WAV for this key (`kit=sample Kick="kick.wav"`).
    pub sample: Option<SampleSlot>,
}

/// How a sample loops (`loop=`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleLoop {
    /// `loop=0`: plays once.
    Off,
    /// `loop=1`: the whole sample, for as long as the note is held.
    Whole,
    /// `loop=start-end`: these frames (of the WAV), end exclusive.
    Range(u32, u32),
}

impl SampleLoop {
    /// `0`, `1` or `start-end`; None when it is none of these.
    pub fn parse(s: &str) -> Option<SampleLoop> {
        match s.trim() {
            "0" | "off" | "no" => Some(SampleLoop::Off),
            "1" | "on" | "yes" => Some(SampleLoop::Whole),
            r => {
                let (a, b) = r.split_once('-')?;
                let (a, b) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
                (b > a).then_some(SampleLoop::Range(a, b))
            }
        }
    }
    /// Loop points in frames for a sample of `len` frames (None: no loop).
    pub fn frames(&self, len: usize) -> Option<(usize, usize)> {
        match *self {
            SampleLoop::Off => None,
            SampleLoop::Whole => (len > 1).then_some((0, len)),
            SampleLoop::Range(a, b) => {
                let b = (b as usize).min(len);
                ((a as usize) < b).then_some((a as usize, b))
            }
        }
    }
}

/// One WAV an instrument plays, as written in the score and as loaded.
#[derive(Debug, Clone, PartialEq)]
pub struct SampleSlot {
    /// The path as written (`sample=` or a kit key's value). Shared, so the
    /// rack's per-note copies of a kit sound do not allocate.
    pub path: std::sync::Arc<str>,
    /// The decoded file; None until loaded, or when it is missing (the voice
    /// is then silent).
    pub data: Option<Sample>,
    /// MIDI key at which the sample plays at its own speed (`root=`, default C4).
    pub root: u8,
    pub looping: SampleLoop,
    /// Level factor (`gain=` percent / 100).
    pub gain: f32,
    /// NES DPCM rate index 0..15 the sample is encoded at (`rate=`, default 15).
    pub rate: u8,
    /// NES DPCM: the sample encoded to 1-bit deltas at `rate` (filled at load).
    pub dpcm: Option<std::sync::Arc<[u8]>>,
}

impl SampleSlot {
    pub fn new(path: &str) -> SampleSlot {
        SampleSlot { path: path.into(), data: None, root: 60, looping: SampleLoop::Off, gain: 1.0, rate: 15, dpcm: None }
    }

    /// Encode the loaded data for the NES DPCM channel at `rate`.
    pub fn encode_dpcm(&mut self) {
        self.dpcm = self.data.as_ref().map(|d| {
            let at = crate::sample::resample(&d.data, d.rate, crate::sample::dpcm_rate_hz(self.rate).round() as u32);
            crate::sample::encode_dpcm(&at).into()
        });
    }
}

/// The drum key of a sample kit's per-key DPCM rate (`Kick_rate=12`).
pub fn kit_rate_key(param: &str) -> Option<u8> {
    param.strip_suffix("_rate").and_then(score::model::sample_kit_key)
}

/// `root=C4`, `root=n60` or `root=60`.
fn parse_root(s: &str) -> Option<u8> {
    s.parse::<u8>().ok().filter(|n| *n <= 127).or_else(|| score::notes::name_to_midi(s))
}

/// Default envelope of a sampler: a 2 ms attack, full sustain and a short
/// release; the sampler also smooths every level change, so neither end clicks.
pub fn sampler_env() -> Envelope {
    Envelope { attack: 0.002, decay: 0.0, sustain: 1.0, release: 0.05, hardware: false }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Kit {
    pub name: String,
    /// (MIDI key, sound)
    pub sounds: Vec<(u8, KitSound)>,
}

impl Kit {
    pub fn sound(&self, key: u8) -> Option<&KitSound> {
        self.sounds.iter().find(|(k, _)| *k == key).map(|(_, s)| s)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct InstrumentDef {
    pub id: u32,
    pub name: String,
    pub chip: String,
    pub kind: VoiceKind,
    /// `poly=`: notes this instrument may sound at once; 0 when unset (see
    /// [`InstrumentDef::poly_limit`]).
    pub poly: u8,
    pub timbre: u8,
    pub pulse_width: f32,
    pub env: Envelope,
    pub vib: Option<Vibrato>,
    pub arp: Vec<i8>,
    pub arp_speed: u8,
    pub duty_seq: Vec<u8>,
    pub duty_speed: u8,
    pub transpose: i8,
    pub detune_cents: f32,
    /// Noise/pokey: fixed base pitch instead of the played key, if set.
    pub fixed_hz: Option<f32>,
    pub kit: Option<Kit>,
    /// Chip params passed through to the core (`adsr`, `filter`, `clock`, `pair`, `wave`, `pan`...).
    pub voice_params: Vec<(String, String)>,
    pub chip_params: Vec<(String, String)>,
    pub gain: f32,
    /// The WAV a sample instrument plays (`sample=`); kits keep theirs per sound.
    pub sample: Option<SampleSlot>,
    /// `gm=N`: the General MIDI program a MIDI device plays this sound with
    /// (instead of the nearest one the engine picks for the chip voice).
    pub gm: Option<u8>,
    /// `gmkey=K` (a key number or a drum name such as `Snare`): on a MIDI
    /// device the sound is percussion on channel 10 and every note plays drum key K.
    pub gm_key: Option<u8>,
}

/// `gmkey=`: a MIDI key 0..127 or a GM drum name (`Kick`, `Snare`, `CHat`...).
pub fn parse_gm_key(v: &str) -> Option<u8> {
    v.trim().parse::<u8>().ok().filter(|k| *k <= 127).or_else(|| score::notes::drum_to_midi(v.trim()))
}

pub fn parse_duty(chip: &str, s: &str) -> Option<u8> {
    match chip {
        "nes" | "gameboy" => match s.trim_end_matches('%') {
            "12" | "12.5" | "0" => Some(0),
            "25" | "1" => Some(1),
            "50" | "2" => Some(2),
            "75" | "3" => Some(3),
            _ => None,
        },
        _ => s.parse().ok(),
    }
}

pub fn parse_voice_kind(chip: &str, s: &str) -> Option<VoiceKind> {
    Some(match (chip, s) {
        (_, "pulse") | (_, "square") => VoiceKind::Pulse,
        (_, "tri") | (_, "triangle") => VoiceKind::Triangle,
        (_, "wave") => VoiceKind::Wave,
        (_, "noise") => VoiceKind::Noise,
        ("nes", "dpcm") | ("nes", "pcm") => VoiceKind::Dpcm,
        ("atari", _) => VoiceKind::Pokey,
        ("c64", _) => VoiceKind::Sid,
        _ => return None,
    })
}

/// SID waveform names -> timbre bits; POKEY distortion names -> 0..7; GB wave names -> index.
pub fn parse_timbre(chip: &str, kind: VoiceKind, s: &str) -> Option<u8> {
    match chip {
        "c64" => {
            let mut bits = 0u8;
            for part in s.split('+') {
                bits |= match part.trim() {
                    "tri" | "triangle" => 1,
                    "saw" | "sawtooth" => 2,
                    "pulse" | "square" => 4,
                    "noise" => 8,
                    other => other.parse::<u8>().ok()?,
                };
            }
            Some(bits)
        }
        "atari" => Some(match s {
            "pure" | "tone" => 5,
            "poly17" | "noise" => 4,
            "poly5+17" | "buzz17" => 0,
            "poly5" => 1,
            "poly5+4" => 2,
            "poly4" | "buzz" => 6,
            other => other.parse::<u8>().ok()?,
        }),
        "gameboy" if kind == VoiceKind::Wave => Some(match s {
            "saw" => 0,
            "tri" => 1,
            "sine" => 2,
            "square" => 3,
            "organ" => 4,
            "pulse25" => 5,
            "bass" => 6,
            "custom" => 7,
            other => other.parse::<u8>().ok()?,
        }),
        _ => match kind {
            VoiceKind::Noise => Some(match s {
                "long" | "white" => 0,
                "short" | "metal" | "periodic" => 1,
                other => other.parse::<u8>().ok()?,
            }),
            _ => parse_duty(chip, s),
        },
    }
}

impl InstrumentDef {
    /// Build from `## INSTRUMENT` params. Returns None for SoundFont instruments.
    pub fn from_params(id: u32, name: &str, params: &[(String, String)]) -> Option<InstrumentDef> {
        let get = |k: &str| params.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.as_str());
        let sampled = get("sample").is_some() || get("kit") == Some("sample");
        let chip = match get("chip").or(if sampled && get("sf2").is_none() { Some("sampler") } else { None })? {
            "gb" => "gameboy",
            "sid" => "c64",
            "pokey" => "atari",
            c => c,
        }
        .to_string();
        let default_kind = match chip.as_str() {
            "c64" => VoiceKind::Sid,
            "atari" => VoiceKind::Pokey,
            "sampler" => VoiceKind::Sample,
            _ => VoiceKind::Pulse,
        };
        let kind = if chip == "sampler" { VoiceKind::Sample } else { get("voice").and_then(|v| parse_voice_kind(&chip, v)).unwrap_or(default_kind) };
        let mut def = InstrumentDef {
            id,
            name: name.to_string(),
            chip: chip.clone(),
            kind,
            poly: get("poly").and_then(|p| p.parse().ok()).unwrap_or(0),
            timbre: match (chip.as_str(), kind) {
                ("c64", _) => 4,          // pulse
                ("atari", _) => 5,        // pure tone
                (_, VoiceKind::Noise) => 0,
                (_, VoiceKind::Dpcm) => u8::from(get("voice") == Some("pcm")),
                _ => 2,                   // 50 % duty
            },
            pulse_width: 0.5,
            env: match chip.as_str() {
                "c64" => Envelope::named("hw").unwrap(),
                "sampler" => sampler_env(),
                // DPCM has no volume: the note gates the sample
                _ if kind == VoiceKind::Dpcm => Envelope::named("organ").unwrap(),
                _ => Envelope::named("lead").unwrap(),
            },
            vib: None,
            arp: Vec::new(),
            arp_speed: 1,
            duty_seq: Vec::new(),
            duty_speed: 1,
            transpose: 0,
            detune_cents: 0.0,
            fixed_hz: None,
            kit: None,
            voice_params: Vec::new(),
            chip_params: Vec::new(),
            gain: 1.0,
            sample: None,
            gm: None,
            gm_key: None,
        };
        // sample settings shared by `sample=` and every kit sound
        let mut slot = SampleSlot::new("");
        if let Some(r) = get("root").and_then(parse_root) {
            slot.root = r;
        }
        if let Some(l) = get("loop").and_then(SampleLoop::parse) {
            slot.looping = l;
        }
        if let Some(r) = get("rate").and_then(|r| r.parse::<u8>().ok()) {
            slot.rate = r.min(15);
        }
        let sample_kit = get("kit") == Some("sample");
        for (k, v) in params {
            if sample_kit && (score::model::sample_kit_key(k).is_some() || kit_rate_key(k).is_some()) {
                continue; // a kit sound (or its DPCM rate), built below
            }
            match k.as_str() {
                "chip" | "voice" | "poly" | "root" | "loop" | "rate" => {}
                "gm" => def.gm = v.trim().parse::<u8>().ok().filter(|p| *p <= 127),
                "gmkey" => def.gm_key = parse_gm_key(v),
                "sample" => def.sample = Some(SampleSlot { path: v.as_str().into(), ..slot.clone() }),
                "gain" if chip == "sampler" => slot.gain = v.parse::<f32>().map(|g| (g / 100.0).clamp(0.0, 4.0)).unwrap_or(1.0),
                "duty" | "wave" | "dist" | "timbre" => {
                    if let Some(t) = parse_timbre(&chip, kind, v) {
                        def.timbre = t;
                    }
                    if k == "wave" && chip == "gameboy" && v.len() == 32 {
                        def.timbre = 7;
                        def.voice_params.push(("wave".into(), v.clone()));
                    }
                }
                "pw" | "pulse_width" => def.pulse_width = v.parse().unwrap_or(0.5),
                "env" => {
                    if let Some(e) = Envelope::parse(v) {
                        def.env = e;
                    }
                }
                "vib" => def.vib = Vibrato::parse(v),
                "arp" => def.arp = v.split(',').filter_map(|x| x.trim().parse().ok()).collect(),
                "arpspeed" => def.arp_speed = v.parse().unwrap_or(1).max(1),
                "dutyseq" => def.duty_seq = v.split(',').filter_map(|x| parse_duty(&chip, x.trim())).collect(),
                "dutyspeed" => def.duty_speed = v.parse().unwrap_or(1).max(1),
                "transpose" => def.transpose = v.parse().unwrap_or(0),
                "detune" => def.detune_cents = v.parse().unwrap_or(0.0),
                "hz" | "pitch" => def.fixed_hz = v.parse().ok(),
                "gain" => def.gain = v.parse().unwrap_or(1.0),
                "kit" if v == "sample" => {}
                "kit" => def.kit = crate::presets::kit(&chip, v),
                // chip-level params
                "fmode" | "cutoff" | "res" | "vol" | "poly9" => def.chip_params.push((k.clone(), v.clone())),
                // everything else goes to the voice (adsr, filter, ring, sync, clock, pair, pan, wave)
                _ => def.voice_params.push((k.clone(), v.clone())),
            }
        }
        if chip == "c64" && !def.env.hardware && get("adsr").is_none() {
            // software envelope on SID: open the hardware envelope fully
            def.voice_params.push(("adsr".into(), "0,0,15,0".into()));
        }
        if let Some(s) = &mut def.sample {
            s.gain = slot.gain;
        }
        if kind == VoiceKind::Dpcm {
            def.chip_params.push(("dmc".into(), "1".into()));
        }
        if sample_kit {
            let mut sounds: Vec<(u8, KitSound)> = Vec::new();
            for (k, v) in params {
                let Some(key) = score::model::sample_kit_key(k) else { continue };
                // each sound plays at its own speed: its pitch is its root
                let hz = crate::key_to_hz(slot.root as f32);
                let rate = params.iter().find(|(rk, _)| kit_rate_key(rk) == Some(key)).and_then(|(_, r)| r.parse::<u8>().ok()).map(|r| r.min(15)).unwrap_or(slot.rate);
                let sample = Some(SampleSlot { path: v.as_str().into(), looping: SampleLoop::Off, rate, ..slot.clone() });
                let env = if get("env").is_some() { def.env.clone() } else { Envelope { attack: 0.0, decay: 0.0, sustain: 1.0, release: 0.02, hardware: false } };
                sounds.retain(|(sk, _)| *sk != key);
                sounds.push((key, KitSound { kind, timbre: def.timbre, hz, hz_end: hz, sweep_frames: 1, env, pulse_width: 0.5, params: Vec::new(), sample }));
            }
            def.kit = Some(Kit { name: "sample".into(), sounds });
        }
        if def.kit.is_some() && (def.chip != "sampler" || def.poly > 0) {
            def.poly = def.poly.max(3);
        }
        Some(def)
    }

    /// Every sample slot of the instrument (its own and its kit's).
    pub fn sample_slots_mut(&mut self) -> impl Iterator<Item = &mut SampleSlot> {
        self.sample.iter_mut().chain(self.kit.iter_mut().flat_map(|k| k.sounds.iter_mut().filter_map(|(_, s)| s.sample.as_mut())))
    }

    /// Fill every sample slot through `load` (path as written -> data; None
    /// leaves the slot silent). Main thread only: `load` reads files.
    pub fn load_samples(&mut self, load: &mut dyn FnMut(&str) -> Option<Sample>) {
        let dpcm = self.kind == VoiceKind::Dpcm && self.timbre == 0;
        for slot in self.sample_slots_mut() {
            slot.data = load(&slot.path);
            if dpcm {
                slot.dpcm = slot.data.as_ref().map(|d| crate::sample::dpcm_cached(d, slot.rate));
            }
        }
    }

    /// The sample slot a note plays: the kit sound's, else the instrument's.
    pub fn sample_for(&self, key: u8) -> Option<&SampleSlot> {
        match &self.kit {
            Some(k) => k.sound(key).and_then(|s| s.sample.as_ref()),
            None => self.sample.as_ref(),
        }
    }

    /// Notes this instrument may sound at once: `poly=` when set; otherwise
    /// one on accurate hardware (a chip channel plays one note) and up to
    /// [`AUTO_POLY`] when chips are added as needed, so a chord played on a
    /// lead simply takes more channels. A sampler is not hardware: it takes
    /// [`AUTO_POLY`] notes either way.
    pub fn poly_limit(&self, accurate: bool) -> usize {
        if self.poly > 0 {
            self.poly as usize
        } else if accurate && self.chip != "sampler" {
            1
        } else {
            AUTO_POLY
        }
    }
}

/// Polyphony of a chip instrument without `poly=` when the song is not
/// hardware accurate.
pub const AUTO_POLY: usize = 8;

/// Software envelope runner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EnvStage {
    Attack,
    Decay,
    Sustain,
    Release,
    Done,
}

#[derive(Debug, Clone)]
pub struct EnvState {
    pub stage: EnvStage,
    pub level: f32,
}

impl EnvState {
    pub fn new() -> Self {
        EnvState { stage: EnvStage::Attack, level: 0.0 }
    }

    /// Advance one frame (1/60 s). Returns the level 0..1.
    pub fn step(&mut self, env: &Envelope, gate: bool) -> f32 {
        if env.hardware {
            self.level = if gate { 1.0 } else { 0.0 };
            self.stage = if gate { EnvStage::Sustain } else { EnvStage::Done };
            return self.level;
        }
        let dt = 1.0 / FRAME_HZ;
        if !gate && !matches!(self.stage, EnvStage::Release | EnvStage::Done) {
            self.stage = EnvStage::Release;
        }
        match self.stage {
            EnvStage::Attack => {
                if env.attack <= 0.0 {
                    self.level = 1.0;
                } else {
                    self.level += dt / env.attack;
                }
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = EnvStage::Decay;
                }
            }
            EnvStage::Decay => {
                if env.decay <= 0.0 {
                    self.level = env.sustain;
                } else {
                    // exponential-ish fall to sustain
                    let k = (dt / env.decay * 4.0).min(1.0);
                    self.level += (env.sustain - self.level) * k;
                    if self.level - env.sustain < 0.02 {
                        self.level = env.sustain;
                    }
                }
                if self.level <= env.sustain + 1e-4 {
                    self.stage = if env.sustain <= 0.0 { EnvStage::Done } else { EnvStage::Sustain };
                }
            }
            EnvStage::Sustain => self.level = env.sustain,
            EnvStage::Release => {
                if env.release <= 0.0 {
                    self.level = 0.0;
                } else {
                    let k = (dt / env.release * 4.0).min(1.0);
                    self.level -= self.level * k;
                    if self.level < 0.02 {
                        self.level = 0.0;
                    }
                }
                if self.level <= 0.0 {
                    self.stage = EnvStage::Done;
                }
            }
            EnvStage::Done => self.level = 0.0,
        }
        self.level
    }
}

impl Default for EnvState {
    fn default() -> Self {
        Self::new()
    }
}

/// Per-note overrides from the `.score` effects column.
#[derive(Debug, Clone, Default)]
pub struct NoteEffects {
    /// Arpeggio steps and how many are used (at most 16; a fixed array so a
    /// note-on on the audio thread does not allocate).
    pub arp: Option<([i8; 16], u8)>,
    /// Frames per arpeggio step for this note (`arpspeed=`), over the sound's.
    pub arp_speed: Option<u8>,
    pub slide_semis: Option<f32>,
    pub timbre: Option<u8>,
    pub vib: Option<Vibrato>,
    pub gain: Option<f32>,
}

impl NoteEffects {
    pub fn parse(chip: &str, kind: VoiceKind, effects: &[(String, String)]) -> NoteEffects {
        let mut e = NoteEffects::default();
        for (k, v) in effects {
            match k.as_str() {
                "arp" => {
                    let mut steps = [0i8; 16];
                    let mut n = 0u8;
                    for x in v.split(',').filter_map(|x| x.trim().parse().ok()).take(16) {
                        steps[n as usize] = x;
                        n += 1;
                    }
                    e.arp = Some((steps, n));
                }
                "arpspeed" => e.arp_speed = v.trim().parse::<u8>().ok().map(|s| s.max(1)),
                "slide" => e.slide_semis = v.trim_start_matches('+').parse().ok(),
                "duty" | "wave" | "dist" | "timbre" => e.timbre = parse_timbre(chip, kind, v),
                "vib" => e.vib = Vibrato::parse(v),
                "vol" => e.gain = v.parse().ok(),
                _ => {}
            }
        }
        e
    }
}

/// A sounding voice: its definition reference, note, and macro state.
#[derive(Debug, Clone)]
pub struct ActiveNote {
    pub inst: u32,
    pub key: u8,
    pub vel: u8,
    pub gate: bool,
    pub env: EnvState,
    pub frame: u32,
    pub age: u64,
    /// The first frame, pushed at note-on, has not been rendered yet.
    pub fresh: bool,
    pub effects: NoteEffects,
    /// A kit hit: the sound is the instrument's kit sound for `key`, looked
    /// up each frame (a note-on copies nothing).
    pub kit: bool,
    /// Last state computed by [`ActiveNote::frame`], before the live controls.
    pub state: VoiceState,
    /// Song track the note came from (`u16::MAX`: none), for the live
    /// controllers (bend, mod wheel, volume) the rack keeps per track.
    pub track: u16,
}

impl ActiveNote {
    /// Compute the voice state for the current frame, then advance.
    pub fn frame(&mut self, def: &InstrumentDef) -> VoiceState {
        let sound = self.kit_sound(def);
        let env = sound.map(|s| &s.env).unwrap_or(&def.env);
        let level = self.env.step(env, self.gate);
        let t = self.frame as f32 / FRAME_HZ;

        // pitch
        let hz = if let Some(s) = sound {
            let n = s.sweep_frames.max(1) as f32;
            let f = (self.frame as f32 / n).min(1.0);
            s.hz * (s.hz_end / s.hz).powf(f)
        } else if let Some(fx) = def.fixed_hz {
            fx
        } else {
            let mut semis = self.key as f32 + def.transpose as f32 + def.detune_cents / 100.0;
            let arp: &[i8] = match &self.effects.arp {
                Some((steps, n)) => &steps[..*n as usize],
                None => &def.arp,
            };
            if !arp.is_empty() {
                let speed = self.effects.arp_speed.unwrap_or(def.arp_speed).max(1);
                let step = (self.frame / speed as u32) as usize % arp.len();
                semis += arp[step] as f32;
            }
            if let Some(v) = self.effects.vib.or(def.vib) {
                if t >= v.delay_s {
                    semis += v.depth_semis * (2.0 * std::f32::consts::PI * v.rate_hz * (t - v.delay_s)).sin();
                }
            }
            if let Some(s) = self.effects.slide_semis {
                let glide = (t / 0.12).min(1.0);
                semis += s * glide;
            }
            crate::key_to_hz(semis)
        };

        // timbre
        let timbre = if let Some(s) = sound {
            s.timbre
        } else if let Some(t) = self.effects.timbre {
            t
        } else if !def.duty_seq.is_empty() {
            let step = (self.frame / def.duty_speed.max(1) as u32) as usize;
            def.duty_seq[step.min(def.duty_seq.len() - 1)]
        } else {
            def.timbre
        };

        let vel = self.vel as f32 / 127.0;
        let gain = self.effects.gain.unwrap_or(1.0) * def.gain;
        self.state = VoiceState {
            freq_hz: hz,
            volume: (level * (0.3 + 0.7 * vel) * gain).clamp(0.0, 1.0),
            timbre,
            gate: self.gate && (env.hardware || level > 0.0 || self.frame == 0),
            pulse_width: sound.map(|s| s.pulse_width).unwrap_or(def.pulse_width),
        };
        if env.hardware {
            // hardware ADSR: the chip shapes level; we only pass velocity
            self.state.volume = ((0.3 + 0.7 * vel) * gain).clamp(0.0, 1.0);
        }
        self.frame += 1;
        self.state
    }

    /// The kit sound this note plays (None for a melodic note).
    pub fn kit_sound<'a>(&self, def: &'a InstrumentDef) -> Option<&'a KitSound> {
        if self.kit {
            def.kit.as_ref().and_then(|k| k.sound(self.key))
        } else {
            None
        }
    }

    pub fn finished(&self) -> bool {
        matches!(self.env.stage, EnvStage::Done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_arpspeed_overrides_the_sounds() {
        let p = |s: &str| s.split_once('=').map(|(a, b)| (a.to_string(), b.to_string())).unwrap();
        let d = InstrumentDef::from_params(0, "a", &[p("chip=nes"), p("voice=pulse"), p("arp=0,12"), p("arpspeed=3")]).unwrap();
        let hz = |effects: &[(String, String)]| {
            let mut n = ActiveNote { inst: 0, key: 60, vel: 100, gate: true, env: EnvState::new(), frame: 0, age: 0, fresh: false, effects: NoteEffects::parse("nes", VoiceKind::Pulse, effects), kit: false, state: VoiceState::default(), track: 0 };
            (0..4).map(|_| n.frame(&d).freq_hz.round() as u32).collect::<Vec<u32>>()
        };
        assert_eq!(hz(&[]), vec![262, 262, 262, 523], "the sound's speed: a step every 3 frames");
        assert_eq!(hz(&[p("arpspeed=1")]), vec![262, 523, 262, 523], "the note's: every frame");
    }

    #[test]
    fn parses_instrument() {
        let p = |s: &str| s.split_once('=').map(|(a, b)| (a.to_string(), b.to_string())).unwrap();
        let params = vec![p("chip=nes"), p("voice=pulse"), p("duty=25"), p("env=0,0.1,0.5,0.1"), p("vib=5/0.3/0.2"), p("arp=0,4,7")];
        let d = InstrumentDef::from_params(0, "lead", &params).unwrap();
        assert_eq!(d.chip, "nes");
        assert_eq!(d.kind, VoiceKind::Pulse);
        assert_eq!(d.timbre, 1);
        assert_eq!(d.env.sustain, 0.5);
        assert_eq!(d.vib.unwrap().rate_hz, 5.0);
        assert_eq!(d.arp, vec![0, 4, 7]);
        let sid = InstrumentDef::from_params(1, "s", &[p("chip=c64"), p("wave=saw+pulse"), p("adsr=0,8,10,8")]).unwrap();
        assert_eq!(sid.timbre, 6);
        assert!(sid.env.hardware);
        assert_eq!(sid.voice_params, vec![("adsr".to_string(), "0,8,10,8".to_string())]);
        assert!(InstrumentDef::from_params(2, "gm", &[p("sf2=gm")]).is_none());
    }

    #[test]
    fn envelope_runs() {
        let env = Envelope::parse("0,0.1,0.5,0.1").unwrap();
        let mut e = EnvState::new();
        assert_eq!(e.step(&env, true), 1.0);
        for _ in 0..30 {
            e.step(&env, true);
        }
        assert!((e.level - 0.5).abs() < 0.05);
        for _ in 0..60 {
            e.step(&env, false);
        }
        assert!(e.finished_or_zero());
    }

    impl EnvState {
        fn finished_or_zero(&self) -> bool {
            self.level == 0.0
        }
    }
}
