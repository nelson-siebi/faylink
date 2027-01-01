//! Single-task local composition; transports, planning and persistence stay separate.
//! No server-facing API. Source and paths must be authorized by the local caller.
pub mod async_client;
mod bandwidth;
pub mod client;
pub mod control;
mod cooldown;
pub mod framing;
pub mod inherited_control;
mod persistent;
mod policy;
mod progress;
mod ranged;
mod reservations;
mod scheduler;
mod sequential;
mod service;
mod service_journal;
#[cfg(unix)]
pub mod unix_control;

use bandwidth::Bandwidth;
use cooldown::Cooldown;
use faylink_config::NetworkConfig;
use faylink_contracts::{Cancellation, ProtocolAdapter, SourceRef};
use faylink_domain::{DownloadError, TaskSpec};
use faylink_engine::EngineError;
pub use faylink_storage::queue::QueueStatus;
use faylink_storage::StorageError;
pub use persistent::QueueOutcome;
pub use policy::RetryPolicy;
use policy::{wait_retry, AdaptiveController};
pub use progress::{ProgressBus, ProgressEvent, ProgressPhase};
use progress::{ProgressSlot, Reporter};
pub use scheduler::BatchScheduler;
pub use service::{ServiceError, ServiceHandle, ServiceProgress, ServiceSnapshot, ServiceState};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Debug)]
pub enum RuntimeError {
    Transfer(DownloadError),
    Engine(EngineError),
    Storage(DownloadError),
    Worker,
}

impl From<DownloadError> for RuntimeError {
    fn from(value: DownloadError) -> Self {
        Self::Transfer(value)
    }
}

impl From<EngineError> for RuntimeError {
    fn from(value: EngineError) -> Self {
        Self::Engine(value)
    }
}

