//! One monotonic session time axis shared by every capture path.
//!
//! All `pts`/`dts` values emitted by adapters are durations since a process-wide
//! epoch. Video, audio and UI therefore compare timestamps without translation.
use std::{sync::OnceLock, time::Duration, time::Instant};

static EPOCH: OnceLock<Instant> = OnceLock::new();

#[derive(Clone, Copy, Debug, Default)]
pub struct SessionClock;

impl SessionClock {
    /// Process-wide origin. Initialised on first use and never changes.
    pub fn epoch() -> Instant {
        *EPOCH.get_or_init(Instant::now)
    }
    /// Current position on the session axis.
    pub fn now() -> Duration {
        Self::at(Instant::now())
    }
    /// Map an `Instant` captured elsewhere onto the session axis (saturating at 0).
    pub fn at(instant: Instant) -> Duration {
        instant.saturating_duration_since(Self::epoch())
    }
}

/// Estimates a constant offset between a device/encoder clock and the session clock.
///
/// Each sample is `arrival - device_ts`; arrival is never earlier than capture, so the
/// minimum over a warm-up window converges to capture time plus the minimal pipeline
/// latency. The offset is frozen afterwards to keep emitted timestamps monotonic.
#[derive(Clone, Debug)]
pub struct OffsetEstimator {
    warmup: usize,
    samples: usize,
    best: Option<i128>,
    frozen: bool,
}

impl OffsetEstimator {
    pub fn new(warmup: usize) -> Self {
        Self {
            warmup: warmup.max(1),
            samples: 0,
            best: None,
            frozen: false,
        }
    }
    /// Feed one observation. Returns `true` once the offset is frozen.
    pub fn observe(&mut self, device_ts: Duration, arrival: Duration) -> bool {
        if self.frozen {
            return true;
        }
        let diff = arrival.as_nanos() as i128 - device_ts.as_nanos() as i128;
        self.best = Some(self.best.map_or(diff, |b| b.min(diff)));
        self.samples += 1;
        self.frozen = self.samples >= self.warmup;
        self.frozen
    }
    pub fn is_frozen(&self) -> bool {
        self.frozen
    }
    /// Map a device timestamp to the session axis using the current estimate.
    pub fn map(&self, device_ts: Duration) -> Option<Duration> {
        let offset = self.best?;
        let nanos = (device_ts.as_nanos() as i128 + offset).max(0);
        Some(Duration::from_nanos(nanos as u64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_clock_is_monotonic() {
        let a = SessionClock::now();
        let b = SessionClock::now();
        assert!(b >= a);
    }

    #[test]
    fn estimator_keeps_minimum_latency_and_freezes() {
        let mut est = OffsetEstimator::new(3);
        let base = Duration::from_secs(10);
        // device clock starts at 0; arrivals have jittering latency 30/12/20 ms.
        assert!(!est.observe(Duration::ZERO, base + Duration::from_millis(30)));
        assert!(!est.observe(Duration::from_millis(16), base + Duration::from_millis(28)));
        assert!(est.observe(Duration::from_millis(33), base + Duration::from_millis(53)));
        // Further, smaller latencies do not move a frozen estimate.
        est.observe(Duration::from_millis(50), base + Duration::from_millis(50));
        assert_eq!(
            est.map(Duration::from_millis(100)),
            Some(base + Duration::from_millis(112))
        );
    }

    #[test]
    fn estimator_saturates_at_zero() {
        let mut est = OffsetEstimator::new(1);
        est.observe(Duration::from_secs(5), Duration::from_secs(1));
        assert_eq!(est.map(Duration::from_secs(1)), Some(Duration::ZERO));
    }
}
