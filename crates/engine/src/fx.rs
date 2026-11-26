//! The song's shared effects: one reverb and one chorus on send buses that
//! every track (SoundFont, chip and sample) feeds by its `reverb=` and
//! `chorus=`, and the master stage (`master:` level and a peak limiter on
//! the whole mix).
//!
//! Everything here is built on the control thread with its largest buffers
//! ([`Reverb::new`], [`Chorus::new`]); changing the room or the decay time
//! later only changes lengths and coefficients inside them, so the audio
//! callback never allocates.

use score::ReverbType;

/// Comb filter lengths of Freeverb (Jezar's public-domain reverb) at 44.1 kHz.
const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
/// All-pass lengths at 44.1 kHz.
const ALLPASSES: [usize; 4] = [556, 441, 341, 225];
/// Extra samples of the right channel's filters (the stereo spread).
const SPREAD: usize = 23;
/// Longest pre-delay, seconds.
const MAX_PREDELAY_S: f32 = 0.1;
/// Below this the reverb's and the chorus's output counts as silent (−100 dBFS).
const QUIET: f32 = 1e-5;
/// Overall level of the reverb's output: a send of 100 on a held note
/// gives a tail somewhat under the dry level.
const REVERB_WET: f32 = 0.03;

/// How one room sounds: the size of its filters, its pre-delay, how much
/// the high end dies faster, how dense the echoes are.
#[derive(Debug, Clone, Copy)]
struct Room {
    /// Comb and all-pass lengths as a factor of Freeverb's.
    size: f32,
    predelay_s: f32,
    /// 0 (bright) .. 1 (dark): the one-pole low-pass in each comb's feedback.
    damp: f32,
    /// All-pass feedback (diffusion).
    diffusion: f32,
}

fn room_of(t: ReverbType) -> Room {
    match t {
        ReverbType::Room => Room { size: 0.55, predelay_s: 0.006, damp: 0.45, diffusion: 0.5 },
        ReverbType::Hall => Room { size: 1.0, predelay_s: 0.022, damp: 0.3, diffusion: 0.5 },
        ReverbType::Plate => Room { size: 0.75, predelay_s: 0.0, damp: 0.12, diffusion: 0.7 },
    }
}

struct Comb {
    buf: Vec<f32>,
    len: usize,
    pos: usize,
    feedback: f32,
    store: f32,
}

impl Comb {
    #[inline]
    fn process(&mut self, x: f32, damp: f32) -> f32 {
        let y = self.buf[self.pos];
        self.store = y * (1.0 - damp) + self.store * damp;
        if self.store.abs() < 1e-20 {
            self.store = 0.0;
        }
        self.buf[self.pos] = x + self.store * self.feedback;
        self.pos += 1;
        if self.pos >= self.len {
            self.pos = 0;
        }
        y
    }
}

struct Allpass {
    buf: Vec<f32>,
    len: usize,
    pos: usize,
}

impl Allpass {
    #[inline]
    fn process(&mut self, x: f32, feedback: f32) -> f32 {
        let b = self.buf[self.pos];
        let y = b - x;
        let mut w = x + b * feedback;
        if w.abs() < 1e-20 {
            w = 0.0;
        }
        self.buf[self.pos] = w;
        self.pos += 1;
        if self.pos >= self.len {
            self.pos = 0;
        }
        y
    }
}

/// A stereo Freeverb-style reverb (eight combs and four all-passes per side
/// after a pre-delay), its decay set in seconds.
pub struct Reverb {
    sample_rate: f32,
    combs: [Vec<Comb>; 2],
    allpasses: [Vec<Allpass>; 2],
    predelay: Vec<f32>,
    pre_len: usize,
    pre_pos: usize,
    room: Room,
    kind: ReverbType,
    time: f32,
    /// One-pole high-pass on the input (chip DC and rumble stay out of the room).
    hp: (f32, f32),
    hp_coef: f32,
    /// Consecutive silent frames in and out; past the longest filter the
    /// reverb is idle and skipped.
    quiet: usize,
    idle: bool,
}

