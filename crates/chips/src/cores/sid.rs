//! Commodore 64 SID (MOS 6581 flavour) driven as a three-voice synth.
//! Clean-room, register-level model written from the public register
//! description; no reSID code.
//!
//! Per voice: a 24-bit phase accumulator stepped by the 16-bit frequency
//! register at the PAL clock (985,248 Hz; f = Fn * clock / 2^24), the four
//! hardware waveforms derived from it (triangle from bits 22..11 folded by the
//! MSB, sawtooth from the top 12 bits, pulse from a 12-bit compare, noise from
//! a 23-bit LFSR clocked on the rising edge of accumulator bit 19), hard sync
//! and ring modulation from the previous voice (voice 0 takes voice 2), and
//! the hardware ADSR: an 8-bit level driven by a rate counter with the 6581's
//! sixteen rate periods, linear attack, and the piecewise exponential
//! decay/release (level steps slow down 2, 4, 8, 16 and 30 times below 93,
//! 54, 26, 14 and 6).
//!
//! Chip-wide: a 4-bit master volume and a 2-pole state-variable filter with
//! summable lp/bp/hp outputs, an 11-bit cutoff register and a 4-bit
//! resonance. The filter is integrated trapezoidally, so it is stable at any
//! cutoff and resonance; its output soft-saturates when a resonance peak gets
//! out of hand, roughly like the real chip's op-amp does.
//!
//! Timing. The accumulators advance in exact native clock counts, but the
//! per-clock loop is replaced by arithmetic: over a chunk of n clocks the
//! accumulator moves by Fn * n, the noise clocks in the chunk are the number
//! of bit-19 rising edges crossed, and a sync source's MSB rising edge is
//! located to the exact clock so the slave restarts at the right phase. Each
//! output sample is the box average of [`OVERSAMPLE`] such chunks whose
//! lengths come from the shared [`Decimator`]: pitch is exact, and the
//! envelope and the filter run at `OVERSAMPLE` times the output rate.
//!
//! Approximations: combined waveforms are the bitwise AND of the selected
//! waveforms (the real chip's combined tables are messier); the cutoff curve
//! is a smooth 30 Hz..12 kHz square law instead of a measured 6581 curve; the
//! resonance reaches Q ~ 8 (a real 6581 barely passes Q 1.7); a sync source
//! that is itself hard-synced within the same chunk is treated as unsynced
//! for that chunk. Two envelope quirks are deliberately not reproduced:
//! raising the sustain above the current level holds instead of decaying to
//! zero, and re-gating at level 255 goes to decay instead of wrapping to
//! silence. `reset` keeps the configuration set through `set_param` (ADSR,
//! sync, ring, filter routing, filter mode/cutoff/resonance, volume) and only
//! clears phases, envelopes, filter state and gates.

use crate::core::{ChipCore, Decimator, VoiceKind, VoiceState};

/// PAL C64 system clock.
pub const CLOCK_HZ: f64 = 985_248.0;

const VOICES: [VoiceKind; 3] = [VoiceKind::Sid; 3];

/// Waveform evaluations (and envelope/filter steps) per output sample.
const OVERSAMPLE: u32 = 4;
/// One voice at envelope 255 and master volume 15 swings +-0.25.
const VOICE_SCALE: f32 = 0.25;

const ACC_MASK: u64 = (1 << 24) - 1;
/// Accumulator MSB: hard-sync and ring-modulation source bit.
const ACC_MSB: u64 = 1 << 23;
/// The noise shift register clocks on this bit's rising edge.
const NOISE_CLOCK_BIT: u64 = 1 << 19;
const LFSR_MASK: u32 = (1 << 23) - 1;
/// Power-on value of the noise shift register.
const LFSR_SEED: u32 = 0x7f_fff8;

/// Clocks per envelope rate tick for registers 0..15. These are the periods of
/// the chip's 15-bit rate counter, i.e. the datasheet's 2, 8, 16, 24, 38, 56,
/// 68, 80, 100, 250, 500, 800, 1000, 3000, 5000 and 8000 ms attack times
/// divided by 256 steps (the first is really 2.3 ms). Decay and release reuse
/// them; their 3x longer times come from the exponential step table.
const RATE_PERIOD: [u32; 16] =
    [9, 32, 63, 95, 149, 220, 267, 313, 392, 977, 1954, 3126, 3907, 11720, 19532, 31251];
/// Attack 0 (2 ms), decay 8 (300 ms), sustain 10, release 8 (300 ms).
const DEFAULT_ADSR: [u8; 4] = [0, 8, 10, 8];

/// Cutoff register 0 and 2047 in Hz (square-law curve in between).
const FILTER_FC_MIN: f32 = 30.0;
const FILTER_FC_SPAN: f32 = 11_970.0;
/// Resonance 0 is a Butterworth Q; register 15 is 2^3.5 times that (Q ~ 8).
const FILTER_Q_MIN: f32 = 0.707;
const FILTER_Q_OCTAVES: f32 = 3.5;
/// Filter output soft-saturation: linear up to +-KNEE voice units, asymptote +-MAX.
const FILTER_SAT_KNEE: f32 = 2.0;
const FILTER_SAT_MAX: f32 = 3.0;
/// Filter state below this is flushed to zero (keeps denormals out of the loop).
const FILTER_FLUSH: f32 = 1e-20;

const MODE_LP: u8 = 1;
const MODE_BP: u8 = 2;
const MODE_HP: u8 = 4;

// ---------------------------------------------------------------------------
// Envelope generator
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnvState {
    Attack,
    DecaySustain,
    Release,
}

#[derive(Debug, Clone, Copy)]
struct Envelope {
    /// Attack, decay, sustain, release registers, 0..15.
    adsr: [u8; 4],
    state: EnvState,
    /// 8-bit envelope level.
    level: u8,
    /// Frozen at zero until the next gate-on (hardware behaviour).
    hold_zero: bool,
    /// Clocks counted towards the next rate tick.
    rate_counter: u32,
    /// Clocks per rate tick in the current phase.
    rate_period: u32,
    /// Rate ticks counted towards the next level step in decay/release.
    exp_counter: u8,
    /// Rate ticks per level step in decay/release: 1, 2, 4, 8, 16 or 30.
    exp_period: u8,
}

impl Envelope {
    const fn new() -> Self {
        Envelope {
            adsr: DEFAULT_ADSR,
            state: EnvState::Release,
            level: 0,
            hold_zero: true,
            rate_counter: 0,
            rate_period: RATE_PERIOD[DEFAULT_ADSR[3] as usize],
            exp_counter: 0,
            exp_period: 1,
        }
    }

    /// Level 0, frozen, as after a chip reset. Keeps the ADSR registers.
    fn reset(&mut self) {
        let adsr = self.adsr;
        *self = Envelope::new();
        self.set_adsr(adsr);
    }

    fn set_adsr(&mut self, adsr: [u8; 4]) {
        self.adsr = [adsr[0] & 15, adsr[1] & 15, adsr[2] & 15, adsr[3] & 15];
        self.reload_period();
        self.fold_counter();
    }

