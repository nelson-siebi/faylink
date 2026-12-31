//! Bounded deterministic policies; independent of any AI service.
use crate::RuntimeError;
use faylink_config::NetworkConfig;
use faylink_contracts::Cancellation;
use faylink_domain::DownloadError;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    attempts: u32,
    initial: Duration,
    maximum: Duration,
}

impl RetryPolicy {
    /// Total attempts including the first; server-directed delays above maximum
    /// are deferred to the caller rather than retrying before the server allows.
    pub fn new(attempts: u32, initial: Duration, maximum: Duration) -> Option<Self> {
        if !(1..=10).contains(&attempts)
            || initial.is_zero()
            || initial > maximum
            || maximum > Duration::from_secs(300)
        {
            return None;
        }
        Some(Self {
            attempts,
            initial,
            maximum,
        })
    }

    pub fn disabled() -> Self {
        Self {
            attempts: 1,
            ..Self::default()
        }
    }

    pub(crate) fn maximum(self) -> Duration {
        self.maximum
    }

    pub(crate) fn delay(self, attempt: u32, error: &RuntimeError) -> Option<Duration> {
        if attempt >= self.attempts {
            return None;
        }
        let base = self
            .initial
            .saturating_mul(1 << attempt.saturating_sub(1))
            .min(self.maximum);
        match error {
            RuntimeError::Transfer(DownloadError::TransientNetwork) => Some(base),
            RuntimeError::Transfer(DownloadError::RetryAfter(delay)) if *delay <= self.maximum => {
                Some(base.max(*delay))
            }
            _ => None,
        }
    }
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self::new(4, Duration::from_millis(250), Duration::from_secs(30)).unwrap()
    }
}

pub(crate) async fn wait_retry(delay: Duration, cancel: &Cancellation) -> Result<(), RuntimeError> {
    let start = Instant::now();
    loop {
        cancel.check()?;
        let remaining = delay.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return Ok(());
        }
        tokio::time::sleep(remaining.min(Duration::from_millis(50))).await;
    }
}

pub(crate) fn prefer_error(old: &RuntimeError, new: &RuntimeError) -> bool {
    fn rank(error: &RuntimeError) -> (u8, Duration) {
        match error {
            RuntimeError::Transfer(DownloadError::Cancelled) => (0, Duration::ZERO),
            RuntimeError::Transfer(DownloadError::RangeUnsupported) => (1, Duration::ZERO),
            RuntimeError::Transfer(DownloadError::TransientNetwork) => (2, Duration::ZERO),
            RuntimeError::Transfer(DownloadError::RetryAfter(delay)) => (3, *delay),
            _ => (4, Duration::ZERO),
        }
    }
    rank(new) > rank(old)
}

#[derive(Debug)]
pub(crate) struct AdaptiveController {
    enabled: bool,
    cap: u32,
    target: u32,
    window: Duration,
    accumulated_time: Duration,
    accumulated_bytes: u64,
    previous_rate: Option<f64>,
    pub(crate) peak_workers: u32,
}

impl AdaptiveController {
    pub(crate) fn new(config: NetworkConfig, enabled: bool) -> Self {
        let cap = config.origin_workers();
        Self {
            enabled,
            cap,
            target: if enabled { cap.min(2) } else { cap },
            window: config.measurement_window(),
            accumulated_time: Duration::ZERO,
            accumulated_bytes: 0,
            previous_rate: None,
            peak_workers: 0,
        }
    }

    pub(crate) fn target(&self) -> u32 {
        self.target
    }

    pub(crate) fn observe(&mut self, bytes: u64, elapsed: Duration, workers: u32) {
        self.peak_workers = self.peak_workers.max(workers);
        // An undersubscribed tail is not a comparable network measurement.
        if !self.enabled || workers != self.target || elapsed.is_zero() || bytes == 0 {
            return;
        }
        self.accumulated_time += elapsed;
        self.accumulated_bytes = self.accumulated_bytes.saturating_add(bytes);
        if self.accumulated_time < self.window {
            return;
        }
        let rate = self.accumulated_bytes as f64 / self.accumulated_time.as_secs_f64();
        self.accumulated_time = Duration::ZERO;
        self.accumulated_bytes = 0;
        match self.previous_rate {
            Some(previous) if rate < previous * 0.9 => {
                self.target = self.target.saturating_sub(1).max(1);
            }
            Some(previous) if rate < previous * 1.05 => {}
            _ => self.target = (self.target + 1).min(self.cap),
        }
        self.previous_rate = Some(rate);
    }

    pub(crate) fn on_failure(&mut self) {
        if self.enabled {
            self.target = (self.target / 2).max(1);
            self.accumulated_time = Duration::ZERO;
            self.accumulated_bytes = 0;
            self.previous_rate = None;
        }
    }

    pub(crate) fn started(&mut self, workers: u32) {
        self.peak_workers = self.peak_workers.max(workers);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_retry_honors_server_and_terminal_errors() {
        let p = RetryPolicy::new(3, Duration::from_secs(1), Duration::from_secs(8)).unwrap();
        let transient = RuntimeError::Transfer(DownloadError::TransientNetwork);
        assert_eq!(p.delay(1, &transient), Some(Duration::from_secs(1)));
        assert_eq!(p.delay(2, &transient), Some(Duration::from_secs(2)));
        assert_eq!(p.delay(3, &transient), None);
        let after = |n| RuntimeError::Transfer(DownloadError::RetryAfter(Duration::from_secs(n)));
        assert_eq!(p.delay(1, &after(5)), Some(Duration::from_secs(5)));
        assert_eq!(p.delay(1, &after(10)), None);
        for error in [
            DownloadError::Integrity,
            DownloadError::SourceChanged,
            DownloadError::Cancelled,
            DownloadError::RetryDeferred,
        ] {
            assert_eq!(p.delay(1, &RuntimeError::Transfer(error)), None);
        }
    }

    #[test]
    fn adaptive_policy_increases_then_backs_off_and_respects_caps() {
        let config = NetworkConfig::new(8, 4, 1024, Duration::from_secs(1), 1024).unwrap();
        let mut policy = AdaptiveController::new(config, true);
        let second = Duration::from_secs(1);
        assert_eq!(policy.target(), 2);
        policy.observe(1000, second, 2);
        assert_eq!(policy.target(), 3);
        policy.observe(2000, second, 3);
        assert_eq!(policy.target(), 4);
        policy.observe(1000, second, 4);
        assert_eq!(policy.target(), 3);
        policy.on_failure();
        assert_eq!(policy.target(), 1);
        policy.observe(1000, second, 1);
        assert_eq!(policy.target(), 2);
        assert_eq!(AdaptiveController::new(config, false).target(), 4);
    }
}
