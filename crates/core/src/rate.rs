//! Transfer speed from progress samples, over a short sliding window so the
//! number follows real changes without jumping on every update.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How far back samples count.
const WINDOW: Duration = Duration::from_secs(3);
/// Less than this much history gives no speed yet.
const MIN_SPAN: Duration = Duration::from_millis(500);

/// Bytes-per-second meter for one transfer.
#[derive(Debug, Default)]
pub(crate) struct RateMeter {
    samples: VecDeque<(Instant, u64)>,
}

impl RateMeter {
    /// Records that `bytes_done` bytes were done at `at`.
    pub(crate) fn record(&mut self, at: Instant, bytes_done: u64) {
        if let Some(&(_, last)) = self.samples.back()
            && bytes_done < last
        {
            // Counter went back (should not happen): start over.
            self.samples.clear();
        }
        self.samples.push_back((at, bytes_done));
        while let Some(&(t, _)) = self.samples.front() {
            if at.duration_since(t) > WINDOW && self.samples.len() > 2 {
                self.samples.pop_front();
            } else {
                break;
            }
        }
    }

    /// Bytes per second over the window, or `None` before there is enough.
    pub(crate) fn bytes_per_second(&self) -> Option<u64> {
        let (t0, b0) = *self.samples.front()?;
        let (t1, b1) = *self.samples.back()?;
        let span = t1.duration_since(t0);
        if span < MIN_SPAN {
            return None;
        }
        Some(((b1 - b0) as f64 / span.as_secs_f64()).round() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_speed_until_half_a_second_of_samples() {
        let t = Instant::now();
        let mut m = RateMeter::default();
        assert_eq!(m.bytes_per_second(), None);
        m.record(t, 0);
        m.record(t + Duration::from_millis(200), 1_000);
        assert_eq!(m.bytes_per_second(), None);
    }

    #[test]
    fn steady_rate_is_reported() {
        let t = Instant::now();
        let mut m = RateMeter::default();
        for i in 0..=10u64 {
            m.record(t + Duration::from_millis(100 * i), i * 100_000);
        }
        // 1,000,000 bytes in 1 s.
        assert_eq!(m.bytes_per_second(), Some(1_000_000));
    }

    #[test]
    fn follows_a_slowdown_once_old_samples_leave_the_window() {
        let t = Instant::now();
        let mut m = RateMeter::default();
        // Fast for 2 s: 10 MB/s.
        for i in 0..=20u64 {
            m.record(t + Duration::from_millis(100 * i), i * 1_000_000);
        }
        // Then slow for 5 s: 1 MB/s.
        let base = 20_000_000;
        for i in 1..=50u64 {
            m.record(
                t + Duration::from_millis(2_000 + 100 * i),
                base + i * 100_000,
            );
        }
        let bps = m.bytes_per_second().unwrap();
        assert!((900_000..=1_100_000).contains(&bps), "got {bps}");
    }

    #[test]
    fn counter_going_back_restarts() {
        let t = Instant::now();
        let mut m = RateMeter::default();
        m.record(t, 5_000_000);
        m.record(t + Duration::from_secs(1), 6_000_000);
        m.record(t + Duration::from_secs(2), 0);
        assert_eq!(m.bytes_per_second(), None);
    }
}