    fn sustain_level(&self) -> u8 {
        self.adsr[2] * 17
    }

    /// Pick the rate period of the current phase.
    fn reload_period(&mut self) {
        let reg = match self.state {
            EnvState::Attack => 0,
            EnvState::DecaySustain => 1,
            EnvState::Release => 3,
        };
        self.rate_period = RATE_PERIOD[self.adsr[reg] as usize];
    }

    /// After a register or gate change from outside: fold the counter into
    /// the new period so a shorter period never fires a burst of ticks (nor
    /// do we reproduce the 6581's up-to-32 ms "ADSR delay bug"). Not used
    /// for the attack-to-decay switch inside `clock`, where the counter still
    /// holds unspent cycles.
    fn fold_counter(&mut self) {
        self.rate_counter %= self.rate_period;
    }

    fn gate_on(&mut self) {
        self.state = EnvState::Attack;
        self.hold_zero = false;
        self.reload_period();
        self.fold_counter();
    }

    fn gate_off(&mut self) {
        self.state = EnvState::Release;
        self.reload_period();
        self.fold_counter();
    }

    /// Run `cycles` clocks.
    #[inline]
    fn clock(&mut self, cycles: u32) {
        if self.hold_zero {
            return;
        }
        self.rate_counter += cycles;
        while self.rate_counter >= self.rate_period {
            self.rate_counter -= self.rate_period;
            self.rate_tick();
            if self.hold_zero {
                self.rate_counter %= self.rate_period;
                break;
            }
        }
    }

    /// One rate-counter period elapsed.
    fn rate_tick(&mut self) {
        if self.state != EnvState::Attack {
            self.exp_counter += 1;
            if self.exp_counter < self.exp_period {
                return;
            }
        }
        self.exp_counter = 0;
        match self.state {
            EnvState::Attack => {
                self.level = self.level.saturating_add(1);
                if self.level == 0xff {
                    self.state = EnvState::DecaySustain;
                    self.reload_period();
                }
            }
            EnvState::DecaySustain => {
                if self.level > self.sustain_level() {
                    self.level -= 1;
                }
            }
            EnvState::Release => {
                if self.level > 0 {
                    self.level -= 1;
                }
            }
        }
        // The exponential step period changes as the level passes these
        // values (in either direction, since the level moves one step at a time).
        self.exp_period = match self.level {
            0xff => 1,
            0x5d => 2,
            0x36 => 4,
            0x1a => 8,
            0x0e => 16,
            0x06 => 30,
            0x00 => {
                self.hold_zero = true;
                1
            }
            _ => self.exp_period,
        };
    }
}

// ---------------------------------------------------------------------------
// Oscillator helpers
// ---------------------------------------------------------------------------

/// Number of rising edges of `bit` among the values `start + freq * j`,
/// j = 1..=steps (unwrapped arithmetic; valid for any power-of-two bit).
#[inline]
fn count_rising_edges(start: u64, freq: u64, steps: u64, bit: u64) -> u64 {
    let period = bit << 1;
    (start + bit + freq * steps) / period - (start + bit) / period
}

/// 1-based index of the last j in 1..=steps at which `start + freq * j` has a
/// rising edge of `bit`, or 0 if there is none.
#[inline]
fn last_rising_edge(start: u64, freq: u64, steps: u64, bit: u64) -> u64 {
    if freq == 0 || steps == 0 {
        return 0;
    }
    let period = bit << 1;
    let before = (start + bit) / period;
    let after = (start + bit + freq * steps) / period;
    if after == before {
        return 0;
    }
    // First value of the last crossing with the bit set; it is > start.
    let boundary = after * period - bit;
    (boundary - start).div_ceil(freq)
}

/// One step of the 23-bit noise LFSR (taps 22 and 17).
#[inline]
fn step_lfsr(lfsr: u32) -> u32 {
    let bit0 = ((lfsr >> 22) ^ (lfsr >> 17)) & 1;
    ((lfsr << 1) & LFSR_MASK) | bit0
}

/// 12-bit noise output: LFSR bits 20, 18, 14, 11, 9, 5, 2, 0 as the top 8 bits.
#[inline]
fn noise_output(lfsr: u32) -> u32 {
    let b = |i: u32| (lfsr >> i) & 1;
    (b(20) << 11)
        | (b(18) << 10)
        | (b(14) << 9)
        | (b(11) << 8)
        | (b(9) << 7)
        | (b(5) << 6)
        | (b(2) << 5)
        | (b(0) << 4)
}

/// 16-bit frequency register closest to `hz`; None means "no pitch change".
fn frequency_register(hz: f32) -> Option<u32> {
    if !(hz.is_finite() && hz > 0.0) {
        return None;
    }
    Some((hz as f64 * 16_777_216.0 / CLOCK_HZ).round().clamp(0.0, 65_535.0) as u32)
}

/// A hard-sync source as seen from a slave over the current chunk: the
/// accumulator at chunk start, its frequency register, and the clock (1-based,
/// 0 = none) at which the source itself was restarted in the chunk.
#[derive(Clone, Copy)]
struct SyncSource {
    start: u64,
    freq: u64,
    reset_at: u64,
}

impl SyncSource {
    /// Clock (1-based) of the source's last MSB rising edge in a chunk of `n`
    /// clocks, 0 if none.
    #[inline]
    fn last_msb_rise(&self, n: u64) -> u64 {
        if self.reset_at != 0 {
            let j = last_rising_edge(0, self.freq, n - self.reset_at, ACC_MSB);
            if j != 0 {
                return self.reset_at + j;
            }
            last_rising_edge(self.start, self.freq, self.reset_at, ACC_MSB)
        } else {
            last_rising_edge(self.start, self.freq, n, ACC_MSB)
        }
    }
}

// ---------------------------------------------------------------------------
// Voice
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct Voice {
    /// 16-bit frequency register.
    freq: u32,
    /// 12-bit pulse width register.
    pw: u32,
    /// Waveform bits: 1 tri, 2 saw, 4 pulse, 8 noise.
    wave: u8,
    gate: bool,
    sync: bool,
    ring: bool,
    /// Routed through the filter.
    filt: bool,
    /// Instrument-layer gain 0..1 (not a hardware control).
    gain: f32,
    /// 24-bit phase accumulator.
    acc: u64,
    /// 23-bit noise shift register.
    lfsr: u32,
    env: Envelope,
    /// Accumulator at the start of the current chunk (for sync slaves).
    chunk_start: u64,
    /// 1-based clock within the current chunk at which hard sync restarted
    /// this voice, 0 if it did not.
    reset_at: u64,
}

impl Voice {
    const fn new() -> Self {
        Voice {
            freq: 0,
            pw: 2048,
            wave: 0,
            gate: false,
            sync: false,
            ring: false,
            filt: false,
            gain: 0.0,
            acc: 0,
            lfsr: LFSR_SEED,
            env: Envelope::new(),
            chunk_start: 0,
            reset_at: 0,
        }
    }

