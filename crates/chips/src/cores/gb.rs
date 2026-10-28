//! Game Boy (DMG) APU core, driven as a synth.
//!
//! Clean-room, register-level model of the four DMG channels:
//!
//! * two pulse channels (11-bit period `x`, f = 131072 / (2048 - x) Hz, four
//!   hardware duty patterns, 4-bit volume),
//! * the wave channel (f = 65536 / (2048 - x) Hz over 32 four-bit samples,
//!   volume only as shift 0/1/2/mute),
//! * the noise channel (15-bit LFSR, 7-bit "metallic" mode, clock
//!   524288 / r / 2^(s+1) Hz).
//!
//! Each channel runs on its own hardware timer; we advance every timer by the
//! exact fractional number of steps per output sample and box-average the DAC
//! level over the sample, so pitch is exactly the hardware pitch for the
//! quantized register and aliasing is tamed without any per-cycle loop.
//!
//! The channel DACs are mapped to bipolar values centred on the channel's own
//! swing (the hardware output capacitor removes the DC anyway), so note on/off
//! does not click with a DC step. Sweep, length and envelope units are not
//! modelled: the instrument layer above does envelopes.

use crate::core::{ChipCore, VoiceKind, VoiceState};

/// Pulse duty-step clock: 4194304 / 4 Hz, 8 steps per period.
const PULSE_STEP_HZ: f64 = 1_048_576.0;
/// Wave sample clock: 4194304 / 2 Hz, 32 steps per period.
const WAVE_STEP_HZ: f64 = 2_097_152.0;
/// Noise LFSR base clock: 4194304 / 8 Hz.
const NOISE_BASE_HZ: f64 = 524_288.0;

/// One full-volume pulse peaks at this level (±).
const SCALE: f32 = 0.24;

/// Hardware duty patterns, bit 7 played first.
const DUTY: [u8; 4] = [0b0000_0001, 0b1000_0001, 0b1000_0111, 0b0111_1110];

/// Wavetable preset index reserved for `set_param("wave", "<32 hex digits>")`.
const CUSTOM_WAVE: usize = 7;

#[derive(Clone, Copy)]
struct Voice {
    /// Audible: gate on and volume > 0 (and for wave, a non-mute shift).
    on: bool,
    /// 4-bit volume (pulse, noise) or wave shift (0, 1, 2; 4 = mute).
    vol: u8,
    timbre: u8,
    /// 11-bit period register for pulse/wave.
    period: u16,
    /// Noise: clock shift `s` (0..13) and divisor code `r` (0..7).
    noise_shift: u8,
    noise_div: u8,
    /// Last requested pitch, so the register search runs only on change.
    last_hz: f32,
    /// Timer steps per output sample for the current register.
    spd: f64,
    /// Fraction of the current timer step already elapsed (0..1).
    frac: f64,
    /// Duty position (0..7) or wave sample position (0..31).
    pos: u32,
    /// 15-bit LFSR.
    lfsr: u16,
    pan_l: bool,
    pan_r: bool,
}

impl Voice {
    const fn new() -> Self {
        Voice {
            on: false,
            vol: 0,
            timbre: 0,
            period: 0,
            noise_shift: 0,
            noise_div: 0,
            last_hz: 0.0,
            spd: 0.0,
            frac: 0.0,
            pos: 0,
            lfsr: 0x7FFF,
            pan_l: true,
            pan_r: true,
        }
    }

    fn reset_phase(&mut self) {
        self.frac = 0.0;
        self.pos = 0;
        self.lfsr = 0x7FFF;
    }
}

pub struct GameBoy {
    sample_rate: u32,
    voices: [VoiceKind; 4],
    v: [Voice; 4],
    /// 8 wavetables of 32 four-bit samples; index 7 is the custom one.
    tables: [[u8; 32]; 8],
}

impl GameBoy {
    pub fn new(sample_rate: u32) -> Self {
        GameBoy {
            sample_rate: sample_rate.max(1),
            voices: [VoiceKind::Pulse, VoiceKind::Pulse, VoiceKind::Wave, VoiceKind::Noise],
            v: [Voice::new(); 4],
            tables: build_tables(),
        }
    }

