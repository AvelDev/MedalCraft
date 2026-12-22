//! Noise reduction for the microphone: RNNoise in its Rust port. It runs in this process,
//! so there is no model file to ship and its delay is known to the sample and removed here.
use nnnoiseless::DenoiseState;

/// The network was trained for this rate; the output always has it.
pub const RATE: u32 = 48_000;
const FRAME: usize = DenoiseState::FRAME_SIZE;
/// Half of the interpolation kernel, in samples of the slower rate.
const HALF: usize = 16;

/// Streaming sample rate conversion without a shift: output sample `n` is the signal at
/// `n / RATE` seconds.
struct Resampler {
    from: u64,
    to: u64,
    half: usize,
    /// One kernel for each position between two input samples.
    kernels: Vec<Vec<f32>>,
    input: Vec<f32>,
    /// Index of `input[0]` in the stream; `half` zeros precede the first sample.
    first: i64,
    next: u64,
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

impl Resampler {
    fn new(rate: u32) -> Self {
        let divisor = gcd(u64::from(rate), u64::from(RATE));
        let (from, to) = (u64::from(rate) / divisor, u64::from(RATE) / divisor);
        // A little below the lower of the two limits keeps aliases out.
        let cutoff = (to as f64 / from as f64).min(1.0) * 0.95;
        let half = (HALF as f64 / cutoff).ceil() as usize;
        let kernels = (0..to)
            .map(|phase| {
                let fraction = phase as f64 / to as f64;
                let kernel: Vec<f64> = (0..2 * half)
                    .map(|i| {
                        let x = i as f64 - (half as f64 - 1.0) - fraction;
                        let window = (std::f64::consts::FRAC_PI_2 * x / half as f64).cos();
                        let angle = std::f64::consts::PI * x * cutoff;
                        let sinc = if x.abs() < 1e-9 {
                            1.0
                        } else {
                            angle.sin() / angle
                        };
                        sinc * window * window
                    })
                    .collect();
                let sum: f64 = kernel.iter().sum();
                kernel.iter().map(|v| (v / sum) as f32).collect()
            })
            .collect();
        Self {
            from,
            to,
            half,
            kernels,
            input: vec![0.0; half],
            first: -(half as i64),
            next: 0,
        }
    }

    fn process(&mut self, samples: impl Iterator<Item = f32>, out: &mut Vec<f32>) {
        self.input.extend(samples);
        loop {
            let (at, phase) = (
                (self.next * self.from / self.to) as i64,
                (self.next * self.from % self.to) as usize,
            );
            let start = (at - (self.half as i64 - 1) - self.first) as usize;
            let Some(window) = self.input.get(start..start + 2 * self.half) else {
                break;
            };
            let kernel = &self.kernels[phase];
            out.push(window.iter().zip(kernel).map(|(a, b)| a * b).sum());
            self.next += 1;
        }
        let at = (self.next * self.from / self.to) as i64;
        let used = ((at - self.half as i64 - self.first).max(0) as usize).min(self.input.len());
        self.input.drain(..used);
        self.first += used as i64;
    }
}

struct Channel {
    resampler: Option<Resampler>,
    state: Option<Box<DenoiseState<'static>>>,
    input: Vec<f32>,
    output: Vec<f32>,
}

/// Interleaved PCM in, interleaved PCM of the same moments at `RATE` out.
pub struct Denoiser {
    channels: Vec<Channel>,
    rate: u32,
    taken: u64,
    given: u64,
    /// The network answers one frame later; its first answer is only a fade-in.
    late: usize,
}

impl Denoiser {
    pub fn new(rate: u32, channels: u16) -> Self {
        Self::with(rate, channels, true)
    }

    /// Only the change of the sample rate.
    pub fn bypass(rate: u32, channels: u16) -> Self {
        Self::with(rate, channels, false)
    }

    fn with(rate: u32, channels: u16, denoise: bool) -> Self {
        let rate = rate.max(1);
        let channel = || Channel {
            resampler: (rate != RATE).then(|| Resampler::new(rate)),
            state: denoise.then(DenoiseState::new),
            input: Vec::new(),
            output: Vec::new(),
        };
        Self {
            channels: (0..channels.max(1)).map(|_| channel()).collect(),
            rate,
            taken: 0,
            given: 0,
            late: if denoise { FRAME } else { 0 },
        }
    }

    pub fn process(&mut self, samples: &[f32]) -> Vec<f32> {
        let count = self.channels.len();
        self.taken += (samples.len() / count) as u64;
        for (i, c) in self.channels.iter_mut().enumerate() {
            let own = samples.chunks_exact(count).map(|frame| frame[i]);
            match &mut c.resampler {
                Some(r) => r.process(own, &mut c.input),
                None => c.input.extend(own),
            }
            let Some(state) = &mut c.state else {
                c.output.append(&mut c.input);
                continue;
            };
            let whole = c.input.len() / FRAME * FRAME;
            for frame in c.input[..whole].as_chunks::<FRAME>().0 {
                // The network expects the range of 16-bit samples.
                let loud: Vec<f32> = frame.iter().map(|s| s * 32_768.0).collect();
                let mut clean = [0.0; FRAME];
                state.process_frame(&mut clean, &loud);
                c.output.extend(clean.iter().map(|s| s / 32_768.0));
            }
            c.input.drain(..whole);
        }
        let ready = self.channels[0].output.len();
        let late = self.late.min(ready);
        self.late -= late;
        self.given += (ready - late) as u64;
        let mut out = Vec::with_capacity((ready - late) * count);
        for n in late..ready {
            out.extend(self.channels.iter().map(|c| c.output[n]));
        }
        for c in &mut self.channels {
            c.output.clear();
        }
        out
    }

