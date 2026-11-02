//! Atari POKEY (C012294) driven as a four-voice synth. Clean-room, register
//! level model of the audio half of the chip.
//!
//! Each channel owns an 8-bit divider (AUDF) plus AUDC-style distortion and
//! volume. Dividers count native 1,789,790 Hz cycles with the base-clock
//! prescaler folded into the reload value (28 for the 64 kHz base, 114 for
//! the 15.7 kHz base, 1 for a channel on the full 1.79 MHz clock, including
//! the hardware's +4 / +7 reload latency). The 4-, 5-, 17- and 9-bit poly
//! counters run at 1.79 MHz; since they are pure functions of time they are
//! stored as lookup tables indexed by `cycle mod period`.
//!
//! Rendering is event driven at native-cycle precision: the four-channel mix
//! is piecewise constant between divider pulses, so every output sample is
//! the exact box average of the mix over its native cycles (see
//! [`Decimator`]). Frequencies are exact; per-sample work is a few integer
//! ops per divider pulse.
//!
//! Not modelled: AUDC bit 4 (volume-only / DAC mode) and the AUDCTL high-pass
//! filters. `reset` keeps the chip configuration set through `set_param`
//! (clock, pair, poly9) and only clears voices, phases and poly seeds.

use crate::core::{ChipCore, Decimator, VoiceKind, VoiceState};

/// NTSC master clock.
const CLOCK_HZ: f64 = 1_789_790.0;
/// Prescaler for the default 64 kHz base (1.79 MHz / 28 = 63,921 Hz).
const DIV_64K: u32 = 28;
/// Prescaler for the AUDCTL bit 0 base (1.79 MHz / 114 = 15,700 Hz).
const DIV_15K: u32 = 114;
/// Reload latency of an 8-bit channel on the 1.79 MHz clock: f = C / (2 (AUDF + 4)).
const MHZ_LAT_8: u32 = 4;
/// Reload latency of a 16-bit pair on the 1.79 MHz clock: f = C / (2 (AUDF16 + 7)).
const MHZ_LAT_16: u32 = 7;
/// One channel at volume 15 swings +-0.24; all four at full volume sum to 0.96.
const SCALE: f32 = 0.24 / 15.0;
const VOICES: [VoiceKind; 4] = [VoiceKind::Pokey; 4];

const POLY4_LEN: u32 = 15;
const POLY5_LEN: u32 = 31;
const POLY9_LEN: u32 = 511;
const POLY17_LEN: u32 = 131_071;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Base {
    K64,
    K15,
    Mhz,
}

#[derive(Clone, Copy, Debug)]
struct Channel {
    /// Last state pushed by the instrument layer.
    state: VoiceState,
    /// `clock=1.79m` requested (only honoured on channels 0 and 2).
    mhz: bool,
    /// AUDF: 8-bit, or the 16-bit joined value when this is the low channel
    /// of a pair.
    audf: u32,
    /// AUDC bits 7-5 as 0..7.
    dist: u8,
    /// AUDC bits 3-0.
    vol: u8,
    /// Native cycles between divider pulses (>= 4).
    period: u32,
    /// Cycles until the next pulse, 1..=period.
    cnt: u32,
    /// Channel output flip-flop / last sampled poly bit.
    out: bool,
    /// Contributes to the mix (gate on, volume > 0, not the muted high half
    /// of a 16-bit pair).
    active: bool,
}

impl Channel {
    const fn new() -> Self {
        Channel {
            state: VoiceState { freq_hz: 0.0, volume: 0.0, timbre: 2, gate: false, pulse_width: 0.5 },
            mhz: false,
            audf: 0,
            dist: 2,
            vol: 0,
            period: DIV_64K,
            cnt: DIV_64K,
            out: false,
            active: false,
        }
    }
}

pub struct Pokey {
    sample_rate: u32,
    dec: Decimator,
    ch: [Channel; 4],
    /// AUDCTL bit 0: 15.7 kHz base instead of 64 kHz (chip wide).
    clock15: bool,
    /// AUDCTL bit 4: channels 1+2 joined into a 16-bit divider.
    pair12: bool,
    /// AUDCTL bit 3: channels 3+4 joined into a 16-bit divider.
    pair34: bool,
    /// AUDCTL bit 7: the 17-bit poly is shortened to 9 bits.
    poly9: bool,
    /// The LFSR tables, built once and shared by every POKEY (the 17-bit one
    /// is 128 KB; the rack keeps 16 spare units).
    poly4: &'static [u8],
    poly5: &'static [u8],
    poly9t: &'static [u8],
    poly17: &'static [u8],
    idx4: u32,
    idx5: u32,
    /// Index into `poly17` or `poly9t`, whichever is selected.
    idx17: u32,
    /// Current summed output of the active channels, in volume units (-60..60).
    mix: i32,
}