    /// Clear phases and the envelope, keep the registers.
    fn reset(&mut self) {
        self.acc = 0;
        self.lfsr = LFSR_SEED;
        self.chunk_start = 0;
        self.reset_at = 0;
        self.gate = false;
        self.env.reset();
    }

    fn sync_source(&self) -> SyncSource {
        SyncSource { start: self.chunk_start, freq: self.freq as u64, reset_at: self.reset_at }
    }

    /// Advance the accumulator and the noise register by `n` clocks, honouring
    /// hard sync from `source`.
    #[inline]
    fn advance(&mut self, n: u64, source: SyncSource) {
        self.chunk_start = self.acc;
        let f = self.freq as u64;
        let reset_at = if self.sync { source.last_msb_rise(n) } else { 0 };
        let noise_clocks = if reset_at != 0 {
            let c = count_rising_edges(self.acc, f, reset_at, NOISE_CLOCK_BIT)
                + count_rising_edges(0, f, n - reset_at, NOISE_CLOCK_BIT);
            self.acc = (f * (n - reset_at)) & ACC_MASK;
            c
        } else {
            let c = count_rising_edges(self.acc, f, n, NOISE_CLOCK_BIT);
            self.acc = (self.acc + f * n) & ACC_MASK;
            c
        };
        self.reset_at = reset_at;
        // Normally 0 or 1 per chunk; the cap only matters at absurd sample rates.
        for _ in 0..noise_clocks.min(64) {
            self.lfsr = step_lfsr(self.lfsr);
        }
    }

