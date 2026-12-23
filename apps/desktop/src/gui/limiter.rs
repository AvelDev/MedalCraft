//! Keeps loud mixes below the full scale, as `alimiter` of FFmpeg does in finished files:
//! the volume falls ahead of a peak, over 5 ms, and comes back in about 50 ms.
use std::collections::VecDeque;

const LIMIT: f32 = 0.97;
const ATTACK: f32 = 0.005;
const RELEASE: f32 = 0.05;

pub(super) struct Limiter {
    length: usize,
    release: f32,
    /// Frames on their way; the sound comes out one attack later.
    waiting: VecDeque<[f32; 2]>,
    /// Highest peaks of the frames ahead with their numbers, falling.
    peaks: VecDeque<(u64, f32)>,
    frame: u64,
    held: f32,
    /// Volumes of the last attack; their mean falls in a straight line.
    volumes: VecDeque<f32>,
    sum: f64,
}

impl Limiter {
    pub(super) fn new(rate: u32) -> Self {
        let length = ((rate as f32 * ATTACK) as usize).max(1);
        Self {
            length,
            release: 1.0 / (rate as f32 * RELEASE).max(1.0),
            waiting: vec![[0.0; 2]; length].into(),
            peaks: VecDeque::new(),
            frame: 0,
            held: 1.0,
            volumes: vec![1.0; length].into(),
            sum: length as f64,
        }
    }

    pub(super) fn push(&mut self, sound: [f32; 2]) -> [f32; 2] {
        let peak = sound[0].abs().max(sound[1].abs());
        while self.peaks.back().is_some_and(|(_, p)| *p <= peak) {
            self.peaks.pop_back();
        }
        self.peaks.push_back((self.frame, peak));
        while self
            .peaks
            .front()
            .is_some_and(|(at, _)| at + self.length as u64 <= self.frame)
        {
            self.peaks.pop_front();
        }
        self.frame += 1;
        let highest = self.peaks.front().map_or(0.0, |(_, p)| *p);
        let wanted = if highest > LIMIT {
            LIMIT / highest
        } else {
            1.0
        };
        self.held = wanted.min(self.held + (1.0 - self.held) * self.release);
        self.volumes.push_back(self.held);
        self.sum += f64::from(self.held) - f64::from(self.volumes.pop_front().unwrap_or(1.0));
        self.waiting.push_back(sound);
        let volume = (self.sum / self.length as f64) as f32;
        let out = self.waiting.pop_front().unwrap_or_default();
        out.map(|v| (v * volume).clamp(-1.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_sound_stays_and_loud_sound_fits() {
        let mut limiter = Limiter::new(48_000);
        let wave = |i: usize, loud: f32| loud * (i as f32 * 0.05).sin();
        let mut out = Vec::new();
        for i in 0..48_000 {
            let loud = if (20_000..30_000).contains(&i) {
                2.0
            } else {
                0.5
            };
            out.push(limiter.push([wave(i, loud), 0.0])[0]);
        }
        let delay = 240;
        for i in 0..19_000 {
            assert!((out[i + delay] - wave(i, 0.5)).abs() < 1e-4, "{i}");
        }
        let highest =
            |from: usize, to: usize| out[from..to].iter().fold(0.0f32, |a, v| a.max(v.abs()));
        assert!(highest(0, 48_000) <= LIMIT + 1e-3);
        assert!(highest(22_000, 30_000) > 0.9, "not quieter than needed");
        assert!(highest(45_000, 48_000) > 0.49, "back to the full volume");
    }
}