/// Output sequence of the Fibonacci LFSR for x^bits + x^tap + 1, one full
/// period long (2^bits - 1 for the primitive polynomials POKEY uses).
fn poly_table(bits: u32, tap: u32) -> Vec<u8> {
    let len = (1usize << bits) - 1;
    let mut s: u32 = 1;
    let mut t = Vec::with_capacity(len);
    for _ in 0..len {
        t.push((s & 1) as u8);
        let fb = (s ^ (s >> tap)) & 1;
        s = (s >> 1) | (fb << (bits - 1));
    }
    debug_assert_eq!(s, 1, "x^{bits} + x^{tap} + 1 is not primitive");
    t
}

type Tables = (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>);

/// The 4-, 5-, 9- and 17-bit poly tables, built on first use.
fn tables() -> &'static Tables {
    static T: std::sync::OnceLock<Tables> = std::sync::OnceLock::new();
    T.get_or_init(|| (poly_table(4, 3), poly_table(5, 3), poly_table(9, 5), poly_table(17, 12)))
}

/// AUDF (8- or 16-bit) whose output is closest to `freq` Hz on `base`.
fn audf_for(freq: f64, base: Base, pair: bool) -> u32 {
    let (clk, offset) = match base {
        Base::Mhz => (CLOCK_HZ, if pair { MHZ_LAT_16 } else { MHZ_LAT_8 }),
        Base::K64 => (CLOCK_HZ / DIV_64K as f64, 1),
        Base::K15 => (CLOCK_HZ / DIV_15K as f64, 1),
    };
    let max = if pair { 65_535.0 } else { 255.0 };
    let n = (clk / (2.0 * freq)).round() - offset as f64;
    n.clamp(0.0, max) as u32
}

/// Native cycles between divider pulses for the given register value.
fn period_cycles(audf: u32, base: Base, pair: bool) -> u32 {
    match base {
        Base::Mhz => audf + if pair { MHZ_LAT_16 } else { MHZ_LAT_8 },
        Base::K64 => DIV_64K * (audf + 1),
        Base::K15 => DIV_15K * (audf + 1),
    }
}

fn flag(value: &str) -> bool {
    matches!(value.trim(), "1" | "on" | "true" | "yes")
}

impl Pokey {
    pub fn new(sample_rate: u32) -> Self {
        let mut p = Pokey {
            sample_rate,
            dec: Decimator::new(CLOCK_HZ, sample_rate),
            ch: [Channel::new(); 4],
            clock15: false,
            pair12: false,
            pair34: false,
            poly9: false,
            poly4: &tables().0,
            poly5: &tables().1,
            poly9t: &tables().2,
            poly17: &tables().3,
            idx4: 0,
            idx5: 0,
            idx17: 0,
            mix: 0,
        };
        p.refresh_all();
        p
    }

    fn p17_len(&self) -> u32 {
        if self.poly9 {
            POLY9_LEN
        } else {
            POLY17_LEN
        }
    }

    fn base_of(&self, i: usize) -> Base {
        if self.ch[i].mhz && (i == 0 || i == 2) {
            Base::Mhz
        } else if self.clock15 {
            Base::K15
        } else {
            Base::K64
        }
    }

    fn compute_mix(&self) -> i32 {
        let mut m = 0i32;
        for c in &self.ch {
            if c.active {
                let v = c.vol as i32;
                m += if c.out { v } else { -v };
            }
        }
        m
    }

