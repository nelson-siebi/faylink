//! Runtime-independent ports. Implementations belong to adapters.
use faylink_domain::{DownloadError, SegmentRange, TaskId, TaskState};
use std::{
    future::Future,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, DownloadError>> + Send + 'a>>;

#[derive(Clone, Default)]
pub struct Cancellation(Arc<AtomicBool>);

impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    pub fn check(&self) -> Result<(), DownloadError> {
        if self.is_cancelled() {
            Err(DownloadError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Opaque adapter-supplied source information; URL may contain credentials.
/// Deliberately no Debug, Display or serialization implementation.
pub struct SourceRef(String);

impl SourceRef {
    pub fn new(value: String) -> Result<Self, DownloadError> {
        if value.trim().is_empty() {
            return Err(DownloadError::SourceUnavailable);
        }
        Ok(Self(value))
    }
    pub fn expose_to_adapter(&self) -> &str {
        &self.0
    }
}

pub struct SourceMetadata {
    pub byte_len: Option<u64>,
    pub range_supported: bool,
    /// Opaque strong validator scoped to the representation and origin.
    pub strong_validator: Option<String>,
}

pub struct TransferRequest<'a> {
    pub source: &'a SourceRef,
    pub range: Option<SegmentRange>,
    pub expected_validator: Option<&'a str>,
}

/// Adapter must validate response status, representation and bounds before returning.
/// Reading into the caller's bounded buffer avoids an unbounded chunk allocation.
/// Implementations must interrupt pending I/O or impose a bounded timeout on cancellation.
pub trait ByteStream: Send {
    fn read<'a>(
        &'a mut self,
        buffer: &'a mut [u8],
        cancel: &'a Cancellation,
    ) -> PortFuture<'a, usize>;
}

pub trait ProtocolAdapter: Send + Sync {
    /// Canonical origin key for shared concurrency limits. Unknown adapters
    /// conservatively share one bucket. Never use credentials in this value.
    fn origin_key(&self, _source: &SourceRef) -> Result<String, DownloadError> {
        Ok(String::new())
    }


    fn probe<'a>(
        &'a self,
        source: &'a SourceRef,
        cancel: &'a Cancellation,
    ) -> PortFuture<'a, SourceMetadata>;
    fn open<'a>(
        &'a self,
        request: TransferRequest<'a>,
        cancel: &'a Cancellation,
    ) -> PortFuture<'a, Box<dyn ByteStream>>;
}

/// Storage must reject stale generations and out-of-range writes; acknowledge
/// durability only after data sync. Epoch identifies the persisted session;
/// generation identifies its lease. Single owner per range is an engine invariant.
pub trait StorageBackend: Send + Sync {
    fn write<'a>(
        &'a self,
        task: TaskId,
        epoch: u64,
        generation: u64,
        range: SegmentRange,
        bytes: &'a [u8],
        cancel: &'a Cancellation,
    ) -> PortFuture<'a, ()>;
    fn sync<'a>(&'a self, task: TaskId, cancel: &'a Cancellation) -> PortFuture<'a, ()>;
}

pub struct DurableCheckpoint {
    pub task: TaskId,
    pub revision: u64,
    pub state: TaskState,
    pub generation: u64,
    pub durable_ranges: Vec<SegmentRange>,
    pub strong_validator: Option<String>,
}

pub trait CheckpointStore: Send + Sync {
    /// Caller must sync data before committing a checkpoint.
    fn commit<'a>(
        &'a self,
        checkpoint: &'a DurableCheckpoint,
        cancel: &'a Cancellation,
    ) -> PortFuture<'a, ()>;
    fn recover<'a>(
        &'a self,
        task: TaskId,
        cancel: &'a Cancellation,
    ) -> PortFuture<'a, Option<DurableCheckpoint>>;
}

pub struct NetworkSample {
    pub bytes_received: u64,
    pub elapsed: Duration,
    pub rtt: Option<Duration>,
    pub transient_errors: u32,
}

pub struct TransferBudget {
    pub max_workers: u32,
    pub bytes_per_second: Option<u64>,
}
pub trait NetworkPolicy: Send {
    fn observe(&mut self, sample: NetworkSample);
    fn budget(&self, task: TaskId) -> TransferBudget;
}

pub trait Clock: Send + Sync {
    /// Monotonic elapsed time relative to an implementation-defined epoch.
    fn monotonic(&self) -> Duration;
}

pub struct TaskEvent {
    pub task: TaskId,
    pub revision: u64,
    pub state: TaskState,
}
pub trait EventSink: Send + Sync {
    /// Implementations must bound buffering and return errors on critical event loss.
    fn publish(&self, event: TaskEvent) -> Result<(), DownloadError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_is_shared_and_idempotent() {
        let c = Cancellation::default();
        let clone = c.clone();
        assert_eq!(c.check(), Ok(()));
        clone.cancel();
        c.cancel();
        assert_eq!(c.check(), Err(DownloadError::Cancelled));
    }

    #[test]
    fn source_is_opaque_and_nonempty() {
        assert!(SourceRef::new(" ".into()).is_err());
        assert_eq!(
            SourceRef::new("https://example.org/file".into())
                .unwrap()
                .expose_to_adapter(),
            "https://example.org/file"
        );
    }

    #[allow(dead_code)]
    fn object_safe(
        _: &dyn ProtocolAdapter,
        _: &dyn StorageBackend,
        _: &dyn CheckpointStore,
        _: &dyn NetworkPolicy,
        _: &dyn EventSink,
        _: &dyn Clock,
        _: &dyn ByteStream,
    ) {
    }
}
