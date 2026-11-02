//! NES / Famicom 2A03 APU core (clean-room, register-level) driven as a synth.
//!
//! Voices, in hardware order: pulse 1, pulse 2, triangle, noise, DMC. The
//! DMC (delta modulation channel) plays 1-bit DPCM at one of the 16 NTSC
//! rates, or 7-bit direct PCM written at the sample's own rate (what games
//! do with `$4011` writes).
//! Everything is simulated in native CPU cycles (NTSC, 1,789,773 Hz) and
//! box-averaged down to the output rate, so pitches are exactly what the
//! 11-bit timers would produce on the real chip. Instead of stepping every
//! cycle, the renderer jumps from one sequencer event to the next inside each
//! output sample (the mixed level is constant in between), which keeps the
//! per-sample cost small.

use crate::core::{ChipCore, Decimator, VoiceKind, VoiceState};
use crate::instrument::{SampleLoop, SampleSlot};
use crate::sample::{dpcm_rate_hz, nearest_dpcm_rate, Sample, DPCM_PERIODS, DPCM_START};
use std::sync::Arc;

/// NTSC 2A03 CPU clock in Hz.
pub const CPU_HZ: f64 = 1_789_773.0;

const VOICES: [VoiceKind; 5] =
    [VoiceKind::Pulse, VoiceKind::Pulse, VoiceKind::Triangle, VoiceKind::Noise, VoiceKind::Dpcm];

/// Duty sequences, MSB first: step `i` reads bit `7 - i`.
/// 12.5% `01000000`, 25% `01100000`, 50% `01111000`, 75% `10011111`.
const DUTY: [u8; 4] = [0b0100_0000, 0b0110_0000, 0b0111_1000, 0b1001_1111];

/// Noise channel timer periods in CPU cycles (NTSC).
const NOISE_PERIOD: [u16; 16] =
    [4, 8, 16, 32, 64, 96, 128, 160, 202, 254, 380, 508, 762, 1016, 2034, 4068];

/// Pulse timer value below which the hardware sweep unit mutes the channel.
const PULSE_MIN_TIMER: u16 = 8;

#[derive(Clone, Copy)]
struct PulseCh {
    /// 11-bit timer value `t`.
    t: u16,
    /// CPU cycles until the sequencer advances.
    next: u32,
    /// Sequencer position 0..7.
    step: u8,
    /// Duty index 0..3.
    duty: u8,
    /// 4-bit volume; 0 when gated off.
    vol: u8,
}

impl PulseCh {
    const fn new() -> Self {
        PulseCh { t: 0, next: 2, step: 0, duty: 2, vol: 0 }
    }
    /// The pulse sequencer is clocked by the APU clock (CPU/2), so one step
    /// lasts `2 * (t + 1)` CPU cycles: f = CPU / (16 * (t + 1)).
    #[inline]
    fn period(&self) -> u32 {
        2 * (self.t as u32 + 1)
    }
    #[inline]
    fn out(&self) -> u8 {
        if self.t < PULSE_MIN_TIMER {
            return 0;
        }
        if (DUTY[self.duty as usize] >> (7 - self.step)) & 1 == 1 {
            self.vol
        } else {
            0
        }
    }
    #[inline]
    fn clock(&mut self) {
        self.step = (self.step + 1) & 7;
        self.next = self.period();
    }
}

#[derive(Clone, Copy)]
struct TriangleCh {
    t: u16,
    next: u32,
    /// Sequencer position 0..31.
    step: u8,
    /// The sequencer runs. While stopped it holds its step and the output
    /// holds that level, as on the hardware (no volume, so no jump).
    on: bool,
    /// Note off requested: keep running until the waveform passes its
    /// midpoint (output 7 or 8), then stop there, so the release does not
    /// click and the next note starts from the middle too.
    stopping: bool,
}

/// Steps where the triangle output is at its midpoint (8, 7, 7, 8).
fn tri_mid(step: u8) -> bool {
    matches!(step, 7 | 8 | 23 | 24)
}

