//! Shared application-body token bucket. Socket buffers and other applications
//! are outside this limiter's authority.
use crate::RuntimeError;
use faylink_contracts::Cancellation;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

pub(crate) struct Bandwidth {
    rate: u64,
    burst: usize,
    state: Mutex<Bucket>,
}

struct Bucket {
    tokens: f64,
    updated: Instant,
}

impl Bandwidth {
    pub(crate) fn new(rate: u64) -> Option<Self> {
        if !(1..=1024 * 1024 * 1024).contains(&rate) {
            return None;
        }
        let burst = (rate / 10).clamp(1, 65536) as usize;
        Some(Self {
            rate,
            burst,
            state: Mutex::new(Bucket {
                tokens: burst as f64,
                updated: Instant::now(),
            }),
        })
    }

    fn replenish(&self, bucket: &mut Bucket) {
        let now = Instant::now();
        bucket.tokens = (bucket.tokens
            + now.duration_since(bucket.updated).as_secs_f64() * self.rate as f64)
            .min(self.burst as f64);
        bucket.updated = now;
    }

    /// Obtain a bounded read reservation; no mutex held across await. The stop
    /// token lets a failed sibling interrupt a throttled range worker.
    pub(crate) async fn reserve(
        &self,
        maximum: usize,
        cancel: &Cancellation,
        stop: &Cancellation,
    ) -> Result<usize, RuntimeError> {
        let size = maximum.min(self.burst);
        loop {
            cancel.check()?;
            stop.check()?;
            let delay = {
                let mut bucket = self.state.lock().map_err(|_| RuntimeError::Worker)?;
                self.replenish(&mut bucket);
                if bucket.tokens >= size as f64 {
                    bucket.tokens -= size as f64;
                    return Ok(size);
                }
                Duration::from_secs_f64((size as f64 - bucket.tokens) / self.rate as f64)
            };
            tokio::time::sleep(delay.min(Duration::from_millis(50))).await;
        }
    }

    pub(crate) fn refund(&self, unused: usize) -> Result<(), RuntimeError> {
        let mut bucket = self.state.lock().map_err(|_| RuntimeError::Worker)?;
        self.replenish(&mut bucket);
        bucket.tokens = (bucket.tokens + unused as f64).min(self.burst as f64);
        Ok(())
    }
}