    /// Recompute a channel's registers from its voice state and the chip
    /// configuration. Phase (`cnt`) is preserved so repeated pushes of the
    /// same state are transparent.
    fn refresh(&mut self, i: usize) {
        let pair_low = (i == 0 && self.pair12) || (i == 2 && self.pair34);
        let pair_high = (i == 1 && self.pair12) || (i == 3 && self.pair34);
        let base = self.base_of(i);
        let c = &mut self.ch[i];
        let st = c.state;
        c.dist = st.timbre & 7;
        c.vol = (st.volume.clamp(0.0, 1.0) * 15.0).round() as u8;
        if st.freq_hz.is_finite() && st.freq_hz > 0.0 {
            c.audf = audf_for(st.freq_hz as f64, base, pair_low);
        }
        let max = if pair_low { 0xFFFF } else { 0xFF };
        c.audf = c.audf.min(max);
        c.period = period_cycles(c.audf, base, pair_low);
        if c.cnt > c.period {
            c.cnt = c.period;
        }
        c.active = st.gate && c.vol > 0 && !pair_high;
        self.mix = self.compute_mix();
    }

    fn refresh_all(&mut self) {
        for i in 0..4 {
            self.refresh(i);
        }
    }

    #[inline]
    fn advance_polys(&mut self, step: u32) {
        self.idx4 = (self.idx4 + step) % POLY4_LEN;
        self.idx5 = (self.idx5 + step) % POLY5_LEN;
        self.idx17 = (self.idx17 + step) % self.p17_len();
    }

    /// Run `n` native cycles and return the integral of the mix over them.
    #[inline]
    fn run(&mut self, n: u32) -> i64 {
        let mut rem = n;
        let mut acc = 0i64;
        while rem > 0 {
            // Nothing changes until the nearest divider pulse.
            let mut step = rem;
            for c in &self.ch {
                if c.active && c.cnt < step {
                    step = c.cnt;
                }
            }
            acc += self.mix as i64 * step as i64;
            self.advance_polys(step);
            let b4 = self.poly4[self.idx4 as usize] != 0;
            let b5 = self.poly5[self.idx5 as usize] != 0;
            let b17 = if self.poly9 {
                self.poly9t[self.idx17 as usize] != 0
            } else {
                self.poly17[self.idx17 as usize] != 0
            };
            let mut changed = false;
            for c in &mut self.ch {
                if !c.active {
                    continue;
                }
                c.cnt -= step;
                if c.cnt == 0 {
                    c.cnt = c.period;
                    // Divider pulse. AUDC bit 7 clear: gated by the 5-bit poly.
                    if c.dist & 4 != 0 || b5 {
                        // Bit 5 set: pure tone (toggle). Otherwise sample the
                        // 4-bit (bit 6 set) or 17-bit poly.
                        let new = if c.dist & 1 != 0 {
                            !c.out
                        } else if c.dist & 2 != 0 {
                            b4
                        } else {
                            b17
                        };
                        if new != c.out {
                            c.out = new;
                            changed = true;
                        }
                    }
                }
            }
            if changed {
                self.mix = self.compute_mix();
            }
            rem -= step;
        }
        acc
    }
}

impl ChipCore for Pokey {
    fn name(&self) -> &'static str {
        "atari"
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn voices(&self) -> &[VoiceKind] {
        &VOICES
    }

    fn set_voice(&mut self, voice: usize, state: &VoiceState) {
        if voice < 4 {
            self.ch[voice].state = *state;
            self.refresh(voice);
        }
    }

    fn set_param(&mut self, voice: usize, key: &str, value: &str) {
        let v = value.trim();
        match key.trim() {
            "clock" => match v {
                "64k" | "64K" => {
                    self.clock15 = false;
                    if voice < 4 {
                        self.ch[voice].mhz = false;
                    }
                }
                "15k" | "15K" => self.clock15 = true,
                "1.79m" | "1.79M" | "1.8m" | "mhz" if voice == 0 || voice == 2 => {
                    self.ch[voice].mhz = true;
                }
                _ => return,
            },
            "pair" => match voice {
                0 => self.pair12 = flag(v),
                2 => self.pair34 = flag(v),
                _ => return,
            },
            "poly9" => {
                let on = flag(v);
                if on != self.poly9 {
                    self.poly9 = on;
                    self.idx17 %= self.p17_len();
                }
            }
            _ => return,
        }
        self.refresh_all();
    }

    fn reset(&mut self) {
        for c in &mut self.ch {
            c.state = VoiceState::default();
            c.out = false;
            c.active = false;
            c.cnt = c.period;
        }
        self.idx4 = 0;
        self.idx5 = 0;
        self.idx17 = 0;
        self.dec = Decimator::new(CLOCK_HZ, self.sample_rate);
        self.refresh_all();
    }