impl Reverb {
    /// Built on the control thread with the buffers of the largest room.
    pub fn new(sample_rate: u32) -> Reverb {
        let sr = sample_rate.max(8000) as f32;
        let scale = sr / 44100.0;
        let side = |extra: usize| -> (Vec<Comb>, Vec<Allpass>) {
            let combs = COMBS.iter().map(|&l| Comb { buf: vec![0.0; ((l + extra) as f32 * scale).ceil() as usize + 1], len: 1, pos: 0, feedback: 0.0, store: 0.0 }).collect();
            let aps = ALLPASSES.iter().map(|&l| Allpass { buf: vec![0.0; ((l + extra) as f32 * scale).ceil() as usize + 1], len: 1, pos: 0 }).collect();
            (combs, aps)
        };
        let (cl, al) = side(0);
        let (cr, ar) = side(SPREAD);
        let mut r = Reverb {
            sample_rate: sr,
            combs: [cl, cr],
            allpasses: [al, ar],
            predelay: vec![0.0; (MAX_PREDELAY_S * sr).ceil() as usize + 1],
            pre_len: 1,
            pre_pos: 0,
            room: room_of(ReverbType::Hall),
            kind: ReverbType::Hall,
            time: ReverbType::Hall.default_time(),
            hp: (0.0, 0.0),
            hp_coef: (-std::f32::consts::TAU * 40.0 / sr).exp(),
            quiet: 0,
            idle: true,
        };
        r.set(ReverbType::Hall, ReverbType::Hall.default_time());
        r
    }

    /// Choose the room and its decay time (seconds to fall 60 dB). Only
    /// lengths and coefficients change (no allocation); a new room starts
    /// empty.
    pub fn set(&mut self, kind: ReverbType, time: f32) {
        let time = time.clamp(score::REVERB_TIME_RANGE.0, score::REVERB_TIME_RANGE.1);
        let new_room = kind != self.kind || self.combs[0][0].len == 1;
        self.kind = kind;
        self.time = time;
        self.room = room_of(kind);
        let scale = self.sample_rate / 44100.0 * self.room.size;
        for (side, extra) in [(0usize, 0usize), (1, SPREAD)] {
            for (c, &l) in self.combs[side].iter_mut().zip(COMBS.iter()) {
                let len = (((l + extra) as f32 * scale).round() as usize).clamp(1, c.buf.len());
                if new_room {
                    c.len = len;
                    c.pos = 0;
                    c.store = 0.0;
                    c.buf.fill(0.0);
                }
                // each comb loses 60 dB over `time`
                c.feedback = 10f32.powf(-3.0 * c.len as f32 / (time * self.sample_rate));
            }
            for (a, &l) in self.allpasses[side].iter_mut().zip(ALLPASSES.iter()) {
                if new_room {
                    a.len = (((l + extra) as f32 * scale).round() as usize).clamp(1, a.buf.len());
                    a.pos = 0;
                    a.buf.fill(0.0);
                }
            }
        }
        if new_room {
            self.pre_len = ((self.room.predelay_s * self.sample_rate).round() as usize).clamp(1, self.predelay.len());
            self.pre_pos = 0;
            self.predelay.fill(0.0);
        }
    }

    pub fn kind(&self) -> ReverbType {
        self.kind
    }
    pub fn time(&self) -> f32 {
        self.time
    }

    /// Frames of silence in and out after which the reverb is idle.
    fn settle_frames(&self) -> usize {
        self.pre_len + self.combs[1].iter().map(|c| c.len).max().unwrap_or(0) * 2
    }

    /// Still ringing (not idle).
    pub fn ringing(&self) -> bool {
        !self.idle
    }

    /// Silence the room at once (a song swap with another room, Panic).
    pub fn clear(&mut self) {
        for side in 0..2 {
            for c in &mut self.combs[side] {
                c.buf.fill(0.0);
                c.store = 0.0;
            }
            for a in &mut self.allpasses[side] {
                a.buf.fill(0.0);
            }
        }
        self.predelay.fill(0.0);
        self.hp = (0.0, 0.0);
        self.quiet = 0;
        self.idle = true;
    }