    /// Period register for a pulse/wave pitch: x = 2048 - base / f, clamped.
    fn period_reg(base: f64, hz: f32) -> u16 {
        let x = (2048.0 - base / hz as f64).round();
        x.clamp(0.0, 2047.0) as u16
    }

    /// (s, r) whose LFSR clock is nearest (in ratio) to `hz`.
    fn noise_regs(hz: f32) -> (u8, u8) {
        let target = (hz.max(1e-3) as f64).ln();
        let mut best = (0u8, 0u8);
        let mut best_err = f64::INFINITY;
        for s in 0..=13u8 {
            for code in 0..=7u8 {
                let r = if code == 0 { 0.5 } else { code as f64 };
                let rate = NOISE_BASE_HZ / r / f64::from(1u32 << (s + 1));
                let err = (rate.ln() - target).abs();
                if err < best_err {
                    best_err = err;
                    best = (s, code);
                }
            }
        }
        best
    }

    fn noise_rate_hz(shift: u8, code: u8) -> f64 {
        let r = if code == 0 { 0.5 } else { code as f64 };
        NOISE_BASE_HZ / r / f64::from(1u32 << (shift + 1))
    }

    fn set_pan(v: &mut Voice, value: &str) {
        match value.trim() {
            "l" | "L" | "left" => {
                v.pan_l = true;
                v.pan_r = false;
            }
            "r" | "R" | "right" => {
                v.pan_l = false;
                v.pan_r = true;
            }
            "c" | "C" | "center" | "centre" | "lr" | "both" => {
                v.pan_l = true;
                v.pan_r = true;
            }
            _ => {}
        }
    }
}

/// Box-average a channel's DAC level over one output sample while advancing
/// its timer by `spd` steps. `frac` is the elapsed fraction of the current
/// step; `level` reads the DAC for the current state, `advance` steps it.
#[inline]
fn box_avg<S>(
    state: &mut S,
    frac: &mut f64,
    spd: f64,
    level: impl Fn(&S) -> f32,
    advance: impl Fn(&mut S),
) -> f32 {
    let mut left = spd;
    let mut acc = 0.0f64;
    loop {
        let room = 1.0 - *frac;
        if left < room {
            acc += f64::from(level(state)) * left;
            *frac += left;
            break;
        }
        acc += f64::from(level(state)) * room;
        left -= room;
        *frac = 0.0;
        advance(state);
    }
    (acc / spd) as f32
}

/// One LFSR clock. Feedback = bit0 XOR bit1 goes into bit 14 (and bit 6 in
/// 7-bit mode).
#[inline]
fn lfsr_step(lfsr: &mut u16, short: bool) {
    let fb = (*lfsr ^ (*lfsr >> 1)) & 1;
    let mut n = (*lfsr >> 1) | (fb << 14);
    if short {
        n = (n & !(1 << 6)) | (fb << 6);
    }
    *lfsr = n;
}

#[allow(clippy::needless_range_loop)] // one index fills eight tables at once
fn build_tables() -> [[u8; 32]; 8] {
    use std::f64::consts::PI;
    let q = |x: f64| -> u8 { (x * 15.0).round().clamp(0.0, 15.0) as u8 };
    let mut t = [[0u8; 32]; 8];
    for i in 0..32 {
        let x = i as f64 / 32.0;
        let ph = 2.0 * PI * x;
        // 0: sawtooth
        t[0][i] = q(i as f64 / 31.0);
        // 1: triangle
        t[1][i] = if i < 16 { i as u8 } else { (31 - i) as u8 };
        // 2: sine
        t[2][i] = q(0.5 + 0.5 * ph.sin());
        // 3: 50% square
        t[3][i] = if i < 16 { 15 } else { 0 };
        // 4: organ = sine + 2nd + 4th harmonic
        let organ = ph.sin() + 0.5 * (2.0 * ph).sin() + 0.25 * (4.0 * ph).sin();
        t[4][i] = q(0.5 + 0.5 * organ / 1.55);
        // 5: 25% pulse
        t[5][i] = if i < 8 { 15 } else { 0 };
        // 6: bass (rounded saw)
        t[6][i] = q((0.5 * PI * i as f64 / 31.0).sin());
        // 7: custom, starts as a sine
        t[7][i] = t[2][i];
    }
    t
}

