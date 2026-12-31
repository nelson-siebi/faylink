//! Runtime policy values with bounded, validated construction.
use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigError {
    InvalidConcurrency,
    InvalidSegmentSize,
    InvalidMeasurementWindow,
    InvalidBufferSize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetworkConfig {
    global_workers: NonZeroU32,
    origin_workers: NonZeroU32,
    min_segment_bytes: NonZeroU64,
    measurement_window: Duration,
    buffer_bytes: NonZeroU32,
}

impl NetworkConfig {
    pub fn new(
        global_workers: u32,
        origin_workers: u32,
        min_segment_bytes: u64,
        measurement_window: Duration,
        buffer_bytes: u32,
    ) -> Result<Self, ConfigError> {
        if global_workers == 0
            || global_workers > 256
            || origin_workers == 0
            || origin_workers > global_workers
        {
            return Err(ConfigError::InvalidConcurrency);
        }
        if min_segment_bytes == 0 {
            return Err(ConfigError::InvalidSegmentSize);
        }
        if measurement_window.is_zero() {
            return Err(ConfigError::InvalidMeasurementWindow);
        }
        if !(1024..=1024 * 1024).contains(&buffer_bytes) {
            return Err(ConfigError::InvalidBufferSize);
        }
        Ok(Self {
            global_workers: NonZeroU32::new(global_workers)
                .ok_or(ConfigError::InvalidConcurrency)?,
            origin_workers: NonZeroU32::new(origin_workers)
                .ok_or(ConfigError::InvalidConcurrency)?,
            min_segment_bytes: NonZeroU64::new(min_segment_bytes)
                .ok_or(ConfigError::InvalidSegmentSize)?,
            measurement_window,
            buffer_bytes: NonZeroU32::new(buffer_bytes).ok_or(ConfigError::InvalidBufferSize)?,
        })
    }

    pub fn global_workers(self) -> u32 {
        self.global_workers.get()
    }
    pub fn origin_workers(self) -> u32 {
        self.origin_workers.get()
    }
    pub fn min_segment_bytes(self) -> u64 {
        self.min_segment_bytes.get()
    }
    pub fn measurement_window(self) -> Duration {
        self.measurement_window
    }
    pub fn buffer_bytes(self) -> u32 {
        self.buffer_bytes.get()
    }
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self::new(16, 8, 2 * 1024 * 1024, Duration::from_secs(2), 64 * 1024)
            .expect("built-in network policy must be valid")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_policy_is_valid() {
        let c = NetworkConfig::default();
        assert_eq!(c.origin_workers(), 8);
        assert!(c.global_workers() >= c.origin_workers());
    }

    #[test]
    fn rejects_invalid_policies() {
        let t = Duration::from_secs(2);
        assert_eq!(
            NetworkConfig::new(2, 3, 1, t, 1024),
            Err(ConfigError::InvalidConcurrency)
        );
        assert_eq!(
            NetworkConfig::new(0, 0, 1, t, 1024),
            Err(ConfigError::InvalidConcurrency)
        );
        assert_eq!(
            NetworkConfig::new(2, 1, 0, t, 1024),
            Err(ConfigError::InvalidSegmentSize)
        );
        assert_eq!(
            NetworkConfig::new(2, 1, 1, Duration::ZERO, 1024),
            Err(ConfigError::InvalidMeasurementWindow)
        );
        assert_eq!(
            NetworkConfig::new(2, 1, 1, t, u32::MAX),
            Err(ConfigError::InvalidBufferSize)
        );
    }
}