    /// What is still inside, so that the output is as long as the input.
    pub fn finish(mut self) -> Vec<f32> {
        let (taken, given) = (self.taken, self.given);
        let length = taken * u64::from(RATE) / u64::from(self.rate);
        let channels = self.channels.len();
        let missing = length.saturating_sub(given) as usize * channels;
        let mut out = Vec::new();
        let silence = vec![0.0; self.rate as usize / 50 * channels];
        while out.len() < missing {
            out.extend(self.process(&silence));
        }
        out.truncate(missing);
        out
    }
}

/// A whole recording at once, mixed to one channel at `RATE`.
pub fn whole(samples: &[f32], rate: u32, channels: u16, denoise: bool) -> Vec<f32> {
    let count = usize::from(channels.max(1));
    let mono: Vec<f32> = samples
        .chunks_exact(count)
        .map(|frame| frame.iter().sum::<f32>() / count as f32)
        .collect();
    let mut d = Denoiser::with(rate, 1, denoise);
    let mut out = d.process(&mono);
    out.extend(d.finish());
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Speech-like: a voiced tone with harmonics in syllables, with pauses between them.
    pub(crate) fn voice(rate: u32, seconds: f32) -> Vec<f32> {
        let step = std::f32::consts::TAU / rate as f32;
        (0..(rate as f32 * seconds) as usize)
            .map(|n| {
                let t = n as f32 / rate as f32;
                let pitch = 140.0 + 25.0 * (t * 5.0).sin();
                let syllable = (t * std::f32::consts::TAU * 2.5).sin().max(0.0).sqrt();
                let sum: f32 = (1..=20)
                    .map(|h| (n as f32 * step * pitch * h as f32).sin() / h as f32)
                    .sum();
                0.12 * syllable * sum
            })
            .collect()
    }

    /// White noise; the same in every run.
    pub(crate) fn hiss(count: usize, level: f32) -> Vec<f32> {
        let mut seed = 0x2545_F491_u32;
        (0..count)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * level
            })
            .collect()
    }

    fn rms(s: &[f32]) -> f32 {
        (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt()
    }

    /// Shift of `b` against `a` with the best match, in samples.
    pub(crate) fn shift(a: &[f32], b: &[f32]) -> i32 {
        let range = 1_000_i32;
        let middle = range as usize..a.len().min(b.len()) - range as usize;
        (-range..=range)
            .max_by(|x, y| {
                let score = |d: i32| -> f32 {
                    middle
                        .clone()
                        .step_by(3)
                        .map(|i| a[i] * b[(i as i32 + d) as usize])
                        .sum()
                };
                score(*x).total_cmp(&score(*y))
            })
            .unwrap()
    }

    #[test]
    fn noise_falls_and_nothing_moves() {
        for rate in [48_000, 44_100, 16_000] {
            let clean = voice(rate, 3.0);
            let noise = hiss(clean.len(), 0.02);
            let noisy: Vec<f32> = clean.iter().zip(&noise).map(|(a, b)| a + b).collect();
            let reference = whole(&clean, rate, 1, false);
            let before = whole(&noisy, rate, 1, false);
            let after = whole(&noisy, rate, 1, true);
            assert_eq!(after.len(), 3 * RATE as usize, "{rate}");
            assert_eq!(before.len(), after.len());
            assert!(shift(&reference, &after).abs() <= 2, "{rate}");
            assert_eq!(shift(&reference, &before), 0, "{rate}");
        }
        // Noise alone, after the network has settled.
        let only = hiss(4 * RATE as usize, 0.02);
        let quiet = whole(&only, RATE, 1, true);
        let left: Vec<f32> = quiet
            .chunks(RATE as usize / 2)
            .map(|part| rms(part) / rms(&only))
            .collect();
        assert!(left[7] < 0.3, "{left:?}");
    }

    #[test]
    fn a_tone_keeps_its_pitch_and_level_at_another_rate() {
        let tone = |rate: u32| -> Vec<f32> {
            (0..rate)
                .map(|n| 0.5 * (n as f32 * std::f32::consts::TAU * 1_000.0 / rate as f32).sin())
                .collect()
        };
        for rate in [8_000, 16_000, 44_100, 96_000] {
            let got = whole(&tone(rate), rate, 1, false);
            let want = tone(RATE);
            assert_eq!(got.len(), want.len());
            let far = 1_000..RATE as usize - 1_000;
            let error: Vec<f32> = far.map(|i| got[i] - want[i]).collect();
            assert!(rms(&error) < 0.003, "{rate}: {}", rms(&error));
        }
    }

    #[test]
    fn channels_stay_apart_and_the_size_of_blocks_does_not_matter() {
        let left = voice(RATE, 1.0);
        let stereo: Vec<f32> = left.iter().flat_map(|s| [*s, 0.0]).collect();
        let run = |block: usize| {
            let mut d = Denoiser::new(RATE, 2);
            let mut out = Vec::new();
            for part in stereo.chunks(block * 2) {
                out.extend(d.process(part));
            }
            out.extend(d.finish());
            out
        };
        let a = run(480);
        assert_eq!(a.len(), stereo.len());
        assert_eq!(a, run(441));
        assert!(a.as_chunks::<2>().0.iter().all(|f| f[1].abs() < 1e-6));
        assert!(rms(&a) > 0.01);
    }
}
