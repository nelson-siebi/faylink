//! Shared admission policy for batch and dynamic dispatchers.
use faylink_config::NetworkConfig;
use std::collections::HashMap;

pub(crate) struct Reservations {
    config: NetworkConfig,
    max_tasks: u32,
    tasks: u32,
    workers: u32,
    origins: HashMap<String, u32>,
}

impl Reservations {
    pub(crate) fn new(config: NetworkConfig, max_tasks: u32) -> Option<Self> {
        if max_tasks == 0 || max_tasks > config.global_workers() {
            return None;
        }
        Some(Self {
            config,
            max_tasks,
            tasks: 0,
            workers: 0,
            origins: HashMap::new(),
        })
    }

    pub(crate) fn available(&self, origin: &str) -> bool {
        self.tasks < self.max_tasks
            && self.workers < self.config.global_workers()
            && self.origins.get(origin).copied().unwrap_or(0) < self.config.origin_workers()
    }

    pub(crate) fn reserve(&mut self, origin: &str) -> Option<NetworkConfig> {
        if !self.available(origin) {
            return None;
        }
        let used = self.origins.entry(origin.to_owned()).or_default();
        let quota = (self.config.global_workers() / self.max_tasks)
            .max(1)
            .min(self.config.global_workers() - self.workers)
            .min(self.config.origin_workers() - *used);
        *used += quota;
        self.workers += quota;
        self.tasks += 1;
        Some(
            NetworkConfig::new(
                self.config.global_workers(),
                quota,
                self.config.min_segment_bytes(),
                self.config.measurement_window(),
                self.config.buffer_bytes(),
            )
            .expect("validated reservation"),
        )
    }

    pub(crate) fn release(&mut self, origin: &str, workers: u32) {
        self.tasks -= 1;
        self.workers -= workers;
        let used = self.origins.get_mut(origin).expect("reserved origin");
        *used -= workers;
        if *used == 0 {
            self.origins.remove(origin);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn reservations_respect_global_and_origin_limits_and_release() {
        let config = NetworkConfig::new(4, 2, 1024, Duration::from_secs(1), 1024).unwrap();
        let mut pool = Reservations::new(config, 2).unwrap();
        assert_eq!(pool.reserve("a").unwrap().origin_workers(), 2);
        assert!(pool.reserve("a").is_none());
        assert_eq!(pool.reserve("b").unwrap().origin_workers(), 2);
        assert!(pool.reserve("c").is_none());
        pool.release("a", 2);
        assert_eq!(pool.reserve("c").unwrap().origin_workers(), 2);
    }
}
