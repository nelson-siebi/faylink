//! Pure domain types. No runtime, database or transport dependency.
mod range;
mod spec;
mod task;

pub use range::SegmentRange;
pub use spec::{Priority, ResourceId, TaskSpec};
pub use task::{Task, TaskId, TaskState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadError {
    InvalidRange,
    IllegalTransition,
    RevisionExhausted,
    InvalidId,
    TransientNetwork,
    RetryAfter(std::time::Duration),
    RetryDeferred,
    SourceChanged,
    AuthenticationRequired,
    SourceUnavailable,
    Quota,
    DiskFull,
    Permission,
    Integrity,
    UnsupportedProtocol,
    Cancelled,
    InvalidResponse,
    RangeUnsupported,
    RedirectUnsupported,
    StorageFailure,
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for DownloadError {}