impl ChipCore for GameBoy {
    fn name(&self) -> &'static str {
        "gameboy"
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn voices(&self) -> &[VoiceKind] {
        &self.voices
    }

    fn set_voice(&mut self, voice: usize, state: &VoiceState) {
        if voice >= 4 {
            return;
        }
        let out_hz = f64::from(self.sample_rate);
        let v = &mut self.v[voice];
        let hz = state.freq_hz;
        let pitch_changed = hz > 0.0 && hz.is_finite() && hz != v.last_hz;
        if pitch_changed {
            v.last_hz = hz;
        }
        match voice {
            0 | 1 => {
                if pitch_changed {
                    v.period = Self::period_reg(131_072.0, hz);
                    v.spd = PULSE_STEP_HZ / f64::from(2048 - u32::from(v.period)) / out_hz;
                }
                v.vol = (state.volume.clamp(0.0, 1.0) * 15.0).round() as u8;
                v.timbre = state.timbre & 3;
                v.on = state.gate && v.vol > 0 && v.spd > 0.0;
            }
            2 => {
                if pitch_changed {
                    v.period = Self::period_reg(65_536.0, hz);
                    v.spd = WAVE_STEP_HZ / f64::from(2048 - u32::from(v.period)) / out_hz;
                }
                let vol = state.volume;
                v.vol = if vol <= 0.0 {
                    4
                } else if vol <= 0.25 {
                    2
                } else if vol <= 0.5 {
                    1
                } else {
                    0
                };
                // Only `set_param("wave", ..)` selects the custom table.
                if state.timbre as usize != CUSTOM_WAVE || v.timbre as usize == CUSTOM_WAVE {
                    v.timbre = state.timbre.min(CUSTOM_WAVE as u8);
                }
                v.on = state.gate && v.vol < 4 && v.spd > 0.0;
            }
            _ => {
                if pitch_changed {
                    let (s, r) = Self::noise_regs(hz);
                    v.noise_shift = s;
                    v.noise_div = r;
                    v.spd = Self::noise_rate_hz(s, r) / out_hz;
                }
                v.vol = (state.volume.clamp(0.0, 1.0) * 15.0).round() as u8;
                v.timbre = state.timbre & 1;
                v.on = state.gate && v.vol > 0 && v.spd > 0.0;
            }
        }
    }

    fn set_param(&mut self, voice: usize, key: &str, value: &str) {
        match key {
            "pan" => {
                if voice == usize::MAX {
                    for v in &mut self.v {
                        Self::set_pan(v, value);
                    }
                } else if voice < 4 {
                    Self::set_pan(&mut self.v[voice], value);
                }
            }
            "wave" if voice == 2 || voice == usize::MAX => {
                let val = value.trim();
                if val.len() == 32 && val.bytes().all(|b| b.is_ascii_hexdigit()) {
                    for (dst, b) in self.tables[CUSTOM_WAVE].iter_mut().zip(val.bytes()) {
                        *dst = (b as char).to_digit(16).unwrap_or(0) as u8;
                    }
                    self.v[2].timbre = CUSTOM_WAVE as u8;
                } else if let Ok(idx) = val.parse::<u8>() {
                    self.v[2].timbre = idx.min(CUSTOM_WAVE as u8);
                }
            }
            _ => {}
        }
    }

    fn reset(&mut self) {
        for v in &mut self.v {
            v.on = false;
            v.vol = 0;
            v.last_hz = 0.0;
            v.spd = 0.0;
            v.reset_phase();
        }
    }

