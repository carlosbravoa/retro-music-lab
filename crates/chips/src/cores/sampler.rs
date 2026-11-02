//! A sample player driven like a chip: eight voices, each playing one WAV
//! with linear interpolation at `freq_hz / root_hz` times its own speed,
//! looping or one-shot. The instrument layer's envelope arrives as a level
//! a few hundred times per second; each voice glides to it with a ~2 ms
//! one-pole, so note starts, ends and steals never click.

use crate::core::{ChipCore, VoiceKind, VoiceState};
use crate::instrument::{SampleLoop, SampleSlot};
use crate::sample::Sample;

/// Voices per sampler unit (the rack adds units when they are all busy).
pub const VOICES: usize = 8;

const KINDS: [VoiceKind; VOICES] = [VoiceKind::Sample; VOICES];

/// Output level of a full-scale sample at full volume. A chip pulse voice
/// peaks around 0.25; a sample is usually denser, so it sits a little above.
const LEVEL: f32 = 0.5;

/// Level smoothing time constant in seconds.
const SMOOTH_S: f32 = 0.002;

#[derive(Default)]
struct Voice {
    data: Option<Sample>,
    /// Position in frames of `data`.
    pos: f64,
    /// Frames of `data` per output frame at the root pitch.
    base_step: f64,
    root_hz: f32,
    step: f64,
    looping: Option<(usize, usize)>,
    gain: f32,
    level: f32,
    target: f32,
    /// The sample has ended (or there is none).
    done: bool,
}

pub struct Sampler {
    sample_rate: u32,
    voices: [Voice; VOICES],
    smooth: f32,
}

impl Sampler {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(1) as f32;
        Sampler { sample_rate, voices: Default::default(), smooth: 1.0 - (-1.0 / (SMOOTH_S * sr)).exp() }
    }
}

impl ChipCore for Sampler {
    fn name(&self) -> &'static str {
        "sampler"
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn voices(&self) -> &[VoiceKind] {
        &KINDS
    }

    fn set_voice(&mut self, voice: usize, state: &VoiceState) {
        let Some(v) = self.voices.get_mut(voice) else { return };
        v.target = if state.gate { state.volume.clamp(0.0, 1.0) } else { 0.0 };
        if state.freq_hz > 0.0 && v.root_hz > 0.0 {
            v.step = v.base_step * (state.freq_hz / v.root_hz) as f64;
        }
    }

    fn set_sample(&mut self, voice: usize, sample: Option<&SampleSlot>) {
        let sr = self.sample_rate.max(1) as f64;
        let Some(v) = self.voices.get_mut(voice) else { return };
        // a stolen voice keeps its level and glides to the new note's
        v.pos = 0.0;
        v.data = sample.and_then(|s| s.data.clone());
        v.done = v.data.as_ref().map(|d| d.data.is_empty()).unwrap_or(true);
        if let (Some(s), Some(d)) = (sample, &v.data) {
            v.base_step = d.rate as f64 / sr;
            v.step = v.base_step;
            v.root_hz = crate::key_to_hz(s.root as f32);
            v.looping = if s.looping == SampleLoop::Off { None } else { s.looping.frames(d.data.len()) };
            v.gain = s.gain;
        }
    }

    fn voice_done(&self, voice: usize) -> bool {
        self.voices.get(voice).map(|v| v.done).unwrap_or(true)
    }

    fn set_param(&mut self, _voice: usize, _key: &str, _value: &str) {}

    fn reset(&mut self) {
        for v in &mut self.voices {
            v.data = None;
            v.done = true;
            v.level = 0.0;
            v.target = 0.0;
        }
    }

