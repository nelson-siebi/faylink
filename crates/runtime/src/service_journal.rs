//! Runtime-to-storage binding for dynamic queues. No plaintext secrets on disk.
use crate::{blocking, DownloadJob, ServiceError};
use faylink_storage::dynamic_queue::DynamicJournal;
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(crate) type Journal = Option<Arc<DynamicJournal>>;

pub(crate) fn binding(job: &DownloadJob) -> Result<[u8; 32], ServiceError> {
    let mut hash = Sha256::new();
    hash.update(b"faylink-dynamic-job-v1");
    for id in [
        job.spec.id.get(),
        job.spec.source.get(),
        job.spec.destination.get(),
    ] {
        hash.update(id.to_be_bytes());
    }
    match job.spec.expected_sha256 {
        Some(digest) => {
            hash.update([1]);
            hash.update(digest);
        }
        None => hash.update([0]),
    }
    for value in [
        job.source.expose_to_adapter(),
        job.workspace
            .to_str()
            .ok_or(ServiceError::BindingMismatch)?,
        job.destination
            .to_str()
            .ok_or(ServiceError::BindingMismatch)?,
    ] {
        hash.update((value.len() as u64).to_be_bytes());
        hash.update(value.as_bytes());
    }
    Ok(hash.finalize().into())
}

pub(crate) async fn persist(
    journal: &Journal,
    operation: impl FnOnce(&DynamicJournal) -> Result<(), faylink_storage::StorageError>
        + Send
        + 'static,
) -> Result<(), ServiceError> {
    let Some(journal) = journal.clone() else {
        return Ok(());
    };
    blocking(move || {
        operation(&journal)?;
        Ok(())
    })
    .await
    .map_err(|_| ServiceError::Storage)
}