    /// Add the reverb of the stereo send `input` (interleaved) to `out`.
    pub fn process_add(&mut self, input: &[f32], out: &mut [f32]) {
        let frames = input.len().min(out.len()) / 2;
        let in_peak = input[..frames * 2].iter().fold(0f32, |m, x| m.max(x.abs()));
        if self.idle && in_peak < 1e-9 {
            return;
        }
        if in_peak >= 1e-9 {
            self.idle = false;
            self.quiet = 0;
        }
        let (damp, diffusion) = (self.room.damp, self.room.diffusion);
        let mut out_peak = 0f32;
        for i in 0..frames {
            // mono into the room, as Freeverb does; high-passed
            let x = (input[2 * i] + input[2 * i + 1]) * 0.5;
            let (px, py) = self.hp;
            let y = self.hp_coef * (py + x - px);
            self.hp = (x, if y.abs() < 1e-20 { 0.0 } else { y });
            let d = self.predelay[self.pre_pos];
            self.predelay[self.pre_pos] = y;
            self.pre_pos += 1;
            if self.pre_pos >= self.pre_len {
                self.pre_pos = 0;
            }
            for side in 0..2 {
                let mut acc = 0.0;
                for c in self.combs[side].iter_mut() {
                    acc += c.process(d, damp);
                }
                for a in self.allpasses[side].iter_mut() {
                    acc = a.process(acc, diffusion);
                }
                let v = acc * REVERB_WET;
                out_peak = out_peak.max(v.abs());
                out[2 * i + side] += v;
            }
        }
        if in_peak < 1e-9 && out_peak < QUIET {
            self.quiet += frames;
            if self.quiet > self.settle_frames() {
                self.clear();
            }
        } else {
            self.quiet = 0;
        }
    }
}

/// A stereo chorus: two modulated taps per side on a short delay line.
pub struct Chorus {
    sample_rate: f32,
    buf: [Vec<f32>; 2],
    pos: usize,
    /// LFO phases 0..1 (two taps per side).
    phase: [f32; 4],
    rate: [f32; 4],
    base: f32,
    depth: f32,
    quiet: usize,
    idle: bool,
}

/// Chorus delay line, seconds (base plus depth fits well inside it).
const CHORUS_MAX_S: f32 = 0.04;
const CHORUS_WET: f32 = 0.7;

/// A sine for an LFO phase 0..1 (a parabola, good enough for modulation).
#[inline]
fn lfo_sin(phase: f32) -> f32 {
    let x = phase * 2.0 - 1.0; // -1..1
    // sin(pi * x) approximated, sign flipped so phase 0 rises
    -4.0 * x * (1.0 - x.abs())
}

impl Chorus {
    pub fn new(sample_rate: u32) -> Chorus {
        let sr = sample_rate.max(8000) as f32;
        let n = (CHORUS_MAX_S * sr).ceil() as usize + 4;
        Chorus { sample_rate: sr, buf: [vec![0.0; n], vec![0.0; n]], pos: 0, phase: [0.0, 0.5, 0.25, 0.75], rate: [0.55, 0.71, 0.63, 0.49], base: 0.014 * sr, depth: 0.004 * sr, quiet: 0, idle: true }
    }

    pub fn ringing(&self) -> bool {
        !self.idle
    }

    pub fn clear(&mut self) {
        for b in &mut self.buf {
            b.fill(0.0);
        }
        self.quiet = 0;
        self.idle = true;
    }

    #[inline]
    fn tap(buf: &[f32], pos: usize, delay: f32) -> f32 {
        let n = buf.len();
        let d = delay.clamp(1.0, (n - 2) as f32);
        let di = d.floor() as usize;
        let frac = d - di as f32;
        let a = buf[(pos + n - di) % n];
        let b = buf[(pos + n - di - 1) % n];
        a + (b - a) * frac
    }