impl TriangleCh {
    /// Starts stopped at the midpoint (step 8, output 7).
    const fn new() -> Self {
        TriangleCh { t: 0, next: 1, step: 8, on: false, stopping: false }
    }
    /// Clocked by the CPU clock: f = CPU / (32 * (t + 1)).
    #[inline]
    fn period(&self) -> u32 {
        self.t as u32 + 1
    }
    /// 15,14,...,0,0,1,...,15, held while stopped. Ultrasonic periods
    /// (t < 2) are treated as the midpoint level (hardware produces a
    /// filtered DC level there).
    #[inline]
    fn out(&self) -> u8 {
        if self.on && self.t < 2 {
            return 7;
        }
        if self.step < 16 {
            15 - self.step
        } else {
            self.step - 16
        }
    }
    #[inline]
    fn clock(&mut self) {
        self.next = self.period();
        if !self.on {
            return;
        }
        self.step = (self.step + 1) & 31;
        if self.stopping && tri_mid(self.step) {
            self.on = false;
            self.stopping = false;
        }
    }
    /// Gate from the voice state: start (from wherever the sequencer is
    /// held) or ask it to stop at the next midpoint.
    fn gate(&mut self, on: bool) {
        if on {
            self.on = true;
            self.stopping = false;
        } else if self.on {
            if tri_mid(self.step) {
                self.on = false;
            } else {
                self.stopping = true;
            }
        }
    }
}

#[derive(Clone, Copy)]
struct NoiseCh {
    /// Period table index 0..15.
    idx: u8,
    next: u32,
    /// 15-bit shift register.
    lfsr: u16,
    /// Mode flag: feedback from bit 6 instead of bit 1 (93/31-step loops).
    short: bool,
    vol: u8,
}

impl NoiseCh {
    const fn new() -> Self {
        NoiseCh { idx: 15, next: 4068, lfsr: 1, short: false, vol: 0 }
    }
    #[inline]
    fn period(&self) -> u32 {
        NOISE_PERIOD[self.idx as usize] as u32
    }
    /// Output is high when bit 0 is clear.
    #[inline]
    fn out(&self) -> u8 {
        if self.lfsr & 1 == 0 {
            self.vol
        } else {
            0
        }
    }
    #[inline]
    fn clock(&mut self) {
        let tap = if self.short { 6 } else { 1 };
        let fb = (self.lfsr ^ (self.lfsr >> tap)) & 1;
        self.lfsr = (self.lfsr >> 1) | (fb << 14);
        self.next = self.period();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DmcMode {
    Off,
    Dpcm,
    Pcm,
}

/// The DMC. Its 7-bit output level is held when it stops (as on the
/// console); the core's DC blocker takes the offset out.
struct DmcCh {
    mode: DmcMode,
    /// Output level 0..127.
    level: u8,
    /// CPU cycles to the next bit (DPCM) or the next sample (PCM).
    next: u32,
    /// DPCM: encoded bytes, the next bit index, the timer period, the rate
    /// index the sample was encoded at, and whether it loops.
    bytes: Option<Arc<[u8]>>,
    bit: usize,
    period: u32,
    base_rate: u8,
    looping: bool,
    /// PCM: the sample, the frame index, CPU cycles per frame (fractional).
    pcm: Option<Sample>,
    pos: usize,
    pcm_period: f64,
    pcm_frac: f64,
    pcm_loop: Option<(usize, usize)>,
    /// PCM is written by software, so velocity can scale it.
    vol: f32,
    root_hz: f32,
    /// The sample has ended (or there is none).
    done: bool,
}

impl DmcCh {
    fn new() -> Self {
        DmcCh { mode: DmcMode::Off, level: 0, next: u32::MAX, bytes: None, bit: 0, period: 54, base_rate: 15, looping: false, pcm: None, pos: 0, pcm_period: 1.0, pcm_frac: 0.0, pcm_loop: None, vol: 1.0, root_hz: 261.63, done: true }
    }

    fn stop(&mut self) {
        self.mode = DmcMode::Off;
        self.next = u32::MAX;
        self.done = true;
    }

    fn pcm_level(&self) -> u8 {
        let x = self.pcm.as_ref().and_then(|s| s.data.get(self.pos).copied()).unwrap_or(0.0);
        (x * self.vol * 63.5 + 64.0).clamp(0.0, 127.0) as u8
    }

    fn pcm_next(&mut self) -> u32 {
        self.pcm_frac += self.pcm_period;
        let n = self.pcm_frac.floor().max(1.0);
        self.pcm_frac -= n;
        n as u32
    }

    fn clock(&mut self) {
        match self.mode {
            DmcMode::Off => self.next = u32::MAX,
            DmcMode::Dpcm => {
                let Some(bytes) = &self.bytes else { return self.stop() };
                if self.bit >= bytes.len() * 8 {
                    if self.looping && !bytes.is_empty() {
                        self.bit = 0;
                    } else {
                        return self.stop();
                    }
                }
                if bytes[self.bit / 8] >> (self.bit % 8) & 1 == 1 {
                    if self.level <= 125 {
                        self.level += 2;
                    }
                } else if self.level >= 2 {
                    self.level -= 2;
                }
                self.bit += 1;
                self.next = self.period;
            }
            DmcMode::Pcm => {
                let len = self.pcm.as_ref().map(|s| s.data.len()).unwrap_or(0);
                self.pos += 1;
                if let Some((a, b)) = self.pcm_loop {
                    if self.pos >= b {
                        self.pos = a;
                    }
                }
                if self.pos >= len {
                    return self.stop();
                }
                self.level = self.pcm_level();
                self.next = self.pcm_next();
            }
        }
    }
}

pub struct Nes {
    sample_rate: u32,
    dec: Decimator,
    pulse: [PulseCh; 2],
    tri: TriangleCh,
    noise: NoiseCh,
    dmc: DmcCh,
    /// Mixer scale (see `new`), for the DMC term computed on the fly.
    scale: f32,
    /// Nonlinear pulse mixer, indexed by `p1 + p2` (0..30), pre-scaled.
    pulse_lut: [f32; 31],
    /// Nonlinear triangle/noise mixer, indexed by `tri * 16 + noise`, pre-scaled.
    tnd_lut: [f32; 256],
    /// ln(CPU / period) per noise period index, for nearest-rate mapping.
    noise_log_rate: [f32; 16],
    /// DC blocker state (the real console's output is AC-coupled).
    dc_x: f32,
    dc_y: f32,
    /// Register logging for the NSF export (off in live playback): the
    /// DPCM sample the last note-on started, and whether a PCM sample played.
    log: bool,
    dmc_trigger: Option<Arc<[u8]>>,
    pcm_used: bool,
}

/// The APU register values that make the sound the core is making right
/// now, as a register-stream player (the NSF export) would write them.
/// Constant-volume envelopes and halted length counters throughout, so the
/// registers alone hold the state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApuShadow {
    /// `$4000`–`$4010`, indexed by address − `$4000`. Unused slots are 0.
    pub regs: [u8; 0x11],
    /// The DMC's output level (what a `$4011` write would set).
    pub dmc_level: u8,
    /// The DMC is playing a DPCM sample.
    pub dmc_playing: bool,
    /// A note-on started this DPCM sample since the last shadow was taken.
    pub dmc_start: Option<Arc<[u8]>>,
    /// A 7-bit PCM sample played since the last shadow (a 60 Hz register
    /// stream cannot write `$4011` at sample rate).
    pub pcm_used: bool,
}

impl Nes {
    /// Turn register logging on or off (see [`Nes::apu_shadow`]). Only the
    /// NSF export turns it on, on the main thread.
    pub fn set_logging(&mut self, on: bool) {
        self.log = on;
        self.dmc_trigger = None;
        self.pcm_used = false;
    }

