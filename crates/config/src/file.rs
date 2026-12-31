//! Strict versioned TOML configuration. No silent fallback on malformed input.
use crate::{ConfigError, NetworkConfig};
use serde::Deserialize;
use std::{io::Read, path::Path, time::Duration};

pub const MAX_CONFIG_BYTES: usize = 64 * 1024;
pub const CURRENT_SCHEMA: u32 = 1;
pub const DEFAULT_TOML: &str = include_str!("../defaults.toml");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadError {
    TooLarge,
    Io,
    InvalidToml,
    UnsupportedVersion,
    InvalidPolicy(ConfigError),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    schema_version: u32,
    network: RawNetwork,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNetwork {
    global_workers: u32,
    origin_workers: u32,
    min_segment_bytes: u64,
    measurement_window_ms: u64,
    buffer_bytes: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    network: NetworkConfig,
}

impl Settings {
    pub fn parse(input: &str) -> Result<Self, LoadError> {
        if input.len() > MAX_CONFIG_BYTES {
            return Err(LoadError::TooLarge);
        }
        let raw: RawConfig = toml::from_str(input).map_err(|_| LoadError::InvalidToml)?;
        if raw.schema_version != CURRENT_SCHEMA {
            return Err(LoadError::UnsupportedVersion);
        }
        let n = raw.network;
        let network = NetworkConfig::new(
            n.global_workers,
            n.origin_workers,
            n.min_segment_bytes,
            Duration::from_millis(n.measurement_window_ms),
            n.buffer_bytes,
        )
        .map_err(LoadError::InvalidPolicy)?;
        Ok(Self { network })
    }

    pub fn load(path: &Path) -> Result<Self, LoadError> {
        let file = std::fs::File::open(path).map_err(|_| LoadError::Io)?;
        let mut input = Vec::new();
        file.take((MAX_CONFIG_BYTES + 1) as u64)
            .read_to_end(&mut input)
            .map_err(|_| LoadError::Io)?;
        if input.len() > MAX_CONFIG_BYTES {
            return Err(LoadError::TooLarge);
        }
        Self::parse(std::str::from_utf8(&input).map_err(|_| LoadError::InvalidToml)?)
    }

    pub fn network(self) -> NetworkConfig {
        self.network
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self::parse(DEFAULT_TOML).expect("packaged configuration must be valid")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_packaged_defaults() {
        assert_eq!(Settings::default().network().origin_workers(), 8);
        assert_eq!(Settings::default().network().min_segment_bytes(), 2097152);
    }

    #[test]
    fn rejects_unknown_version_and_fields() {
        assert_eq!(
            Settings::parse(&DEFAULT_TOML.replace("schema_version = 1", "schema_version = 2")),
            Err(LoadError::UnsupportedVersion)
        );
        assert_eq!(
            Settings::parse(&format!("{DEFAULT_TOML}\nunknown = 1")),
            Err(LoadError::InvalidToml)
        );
        assert_eq!(
            Settings::parse(&format!("{DEFAULT_TOML}\nbuffer_bytes = 5000")),
            Err(LoadError::InvalidToml)
        );
    }

    #[test]
    fn rejects_invalid_values_and_missing_fields() {
        assert_eq!(
            Settings::parse(&DEFAULT_TOML.replace("origin_workers = 8", "origin_workers = 99")),
            Err(LoadError::InvalidPolicy(ConfigError::InvalidConcurrency))
        );
        assert_eq!(
            Settings::parse(&DEFAULT_TOML.replace("buffer_bytes = 65536", "")),
            Err(LoadError::InvalidToml)
        );
    }

    #[test]
    fn bounds_input_size() {
        assert_eq!(
            Settings::parse(&" ".repeat(MAX_CONFIG_BYTES + 1)),
            Err(LoadError::TooLarge)
        );
    }
    #[test]
    fn loads_file_and_rejects_over_limit() {
        let path =
            std::env::temp_dir().join(format!("faylink-config-test-{}.toml", std::process::id()));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        use std::io::Write;
        file.write_all(DEFAULT_TOML.as_bytes()).unwrap();
        drop(file);
        let valid = Settings::load(&path);
        std::fs::write(&path, vec![b' '; MAX_CONFIG_BYTES + 1]).unwrap();
        let oversized = Settings::load(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(valid, Ok(Settings::default()));
        assert_eq!(oversized, Err(LoadError::TooLarge));
    }
}
