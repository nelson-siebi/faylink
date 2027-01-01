//! Presentation-side observed payload rate and remaining payload time.
//! This is not socket-level throughput or a guarantee of completion time.
use faylink_runtime::client::{ClientPhase, ClientProgress, ClientState};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug)]
pub struct RatePolicy {
    minimum_interval: Duration,
    maximum_gap: Duration,
    samples: usize,
}

impl RatePolicy {
    pub fn new(minimum_interval: Duration, maximum_gap: Duration, samples: usize) -> Option<Self> {
        if minimum_interval < Duration::from_millis(100)
            || maximum_gap <= minimum_interval
            || maximum_gap > Duration::from_secs(120)
            || !(2..=64).contains(&samples)
        {
            return None;
        }
        Some(Self {
            minimum_interval,
            maximum_gap,
            samples,
        })
    }
}

impl Default for RatePolicy {
    fn default() -> Self {
        Self::new(Duration::from_millis(500), Duration::from_secs(8), 6).unwrap()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransferMetrics {
    /// Delivery/checkpoint rate observed from progress snapshots.
    pub bytes_per_second: u64,
    /// Estimated remaining payload seconds, excluding verification/finalization.
    pub remaining_seconds: Option<u64>,
}

#[derive(Clone, Copy)]
struct Observation {
    time: Instant,
    progress: ClientProgress,
}

pub struct TransferMeter {
    policy: RatePolicy,
    last: Option<Observation>,
    samples: VecDeque<(Instant, u64)>,
}

impl TransferMeter {
    pub fn new(policy: RatePolicy) -> Self {
        Self {
            policy,
            last: None,
            samples: VecDeque::with_capacity(policy.samples),
        }
    }

    pub fn reset(&mut self) {
        self.last = None;
        self.samples.clear();
    }

    /// A retry, mode/total change, counter rollback, reconnect or a stopped
    /// transfer invalidates the previous window. Paused durations never count.
    pub fn observe(&mut self, state: ClientState, progress: Option<ClientProgress>, time: Instant) {
        let Some(progress) = progress.filter(|p| {
            state == ClientState::Running
                && p.phase == ClientPhase::Transferring
                && p.mode.is_some()
        }) else {
            self.reset();
            return;
        };
        if self.last.is_some_and(|last| {
            last.progress.attempt != progress.attempt
                || last.progress.mode != progress.mode
                || last.progress.total != progress.total
                || progress.bytes < last.progress.bytes
                || time
                    .checked_duration_since(last.time)
                    .is_none_or(|gap| gap > self.policy.maximum_gap)
        }) {
            self.reset();
        }

        if self.samples.back().is_none_or(|(previous, _)| {
            time.duration_since(*previous) >= self.policy.minimum_interval
        }) {
            // Evict before push so capacity never exceeds the policy.
            while self.samples.len() >= self.policy.samples {
                self.samples.pop_front();
            }
            self.samples.push_back((time, progress.bytes));
        }
        while self
            .samples
            .front()
            .is_some_and(|(previous, _)| time.duration_since(*previous) > self.policy.maximum_gap)
        {
            self.samples.pop_front();
        }
        self.last = Some(Observation { time, progress });
    }

    pub fn metrics(&self, now: Instant) -> Option<TransferMetrics> {
        let last = self.last?;
        if now.checked_duration_since(last.time)? > self.policy.maximum_gap {
            return None;
        }
        let (start, initial) = *self.samples.front()?;
        let (end, final_bytes) = *self.samples.back()?;
        let elapsed = end.checked_duration_since(start)?.as_nanos();
        if elapsed == 0 {
            return None;
        }
        let delta = final_bytes.checked_sub(initial)?;
        let rate = (u128::from(delta) * 1_000_000_000 / elapsed).min(u128::from(u64::MAX)) as u64;
        let remaining_seconds = if rate == 0 {
            None
        } else {
            last.progress.total.and_then(|total| {
                total
                    .checked_sub(last.progress.bytes)
                    .map(|remaining| remaining.div_ceil(rate))
            })
        };
        Some(TransferMetrics {
            bytes_per_second: rate,
            remaining_seconds,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use faylink_runtime::client::ClientTransferMode;

    fn progress(attempt: u32, bytes: u64, total: Option<u64>) -> ClientProgress {
        ClientProgress {
            attempt,
            phase: ClientPhase::Transferring,
            mode: Some(ClientTransferMode::Ranged),
            bytes,
            total,
            durable_bytes: Some(bytes),
        }
    }

    #[test]
    fn rate_and_eta_exclude_preexisting_bytes() {
        let start = Instant::now();
        let mut meter = TransferMeter::new(RatePolicy::default());
        meter.observe(
            ClientState::Running,
            Some(progress(1, 10_000, Some(20_000))),
            start,
        );
        assert_eq!(meter.metrics(start), None);
        let next = start + Duration::from_secs(2);
        meter.observe(
            ClientState::Running,
            Some(progress(1, 14_000, Some(20_000))),
            next,
        );
        assert_eq!(
            meter.metrics(next),
            Some(TransferMetrics {
                bytes_per_second: 2000,
                remaining_seconds: Some(3)
            })
        );
    }

    #[test]
    fn retry_pause_stall_and_unknown_length_are_conservative() {
        let start = Instant::now();
        let mut meter = TransferMeter::new(RatePolicy::default());
        let one = start + Duration::from_secs(1);
        let two = start + Duration::from_secs(2);
        meter.observe(ClientState::Running, Some(progress(1, 100, None)), start);
        meter.observe(ClientState::Running, Some(progress(1, 100, None)), one);
        assert_eq!(
            meter.metrics(one),
            Some(TransferMetrics {
                bytes_per_second: 0,
                remaining_seconds: None
            })
        );
        meter.observe(ClientState::Running, Some(progress(2, 20, None)), two);
        assert_eq!(meter.metrics(two), None);
        meter.observe(
            ClientState::Running,
            Some(progress(2, 120, None)),
            two + Duration::from_secs(1),
        );
        assert_eq!(
            meter
                .metrics(two + Duration::from_secs(1))
                .unwrap()
                .remaining_seconds,
            None
        );
        meter.observe(ClientState::Paused, None, two + Duration::from_secs(2));
        assert_eq!(meter.metrics(two + Duration::from_secs(2)), None);
    }

    #[test]
    fn stale_or_out_of_order_samples_reset() {
        let start = Instant::now();
        let mut meter = TransferMeter::new(RatePolicy::default());
        let later = start + Duration::from_secs(1);
        meter.observe(ClientState::Running, Some(progress(1, 0, Some(100))), start);
        meter.observe(
            ClientState::Running,
            Some(progress(1, 50, Some(100))),
            later,
        );
        assert!(meter.metrics(later).is_some());
        assert!(meter.metrics(later + Duration::from_secs(9)).is_none());
        meter.observe(
            ClientState::Running,
            Some(progress(1, 60, Some(100))),
            start,
        );
        assert!(meter.metrics(start).is_none());
    }
}