    /// The registers for the current state, and the DMC events since the
    /// last call (taken: the next call reports new ones only).
    pub fn apu_shadow(&mut self) -> ApuShadow {
        let mut r = [0u8; 0x11];
        for (i, p) in self.pulse.iter().enumerate() {
            r[i * 4] = (p.duty & 3) << 6 | 0x30 | (p.vol & 15);
            r[i * 4 + 1] = 0x08; // sweep off, negate set (no sweep muting)
            r[i * 4 + 2] = (p.t & 0xff) as u8;
            r[i * 4 + 3] = 0x08 | (p.t >> 8) as u8 & 7;
        }
        let tri_on = self.tri.on && !self.tri.stopping;
        r[8] = if tri_on { 0xff } else { 0x80 };
        r[0xa] = (self.tri.t & 0xff) as u8;
        r[0xb] = 0x08 | (self.tri.t >> 8) as u8 & 7;
        r[0xc] = 0x30 | (self.noise.vol & 15);
        r[0xe] = (self.noise.short as u8) << 7 | (self.noise.idx & 15);
        r[0xf] = 0x08;
        let rate = DPCM_PERIODS.iter().position(|p| *p as u32 == self.dmc.period).unwrap_or(15) as u8;
        r[0x10] = (self.dmc.looping as u8) << 6 | rate;
        ApuShadow { regs: r, dmc_level: self.dmc.level, dmc_playing: self.dmc.mode == DmcMode::Dpcm, dmc_start: self.dmc_trigger.take(), pcm_used: std::mem::take(&mut self.pcm_used) }
    }

