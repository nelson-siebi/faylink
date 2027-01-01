//! Shared, bounded origin admission after explicit server retry instructions.
use crate::RuntimeError;
use faylink_domain::DownloadError;
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

const MAX_ORIGINS: usize = 1024;

#[derive(Default)]
pub(crate) struct Cooldown {
    deadlines: Mutex<HashMap<String, Option<Instant>>>,
}

impl Cooldown {
    pub(crate) fn observe(&self, origin: &str, error: &RuntimeError) -> Result<(), RuntimeError> {
        let now = Instant::now();
        let deadline = match error {
            RuntimeError::Transfer(DownloadError::RetryAfter(delay)) => now.checked_add(*delay),
            RuntimeError::Transfer(DownloadError::RetryDeferred) => None,
            _ => return Ok(()),
        };
        let mut deadlines = self.deadlines.lock().map_err(|_| RuntimeError::Worker)?;
        deadlines.retain(|_, value| value.is_none_or(|end| end > now));
        if let Some(previous) = deadlines.get_mut(origin) {
            // Unknown instructions stay deferred; never shorten known deadlines.
            *previous = match (*previous, deadline) {
                (Some(a), Some(b)) => Some(a.max(b)),
                _ => None,
            };
        } else {
            if deadlines.len() >= MAX_ORIGINS {
                return Err(DownloadError::Quota.into());
            }
            deadlines.insert(origin.to_owned(), deadline);
        }
        Ok(())
    }

    pub(crate) fn remaining(
        &self,
        origin: &str,
        maximum: Duration,
    ) -> Result<Duration, RuntimeError> {
        let now = Instant::now();
        let mut deadlines = self.deadlines.lock().map_err(|_| RuntimeError::Worker)?;
        deadlines.retain(|_, value| value.is_none_or(|end| end > now));
        match deadlines.get(origin) {
            None => Ok(Duration::ZERO),
            Some(Some(end)) => {
                let delay = end.saturating_duration_since(now);
                if delay <= maximum {
                    Ok(delay)
                } else {
                    Err(DownloadError::RetryDeferred.into())
                }
            }
            Some(None) => Err(DownloadError::RetryDeferred.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longer_server_wait_is_not_shortened_and_origins_are_isolated() {
        let gate = Cooldown::default();
        let maximum = Duration::from_secs(30);
        gate.observe(
            "a",
            &DownloadError::RetryAfter(Duration::from_secs(60)).into(),
        )
        .unwrap();
        gate.observe(
            "a",
            &DownloadError::RetryAfter(Duration::from_secs(1)).into(),
        )
        .unwrap();
        assert!(matches!(
            gate.remaining("a", maximum),
            Err(RuntimeError::Transfer(DownloadError::RetryDeferred))
        ));
        assert_eq!(gate.remaining("b", maximum).unwrap(), Duration::ZERO);
        gate.observe("b", &DownloadError::RetryDeferred.into())
            .unwrap();
        assert!(gate.remaining("b", maximum).is_err());
    }
}