impl From<StorageError> for RuntimeError {
    fn from(value: StorageError) -> Self {
        Self::Storage(value.into())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferMode {
    Ranged,
    Sequential,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadReport {
    pub mode: TransferMode,
    pub bytes: u64,
    pub resumed_bytes: u64,
    pub sha256: [u8; 32],
    pub attempts: u32,
    pub peak_workers: u32,
}

#[derive(Clone)]
pub struct DownloadJob {
    pub spec: TaskSpec,
    pub source: Arc<SourceRef>,
    pub workspace: PathBuf,
    pub destination: PathBuf,
}

/// One task per runtime instance; use BatchScheduler for shared limits.
#[derive(Clone)]
pub struct Runtime {
    adapter: Arc<dyn ProtocolAdapter>,
    config: NetworkConfig,
    retry: RetryPolicy,
    adaptive: bool,
    checkpoint_bytes: usize,
    bandwidth: Option<Arc<Bandwidth>>,
    progress: Option<ProgressBus>,
    progress_slot: Option<ProgressSlot>,
    cooldown: Arc<Cooldown>,
}

impl Runtime {
    pub fn new(adapter: Arc<dyn ProtocolAdapter>, config: NetworkConfig) -> Self {
        Self {
            adapter,
            config,
            retry: RetryPolicy::default(),
            adaptive: true,
            checkpoint_bytes: 256 * 1024,
            bandwidth: None,
            progress: None,
            progress_slot: None,
            cooldown: Arc::new(Cooldown::default()),
        }
    }

    pub fn with_retry_policy(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    pub fn with_adaptive(mut self, enabled: bool) -> Self {
        self.adaptive = enabled;
        self
    }

    /// Data is synced and checkpointed per batch, not per network read.
    pub fn with_checkpoint_bytes(mut self, bytes: usize) -> Option<Self> {
        if !(1024..=1024 * 1024).contains(&bytes) {
            return None;
        }
        self.checkpoint_bytes = bytes;
        Some(self)
    }

    /// One shared payload budget across this runtime and its scheduler clones.
    /// Use None to disable the cap.
    pub fn with_bandwidth_limit(mut self, bytes_per_second: Option<u64>) -> Option<Self> {
        self.bandwidth = match bytes_per_second {
            Some(rate) => Some(Arc::new(Bandwidth::new(rate)?)),
            None => None,
        };
        Some(self)
    }

    /// Attach an optional bounded observer shared by scheduler clones.
    pub fn with_progress(mut self, progress: ProgressBus) -> Self {
        self.progress = Some(progress);
        self
    }

    pub async fn download(
        &mut self,
        job: &DownloadJob,
        cancel: &Cancellation,
    ) -> Result<DownloadReport, RuntimeError> {
        let reporter = Reporter::new(
            self.progress.as_ref(),
            job.spec.id,
            self.progress_slot.as_ref(),
        );
        reporter.attempt(1);
        let result = self.download_inner(job, cancel, &reporter).await;
        match &result {
            Ok(report) => reporter.completed(report.bytes),
            Err(RuntimeError::Transfer(DownloadError::Cancelled)) => {
                reporter.phase(ProgressPhase::Cancelled);
            }
            Err(_) => reporter.phase(ProgressPhase::Failed),
        }
        result
    }

    async fn download_inner(
        &mut self,
        job: &DownloadJob,
        cancel: &Cancellation,
        reporter: &Reporter,
    ) -> Result<DownloadReport, RuntimeError> {
        cancel.check()?;
        let root = job.workspace.clone();
        let destination = job.destination.clone();
        blocking(move || validate_destination(&root, &destination)).await?;
        let mut controller = AdaptiveController::new(self.config, self.adaptive);
        let mut identity = None;
        let mut attempt = 1;
        let origin = self.adapter.origin_key(&job.source)?;
        loop {
            let mut waited = false;
            loop {
                cancel.check()?;
                let delay = self.cooldown.remaining(&origin, self.retry.maximum())?;
                if delay.is_zero() {
                    break;
                }
                if !waited {
                    reporter.phase(ProgressPhase::OriginWaiting);
                    waited = true;
                }
                wait_retry(delay, cancel).await?;
            }
            if waited {
                reporter.phase(ProgressPhase::Probing);
            }
            let result = self
                .download_attempt(job, cancel, &mut identity, &mut controller, reporter)
                .await;
            match result {
                Ok(mut report) => {
                    report.attempts = attempt;
                    report.peak_workers = report.peak_workers.max(controller.peak_workers);
                    return Ok(report);
                }
                Err(error) => {
                    self.cooldown.observe(&origin, &error)?;
                    cancel.check()?;
                    let Some(delay) = self.retry.delay(attempt, &error) else {
                        return Err(error);
                    };
                    controller.on_failure();
                    reporter.phase(ProgressPhase::RetryWaiting);
                    wait_retry(delay, cancel).await?;
                    attempt += 1;
                    reporter.attempt(attempt);
                }
            }
        }
    }

    async fn download_attempt(
        &self,
        job: &DownloadJob,
        cancel: &Cancellation,
        identity: &mut Option<String>,
        controller: &mut AdaptiveController,
        reporter: &Reporter,
    ) -> Result<DownloadReport, RuntimeError> {
        let meta = self.adapter.probe(&job.source, cancel).await?;
        if let Some(previous) = identity.as_deref() {
            if meta.strong_validator.as_deref() != Some(previous) {
                return Err(DownloadError::SourceChanged.into());
            }
        } else {
            *identity = meta.strong_validator.clone();
        }
        if meta.range_supported && meta.byte_len.is_some() && meta.strong_validator.is_some() {
            let result = ranged::download(self, job, &meta, cancel, controller, reporter).await;
            if !matches!(
                &result,
                Err(RuntimeError::Transfer(DownloadError::RangeUnsupported))
            ) {
                return result;
            }
            // An ignored range is safe to retry only as a fresh sequential body
            // of the same strong representation. Never combine with partial data.
            let fresh = self.adapter.probe(&job.source, cancel).await?;
            if fresh.byte_len != meta.byte_len || fresh.strong_validator != meta.strong_validator {
                return Err(DownloadError::SourceChanged.into());
            }
        }
        sequential::download(self, job, &meta, cancel, reporter).await
    }
}

async fn blocking<T, F>(operation: F) -> Result<T, RuntimeError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, RuntimeError> + Send + 'static,
{
    tokio::task::spawn_blocking(operation)
        .await
        .map_err(|_| RuntimeError::Worker)?
}

fn validate_destination(root: &Path, destination: &Path) -> Result<(), RuntimeError> {
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or(DownloadError::Permission)?;
    let io_error = |e| RuntimeError::from(StorageError::Io(e));
    if !fs::symlink_metadata(root).map_err(io_error)?.is_dir()
        || !fs::symlink_metadata(parent).map_err(io_error)?.is_dir()
        || parent
            .canonicalize()
            .map_err(io_error)?
            .starts_with(root.canonicalize().map_err(io_error)?)
        || destination.file_name().is_none()
    {
        return Err(DownloadError::Permission.into());
    }
    match fs::symlink_metadata(destination) {
        Ok(_) => Err(DownloadError::Permission.into()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(io_error(err)),
    }
}