    pub fn new(sample_rate: u32) -> Self {
        // nesdev mixer: pulse_out = 95.88 / (8128 / (p1 + p2) + 100)
        //               tnd_out   = 159.79 / (1 / (t / 8227 + n / 12241) + 100)
        // Scaled so one pulse at volume 15 peaks at about 0.25, capped so the
        // absolute mixer maximum (both pulses, triangle and noise all at 15,
        // which the raw formula puts at ~1.06 x that scale) stays below 1.0.
        let pulse_raw = |n: f64| if n > 0.0 { 95.88 / (8128.0 / n + 100.0) } else { 0.0 };
        let tnd_raw = |t: f64, n: f64| {
            if t + n > 0.0 {
                159.79 / (1.0 / (t / 8227.0 + n / 12241.0) + 100.0)
            } else {
                0.0
            }
        };
        let max_total = pulse_raw(30.0) + tnd_raw(15.0, 15.0);
        let scale = (0.25 / pulse_raw(15.0)).min(0.995 / max_total);

        let mut pulse_lut = [0.0f32; 31];
        for (i, v) in pulse_lut.iter_mut().enumerate() {
            *v = (pulse_raw(i as f64) * scale) as f32;
        }
        let mut tnd_lut = [0.0f32; 256];
        for (i, v) in tnd_lut.iter_mut().enumerate() {
            *v = (tnd_raw((i / 16) as f64, (i % 16) as f64) * scale) as f32;
        }
        let mut noise_log_rate = [0.0f32; 16];
        for (i, v) in noise_log_rate.iter_mut().enumerate() {
            *v = (CPU_HZ / NOISE_PERIOD[i] as f64).ln() as f32;
        }

        let mut nes = Nes {
            sample_rate,
            dec: Decimator::new(CPU_HZ, sample_rate.max(1)),
            pulse: [PulseCh::new(); 2],
            tri: TriangleCh::new(),
            noise: NoiseCh::new(),
            dmc: DmcCh::new(),
            scale: scale as f32,
            pulse_lut,
            tnd_lut,
            noise_log_rate,
            dc_x: 0.0,
            dc_y: 0.0,
            log: false,
            dmc_trigger: None,
            pcm_used: false,
        };
        // the held triangle level is DC: start the blocker settled on it so a
        // new unit does not click
        nes.dc_x = nes.level();
        nes
    }

    /// Hardware timer for a divider of `div` CPU cycles per sequencer step:
    /// t = round(CPU / (div * f)) - 1, clamped to the 11-bit range.
    fn timer_for(freq_hz: f32, div: f64) -> u16 {
        let t = (CPU_HZ / (div * freq_hz as f64)).round() - 1.0;
        t.clamp(0.0, 2047.0) as u16
    }

    fn volume4(state: &VoiceState) -> u8 {
        if !state.gate || state.volume <= 0.0 {
            return 0;
        }
        (state.volume.min(1.0) * 15.0).round() as u8
    }

    /// Current mixed output level (constant between sequencer events).
    #[inline]
    fn level(&self) -> f32 {
        let p = (self.pulse[0].out() + self.pulse[1].out()) as usize;
        let (t, n) = (self.tri.out(), self.noise.out());
        let tnd = if self.dmc.level == 0 {
            self.tnd_lut[t as usize * 16 + n as usize]
        } else {
            // tnd_out = 159.79 / (1 / (t / 8227 + n / 12241 + dmc / 22638) + 100)
            let x = t as f32 / 8227.0 + n as f32 / 12241.0 + self.dmc.level as f32 / 22638.0;
            159.79 / (1.0 / x + 100.0) * self.scale
        };
        self.pulse_lut[p] + tnd
    }
}

impl ChipCore for Nes {
    fn name(&self) -> &'static str {
        "nes"
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn voices(&self) -> &[VoiceKind] {
        &VOICES
    }