    /// Add the chorus of the stereo send `input` (interleaved) to `out`.
    pub fn process_add(&mut self, input: &[f32], out: &mut [f32]) {
        let frames = input.len().min(out.len()) / 2;
        let in_peak = input[..frames * 2].iter().fold(0f32, |m, x| m.max(x.abs()));
        let inc: [f32; 4] = std::array::from_fn(|k| self.rate[k] / self.sample_rate);
        if self.idle && in_peak < 1e-9 {
            // the LFOs run on while idle, step by step as below, so their
            // phase depends on the time alone and not on when a track last
            // sent: the chorus of two tracks is then the sum of each one's
            // chorus (the stems of an export add up to the mix)
            for _ in 0..frames {
                for (ph, inc) in self.phase.iter_mut().zip(inc) {
                    *ph += inc;
                    if *ph >= 1.0 {
                        *ph -= 1.0;
                    }
                }
            }
            return;
        }
        if in_peak >= 1e-9 {
            self.idle = false;
            self.quiet = 0;
        }
        let n = self.buf[0].len();
        let mut out_peak = 0f32;
        for i in 0..frames {
            for side in 0..2 {
                self.buf[side][self.pos] = input[2 * i + side];
            }
            for side in 0..2 {
                let (k1, k2) = (side * 2, side * 2 + 1);
                let d1 = self.base + self.depth * lfo_sin(self.phase[k1]);
                let d2 = self.base * 1.3 + self.depth * lfo_sin(self.phase[k2]);
                let v = (Self::tap(&self.buf[side], self.pos, d1) + Self::tap(&self.buf[side], self.pos, d2)) * 0.5 * CHORUS_WET;
                out_peak = out_peak.max(v.abs());
                out[2 * i + side] += v;
            }
            for (ph, inc) in self.phase.iter_mut().zip(inc) {
                *ph += inc;
                if *ph >= 1.0 {
                    *ph -= 1.0;
                }
            }
            self.pos += 1;
            if self.pos >= n {
                self.pos = 0;
            }
        }
        if in_peak < 1e-9 && out_peak < QUIET {
            self.quiet += frames;
            if self.quiet > n {
                self.clear();
            }
        } else {
            self.quiet = 0;
        }
    }
}

/// The peak limiter on the whole mix, after the master level: instant
/// attack, ~200 ms release; below full scale the samples pass untouched.
pub struct Limiter {
    env: f32,
    release: f32,
}

impl Limiter {
    pub fn new(sample_rate: u32) -> Limiter {
        Limiter { env: 0.0, release: (-1.0 / (0.2 * sample_rate.max(1) as f32)).exp() }
    }

    /// Limit interleaved stereo `buf` in place; returns the smallest gain applied (1.0: none).
    pub fn process(&mut self, buf: &mut [f32]) -> f32 {
        let mut least = 1.0f32;
        for f in buf.chunks_exact_mut(2) {
            let peak = f[0].abs().max(f[1].abs());
            self.env = peak.max(self.env * self.release);
            if self.env > 1.0 {
                let g = 1.0 / self.env;
                f[0] *= g;
                f[1] *= g;
                least = least.min(g);
            }
        }
        least
    }

