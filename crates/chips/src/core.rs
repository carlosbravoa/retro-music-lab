//! The contract every chip core implements. A core is a register-level model
//! of one physical chip: it owns N voices, each driven by a [`VoiceState`]
//! that the generic instrument layer updates a few hundred times per second.
//! Cores do no envelopes, vibrato or arpeggios themselves (except SID's
//! hardware ADSR); they only turn voice state into authentic waveforms.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VoiceKind {
    /// Square/pulse with selectable duty (NES, GB, SID pulse).
    Pulse,
    /// NES triangle: fixed volume, 32-step.
    Triangle,
    /// GB wavetable (4-bit × 32 samples).
    Wave,
    /// LFSR noise (NES, GB, POKEY poly, SID noise).
    Noise,
    /// POKEY channel: any of its distortions/polys, selected by `timbre`.
    Pokey,
    /// SID voice: tri/saw/pulse/noise with hardware ADSR, ring/sync, filter.
    Sid,
    /// Sampler voice: plays a WAV at a speed set by `freq_hz` against the
    /// sample's root pitch.
    Sample,
    /// NES delta-modulation channel: 1-bit DPCM at one of 16 hardware rates,
    /// or 7-bit direct PCM (`timbre` 0 = DPCM, 1 = PCM).
    Dpcm,
}

/// What the instrument layer asks of a voice. Cores quantize to their real
/// register resolution (e.g. 11-bit timers, 4-bit volume).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceState {
    /// Desired pitch in Hz. For noise voices this is a "pitch" the core maps to
    /// its nearest noise period (higher = brighter). 0 = no pitch change.
    pub freq_hz: f32,
    /// 0.0..=1.0; cores quantize (4-bit on NES/GB/POKEY). 0 = silent.
    pub volume: f32,
    /// Chip-specific timbre index:
    /// Pulse: duty 0..3 (12.5/25/50/75 %), GB uses the same 4.
    /// Noise: 0 = long/white, 1 = short/periodic (NES mode bit, GB 7-bit).
    /// Pokey: distortion 0..7 as in AUDC bits 5-7 (0=17-bit poly, 2=5+4 poly,
    ///        4=4-bit poly, 5/7 (ish)=pure tone, 6=5-bit poly, 1/3=5-bit...).
    /// Sid: waveform bits 0x1 tri, 0x2 saw, 0x4 pulse, 0x8 noise (combinable).
    /// Wave: wavetable preset index.
    pub timbre: u8,
    /// Gate on = key held. SID starts its ADSR on the rising edge and releases
    /// on the falling edge; other chips just mute when false.
    pub gate: bool,
    /// Pulse width 0.0..1.0 for SID (12-bit); ignored elsewhere.
    pub pulse_width: f32,
}

impl Default for VoiceState {
    fn default() -> Self {
        VoiceState { freq_hz: 0.0, volume: 0.0, timbre: 2, gate: false, pulse_width: 0.5 }
    }
}

pub trait ChipCore: Send {
    /// `nes`, `gameboy`, `c64`, `atari`.
    fn name(&self) -> &'static str;
    fn sample_rate(&self) -> u32;
    /// Fixed list of voices, in hardware order.
    fn voices(&self) -> &[VoiceKind];
    /// Push the full state of a voice. Called whenever anything changes, at
    /// least once per render block, so cores may just copy it.
    fn set_voice(&mut self, voice: usize, state: &VoiceState);
    /// Chip-specific extra parameter for a voice or the whole chip (voice =
    /// usize::MAX). Unknown keys are ignored. Examples: SID `adsr=0,9,0,9`,
    /// `filter=lp`, `cutoff=0.5`, `res=0.7`, `ring=1`, `sync=1`; POKEY `clock=64k`,
    /// `pair=1` (16-bit with the next channel); GB `wave=0..` or `wave=0123456789abcdef...`,
    /// `pan=l|r|c`; NES nothing yet.
    fn set_param(&mut self, voice: usize, key: &str, value: &str);
    /// Attach the sample a voice plays next (sampler voices; NES DPCM), or
    /// None to detach it. Called by the rack at note-on before the first
    /// `set_voice`; the voice starts the sample from its beginning. Cores
    /// without sample voices ignore it. Only clones `Arc`s: no allocation.
    fn set_sample(&mut self, _voice: usize, _sample: Option<&crate::instrument::SampleSlot>) {}
    /// The voice's sample has played to its end (or it has none): the rack
    /// frees the note even if its envelope is still open.
    fn voice_done(&self, _voice: usize) -> bool {
        false
    }
    /// The core as the NES model, for the NSF export's register log (None
    /// for every other chip).
    fn as_nes(&mut self) -> Option<&mut crate::cores::nes::Nes> {
        None
    }
    /// Silence everything immediately and reset state.
    fn reset(&mut self);
    /// Add `out.len()/2` stereo frames (interleaved, -1..1) into `out`.
    /// Mono chips write the same value to both channels. Loudness: a single
    /// full-volume pulse voice should peak around 0.25 so four voices sum below 1.
    fn render_add(&mut self, out: &mut [f32]);
}

/// Shared helper: a phase accumulator run at the chip's native clock, averaged
/// into output samples ("box" decimation). Good enough band-limiting for M1
/// and keeps every core's timing exactly in native clock cycles.
pub struct Decimator {
    pub native_hz: f64,
    pub out_hz: f64,
    /// Native cycles per output sample.
    pub step: f64,
    acc: f64,
}

impl Decimator {
    pub fn new(native_hz: f64, out_hz: u32) -> Self {
        Decimator { native_hz, out_hz: out_hz as f64, step: native_hz / out_hz as f64, acc: 0.0 }
    }
    /// How many whole native cycles to run for the next output sample.
    pub fn cycles_for_next_sample(&mut self) -> u32 {
        self.acc += self.step;
        let n = self.acc.floor();
        self.acc -= n;
        n as u32
    }
}