    /// 12-bit waveform output for the current accumulator state;
    /// `ring_acc` is the ring-modulation source's accumulator.
    #[inline]
    fn output(&self, ring_acc: u64) -> u32 {
        let mut out = 0xfff;
        if self.wave & 1 != 0 {
            let fold = if self.ring { self.acc ^ ring_acc } else { self.acc };
            let a = if fold & ACC_MSB != 0 { !self.acc } else { self.acc };
            out &= ((a >> 11) & 0xfff) as u32;
        }
        if self.wave & 2 != 0 {
            out &= (self.acc >> 12) as u32;
        }
        if self.wave & 4 != 0 {
            out &= if (self.acc >> 12) as u32 >= self.pw { 0xfff } else { 0 };
        }
        if self.wave & 8 != 0 {
            out &= noise_output(self.lfsr);
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Filter
// ---------------------------------------------------------------------------

/// Two-pole state-variable filter, trapezoidal integration (stable for any
/// cutoff below Nyquist and any positive damping), lp/bp/hp outputs summed
/// according to `mode`.
#[derive(Debug, Clone, Copy)]
struct Filter {
    /// Rate at which `process` is called.
    rate: f32,
    mode: u8,
    /// 11-bit cutoff register.
    cutoff: u16,
    /// 4-bit resonance register.
    res: u8,
    /// Damping 1/Q and the integration coefficients.
    k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    /// Integrator states.
    ic1: f32,
    ic2: f32,
}

impl Filter {
    fn new(rate: f32) -> Self {
        let mut f = Filter {
            rate: rate.max(1.0),
            mode: MODE_LP,
            cutoff: 2047,
            res: 0,
            k: 0.0,
            a1: 0.0,
            a2: 0.0,
            a3: 0.0,
            ic1: 0.0,
            ic2: 0.0,
        };
        f.update();
        f
    }

    fn cutoff_hz(&self) -> f32 {
        let x = self.cutoff as f32 / 2047.0;
        FILTER_FC_MIN + FILTER_FC_SPAN * x * x
    }

    fn q(&self) -> f32 {
        FILTER_Q_MIN * (FILTER_Q_OCTAVES * self.res as f32 / 15.0).exp2()
    }

    fn update(&mut self) {
        let fc = self.cutoff_hz().min(self.rate * 0.45);
        let g = (core::f32::consts::PI * fc / self.rate).tan();
        let k = 1.0 / self.q();
        self.k = k;
        self.a1 = 1.0 / (1.0 + g * (g + k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    fn set_cutoff(&mut self, unit: f32) {
        self.cutoff = (unit * 2047.0).round() as u16;
        self.update();
    }

    fn set_resonance(&mut self, unit: f32) {
        self.res = (unit * 15.0).round() as u8;
        self.update();
    }

    fn set_mode(&mut self, mode: u8) {
        self.mode = mode & 7;
    }

    fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }

    #[inline]
    fn process(&mut self, v0: f32) -> f32 {
        let v3 = v0 - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        if self.ic1.abs() < FILTER_FLUSH {
            self.ic1 = 0.0;
        }
        if self.ic2.abs() < FILTER_FLUSH {
            self.ic2 = 0.0;
        }
        let mut y = 0.0;
        if self.mode & MODE_LP != 0 {
            y += v2;
        }
        if self.mode & MODE_BP != 0 {
            y += v1;
        }
        if self.mode & MODE_HP != 0 {
            y += v0 - self.k * v1 - v2;
        }
        saturate(y)
    }

    /// Belt and braces: a non-finite state could only come from a non-finite
    /// input, but it must never survive a render call.
    fn sanitize(&mut self) {
        if !(self.ic1.is_finite() && self.ic2.is_finite()) {
            self.reset();
        }
    }
}

/// Linear up to the knee, then a smooth 1/(1+x) approach to the asymptote.
#[inline]
fn saturate(y: f32) -> f32 {
    let a = y.abs();
    if a <= FILTER_SAT_KNEE {
        return y;
    }
    let s = (a - FILTER_SAT_KNEE) / (FILTER_SAT_MAX - FILTER_SAT_KNEE);
    (FILTER_SAT_KNEE + (FILTER_SAT_MAX - FILTER_SAT_KNEE) * s / (1.0 + s)).copysign(y)
}

// ---------------------------------------------------------------------------
// Parameter parsing
// ---------------------------------------------------------------------------

fn parse_unit(s: &str) -> Option<f32> {
    let x: f32 = s.trim().parse().ok()?;
    if x.is_finite() {
        Some(x.clamp(0.0, 1.0))
    } else {
        None
    }
}

fn parse_bool(s: &str) -> Option<bool> {
    let s = s.trim();
    if ["1", "on", "true", "yes"].iter().any(|t| s.eq_ignore_ascii_case(t)) {
        Some(true)
    } else if ["0", "off", "false", "no"].iter().any(|t| s.eq_ignore_ascii_case(t)) {
        Some(false)
    } else {
        None
    }
}

/// `lp`, `bp`, `hp`, `notch`, combined with `+` (or `,`, `|`, `/`, space),
/// `off`/`none`, or the 3-bit register value.
fn parse_mode(s: &str) -> Option<u8> {
    let s = s.trim();
    if let Ok(n) = s.parse::<u8>() {
        return (n <= 7).then_some(n);
    }
    let mut mode = 0u8;
    let mut any = false;
    for tok in s.split(|c: char| c == '+' || c == ',' || c == '|' || c == '/' || c.is_whitespace()) {
        if tok.is_empty() {
            continue;
        }
        any = true;
        const NAMES: [(&str, u8); 11] = [
            ("lp", MODE_LP),
            ("low", MODE_LP),
            ("lowpass", MODE_LP),
            ("bp", MODE_BP),
            ("band", MODE_BP),
            ("bandpass", MODE_BP),
            ("hp", MODE_HP),
            ("high", MODE_HP),
            ("highpass", MODE_HP),
            ("notch", MODE_LP | MODE_HP),
            ("off", 0),
        ];
        let bits = NAMES.iter().find(|(name, _)| tok.eq_ignore_ascii_case(name)).map(|(_, b)| *b);
        mode |= bits.or_else(|| tok.eq_ignore_ascii_case("none").then_some(0))?;
    }
    any.then_some(mode)
}

/// `a,d,s,r` with four values 0..15 (separators `,`, `/`, space).
fn parse_adsr(s: &str) -> Option<[u8; 4]> {
    let mut out = [0u8; 4];
    let mut n = 0;
    for tok in s.split(|c: char| c == ',' || c == '/' || c.is_whitespace()) {
        if tok.is_empty() {
            continue;
        }
        if n == 4 {
            return None;
        }
        out[n] = tok.parse::<u8>().ok()?.min(15);
        n += 1;
    }
    (n == 4).then_some(out)
}

// ---------------------------------------------------------------------------
// The chip
// ---------------------------------------------------------------------------

pub struct Sid {
    sample_rate: u32,
    dec: Decimator,
    voices: [Voice; 3],
    filter: Filter,
    /// 4-bit master volume as 0..1.
    master_vol: f32,
    /// DC blocker state (the real chip's output is AC-coupled).
    dc_x: f32,
    dc_y: f32,
}

impl Sid {
    pub fn new(sample_rate: u32) -> Self {
        let sub_rate = sample_rate.max(1).saturating_mul(OVERSAMPLE);
        Sid {
            sample_rate,
            dec: Decimator::new(CLOCK_HZ, sub_rate),
            voices: [Voice::new(); 3],
            filter: Filter::new(sub_rate as f32),
            master_vol: 1.0,
            dc_x: 0.0,
            dc_y: 0.0,
        }
    }

    /// Voice indices a `set_param` call addresses: one voice, or all three
    /// for the chip-wide `usize::MAX`.
    fn targets(&self, voice: usize) -> std::ops::Range<usize> {
        if voice < self.voices.len() {
            voice..voice + 1
        } else {
            0..self.voices.len()
        }
    }

    /// Advance everything by one chunk of `n` clocks and return the mix in
    /// voice units (one voice at full level is +-1).
    #[inline]
    fn step(&mut self, n: u64) -> f32 {
        let v = &mut self.voices;
        // Accumulators. Voice i syncs to voice i-1; voice 0 to voice 2, whose
        // trajectory in this chunk is taken as not itself synced.
        let src = SyncSource { start: v[2].acc, freq: v[2].freq as u64, reset_at: 0 };
        v[0].advance(n, src);
        let src = v[0].sync_source();
        v[1].advance(n, src);
        let src = v[1].sync_source();
        v[2].advance(n, src);
        // Envelopes and waveforms.
        let accs = [v[0].acc, v[1].acc, v[2].acc];
        let cycles = n as u32;
        let mut direct = 0.0f32;
        let mut filtered = 0.0f32;
        for (i, voice) in v.iter_mut().enumerate() {
            voice.env.clock(cycles);
            let level = voice.env.level;
            if level == 0 || voice.wave == 0 || voice.gain <= 0.0 {
                continue;
            }
            let wave = voice.output(accs[(i + 2) % 3]) as i32 - 2048;
            let s = wave as f32 * (1.0 / 2048.0) * (level as f32 * (1.0 / 255.0)) * voice.gain;
            if voice.filt {
                filtered += s;
            } else {
                direct += s;
            }
        }
        direct + self.filter.process(filtered)
    }
}

impl ChipCore for Sid {
    fn name(&self) -> &'static str {
        "c64"
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn voices(&self) -> &[VoiceKind] {
        &VOICES
    }

    fn set_voice(&mut self, voice: usize, state: &VoiceState) {
        let Some(v) = self.voices.get_mut(voice) else { return };
        if let Some(f) = frequency_register(state.freq_hz) {
            v.freq = f;
        }
        v.gain = if state.volume.is_finite() { state.volume.clamp(0.0, 1.0) } else { 0.0 };
        v.wave = state.timbre & 0x0f;
        v.pw = if state.pulse_width.is_finite() {
            (state.pulse_width.clamp(0.0, 1.0) * 4095.0).round() as u32
        } else {
            2048
        };
        if state.gate != v.gate {
            v.gate = state.gate;
            if state.gate {
                v.env.gate_on();
            } else {
                v.env.gate_off();
            }
        }
    }

    fn set_param(&mut self, voice: usize, key: &str, value: &str) {
        let targets = self.targets(voice);
        match key.trim() {
            "vol" | "volume" => {
                if let Some(x) = parse_unit(value) {
                    self.master_vol = (x * 15.0).round() / 15.0;
                }
            }
            "fmode" | "mode" | "filtermode" => {
                if let Some(m) = parse_mode(value) {
                    self.filter.set_mode(m);
                }
            }
            "cutoff" | "fc" => {
                if let Some(x) = parse_unit(value) {
                    self.filter.set_cutoff(x);
                }
            }
            "res" | "resonance" => {
                if let Some(x) = parse_unit(value) {
                    self.filter.set_resonance(x);
                }
            }
            // `filter=1|0` routes the voice(s); `filter=lp+hp` also sets the mode.
            "filter" | "filt" => {
                if let Some(b) = parse_bool(value) {
                    for i in targets {
                        self.voices[i].filt = b;
                    }
                } else if let Some(m) = parse_mode(value) {
                    self.filter.set_mode(m);
                    for i in targets {
                        self.voices[i].filt = m != 0;
                    }
                }
            }
            "adsr" | "env" => {
                if let Some(adsr) = parse_adsr(value) {
                    for i in targets {
                        self.voices[i].env.set_adsr(adsr);
                    }
                }
            }
            k @ ("attack" | "decay" | "sustain" | "release") => {
                if let Some(x) = value.trim().parse::<u8>().ok().filter(|x| *x <= 15) {
                    let reg = match k {
                        "attack" => 0,
                        "decay" => 1,
                        "sustain" => 2,
                        _ => 3,
                    };
                    for i in targets {
                        let mut adsr = self.voices[i].env.adsr;
                        adsr[reg] = x;
                        self.voices[i].env.set_adsr(adsr);
                    }
                }
            }
            "sync" => {
                if let Some(b) = parse_bool(value) {
                    for i in targets {
                        self.voices[i].sync = b;
                    }
                }
            }
            "ring" => {
                if let Some(b) = parse_bool(value) {
                    for i in targets {
                        self.voices[i].ring = b;
                    }
                }
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        for v in &mut self.voices {
            v.reset();
        }
        self.filter.reset();
        self.dc_x = 0.0;
        self.dc_y = 0.0;
    }

    fn render_add(&mut self, out: &mut [f32]) {
        let scale = VOICE_SCALE * self.master_vol / OVERSAMPLE as f32;
        for frame in out.chunks_exact_mut(2) {
            let mut sum = 0.0f32;
            for _ in 0..OVERSAMPLE {
                let n = self.dec.cycles_for_next_sample() as u64;
                sum += self.step(n);
            }
            let x = sum * scale;
            // one-pole high-pass at ~8 Hz removes the DC of narrow pulses
            // and combined waveforms
            let v = x - self.dc_x + 0.999 * self.dc_y;
            self.dc_x = x;
            self.dc_y = v;
            frame[0] += v;
            frame[1] += v;
        }
        self.filter.sanitize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    /// Render block: 10 ms, like a 100 Hz instrument-layer update.
    const BLOCK: usize = 480;

    fn vs(freq_hz: f32, timbre: u8, gate: bool, pulse_width: f32) -> VoiceState {
        VoiceState { freq_hz, volume: 1.0, timbre, gate, pulse_width }
    }

    fn ms(n: usize) -> usize {
        RATE as usize * n / 1000
    }

    /// Render `frames` frames in 10 ms blocks, re-pushing `states` before each
    /// block the way the rack does. Returns the left channel (asserting mono).
    fn render(sid: &mut Sid, states: &[(usize, VoiceState)], frames: usize) -> Vec<f32> {
        let mut mono = Vec::with_capacity(frames);
        let mut buf = vec![0.0f32; BLOCK * 2];
        let mut done = 0;
        while done < frames {
            let n = (frames - done).min(BLOCK);
            for (v, s) in states {
                sid.set_voice(*v, s);
            }
            let out = &mut buf[..n * 2];
            out.fill(0.0);
            sid.render_add(out);
            for f in out.chunks_exact(2) {
                assert_eq!(f[0], f[1], "mono");
                mono.push(f[0]);
            }
            done += n;
        }
        mono
    }

    fn zero_cross_hz(sig: &[f32]) -> f64 {
        let crossings = sig.windows(2).filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0)).count();
        crossings as f64 / 2.0 * RATE as f64 / sig.len() as f64
    }

    fn rms(sig: &[f32]) -> f64 {
        (sig.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>() / sig.len() as f64).sqrt()
    }

    fn peak(sig: &[f32]) -> f32 {
        sig.iter().fold(0.0f32, |m, x| m.max(x.abs()))
    }

    fn mean(sig: &[f32]) -> f64 {
        sig.iter().map(|x| *x as f64).sum::<f64>() / sig.len() as f64
    }

    fn mean_abs_diff(sig: &[f32]) -> f64 {
        sig.windows(2).map(|w| (w[1] - w[0]).abs() as f64).sum::<f64>() / (sig.len() - 1) as f64
    }

    fn mean_abs_diff2(sig: &[f32]) -> f64 {
        sig.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs() as f64).sum::<f64>()
            / (sig.len() - 2) as f64
    }

    fn assert_finite(sig: &[f32]) {
        assert!(sig.iter().all(|x| x.is_finite()), "non-finite sample");
    }

    fn open_env(sid: &mut Sid, voice: usize) {
        sid.set_param(voice, "adsr", "0,0,15,0");
    }

    #[test]
    fn frequency_register_is_exact() {
        // Fn = round(f * 2^24 / clock)
        assert_eq!(frequency_register(440.0), Some(7493));
        assert_eq!(frequency_register(1.0), Some(17));
        assert_eq!(frequency_register(1e9), Some(65535));
        assert_eq!(frequency_register(0.0), None);
        assert_eq!(frequency_register(f32::NAN), None);
        let hz = 7493.0 * CLOCK_HZ / 16_777_216.0;
        assert!((hz - 440.0).abs() < 0.05, "{hz}");
    }

    #[test]
    fn sawtooth_pitch_and_level() {
        let mut sid = Sid::new(RATE);
        open_env(&mut sid, 0);
        let sig = render(&mut sid, &[(0, vs(440.0, 0x2, true, 0.5))], ms(1050));
        let sig = &sig[ms(50)..];
        assert_finite(sig);
        let hz = zero_cross_hz(sig);
        assert!((hz - 440.0).abs() / 440.0 < 0.005, "saw zero-crossing rate {hz} Hz");
        let p = peak(sig);
        assert!(p > 0.2 && p < 0.3, "one voice should peak near 0.25, got {p}");
        assert!(mean(sig).abs() < 0.01, "saw is centred");
    }

    #[test]
    fn pulse_pitch_and_duty() {
        let mut sid = Sid::new(RATE);
        open_env(&mut sid, 0);
        let sig = render(&mut sid, &[(0, vs(220.0, 0x4, true, 0.5))], ms(1050));
        let sig = &sig[ms(50)..];
        assert_finite(sig);
        let hz = zero_cross_hz(sig);
        assert!((hz - 220.0).abs() / 220.0 < 0.005, "pulse zero-crossing rate {hz} Hz");
        assert!(mean(sig).abs() < 0.02, "50 % pulse has mean {}", mean(sig));

        let mut sid = Sid::new(RATE);
        open_env(&mut sid, 0);
        let sig = render(&mut sid, &[(0, vs(220.0, 0x4, true, 0.1))], ms(1050));
        let sig = &sig[ms(50)..];
        let m = mean(sig);
        let above = sig.iter().filter(|x| (**x as f64) > m).count() as f64 / sig.len() as f64;
        assert!(
            (above - 0.1).abs() < 0.03 || (above - 0.9).abs() < 0.03,
            "10 % pulse width: fraction above mean {above}"
        );
        // Pulse width is a 12-bit register.
        assert_eq!(sid.voices[0].pw, 410);
    }

    #[test]
    fn envelope_attack_sustain_release() {
        let mut sid = Sid::new(RATE);
        sid.set_param(0, "adsr", "8,8,15,8"); // 100 ms attack, 300 ms release
        let on = vs(440.0, 0x2, true, 0.5);
        let off = VoiceState { gate: false, ..on };
        let held = render(&mut sid, &[(0, on)], ms(500));
        let released = render(&mut sid, &[(0, off)], ms(1500));
        assert_finite(&held);
        assert_finite(&released);

        let early = rms(&held[..ms(50)]);
        let late = rms(&held[ms(100)..ms(150)]);
        assert!(late > 0.1, "full level RMS {late}");
        assert!(early < 0.5 * late, "attack: RMS 0-50 ms {early} vs 100-150 ms {late}");
        // Repeated gate=true pushes do not retrigger: still at sustain later on.
        let sustain = rms(&held[ms(400)..ms(500)]);
        assert!((sustain - late).abs() < 0.05 * late, "sustain {sustain} vs {late}");
        // Release is audible right after gate off and gone 1 s later.
        let rel = rms(&released[..ms(50)]);
        assert!(rel > 0.3 * late, "release start RMS {rel}");
        let tail = peak(&released[ms(1000)..]);
        assert!(tail < 1e-3, "release tail peak {tail}");
        assert!(sid.voices[0].env.hold_zero);
    }

    #[test]
    fn envelope_rates_follow_the_hardware_table() {
        // Attack 0 reaches 255 in 9 * 255 clocks; release 8 from 255 takes
        // 756 rate ticks of 392 clocks (~300 ms).
        let mut e = Envelope::new();
        e.set_adsr([0, 0, 15, 8]);
        e.gate_on();
        e.clock(9 * 255);
        assert_eq!(e.level, 255);
        assert_eq!(e.state, EnvState::DecaySustain);
        e.gate_off();
        e.clock(392 * 700);
        assert!(e.level > 0 && e.level < 10, "level {} near the end of release", e.level);
        e.clock(392 * 60);
        assert_eq!(e.level, 0);
        assert!(e.hold_zero);
        // Decay to sustain 10 (170) takes 85 ticks at exponential period 1.
        let mut e = Envelope::new();
        e.set_adsr([0, 8, 10, 8]);
        e.gate_on();
        e.clock(9 * 255 + 392 * 85);
        assert_eq!(e.level, 170);
        e.clock(392 * 1000);
        assert_eq!(e.level, 170, "holds at sustain");
    }

    #[test]
    fn lowpass_removes_highs_and_resonance_is_stable() {
        let saw = vs(110.0, 0x2, true, 0.5);
        let mut dry = Sid::new(RATE);
        open_env(&mut dry, 0);
        let dry_sig = render(&mut dry, &[(0, saw)], ms(1000));
        let dry_sig = &dry_sig[ms(100)..];

        let mut wet = Sid::new(RATE);
        open_env(&mut wet, 0);
        wet.set_param(0, "filter", "1");
        wet.set_param(usize::MAX, "fmode", "lp");
        wet.set_param(usize::MAX, "cutoff", "0.1");
        let wet_sig = render(&mut wet, &[(0, saw)], ms(1000));
        let wet_sig = &wet_sig[ms(100)..];
        assert_finite(wet_sig);
        assert!(rms(wet_sig) > 0.02, "something passes the filter");
        let (d1_dry, d1_wet) = (mean_abs_diff(dry_sig), mean_abs_diff(wet_sig));
        let (d2_dry, d2_wet) = (mean_abs_diff2(dry_sig), mean_abs_diff2(wet_sig));
        eprintln!("lp 150 Hz on 110 Hz saw: mean|d1| wet/dry {:.3}, mean|d2| wet/dry {:.4}", d1_wet / d1_dry, d2_wet / d2_dry);
        assert!(d1_wet < 0.8 * d1_dry, "mean |diff|: wet {d1_wet} vs dry {d1_dry}");
        assert!(d2_wet < 0.1 * d2_dry, "mean |diff2|: wet {d2_wet} vs dry {d2_dry}");
        // The saw's 110 Hz fundamental is below the 150 Hz cutoff and survives.
        let hz = zero_cross_hz(wet_sig);
        assert!((hz - 110.0).abs() < 2.0, "filtered fundamental {hz}");

        // Full resonance at various cutoffs: finite, bounded.
        for (cutoff, mode) in
            [("0.02", "lp"), ("0.1", "lp"), ("0.3", "bp"), ("0.6", "lp+hp"), ("1.0", "hp")]
        {
            let mut s = Sid::new(RATE);
            open_env(&mut s, 0);
            s.set_param(0, "filter", "1");
            s.set_param(usize::MAX, "fmode", mode);
            s.set_param(usize::MAX, "cutoff", cutoff);
            s.set_param(usize::MAX, "res", "1.0");
            let sig = render(&mut s, &[(0, saw)], ms(500));
            assert_finite(&sig);
            let p = peak(&sig);
            assert!(p < 1.0, "cutoff {cutoff} {mode} res 1.0 peaks at {p}");
        }
        // A sweep with high resonance while playing.
        let mut s = Sid::new(RATE);
        open_env(&mut s, 0);
        s.set_param(0, "filter", "lp");
        s.set_param(usize::MAX, "res", "0.9");
        let mut all = Vec::new();
        for i in 0..100 {
            s.set_param(usize::MAX, "cutoff", &format!("{}", i as f32 / 99.0));
            all.extend(render(&mut s, &[(0, saw)], ms(10)));
        }
        assert_finite(&all);
        assert!(peak(&all) < 1.0);
    }

    #[test]
    fn filter_mapping() {
        let mut f = Filter::new(192_000.0);
        f.set_cutoff(0.0);
        assert!((f.cutoff_hz() - 30.0).abs() < 1e-3);
        f.set_cutoff(1.0);
        assert_eq!(f.cutoff, 2047);
        assert!((f.cutoff_hz() - 12_000.0).abs() < 1e-2);
        f.set_cutoff(0.5);
        assert!((f.cutoff_hz() - (30.0 + 11_970.0 * 0.25)).abs() < 10.0);
        f.set_resonance(0.0);
        assert!((f.q() - 0.707).abs() < 1e-3);
        f.set_resonance(1.0);
        assert_eq!(f.res, 15);
        assert!((f.q() - 8.0).abs() < 0.1, "Q at full resonance {}", f.q());
        assert_eq!(parse_mode("lp+hp"), Some(5));
        assert_eq!(parse_mode("bp"), Some(2));
        assert_eq!(parse_mode("notch"), Some(5));
        assert_eq!(parse_mode("LP, BP"), Some(3));
        assert_eq!(parse_mode("7"), Some(7));
        assert_eq!(parse_mode("off"), Some(0));
        assert_eq!(parse_mode("bogus"), None);
        assert_eq!(parse_mode(""), None);
    }

    #[test]
    fn noise_is_aperiodic() {
        let mut sid = Sid::new(RATE);
        open_env(&mut sid, 0);
        let sig = render(&mut sid, &[(0, vs(3000.0, 0x8, true, 0.5))], ms(550));
        let sig = &sig[ms(50)..];
        assert_finite(sig);
        assert!(rms(sig) > 0.02, "noise RMS {}", rms(sig));
        assert!(peak(sig) <= 0.26);
        let head = &sig[..4000];
        for p in 1..=2000usize {
            assert!(head.iter().zip(&sig[p..p + 4000]).any(|(a, b)| a != b), "period {p}");
        }
        let mut vals: Vec<i32> = sig.iter().map(|x| (x * 1e5) as i32).collect();
        vals.sort_unstable();
        vals.dedup();
        assert!(vals.len() > 64, "{} distinct values", vals.len());
        // The shift register is a maximal-length 23-bit LFSR: it never sticks.
        let mut l = LFSR_SEED;
        for _ in 0..100_000 {
            l = step_lfsr(l);
            assert_ne!(l, 0);
        }
        assert_ne!(l, LFSR_SEED);
    }

    #[test]
    fn hard_sync_locks_to_the_source() {
        // Slave saw at 700 Hz synced to a 440 Hz source: every source period
        // holds 1.59 slave cycles, so the slave crosses zero 4 times per
        // source period -> 880 Hz zero-crossing rate (700 Hz without sync).
        let master = VoiceState { volume: 0.0, ..vs(440.0, 0x2, true, 0.5) };
        let slave = vs(700.0, 0x2, true, 0.5);
        let mut plain = Sid::new(RATE);
        open_env(&mut plain, 1);
        let p = render(&mut plain, &[(0, master), (1, slave)], ms(1050));
        let hz = zero_cross_hz(&p[ms(50)..]);
        assert!((hz - 700.0).abs() / 700.0 < 0.005, "unsynced {hz}");

        let mut synced = Sid::new(RATE);
        open_env(&mut synced, 1);
        synced.set_param(1, "sync", "1");
        let s = render(&mut synced, &[(0, master), (1, slave)], ms(1050));
        assert_finite(&s);
        let hz = zero_cross_hz(&s[ms(50)..]);
        assert!((hz - 880.0).abs() / 880.0 < 0.01, "synced {hz}");

        // Voice 0 syncs to voice 2 (wrap-around).
        let mut wrap = Sid::new(RATE);
        open_env(&mut wrap, 0);
        wrap.set_param(0, "sync", "1");
        let w = render(&mut wrap, &[(2, master), (0, slave)], ms(1050));
        let hz = zero_cross_hz(&w[ms(50)..]);
        assert!((hz - 880.0).abs() / 880.0 < 0.01, "voice 0 synced to voice 2: {hz}");
    }

    #[test]
    fn sync_edge_arithmetic() {
        // Rising MSB exactly at the first step.
        assert_eq!(last_rising_edge(ACC_MSB - 1, 1, 1, ACC_MSB), 1);
        // MSB already set: no rising edge.
        assert_eq!(last_rising_edge(ACC_MSB, 1, 5, ACC_MSB), 0);
        // Wrapping 24 bits is a falling edge.
        assert_eq!(last_rising_edge(ACC_MASK, 1, 1, ACC_MSB), 0);
        // start 0, freq 2^22: steps 1, 2 -> bit 23 set at step 2.
        assert_eq!(last_rising_edge(0, 1 << 22, 3, ACC_MSB), 2);
        assert_eq!(count_rising_edges(0, 1 << 22, 3, ACC_MSB), 1);
        // Two full accumulator periods in one chunk: the last edge wins.
        assert_eq!(count_rising_edges(0, 1 << 22, 8, ACC_MSB), 2);
        assert_eq!(last_rising_edge(0, 1 << 22, 8, ACC_MSB), 6);
        // Noise clocks: bit 19 rises every 2^20 clocks at freq 1.
        assert_eq!(count_rising_edges(0, 1, 1 << 20, NOISE_CLOCK_BIT), 1);
        assert_eq!(count_rising_edges(0, 1, (1 << 19) - 1, NOISE_CLOCK_BIT), 0);
        assert_eq!(count_rising_edges(0, 1, 1 << 19, NOISE_CLOCK_BIT), 1);
        // Chunked advance equals a clock-by-clock walk, with sync, for a
        // couple of thousand clocks.
        let mut a = Sid::new(RATE);
        a.set_param(1, "sync", "1");
        a.set_voice(0, &vs(3520.0, 0x2, true, 0.5));
        a.set_voice(1, &vs(5000.0, 0x2, true, 0.5));
        let (f0, f1) = (a.voices[0].freq as u64, a.voices[1].freq as u64);
        let (mut acc0, mut acc1) = (0u64, 0u64);
        let mut lfsr1 = LFSR_SEED;
        let mut clocks = 0u64;
        for n in [5u64, 6, 5, 5, 6, 1, 2, 17, 5, 5, 5, 5, 6, 5, 21, 3, 5, 6, 5, 5].iter().cycle().take(600) {
            for _ in 0..*n {
                let old0 = acc0;
                acc0 = (acc0 + f0) & ACC_MASK;
                let old1 = acc1;
                acc1 = (acc1 + f1) & ACC_MASK;
                if old1 & NOISE_CLOCK_BIT == 0 && acc1 & NOISE_CLOCK_BIT != 0 {
                    lfsr1 = step_lfsr(lfsr1);
                }
                if old0 & ACC_MSB == 0 && acc0 & ACC_MSB != 0 {
                    acc1 = 0;
                }
                clocks += 1;
            }
            a.step(*n);
            assert_eq!(a.voices[0].acc, acc0, "source after {clocks} clocks");
            assert_eq!(a.voices[1].acc, acc1, "slave after {clocks} clocks");
            assert_eq!(a.voices[1].lfsr, lfsr1, "slave noise after {clocks} clocks");
        }
    }

    #[test]
    fn ring_mod_and_combined_waveforms_run() {
        let a = vs(440.0, 0x1, true, 0.5);
        let b = VoiceState { volume: 0.0, ..vs(623.0, 0x1, true, 0.5) };
        let mut plain = Sid::new(RATE);
        open_env(&mut plain, 1);
        let p = render(&mut plain, &[(0, b), (1, a)], ms(300));
        let mut ring = Sid::new(RATE);
        open_env(&mut ring, 1);
        ring.set_param(1, "ring", "1");
        let r = render(&mut ring, &[(0, b), (1, a)], ms(300));
        assert_finite(&r);
        assert!(rms(&r[ms(50)..]) > 0.05);
        assert!(p != r, "ring modulation changes the triangle");
        // Triangle alone: zero crossings at the pitch, peak near 0.25.
        let hz = zero_cross_hz(&p[ms(50)..]);
        assert!((hz - 440.0).abs() / 440.0 < 0.005, "triangle {hz}");
        assert!(peak(&p[ms(50)..]) > 0.2);

        for timbre in [0x3u8, 0x5, 0x6, 0x7, 0x9, 0xa, 0xc] {
            let mut s = Sid::new(RATE);
            open_env(&mut s, 0);
            let sig = render(&mut s, &[(0, vs(330.0, timbre, true, 0.5))], ms(200));
            assert_finite(&sig);
            // One voice spans at most 0.5 peak to peak; combined waveforms
            // are mostly low, so the AC coupling re-centres them (skip the
            // coupling transient; noisy mixes drift a little past 0.5).
            let sig = &sig[ms(50)..];
            let hi = sig.iter().cloned().fold(f32::MIN, f32::max);
            let lo = sig.iter().cloned().fold(f32::MAX, f32::min);
            assert!(hi - lo <= 0.55, "timbre {timbre:#x} peak-to-peak {}", hi - lo);
        }
        // Waveform 0 is silent although the envelope runs.
        let mut s = Sid::new(RATE);
        open_env(&mut s, 0);
        let sig = render(&mut s, &[(0, vs(330.0, 0, true, 0.5))], ms(100));
        assert!(sig.iter().all(|x| *x == 0.0));
        assert_eq!(s.voices[0].env.level, 255);
    }

    #[test]
    fn params_reset_and_scoping() {
        let mut s = Sid::new(RATE);
        s.set_param(0, "adsr", "1, 2, 3, 4");
        assert_eq!(s.voices[0].env.adsr, [1, 2, 3, 4]);
        assert_eq!(s.voices[1].env.adsr, DEFAULT_ADSR);
        s.set_param(0, "adsr", "garbage");
        s.set_param(0, "adsr", "1,2,3");
        s.set_param(0, "adsr", "1,2,3,4,5");
        assert_eq!(s.voices[0].env.adsr, [1, 2, 3, 4]);
        s.set_param(usize::MAX, "adsr", "9/9/9/9");
        assert!(s.voices.iter().all(|v| v.env.adsr == [9, 9, 9, 9]));
        s.set_param(2, "sustain", "15");
        assert_eq!(s.voices[2].env.adsr, [9, 9, 15, 9]);
        s.set_param(usize::MAX, "vol", "0.5");
        assert!((s.master_vol - 8.0 / 15.0).abs() < 1e-6);
        s.set_param(usize::MAX, "vol", "nan");
        assert!((s.master_vol - 8.0 / 15.0).abs() < 1e-6);
        s.set_param(usize::MAX, "cutoff", "0.1");
        assert_eq!(s.filter.cutoff, 205);
        s.set_param(usize::MAX, "res", "1");
        assert_eq!(s.filter.res, 15);
        s.set_param(usize::MAX, "fmode", "bp+hp");
        assert_eq!(s.filter.mode, 6);
        s.set_param(1, "filter", "on");
        assert_eq!(s.voices.iter().map(|v| v.filt).collect::<Vec<_>>(), [false, true, false]);
        s.set_param(usize::MAX, "filter", "0");
        assert!(s.voices.iter().all(|v| !v.filt));
        s.set_param(0, "filter", "lp");
        assert!(s.voices[0].filt && s.filter.mode == MODE_LP);
        s.set_param(2, "sync", "1");
        s.set_param(2, "ring", "yes");
        assert!(s.voices[2].sync && s.voices[2].ring);
        s.set_param(7, "sync", "1"); // out of range voice: chip-wide
        assert!(s.voices.iter().all(|v| v.sync));
        s.set_param(0, "bogus", "1");
        s.set_param(0, "pair", "0"); // POKEY key the rack may send: ignored

        // Volume 0 silences a voice; reset silences the chip and lets a
        // held gate retrigger.
        let mut s = Sid::new(RATE);
        open_env(&mut s, 0);
        s.set_param(0, "filter", "1");
        let quiet = render(&mut s, &[(0, VoiceState { volume: 0.0, ..vs(440.0, 2, true, 0.5) })], ms(50));
        assert!(quiet.iter().all(|x| *x == 0.0));
        let loud = render(&mut s, &[(0, vs(440.0, 2, true, 0.5))], ms(50));
        assert!(rms(&loud) > 0.1);
        s.reset();
        assert_eq!(s.voices[0].env.adsr, [0, 0, 15, 0], "reset keeps configuration");
        assert!(s.voices[0].filt);
        let mut buf = vec![0.0f32; ms(50) * 2];
        s.render_add(&mut buf);
        assert!(buf.iter().all(|x| *x == 0.0), "silent after reset");
        let again = render(&mut s, &[(0, vs(440.0, 2, true, 0.5))], ms(50));
        assert!(rms(&again[ms(10)..]) > 0.1, "gate retriggers after reset");

        // render_add adds and is mono.
        let mut buf = vec![0.5f32; 64];
        s.render_add(&mut buf);
        assert!(buf.iter().all(|x| *x != 0.5));

        let core = crate::cores::new_core("c64", RATE).unwrap();
        assert_eq!(core.name(), "c64");
        assert_eq!(core.voices(), &[VoiceKind::Sid; 3]);
        assert_eq!(core.sample_rate(), RATE);
    }

    #[test]
    fn three_voices_render_one_second_fast() {
        let mut s = Sid::new(RATE);
        for v in 0..3 {
            s.set_param(v, "adsr", "2,6,9,8");
        }
        s.set_param(0, "filter", "1");
        s.set_param(1, "sync", "1");
        s.set_param(2, "ring", "1");
        s.set_param(usize::MAX, "fmode", "lp");
        s.set_param(usize::MAX, "cutoff", "0.4");
        s.set_param(usize::MAX, "res", "0.6");
        let states =
            [(0, vs(110.0, 0x2, true, 0.5)), (1, vs(330.0, 0x4, true, 0.3)), (2, vs(2500.0, 0x8, true, 0.5))];
        for (v, st) in &states {
            s.set_voice(*v, st);
        }
        let mut buf = vec![0.0f32; RATE as usize * 2];
        let t = std::time::Instant::now();
        s.render_add(&mut buf);
        let el = t.elapsed();
        eprintln!("1 s of 3-voice SID at 48 kHz rendered in {el:?}");
        assert_finite(&buf);
        assert!(peak(&buf) > 0.1 && peak(&buf) < 1.0);
        assert!(el.as_millis() < 200, "1 s of SID took {el:?}");
    }

    #[test]
    fn odd_sample_rates_stay_sane() {
        for rate in [8_000u32, 22_050, 44_100, 96_000, 192_000] {
            // Dry: pitch is exact at any output rate.
            let mut s = Sid::new(rate);
            open_env(&mut s, 0);
            s.set_voice(0, &vs(440.0, 0x2, true, 0.5));
            let mut buf = vec![0.0f32; rate as usize / 4 * 2];
            s.render_add(&mut buf);
            assert_finite(&buf);
            assert!(peak(&buf) < 0.3);
            let mono: Vec<f32> = buf.chunks_exact(2).map(|f| f[0]).collect();
            let skip = rate as usize / 20;
            let crossings = mono[skip..].windows(2).filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0)).count();
            let hz = crossings as f64 / 2.0 * rate as f64 / (mono.len() - skip) as f64;
            assert!((hz - 440.0).abs() / 440.0 < 0.01, "{rate} Hz: {hz}");
            // Wet, fully open and fully resonant: bounded and finite.
            s.set_param(0, "filter", "1");
            s.set_param(usize::MAX, "cutoff", "1.0");
            s.set_param(usize::MAX, "res", "1.0");
            buf.fill(0.0);
            s.render_add(&mut buf);
            assert_finite(&buf);
            assert!(peak(&buf) < 1.0, "{rate} Hz resonant peak {}", peak(&buf));
        }
    }

    #[test]
    fn output_is_dc_free() {
        // A 25 % pulse is unipolar before the coupling; one second at full
        // volume must still average to (nearly) zero.
        for (timbre, pw) in [(0x4u8, 0.25f32), (0x2, 0.5)] {
            let mut sid = Sid::new(RATE);
            open_env(&mut sid, 0);
            let sig = render(&mut sid, &[(0, vs(440.0, timbre, true, pw))], ms(1000));
            assert_finite(&sig);
            assert!(rms(&sig[ms(50)..]) > 0.1);
            assert!(mean(&sig).abs() < 0.005, "timbre {timbre:#x} pw {pw}: mean {}", mean(&sig));
        }
    }
}