    /// Gain it applies right now (1.0 when the mix is below full scale).
    pub fn gain(&self) -> f32 {
        if self.env > 1.0 { 1.0 / self.env } else { 1.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn impulse_tail(kind: ReverbType, time: f32) -> Vec<f32> {
        let mut r = Reverb::new(48000);
        r.set(kind, time);
        let mut input = vec![0f32; 48000 * 2 * 4];
        input[0] = 1.0;
        input[1] = 1.0;
        let mut out = vec![0f32; input.len()];
        for (i, o) in input.chunks(1024).zip(out.chunks_mut(1024)) {
            r.process_add(i, o);
        }
        out
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    #[test]
    fn a_longer_time_rings_longer_and_the_tail_dies() {
        let short = impulse_tail(ReverbType::Hall, 0.5);
        let long = impulse_tail(ReverbType::Hall, 3.0);
        let late = |x: &[f32]| rms(&x[48000 * 2..48000 * 2 * 2]);
        assert!(late(&long) > 10.0 * late(&short), "{} vs {}", late(&long), late(&short));
        let at_end = rms(&short[48000 * 2 * 3..]);
        assert!(at_end < 1e-6, "a 0.5 s room is silent after 3 s: {at_end}");
    }

    #[test]
    fn silence_in_is_silence_out_and_the_reverb_goes_idle() {
        let mut r = Reverb::new(48000);
        let input = vec![0f32; 2048];
        let mut out = vec![0f32; 2048];
        r.process_add(&input, &mut out);
        assert!(out.iter().all(|v| *v == 0.0));
        assert!(!r.ringing());
        let mut hit = vec![0f32; 2048];
        hit[0] = 0.5;
        r.process_add(&hit, &mut out);
        assert!(r.ringing());
        for _ in 0..48000 * 12 / 1024 {
            r.process_add(&input, &mut out);
        }
        assert!(!r.ringing(), "the tail ends and the reverb is skipped again");
    }

    #[test]
    fn every_room_is_stereo_and_decays() {
        for kind in ReverbType::ALL {
            let t = impulse_tail(kind, kind.default_time());
            let (l, r): (Vec<f32>, Vec<f32>) = t.chunks(2).map(|f| (f[0], f[1])).unzip();
            assert!(rms(&l) > 1e-4 && rms(&r) > 1e-4, "{kind:?}");
            assert_ne!(l, r, "{kind:?}: the sides differ");
            assert!(rms(&t[..48000 * 2 / 2]) > rms(&t[48000 * 2 * 3..]), "{kind:?}");
        }
    }

    #[test]
    fn the_chorus_delays_and_goes_idle() {
        let mut c = Chorus::new(48000);
        let mut input = vec![0f32; 4096];
        input[0] = 1.0;
        input[1] = 1.0;
        let mut out = vec![0f32; 4096];
        c.process_add(&input, &mut out);
        let first = out.iter().position(|v| v.abs() > 1e-6).unwrap() / 2;
        assert!(first > 48000 * 8 / 1000, "the wet signal is delayed: {first} frames");
        let silent = vec![0f32; 4096];
        for _ in 0..4 {
            c.process_add(&silent, &mut out);
        }
        assert!(!c.ringing());
    }

    #[test]
    fn the_limiter_leaves_quiet_audio_alone_and_holds_loud_audio_under_full_scale() {
        let mut l = Limiter::new(48000);
        let mut quiet: Vec<f32> = (0..2000).map(|i| (i as f32 * 0.01).sin() * 0.9).collect();
        let copy = quiet.clone();
        assert_eq!(l.process(&mut quiet), 1.0);
        assert_eq!(quiet, copy);
        let mut loud: Vec<f32> = (0..2000).map(|i| (i as f32 * 0.01).sin() * 1.8).collect();
        assert!(l.process(&mut loud) < 0.6);
        assert!(loud.iter().all(|v| v.abs() <= 1.0 + 1e-6));
    }

    #[test]
    fn the_chorus_of_two_sends_is_the_sum_of_each_ones_chorus() {
        // a: a tone in the first and last 0.4 s with a long gap that lets
        // the chorus go idle; b: a tone in the middle. Their choruses add up
        // only when the LFOs ran on through a's gap.
        let n = 48000 * 3;
        let tone = |i: usize| (i as f32 * 0.031).sin() * 0.3;
        let a: Vec<f32> = (0..n).flat_map(|i| { let v = if i < 19200 || i > n - 19200 { tone(i) } else { 0.0 }; [v, v] }).collect();
        let b: Vec<f32> = (0..n).flat_map(|i| { let v = if (60000..80000).contains(&i) { tone(i) * 0.7 } else { 0.0 }; [v, -v] }).collect();
        let ab: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x + y).collect();
        let run = |input: &[f32]| {
            let mut c = Chorus::new(48000);
            let mut out = vec![0f32; input.len()];
            for (i, o) in input.chunks(1024).zip(out.chunks_mut(1024)) {
                c.process_add(i, o);
            }
            out
        };
        let (ca, cb, cab) = (run(&a), run(&b), run(&ab));
        let worst = (0..cab.len()).map(|i| (ca[i] + cb[i] - cab[i]).abs()).fold(0f32, f32::max);
        assert!(worst < 1e-5, "{worst}");
    }
}
