use crate::{DownloadError, TaskId};

/// Application-managed identifiers; never embed a signed URL or filesystem path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceId(u128);

impl ResourceId {
    pub fn new(value: u128) -> Result<Self, DownloadError> {
        if value == 0 {
            return Err(DownloadError::InvalidId);
        }
        Ok(Self(value))
    }

    pub fn get(self) -> u128 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Priority {
    Low,
    #[default]
    Normal,
    High,
}

/// The application resolves source/destination IDs, checks permissions and
/// supplies an authorized adapter. Expected digest must come from a trusted source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskSpec {
    pub id: TaskId,
    pub source: ResourceId,
    pub destination: ResourceId,
    pub priority: Priority,
    pub expected_sha256: Option<[u8; 32]>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_ids_are_nonzero() {
        assert_eq!(ResourceId::new(0), Err(DownloadError::InvalidId));
        assert_eq!(ResourceId::new(42).unwrap().get(), 42);
        assert_eq!(Priority::default(), Priority::Normal);
    }
}
