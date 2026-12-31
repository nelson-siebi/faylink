//! Fresh single-stream downloads for sources that cannot safely resume ranges.
use crate::{
    blocking, progress::Reporter, DownloadJob, DownloadReport, ProgressPhase, Runtime, RuntimeError,
    TransferMode,
};
use faylink_contracts::{Cancellation, SourceMetadata, TransferRequest};
use faylink_domain::DownloadError;
use faylink_storage::StorageError;
use sha2::{Digest, Sha256};
use std::{io::Write, path::Path};
use tempfile::NamedTempFile;

fn io_error(error: std::io::Error) -> RuntimeError {
    StorageError::Io(error).into()
}

pub(super) async fn download(
    runtime: &Runtime,
    job: &DownloadJob,
    meta: &SourceMetadata,
    cancel: &Cancellation,
    reporter: &Reporter,
) -> Result<DownloadReport, RuntimeError> {
    reporter.transferring(TransferMode::Sequential, meta.byte_len, 0);
    let destination = job.destination.clone();
    let mut temp = blocking(move || {
        let parent = destination.parent().ok_or(DownloadError::Permission)?;
        NamedTempFile::new_in(parent).map_err(io_error)
    })
    .await?;
    let mut stream = runtime
        .adapter
        .open(
            TransferRequest {
                source: &job.source,
                range: None,
                expected_validator: meta.strong_validator.as_deref(),
            },
            cancel,
        )
        .await?;
    let mut hash = Sha256::new();
    let mut total = 0u64;
    let buffer_bytes = runtime.config.buffer_bytes() as usize;
    loop {
        cancel.check()?;
        let reserved = match &runtime.bandwidth {
            Some(budget) => budget.reserve(buffer_bytes, cancel, cancel).await?,
            None => buffer_bytes,
        };
        let mut bytes = vec![0; reserved];
        let count = stream.read(&mut bytes, cancel).await?;
        if count <= reserved {
            if let Some(budget) = &runtime.bandwidth {
                budget.refund(reserved - count)?;
            }
        }
        if count == 0 {
            break;
        }
        if count > bytes.len() {
            return Err(DownloadError::InvalidResponse.into());
        }
        total = total
            .checked_add(count as u64)
            .ok_or(DownloadError::InvalidResponse)?;
        if meta.byte_len.is_some_and(|expected| total > expected) {
            return Err(DownloadError::InvalidResponse.into());
        }
        bytes.truncate(count);
        hash.update(&bytes);
        temp = blocking(move || {
            temp.write_all(&bytes).map_err(io_error)?;
            Ok(temp)
        })
        .await?;
        reporter.advance(count as u64);
    }
    if meta.byte_len.is_some_and(|expected| total != expected) {
        return Err(DownloadError::InvalidResponse.into());
    }
    reporter.phase(ProgressPhase::Verifying);
    let sha256: [u8; 32] = hash.finalize().into();
    if job
        .spec
        .expected_sha256
        .is_some_and(|expected| expected != sha256)
    {
        return Err(DownloadError::Integrity.into());
    }
    cancel.check()?;
    let destination = job.destination.clone();
    let cancellation = cancel.clone();
    blocking(move || {
        temp.as_file().sync_all().map_err(io_error)?;
        cancellation.check()?;
        temp.persist_noclobber(&destination)
            .map_err(|err| io_error(err.error))?;
        sync_parent(&destination)?;
        Ok(())
    })
    .await?;
    Ok(DownloadReport {
        mode: TransferMode::Sequential,
        bytes: total,
        resumed_bytes: 0,
        sha256,
        attempts: 1,
        peak_workers: 1,
    })
}

fn sync_parent(path: &Path) -> Result<(), RuntimeError> {
    #[cfg(unix)]
    {
        std::fs::File::open(path.parent().ok_or(DownloadError::Permission)?)
            .map_err(io_error)?
            .sync_all()
            .map_err(io_error)?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}
