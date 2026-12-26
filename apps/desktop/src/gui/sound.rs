//! Short signals heard in a game, when nobody sees the window.
use super::player::{DeviceOutput, Output};
use std::{
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Saved,
    Failed,
}

const RATE: u32 = 48_000;
/// The device still plays its last block after taking it.
const TAIL: Duration = Duration::from_millis(150);

impl Sound {
    /// Ready in the memory: the signal answers a key.
    fn ready(self) -> &'static Arc<[f32]> {
        static SAVED: LazyLock<Arc<[f32]>> = LazyLock::new(|| Sound::Saved.samples().into());
        static FAILED: LazyLock<Arc<[f32]>> = LazyLock::new(|| Sound::Failed.samples().into());
        match self {
            Self::Saved => &SAVED,
            Self::Failed => &FAILED,
        }
    }

    /// Mono samples of the files made by `assets/sounds/make.py`.
    fn samples(self) -> Vec<f32> {
        const HEADER: usize = 44;
        let file: &[u8] = match self {
            Self::Saved => include_bytes!("../../../../assets/sounds/saved.wav"),
            Self::Failed => include_bytes!("../../../../assets/sounds/failed.wav"),
        };
        file[HEADER..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|s| f32::from(i16::from_le_bytes(*s)) / 32_768.0)
            .collect()
    }
}

/// Before the first signal, so that it does not wait for the samples.
pub fn prepare() {
    for sound in [Sound::Saved, Sound::Failed] {
        sound.ready();
    }
}

/// Does not wait. A missing device only means silence.
pub fn play(sound: Sound, percent: u8) {
    let thread = std::thread::Builder::new().name("medalcraft-sound".into());
    let _ = thread.spawn(move || {
        if let Err(e) = play_signal(&DeviceOutput::new(), sound, percent) {
            tracing::warn!(error = %e, "no signal sound");
        }
    });
}

/// Mono samples at `RATE` as they are; `done` runs at the end, also after `stop`.
pub fn play_samples(
    samples: Arc<[f32]>,
    stop: Arc<AtomicBool>,
    done: impl FnOnce() + Send + 'static,
) {
    let thread = std::thread::Builder::new().name("medalcraft-sample".into());
    let _ = thread.spawn(move || {
        if let Err(e) = play_on(&DeviceOutput::new(), &samples, 1.0, &stop) {
            tracing::warn!(error = %e, "cannot play the sample");
        }
        done();
    });
}

fn play_signal(
    output: &dyn Output,
    sound: Sound,
    percent: u8,
) -> Result<(), Box<dyn std::error::Error>> {
    let gain = (f32::from(percent.min(100)) / 100.0).powi(2);
    play_on(output, sound.ready(), gain, &AtomicBool::new(false))
}

fn play_on(
    output: &dyn Output,
    samples: &Arc<[f32]>,
    gain: f32,
    stop: &AtomicBool,
) -> Result<(), Box<dyn std::error::Error>> {
    let samples = Arc::clone(samples);
    let (rate, channels) = output.format()?;
    let step = f64::from(RATE) / f64::from(rate);
    let length = Duration::from_secs_f64(samples.len() as f64 / f64::from(RATE));
    let ended = Arc::new(AtomicBool::new(false));
    let lost = Arc::new(AtomicBool::new(false));
    let end = Arc::clone(&ended);
    let mut at = 0.0_f64;
    let _stream = output.start(
        Box::new(move |out| {
            for frame in out.chunks_mut(channels.max(1)) {
                let i = at as usize;
                let a = samples.get(i).copied().unwrap_or(0.0);
                let b = samples.get(i + 1).copied().unwrap_or(0.0);
                frame.fill((a + (b - a) * at.fract() as f32) * gain);
                at += step;
            }
            if at as usize >= samples.len() {
                end.store(true, Ordering::Release);
            }
        }),
        Arc::clone(&lost),
    )?;
    // A stuck device must not keep the thread.
    let limit = Instant::now() + length + Duration::from_secs(2);
    while !ended.load(Ordering::Acquire)
        && !lost.load(Ordering::Acquire)
        && !stop.load(Ordering::Acquire)
        && Instant::now() < limit
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    if !stop.load(Ordering::Acquire) {
        std::thread::sleep(TAIL);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::player::Fill;
    use std::{any::Any, sync::Mutex};

    /// Takes the sound at once, in blocks of a device with its own format.
    struct Tape {
        rate: u32,
        heard: Mutex<Vec<f32>>,
    }

    impl Output for Tape {
        fn format(&self) -> Result<(u32, usize), Box<dyn std::error::Error>> {
            Ok((self.rate, 2))
        }
        fn start(
            &self,
            mut fill: Fill,
            _lost: Arc<AtomicBool>,
        ) -> Result<Box<dyn Any>, Box<dyn std::error::Error>> {
            let mut heard = self.heard.lock().unwrap();
            for _ in 0..self.rate / 480 {
                let mut block = [1.0; 960];
                fill(&mut block);
                heard.extend(block);
            }
            Ok(Box::new(()))
        }
    }

    fn heard(sound: Sound, rate: u32, percent: u8) -> Vec<f32> {
        let tape = Tape {
            rate,
            heard: Mutex::default(),
        };
        play_signal(&tape, sound, percent).unwrap();
        tape.heard.into_inner().unwrap()
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |m, s| m.max(s.abs()))
    }

    #[test]
    fn signals_are_short_and_different() {
        for sound in [Sound::Saved, Sound::Failed] {
            let s = sound.samples();
            assert!(s.len() < RATE as usize / 2, "{sound:?}");
            assert!((0.3..1.0).contains(&peak(&s)), "{sound:?} {}", peak(&s));
        }
        assert_ne!(Sound::Saved.samples(), Sound::Failed.samples());
    }

    #[test]
    fn volume_and_device_rate_are_respected() {
        let full = heard(Sound::Saved, 48_000, 100);
        let half = heard(Sound::Saved, 48_000, 50);
        assert!((peak(&half) / peak(&full) - 0.25).abs() < 0.01);
        assert_eq!(peak(&heard(Sound::Saved, 48_000, 0)), 0.0);

        let end = |s: &[f32], rate: u32| {
            let frames = s.iter().rposition(|v| *v != 0.0).unwrap() / 2;
            frames as f64 / f64::from(rate)
        };
        let slow = heard(Sound::Saved, 44_100, 100);
        assert!((end(&slow, 44_100) - end(&full, 48_000)).abs() < 0.002);
        assert!(full.as_chunks::<2>().0.iter().all(|[l, r]| l == r));
    }
}