    fn set_voice(&mut self, voice: usize, state: &VoiceState) {
        match voice {
            0 | 1 => {
                let ch = &mut self.pulse[voice];
                ch.vol = Self::volume4(state);
                ch.duty = state.timbre & 3;
                if state.freq_hz > 0.0 {
                    ch.t = Self::timer_for(state.freq_hz, 16.0);
                    // Like a timer write, the reload value changes immediately;
                    // never wait longer than the new period for the next step.
                    ch.next = ch.next.min(ch.period());
                }
            }
            2 => {
                let ch = &mut self.tri;
                ch.gate(Self::volume4(state) > 0);
                if state.freq_hz > 0.0 {
                    ch.t = Self::timer_for(state.freq_hz, 32.0);
                    ch.next = ch.next.min(ch.period());
                }
            }
            3 => {
                let ch = &mut self.noise;
                ch.vol = Self::volume4(state);
                ch.short = state.timbre & 1 == 1;
                if state.freq_hz > 0.0 {
                    // Nearest LFSR clock rate in the log (pitch) domain.
                    let lf = state.freq_hz.ln();
                    let mut best = 0usize;
                    let mut best_d = f32::INFINITY;
                    for (i, r) in self.noise_log_rate.iter().enumerate() {
                        let d = (r - lf).abs();
                        if d < best_d {
                            best_d = d;
                            best = i;
                        }
                    }
                    ch.idx = best as u8;
                    ch.next = ch.next.min(ch.period());
                }
            }
            4 => {
                let ch = &mut self.dmc;
                if Self::volume4(state) == 0 {
                    if ch.mode != DmcMode::Off {
                        ch.stop();
                    }
                    return;
                }
                ch.vol = state.volume.clamp(0.0, 1.0);
                if state.freq_hz > 0.0 && ch.root_hz > 0.0 {
                    let ratio = state.freq_hz / ch.root_hz;
                    match ch.mode {
                        // pitched DPCM: the nearest of the 16 hardware rates
                        DmcMode::Dpcm => ch.period = DPCM_PERIODS[nearest_dpcm_rate(dpcm_rate_hz(ch.base_rate) * ratio) as usize] as u32,
                        DmcMode::Pcm => {
                            let rate = ch.pcm.as_ref().map(|s| s.rate).unwrap_or(8000) as f64;
                            ch.pcm_period = CPU_HZ / (rate * ratio as f64).max(1.0);
                        }
                        DmcMode::Off => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn set_sample(&mut self, voice: usize, sample: Option<&SampleSlot>) {
        if voice != 4 {
            return;
        }
        let ch = &mut self.dmc;
        ch.stop();
        let Some(s) = sample else { return };
        ch.root_hz = crate::key_to_hz(s.root as f32);
        if let Some(bytes) = &s.dpcm {
            // a `$4011` write sets the start level, then the bits play
            ch.bytes = Some(bytes.clone());
            ch.bit = 0;
            ch.base_rate = s.rate.min(15);
            ch.period = DPCM_PERIODS[ch.base_rate as usize] as u32;
            ch.looping = s.looping != SampleLoop::Off;
            ch.level = DPCM_START;
            ch.mode = DmcMode::Dpcm;
            ch.next = ch.period;
            ch.done = false;
            if self.log {
                self.dmc_trigger = Some(bytes.clone());
            }
        } else if let Some(d) = s.data.as_ref().filter(|d| !d.data.is_empty()) {
            ch.pcm = Some(d.clone());
            ch.pos = 0;
            ch.pcm_loop = if s.looping == SampleLoop::Off { None } else { s.looping.frames(d.data.len()) };
            ch.pcm_period = CPU_HZ / d.rate.max(1) as f64;
            ch.pcm_frac = 0.0;
            ch.mode = DmcMode::Pcm;
            ch.level = ch.pcm_level();
            ch.next = ch.pcm_next();
            ch.done = false;
            self.pcm_used |= self.log;
        }
    }

    fn voice_done(&self, voice: usize) -> bool {
        voice == 4 && self.dmc.done
    }

    fn as_nes(&mut self) -> Option<&mut Nes> {
        Some(self)
    }

    /// `dmc=1` (chip-wide, set when a song has a DPCM instrument): the DMC
    /// rests at the level its samples start from, so the first hit does not
    /// thump. The DC blocker moves with it, so the change itself is silent.
    fn set_param(&mut self, voice: usize, key: &str, value: &str) {
        if voice == usize::MAX && key == "dmc" && value == "1" && self.dmc.level == 0 && self.dmc.mode == DmcMode::Off {
            let before = self.level();
            self.dmc.level = DPCM_START;
            self.dc_x += self.level() - before;
        }
    }

    fn reset(&mut self) {
        self.pulse = [PulseCh::new(); 2];
        // the triangle stops where it is: its level is held, so a reset
        // (all notes off) does not click
        let step = self.tri.step;
        self.tri = TriangleCh { step, ..TriangleCh::new() };
        self.noise = NoiseCh::new();
        // the DMC holds its level, like the triangle
        self.dmc.stop();
        self.dec = Decimator::new(CPU_HZ, self.sample_rate.max(1));
    }

    fn render_add(&mut self, out: &mut [f32]) {
        for frame in out.chunks_exact_mut(2) {
            let n = self.dec.cycles_for_next_sample();
            if n == 0 {
                continue;
            }
            let mut remaining = n;
            let mut acc = 0.0f32;
            while remaining > 0 {
                // Run until the next sequencer event or the end of this sample.
                let d = remaining
                    .min(self.pulse[0].next)
                    .min(self.pulse[1].next)
                    .min(self.tri.next)
                    .min(self.noise.next)
                    .min(self.dmc.next);
                acc += self.level() * d as f32;
                remaining -= d;

                for ch in self.pulse.iter_mut() {
                    ch.next -= d;
                    if ch.next == 0 {
                        ch.clock();
                    }
                }
                self.tri.next -= d;
                if self.tri.next == 0 {
                    self.tri.clock();
                }
                self.noise.next -= d;
                if self.noise.next == 0 {
                    self.noise.clock();
                }
                if self.dmc.mode != DmcMode::Off {
                    self.dmc.next -= d;
                    if self.dmc.next == 0 {
                        self.dmc.clock();
                    }
                }
            }
            let x = acc / n as f32;
            // one-pole high-pass at ~8 Hz removes the mixer's DC offset
            let v = x - self.dc_x + 0.999 * self.dc_y;
            self.dc_x = x;
            self.dc_y = v;
            frame[0] += v;
            frame[1] += v;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48000;

    fn state(freq_hz: f32, volume: f32, timbre: u8, gate: bool) -> VoiceState {
        VoiceState { freq_hz, volume, timbre, gate, pulse_width: 0.5 }
    }

    fn render_mono(nes: &mut Nes, seconds: f32) -> Vec<f32> {
        let frames = (SR as f32 * seconds) as usize;
        let mut buf = vec![0.0f32; frames * 2];
        nes.render_add(&mut buf);
        buf.chunks_exact(2).map(|f| f[0]).collect()
    }

    fn mean(x: &[f32]) -> f32 {
        x.iter().sum::<f32>() / x.len() as f32
    }

    /// Rising zero crossings of (x - mean).
    /// Rising crossings of the mean with hysteresis (the AC-coupled output
    /// droops on flat steps, so a plain threshold would double count).
    fn rising_crossings(x: &[f32]) -> usize {
        let m = mean(x);
        let peak = x.iter().fold(0.0f32, |a, v| a.max((v - m).abs()));
        let h = peak * 0.2;
        let mut below = true;
        let mut n = 0;
        for &v in x {
            if below && v - m > h {
                below = false;
                n += 1;
            } else if !below && v - m < -h {
                below = true;
            }
        }
        n
    }

    #[test]
    fn pulse_440_frequency_matches_hardware_timer() {
        let mut nes = Nes::new(SR);
        nes.set_voice(0, &state(440.0, 1.0, 2, true));
        let x = render_mono(&mut nes, 1.0);

        let t = Nes::timer_for(440.0, 16.0);
        assert_eq!(t, 253);
        let expected = CPU_HZ / (16.0 * (t as f64 + 1.0));
        let measured = rising_crossings(&x) as f64;
        assert!(
            (measured - expected).abs() / expected < 0.015,
            "measured {measured} Hz vs hardware {expected} Hz"
        );
        assert!((measured - 440.0).abs() / 440.0 < 0.02, "measured {measured} Hz vs 440");

        // One pulse at full volume swings about 0.25 peak to peak (AC coupled;
        // skip the coupling transient).
        let x = &x[SR as usize / 4..];
        let hi = x.iter().cloned().fold(f32::MIN, f32::max);
        let lo = x.iter().cloned().fold(f32::MAX, f32::min);
        assert!((hi - lo - 0.25).abs() < 0.03, "peak-to-peak {}", hi - lo);

        // Pulses are only written into the same value on both channels, additively.
        let mut buf = vec![0.5f32; 4];
        nes.render_add(&mut buf);
        assert_eq!(buf[0], buf[1]);
        assert!(buf[0] >= 0.5);
    }

    #[test]
    fn pulse_silenced_below_timer_8() {
        let mut nes = Nes::new(SR);
        // t = 7 -> f = CPU / (16 * 8) ~ 13982 Hz; anything higher is muted.
        nes.set_voice(0, &state(20000.0, 1.0, 2, true));
        let x = render_mono(&mut nes, 0.1);
        // (the held triangle level averages to itself within float rounding)
        assert!(x.iter().all(|&v| v.abs() < 1e-6));
    }

    #[test]
    fn triangle_110_period_and_shape() {
        let mut nes = Nes::new(SR);
        nes.set_voice(2, &state(110.0, 1.0, 0, true));
        let x = render_mono(&mut nes, 1.0);

        let t = Nes::timer_for(110.0, 32.0);
        let expected_hz = CPU_HZ / (32.0 * (t as f64 + 1.0));
        let expected_period = SR as f64 / expected_hz;
        let measured_period = x.len() as f64 / rising_crossings(&x) as f64;
        assert!(
            (measured_period - expected_period).abs() / expected_period < 0.02,
            "period {measured_period} samples vs {expected_period}"
        );

        let max = x.iter().cloned().fold(f32::MIN, f32::max);
        let min = x.iter().cloned().fold(f32::MAX, f32::min);
        let range = max - min;
        assert!(range > 0.05, "min {min} max {max}");

        // Not a square: the largest per-sample jump is a small fraction of
        // the range (a square would jump the full range in one sample).
        let max_slope = x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(max_slope < 0.2 * range, "max slope {max_slope} vs range {range}");

        // Staircase with many distinct levels.
        let mut levels: Vec<i32> = x.iter().map(|v| ((v - min) / range * 64.0).round() as i32).collect();
        levels.sort_unstable();
        levels.dedup();
        assert!(levels.len() >= 16, "only {} distinct levels", levels.len());
    }

    #[test]
    fn triangle_mutes_when_gate_off_or_volume_zero() {
        let mut nes = Nes::new(SR);
        nes.set_voice(2, &state(110.0, 1.0, 0, false));
        assert!(render_mono(&mut nes, 0.05).iter().all(|&v| v.abs() < 1e-6));
        nes.set_voice(2, &state(110.0, 0.0, 0, true));
        assert!(render_mono(&mut nes, 0.05).iter().all(|&v| v.abs() < 1e-6));
        nes.set_voice(2, &state(110.0, 1.0, 0, true));
        assert!(render_mono(&mut nes, 0.05).iter().any(|&v| v > 0.0));
    }

    #[test]
    fn triangle_release_stops_at_the_midpoint_without_a_click() {
        for hz in [55.0f32, 110.0, 220.0, 440.0] {
            let mut nes = Nes::new(SR);
            nes.set_voice(2, &state(hz, 1.0, 0, true));
            let note = render_mono(&mut nes, 0.2);
            let max = note.iter().cloned().fold(f32::MIN, f32::max);
            let min = note.iter().cloned().fold(f32::MAX, f32::min);
            let range = max - min; // full triangle amplitude, 15 steps
            // release at many phases: no jump bigger than two steps, ever
            for k in 0..8 {
                nes.set_voice(2, &state(hz, 1.0, 0, true));
                let lead = render_mono(&mut nes, 0.0013 * k as f32 + 0.01);
                nes.set_voice(2, &state(hz, 0.0, 0, true));
                let tail = render_mono(&mut nes, 0.1);
                assert!(!nes.tri.on, "{hz} Hz: stopped after the release");
                assert!(tri_mid(nes.tri.step), "{hz} Hz: stopped at step {}", nes.tri.step);
                let x: Vec<f32> = lead.iter().chain(tail.iter()).cloned().collect();
                let jump = x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
                assert!(jump < range * 2.0 / 15.0, "{hz} Hz phase {k}: jump {jump} vs range {range}");
                // a new note starts from the held midpoint: no jump either
                nes.set_voice(2, &state(hz, 1.0, 0, true));
                let again = render_mono(&mut nes, 0.02);
                let x: Vec<f32> = tail.iter().chain(again.iter()).cloned().collect();
                let jump = x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
                assert!(jump < range * 2.0 / 15.0, "{hz} Hz phase {k}: restart jump {jump}");
            }
        }
    }

    #[test]
    fn noise_modes_gate_and_mix_bounds() {
        let mut nes = Nes::new(SR);
        nes.set_voice(3, &state(4000.0, 1.0, 0, true));
        let long = render_mono(&mut nes, 0.25);
        nes.reset();
        nes.set_voice(3, &state(4000.0, 1.0, 1, true));
        let short = render_mono(&mut nes, 0.25);

        assert!(long.iter().any(|&v| v != 0.0));
        assert!(short.iter().any(|&v| v != 0.0));
        assert!(long != short, "long and short LFSR modes must differ");
        assert!(long.iter().chain(short.iter()).all(|v| v.is_finite()));

        // Gate off -> silence.
        nes.set_voice(3, &state(4000.0, 1.0, 1, false));
        let _ = render_mono(&mut nes, 0.3); // DC blocker settles
        assert!(render_mono(&mut nes, 0.1).iter().all(|&v| v.abs() < 2e-3));

        // All four voices at max volume stay below full scale and finite.
        nes.reset();
        nes.set_voice(0, &state(440.0, 1.0, 2, true));
        nes.set_voice(1, &state(660.0, 1.0, 1, true));
        nes.set_voice(2, &state(110.0, 1.0, 0, true));
        nes.set_voice(3, &state(8000.0, 1.0, 0, true));
        let all = render_mono(&mut nes, 1.0);
        assert!(all.iter().all(|v| v.is_finite()));
        let peak = all.iter().cloned().fold(0.0f32, f32::max);
        assert!(peak < 1.0 && peak > 0.25, "peak {peak}");
    }

    #[test]
    fn noise_period_mapping_is_monotonic() {
        let mut nes = Nes::new(SR);
        nes.set_voice(3, &state(440.0, 1.0, 0, true));
        assert_eq!(nes.noise.idx, 15);
        nes.set_voice(3, &state(100_000.0, 1.0, 0, true));
        assert_eq!(nes.noise.idx, 2);
        nes.set_voice(3, &state(1_000_000.0, 1.0, 0, true));
        assert_eq!(nes.noise.idx, 0);
    }

    #[test]
    fn renders_one_second_fast() {
        let mut nes = Nes::new(SR);
        nes.set_voice(0, &state(440.0, 1.0, 2, true));
        nes.set_voice(1, &state(659.0, 1.0, 1, true));
        nes.set_voice(2, &state(110.0, 1.0, 0, true));
        nes.set_voice(3, &state(400_000.0, 1.0, 0, true)); // fastest noise period
        let mut buf = vec![0.0f32; SR as usize * 2];
        // Warm-up block, then the timed second.
        nes.render_add(&mut buf[..512]);
        let t0 = std::time::Instant::now();
        nes.render_add(&mut buf);
        let dt = t0.elapsed();
        assert!(dt.as_millis() < 150, "render took {dt:?}");
    }

    fn dpcm_slot(seconds: f32, rate: u8, pcm: bool) -> SampleSlot {
        let sr = 22050;
        let data: Vec<f32> = (0..(seconds * sr as f32) as usize).map(|i| 0.7 * (i as f32 * 440.0 * std::f32::consts::TAU / sr as f32).sin()).collect();
        let mut s = SampleSlot::new("t.wav");
        s.data = Some(Sample::new(data, sr));
        s.rate = rate;
        if !pcm {
            s.encode_dpcm();
        }
        s
    }

    #[test]
    fn dmc_plays_dpcm_then_holds_and_reports_done() {
        let mut nes = Nes::new(SR);
        assert_eq!(nes.voices()[4], VoiceKind::Dpcm);
        nes.set_param(usize::MAX, "dmc", "1");
        let quiet = render_mono(&mut nes, 0.05);
        assert!(quiet.iter().all(|v| v.abs() < 1e-3), "resting at the start level is silent");
        nes.set_sample(4, Some(&dpcm_slot(0.1, 15, false)));
        nes.set_voice(4, &state(crate::key_to_hz(60.0), 1.0, 0, true));
        assert!(!nes.voice_done(4));
        let y = render_mono(&mut nes, 0.08);
        let rms = (y.iter().map(|v| v * v).sum::<f32>() / y.len() as f32).sqrt();
        assert!(rms > 0.02, "it sounds: {rms}");
        // 440 Hz survives the 1-bit coding
        let hz = rising_crossings(&y[400..]) as f32 / ((y.len() - 400) as f32 / SR as f32);
        assert!((hz - 440.0).abs() < 25.0, "{hz} Hz");
        render_mono(&mut nes, 0.1);
        assert!(nes.voice_done(4), "the one-shot ended");
    }

    #[test]
    fn pitched_dpcm_picks_the_nearest_rate_and_pcm_plays_at_its_own_rate() {
        let mut nes = Nes::new(SR);
        nes.set_sample(4, Some(&dpcm_slot(0.5, 7, false)));
        nes.set_voice(4, &state(crate::key_to_hz(72.0), 1.0, 0, true));
        // rate 7 (~8.4 kHz) an octave up is ~16.7 kHz: index 12 (16.9 kHz)
        assert_eq!(nes.dmc.period, DPCM_PERIODS[12] as u32);
        // PCM: a frame every CPU / 22050 cycles at the root
        let mut nes = Nes::new(SR);
        nes.set_sample(4, Some(&dpcm_slot(0.2, 15, true)));
        nes.set_voice(4, &state(crate::key_to_hz(60.0), 1.0, 0, true));
        assert!(nes.dmc.mode == DmcMode::Pcm);
        let y = render_mono(&mut nes, 0.1);
        let hz = rising_crossings(&y[400..]) as f32 / ((y.len() - 400) as f32 / SR as f32);
        assert!((hz - 440.0).abs() < 15.0, "{hz} Hz");
        // a note-off (volume 0) stops it
        nes.set_voice(4, &state(0.0, 0.0, 0, false));
        assert!(nes.voice_done(4));
    }
}