    fn render_add(&mut self, out: &mut [f32]) {
        let k = self.smooth;
        for v in &mut self.voices {
            let Some(d) = &v.data else { continue };
            if v.done || (v.target == 0.0 && v.level < 1e-4) {
                continue;
            }
            let data = &d.data[..];
            let len = data.len();
            for frame in out.chunks_exact_mut(2) {
                v.level += (v.target - v.level) * k;
                let i = v.pos as usize;
                if i >= len {
                    v.done = true;
                    break;
                }
                let f = (v.pos - i as f64) as f32;
                let a = data[i];
                let b = match v.looping {
                    Some((ls, le)) if i + 1 >= le => data[ls],
                    _ => data.get(i + 1).copied().unwrap_or(0.0),
                };
                let y = (a + (b - a) * f) * v.level * v.gain * LEVEL;
                frame[0] += y;
                frame[1] += y;
                v.pos += v.step;
                if let Some((ls, le)) = v.looping {
                    if v.pos >= le as f64 {
                        let span = (le - ls).max(1) as f64;
                        v.pos = ls as f64 + (v.pos - le as f64) % span;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(data: Vec<f32>, rate: u32, looping: SampleLoop) -> SampleSlot {
        SampleSlot { path: "t.wav".into(), data: Some(Sample::new(data, rate)), root: 60, looping, gain: 1.0, rate: 15, dpcm: None }
    }

    fn on(s: &mut Sampler, key: f32) {
        s.set_voice(0, &VoiceState { freq_hz: crate::key_to_hz(key), volume: 1.0, gate: true, ..Default::default() });
    }

    fn render(s: &mut Sampler, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0; frames * 2];
        s.render_add(&mut out);
        out.chunks(2).map(|f| f[0]).collect()
    }

    #[test]
    fn plays_an_octave_up_twice_as_fast() {
        // a ramp: the position read back tells the speed
        let ramp: Vec<f32> = (0..1000).map(|i| i as f32 / 1000.0).collect();
        let mut s = Sampler::new(1000);
        s.set_sample(0, Some(&slot(ramp.clone(), 1000, SampleLoop::Off)));
        on(&mut s, 72.0);
        let y = render(&mut s, 200);
        // after the level has settled, value / (level * LEVEL) is the position
        let pos = |i: usize| y[i] / LEVEL / 1000.0 * 1000.0;
        let speed = (pos(150) - pos(100)) / 50.0;
        assert!((speed - 2.0 / 1000.0).abs() < 1e-4, "speed {speed}");
        // and a sample at half the engine rate plays at half speed per frame
        let mut s = Sampler::new(2000);
        s.set_sample(0, Some(&slot(ramp, 1000, SampleLoop::Off)));
        on(&mut s, 60.0);
        let y = render(&mut s, 400);
        let speed = (y[300] - y[200]) / LEVEL / 100.0;
        assert!((speed - 0.5 / 1000.0).abs() < 1e-4, "speed {speed}");
    }

    #[test]
    fn one_shot_ends_and_reports_done() {
        let mut s = Sampler::new(1000);
        s.set_sample(0, Some(&slot(vec![0.5; 100], 1000, SampleLoop::Off)));
        on(&mut s, 60.0);
        assert!(!s.voice_done(0));
        let y = render(&mut s, 300);
        assert!(s.voice_done(0));
        assert!(y[50] > 0.2);
        assert!(y[150..].iter().all(|v| *v == 0.0));
    }

    #[test]
    fn loop_sustains_while_held() {
        let mut s = Sampler::new(1000);
        s.set_sample(0, Some(&slot(vec![0.5; 100], 1000, SampleLoop::Whole)));
        on(&mut s, 60.0);
        let y = render(&mut s, 1000);
        assert!(!s.voice_done(0));
        assert!(y[900] > 0.2);
        // a loop range repeats only its frames
        let data: Vec<f32> = (0..100).map(|i| if i < 50 { 0.0 } else { 0.5 }).collect();
        s.set_sample(0, Some(&slot(data, 1000, SampleLoop::Range(50, 100))));
        on(&mut s, 60.0);
        let y = render(&mut s, 1000);
        assert!(y[500..].iter().all(|v| *v > 0.2));
    }

    #[test]
    fn release_glides_to_silence() {
        let mut s = Sampler::new(48000);
        s.set_sample(0, Some(&slot(vec![0.5; 48000], 48000, SampleLoop::Whole)));
        on(&mut s, 60.0);
        render(&mut s, 2000);
        s.set_voice(0, &VoiceState { freq_hz: crate::key_to_hz(60.0), volume: 0.0, gate: false, ..Default::default() });
        let y = render(&mut s, 2000);
        // no jump larger than the smoothing allows, and silent at the end
        for w in y.windows(2) {
            assert!((w[1] - w[0]).abs() < 0.02, "click");
        }
        assert!(y[1999].abs() < 1e-3);
    }

    #[test]
    fn missing_sample_is_silent_and_done() {
        let mut s = Sampler::new(1000);
        s.set_sample(0, Some(&SampleSlot::new("missing.wav")));
        on(&mut s, 60.0);
        assert!(s.voice_done(0));
        assert!(render(&mut s, 10).iter().all(|v| *v == 0.0));
    }
}