    fn render_add(&mut self, out: &mut [f32]) {
        for frame in out.chunks_exact_mut(2) {
            let n = self.dec.cycles_for_next_sample();
            let v = if n == 0 {
                self.mix as f32 * SCALE
            } else {
                self.run(n) as f32 * (SCALE / n as f32)
            };
            frame[0] += v;
            frame[1] += v;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn voice(freq_hz: f32, volume: f32, timbre: u8, gate: bool) -> VoiceState {
        VoiceState { freq_hz, volume, timbre, gate, pulse_width: 0.5 }
    }

    /// Render `secs` of audio and return the left channel.
    fn render(p: &mut Pokey, secs: f64) -> Vec<f32> {
        let n = (p.sample_rate as f64 * secs).round() as usize;
        let mut buf = vec![0.0f32; n * 2];
        p.render_add(&mut buf);
        for f in buf.chunks_exact(2) {
            assert!(f[0].is_finite() && f[1].is_finite(), "non-finite sample");
            assert_eq!(f[0], f[1], "mono core must write both channels");
        }
        buf.iter().step_by(2).copied().collect()
    }

    /// Indices where the sign goes from negative to positive (zeros ignored).
    fn rising_edges(x: &[f32]) -> Vec<usize> {
        let mut prev = 0i8;
        let mut v = Vec::new();
        for (i, &s) in x.iter().enumerate() {
            let sg = if s > 0.0 { 1 } else if s < 0.0 { -1 } else { 0 };
            if sg != 0 {
                if prev == -1 && sg == 1 {
                    v.push(i);
                }
                prev = sg;
            }
        }
        v
    }

    fn sign_changes(x: &[f32]) -> usize {
        let mut prev = 0i8;
        let mut n = 0;
        for &s in x {
            let sg = if s > 0.0 { 1 } else if s < 0.0 { -1 } else { 0 };
            if sg != 0 {
                if prev != 0 && sg != prev {
                    n += 1;
                }
                prev = sg;
            }
        }
        n
    }

    fn measured_hz(x: &[f32], sr: f64) -> f64 {
        let e = rising_edges(x);
        assert!(e.len() > 10, "too few periods to measure");
        (e.len() - 1) as f64 * sr / (e[e.len() - 1] - e[0]) as f64
    }

    #[test]
    fn poly_tables_have_full_period_and_balance() {
        let p = Pokey::new(48_000);
        for (t, len) in [
            (p.poly4, POLY4_LEN),
            (p.poly5, POLY5_LEN),
            (p.poly9t, POLY9_LEN),
            (p.poly17, POLY17_LEN),
        ] {
            assert_eq!(t.len() as u32, len);
            let ones: u32 = t.iter().map(|&b| b as u32).sum();
            // An m-sequence has exactly one more 1 than 0.
            assert_eq!(ones, len.div_ceil(2));
        }
    }

    #[test]
    fn pure_tone_64k_base_lands_on_audf_72() {
        let mut p = Pokey::new(48_000);
        p.set_voice(0, &voice(440.0, 1.0, 5, true));
        let audf = p.ch[0].audf;
        assert_eq!(audf, 72, "440 Hz on the 64 kHz base should pick AUDF 72");
        let exact = CLOCK_HZ / DIV_64K as f64 / (2.0 * (audf as f64 + 1.0)); // 437.8 Hz
        let x = render(&mut p, 1.0);
        let f = measured_hz(&x, 48_000.0);
        let err = (f - exact).abs() / exact;
        assert!(err < 0.015, "measured {f:.2} Hz, exact for AUDF {audf} is {exact:.2} Hz");
        // The 8-bit divider is authentically out of tune: not 440, but close.
        assert!((f - 440.0).abs() > 1.0 && (f - 440.0).abs() < 440.0 * 0.02, "{f}");
        let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.2 && peak < 0.26, "one channel at vol 15 should peak near 0.24, got {peak}");
    }

    #[test]
    fn pure_tone_15k_base() {
        let mut p = Pokey::new(48_000);
        p.set_param(usize::MAX, "clock", "15k");
        p.set_voice(0, &voice(440.0, 1.0, 5, true));
        assert_eq!(p.ch[0].audf, 17);
        let exact = CLOCK_HZ / DIV_15K as f64 / (2.0 * 18.0); // 436.1 Hz
        let x = render(&mut p, 1.0);
        let f = measured_hz(&x, 48_000.0);
        assert!((f - exact).abs() / exact < 0.015, "{f} vs {exact}");
    }

    #[test]
    fn sixteen_bit_pair_at_1_79mhz_is_in_tune() {
        let mut p = Pokey::new(48_000);
        p.set_param(0, "clock", "1.79m");
        p.set_param(0, "pair", "1");
        p.set_voice(0, &voice(440.0, 1.0, 5, true));
        // The second half of the pair is muted even if driven.
        p.set_voice(1, &voice(1000.0, 1.0, 5, true));
        assert_eq!(p.ch[0].audf, 2027, "AUDF16 = round(1789790 / 880) - 7");
        assert!(!p.ch[1].active);
        let x = render(&mut p, 1.0);
        let f = measured_hz(&x, 48_000.0);
        assert!((f - 440.0).abs() / 440.0 < 0.005, "measured {f:.3} Hz");

        // 8-bit channel on 1.79 MHz: f = C / (2 (AUDF + 4)).
        let mut q = Pokey::new(48_000);
        q.set_param(2, "clock", "1.79m");
        q.set_voice(2, &voice(4000.0, 1.0, 5, true));
        let audf = q.ch[2].audf;
        assert_eq!(audf, 220);
        let exact = CLOCK_HZ / (2.0 * (audf as f64 + 4.0));
        let x = render(&mut q, 0.5);
        let f = measured_hz(&x, 48_000.0);
        assert!((f - exact).abs() / exact < 0.01, "{f} vs {exact}");
    }

    #[test]
    fn poly_distortions_are_noisy_where_tone_is_regular() {
        // Same AUDF (72 on the 64 kHz base) for every distortion.
        let crossings = |dist: u8| {
            let mut p = Pokey::new(48_000);
            p.set_voice(0, &voice(440.0, 1.0, dist, true));
            assert_eq!(p.ch[0].audf, 72);
            let x = render(&mut p, 1.0);
            (sign_changes(&x), x)
        };
        let (tone, tx) = crossings(5);
        let (noise17, _) = crossings(4);
        let (noise17_gated, _) = crossings(0);
        // A pure tone toggles on every divider pulse (2 * 437.8 per second);
        // a poly-sampled output can change at most once per pulse, and does
        // so about half the time, so noise has fewer but irregular crossings.
        assert!((tone as i64 - 876).abs() < 10, "tone crossings {tone}");
        assert!(noise17 > tone / 4 && noise17 < tone * 3 / 4, "17-bit crossings {noise17} vs tone {tone}");
        assert!(noise17_gated > tone / 10 && noise17_gated < tone * 3 / 4, "{noise17_gated}");
        // Tone edges are evenly spaced; noise edges are not.
        let te = rising_edges(&tx);
        let gaps: Vec<usize> = te.windows(2).map(|w| w[1] - w[0]).collect();
        let (gmin, gmax) = (gaps.iter().min().unwrap(), gaps.iter().max().unwrap());
        assert!(gmax - gmin <= 1, "tone period jitter {gmin}..{gmax}");
    }

    #[test]
    fn poly17_is_nonrepeating_and_poly4_is_a_short_buzz() {
        // 20,110 Hz is exactly 89 native cycles per sample, and AUDF 85 on the
        // 1.79 MHz clock is one divider pulse every 89 cycles, so the sampled
        // poly bit lands once per output sample at a fixed phase.
        let sr = 20_110;
        let f = CLOCK_HZ / (2.0 * 89.0);
        let make = |dist: u8| {
            let mut p = Pokey::new(sr);
            p.set_param(0, "clock", "1.79m");
            p.set_voice(0, &voice(f as f32, 1.0, dist, true));
            assert_eq!(p.ch[0].audf, 85);
            assert_eq!(p.ch[0].period, 89);
            let x = render(&mut p, 0.8); // 16,088 samples
            x[200..].to_vec()
        };

        // Distortion 6: 4-bit poly, period 15 pulses = 15 samples here.
        let buzz = make(6);
        for i in 0..(buzz.len() - 15) {
            assert!((buzz[i] - buzz[i + 15]).abs() < 1e-6, "4-bit poly not periodic at {i}");
        }
        assert!(buzz.iter().any(|&v| (v - buzz[0]).abs() > 1e-3), "buzz is flat");

        // Distortion 0: 17-bit poly (gated by the 5-bit poly) never repeats
        // within 10,000 samples.
        let noise = make(0);
        let n = 10_000;
        assert!(noise.len() >= n + 5000);
        for p in 1..=5000usize {
            let repeats = (0..n).all(|i| (noise[i] - noise[i + p]).abs() < 1e-6);
            assert!(!repeats, "17-bit poly output repeats with period {p}");
        }
        // Ungated 17-bit: close to a coin flip per pulse.
        let white = make(4);
        let ch = sign_changes(&white);
        assert!(ch > white.len() / 3 && ch < white.len() * 2 / 3, "{ch} of {}", white.len());

        // poly9 shortens the sequence to 511 pulses.
        let mut p = Pokey::new(sr);
        p.set_param(usize::MAX, "poly9", "1");
        p.set_param(0, "clock", "1.79m");
        p.set_voice(0, &voice(f as f32, 1.0, 4, true));
        let x = render(&mut p, 0.6);
        let x = &x[200..];
        for i in 0..(x.len() - 511) {
            assert!((x[i] - x[i + 511]).abs() < 1e-6, "9-bit poly not periodic at {i}");
        }
    }

    #[test]
    fn silence_levels_and_speed() {
        let mut p = Pokey::new(48_000);
        // Gate off and volume 0 are both silent.
        p.set_voice(0, &voice(440.0, 1.0, 5, false));
        p.set_voice(1, &voice(440.0, 0.0, 5, true));
        let x = render(&mut p, 0.1);
        assert!(x.iter().all(|&v| v == 0.0));

        // Four channels at full volume stay below 1.0 and clearly above one.
        let freqs = [440.0, 660.0, 880.0, 1100.0];
        for (i, &f) in freqs.iter().enumerate() {
            p.set_voice(i, &voice(f, 1.0, 5, true));
        }
        let x = render(&mut p, 1.0);
        let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak < 1.0 && peak > 0.5, "four-voice peak {peak}");

        // Reset silences immediately.
        p.reset();
        let x = render(&mut p, 0.05);
        assert!(x.iter().all(|&v| v == 0.0));

        // Mixed distortions, 1 s of 48 kHz stereo well under the budget.
        let mut p = Pokey::new(48_000);
        p.set_param(2, "clock", "1.79m");
        for (i, d) in [0u8, 4, 5, 6].iter().enumerate() {
            p.set_voice(i, &voice(220.0 * (i as f32 + 1.0), 1.0, *d, true));
        }
        let mut buf = vec![0.0f32; 48_000 * 2];
        p.render_add(&mut buf[..2]); // warm-up
        let t = Instant::now();
        p.render_add(&mut buf);
        let ms = t.elapsed().as_secs_f64() * 1e3;
        eprintln!("pokey: 1 s of 48 kHz stereo, 4 voices: {ms:.2} ms");
        assert!(ms < 150.0, "1 s render took {ms:.1} ms");
        assert!(buf.iter().all(|v| v.is_finite()));
        assert!(buf.iter().any(|&v| v != 0.0));
    }

    #[test]
    fn params_are_scoped_and_unknown_ignored() {
        let mut p = Pokey::new(48_000);
        p.set_param(1, "clock", "1.79m"); // invalid on channel 2: ignored
        p.set_param(3, "pair", "1"); // only voices 0 and 2 may pair
        p.set_param(0, "bogus", "1");
        assert!(!p.ch[1].mhz && !p.pair12 && !p.pair34);
        p.set_voice(1, &voice(440.0, 1.0, 5, true));
        assert_eq!(p.ch[1].audf, 72);
        // 15k is chip wide; 64k restores the default for the chip and voice.
        p.set_param(0, "clock", "1.79m");
        p.set_param(usize::MAX, "clock", "15k");
        p.set_voice(0, &voice(440.0, 1.0, 5, true));
        // 440 Hz is too low for an 8-bit divider on 1.79 MHz: clamps to 255.
        assert_eq!(p.ch[0].audf, 255);
        assert_eq!(p.ch[0].period, 259, "1.79m channel ignores 15k");
        assert_eq!(p.ch[1].audf, 17);
        p.set_param(usize::MAX, "clock", "64k");
        p.set_voice(1, &voice(440.0, 1.0, 5, true));
        assert_eq!(p.ch[1].audf, 72);
    }
}