    fn render_add(&mut self, out: &mut [f32]) {
        let frames = out.len() / 2;
        if frames == 0 {
            return;
        }
        for (i, v) in self.v.iter_mut().enumerate() {
            if !v.on || !(v.pan_l || v.pan_r) {
                continue;
            }
            let gl = if v.pan_l { SCALE } else { 0.0 };
            let gr = if v.pan_r { SCALE } else { 0.0 };
            let spd = v.spd;
            match i {
                0 | 1 => {
                    let duty = DUTY[v.timbre as usize & 3];
                    let amp = f32::from(v.vol) / 15.0;
                    let level = |p: &u32| if (duty >> (7 - *p)) & 1 == 1 { amp } else { -amp };
                    let advance = |p: &mut u32| *p = (*p + 1) & 7;
                    for f in out.chunks_exact_mut(2).take(frames) {
                        let s = box_avg(&mut v.pos, &mut v.frac, spd, level, advance);
                        f[0] += s * gl;
                        f[1] += s * gr;
                    }
                }
                2 => {
                    let table = self.tables[v.timbre as usize & 7];
                    let shift = v.vol.min(3);
                    // Centre the shifted 4-bit range so the wave has no DC.
                    let mid = 7.5 / f32::from(1u8 << shift);
                    let level = |p: &u32| (f32::from(table[*p as usize & 31] >> shift) - mid) / 7.5;
                    let advance = |p: &mut u32| *p = (*p + 1) & 31;
                    for f in out.chunks_exact_mut(2).take(frames) {
                        let s = box_avg(&mut v.pos, &mut v.frac, spd, level, advance);
                        f[0] += s * gl;
                        f[1] += s * gr;
                    }
                }
                _ => {
                    let short = v.timbre & 1 == 1;
                    let amp = f32::from(v.vol) / 15.0;
                    // Output is high when bit 0 is clear.
                    let level = |l: &u16| if *l & 1 == 0 { amp } else { -amp };
                    let advance = |l: &mut u16| lfsr_step(l, short);
                    for f in out.chunks_exact_mut(2).take(frames) {
                        let s = box_avg(&mut v.lfsr, &mut v.frac, spd, level, advance);
                        f[0] += s * gl;
                        f[1] += s * gr;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    fn on(hz: f32, vol: f32, timbre: u8) -> VoiceState {
        VoiceState { freq_hz: hz, volume: vol, timbre, gate: true, pulse_width: 0.5 }
    }

    fn render(gb: &mut GameBoy, seconds: f32) -> Vec<f32> {
        let frames = (SR as f32 * seconds) as usize;
        let mut out = vec![0.0f32; frames * 2];
        // Render in blocks like the engine does.
        for block in out.chunks_mut(2 * 512) {
            gb.render_add(block);
        }
        out
    }

    fn left(buf: &[f32]) -> Vec<f32> {
        buf.iter().step_by(2).copied().collect()
    }

    fn rising_crossings(x: &[f32]) -> usize {
        let mean = x.iter().map(|&v| v as f64).sum::<f64>() / x.len() as f64;
        let mut n = 0;
        let mut prev = x[0] as f64 - mean;
        for &s in &x[1..] {
            let c = s as f64 - mean;
            if prev < 0.0 && c >= 0.0 {
                n += 1;
            }
            prev = c;
        }
        n
    }

    fn assert_finite(buf: &[f32]) {
        assert!(buf.iter().all(|v| v.is_finite()), "NaN/inf in output");
    }

    #[test]
    fn gb_pulse_440_hz_pitch() {
        let mut gb = GameBoy::new(SR);
        gb.set_voice(0, &on(440.0, 1.0, 2));
        let buf = render(&mut gb, 1.0);
        assert_finite(&buf);
        let l = left(&buf);
        let n = rising_crossings(&l) as f64;
        let x = (2048.0 - 131072.0 / 440.0f64).round();
        let hw = 131072.0 / (2048.0 - x);
        assert!((n - hw).abs() / hw < 0.015, "got {n} crossings, hardware {hw}");
        assert!((n - 440.0).abs() / 440.0 < 0.02, "got {n} crossings, want ~440");
        let peak = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.2 && peak < 0.3, "peak {peak}");
    }

    #[test]
    fn gb_wave_saw_220_hz() {
        let mut gb = GameBoy::new(SR);
        gb.set_voice(2, &on(220.0, 1.0, 0));
        let buf = render(&mut gb, 1.0);
        assert_finite(&buf);
        let l = left(&buf);
        let n = rising_crossings(&l) as f64;
        assert!((n - 220.0).abs() / 220.0 < 0.02, "got {n} crossings, want ~220");
        let mut levels: Vec<i32> = l.iter().map(|v| (v * 10000.0).round() as i32).collect();
        levels.sort_unstable();
        levels.dedup();
        assert!(levels.len() > 2, "only {} distinct levels", levels.len());
    }

    #[test]
    fn gb_wave_custom_table_and_volume_steps() {
        let mut gb = GameBoy::new(SR);
        gb.set_param(2, "wave", "0123456789abcdeffedcba9876543210");
        gb.set_voice(2, &on(220.0, 1.0, 7));
        let full = left(&render(&mut gb, 0.1));
        gb.set_voice(2, &on(220.0, 0.4, 7));
        let half = left(&render(&mut gb, 0.1));
        gb.set_voice(2, &on(220.0, 0.2, 7));
        let quarter = left(&render(&mut gb, 0.1));
        let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let (pf, ph, pq) = (peak(&full), peak(&half), peak(&quarter));
        assert!(pf > 0.2, "custom table silent: {pf}");
        assert!(ph < pf * 0.6 && ph > pf * 0.4, "half {ph} vs full {pf}");
        assert!(pq < pf * 0.35 && pq > pf * 0.15, "quarter {pq} vs full {pf}");
        // Garbage values are ignored.
        gb.set_param(2, "wave", "not-hex");
        assert_eq!(gb.v[2].timbre as usize, CUSTOM_WAVE);
    }

    #[test]
    fn gb_noise_modes_pan_gate_and_headroom() {
        // 15-bit vs 7-bit differ, both nonzero.
        let mut gb = GameBoy::new(SR);
        gb.set_voice(3, &on(8000.0, 1.0, 0));
        let white = render(&mut gb, 0.2);
        gb.reset();
        gb.set_voice(3, &on(8000.0, 1.0, 1));
        let metal = render(&mut gb, 0.2);
        assert_finite(&white);
        assert_finite(&metal);
        assert!(white.iter().any(|&v| v != 0.0));
        assert!(metal.iter().any(|&v| v != 0.0));
        assert!(white != metal, "15-bit and 7-bit noise are identical");

        // Pan left: right channel silent.
        let mut gb = GameBoy::new(SR);
        gb.set_param(0, "pan", "l");
        gb.set_voice(0, &on(440.0, 1.0, 2));
        let buf = render(&mut gb, 0.1);
        assert!(buf.iter().step_by(2).any(|&v| v != 0.0));
        assert!(buf.iter().skip(1).step_by(2).all(|&v| v == 0.0));

        // Gate off: silence.
        let mut gb = GameBoy::new(SR);
        let mut st = on(440.0, 1.0, 2);
        st.gate = false;
        gb.set_voice(0, &st);
        gb.set_voice(2, &st);
        gb.set_voice(3, &st);
        assert!(render(&mut gb, 0.1).iter().all(|&v| v == 0.0));

        // All four voices at max: finite and below 1.0.
        let mut gb = GameBoy::new(SR);
        gb.set_voice(0, &on(440.0, 1.0, 3));
        gb.set_voice(1, &on(660.0, 1.0, 3));
        gb.set_voice(2, &on(110.0, 1.0, 0));
        gb.set_voice(3, &on(4000.0, 1.0, 0));
        let buf = render(&mut gb, 1.0);
        assert_finite(&buf);
        let peak = buf.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak < 1.0 && peak > 0.3, "peak {peak}");
    }

    #[test]
    fn gb_noise_pitch_mapping_is_monotonic() {
        let lo = GameBoy::noise_regs(100.0);
        let hi = GameBoy::noise_regs(1_000_000.0);
        assert!(GameBoy::noise_rate_hz(lo.0, lo.1) < GameBoy::noise_rate_hz(hi.0, hi.1));
        assert_eq!(hi, (0, 0)); // fastest clock: s=0, r=0.5
    }

    #[test]
    fn gb_perf_one_second_under_150ms() {
        let mut gb = GameBoy::new(SR);
        gb.set_voice(0, &on(440.0, 1.0, 2));
        gb.set_voice(1, &on(660.0, 1.0, 1));
        gb.set_voice(2, &on(220.0, 1.0, 4));
        gb.set_voice(3, &on(8000.0, 1.0, 0));
        // Warm-up.
        let _ = render(&mut gb, 0.05);
        let t = std::time::Instant::now();
        let buf = render(&mut gb, 1.0);
        let dt = t.elapsed();
        assert_finite(&buf);
        eprintln!("gb: 1 s stereo render took {dt:?}");
        assert!(dt.as_millis() < 150, "1 s render took {dt:?}");
    }
}
