//! Single-task local composition; transports, planning and persistence stay separate.
//! No server-facing API. Source and paths must be authorized by the local caller.
mod ranged;
mod sequential;

use faylink_config::NetworkConfig;
use faylink_contracts::{Cancellation, ProtocolAdapter, SourceRef};
use faylink_domain::{DownloadError, TaskSpec};
use faylink_engine::EngineError;
use faylink_storage::StorageError;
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
}

pub struct DownloadJob {
    pub spec: TaskSpec,
    pub source: Arc<SourceRef>,
    pub workspace: PathBuf,
    pub destination: PathBuf,
}

/// One task per runtime instance. No global scheduler across instances yet.
pub struct Runtime {
    adapter: Arc<dyn ProtocolAdapter>,
    config: NetworkConfig,
}

impl Runtime {
    pub fn new(adapter: Arc<dyn ProtocolAdapter>, config: NetworkConfig) -> Self {
        Self { adapter, config }
    }

    pub async fn download(
        &mut self,
        job: &DownloadJob,
        cancel: &Cancellation,
    ) -> Result<DownloadReport, RuntimeError> {
        cancel.check()?;
        let root = job.workspace.clone();
        let destination = job.destination.clone();
        blocking(move || validate_destination(&root, &destination)).await?;
        let meta = self.adapter.probe(&job.source, cancel).await?;
        if meta.range_supported && meta.byte_len.is_some() && meta.strong_validator.is_some() {
            let result = ranged::download(self, job, &meta, cancel).await;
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
        sequential::download(self, job, &meta, cancel).await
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
