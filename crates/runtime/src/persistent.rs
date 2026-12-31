//! Durable finite batches; manifest supplies source/path information on reopen.
use crate::{blocking, BatchScheduler, DownloadJob, DownloadReport, QueueStatus, RuntimeError};
use faylink_contracts::Cancellation;
use faylink_domain::{DownloadError, Priority};
use faylink_storage::queue::QueueJournal;
use sha2::{Digest, Sha256};
use std::{collections::HashSet, path::PathBuf, sync::Arc};

#[derive(Debug)]
pub enum QueueOutcome {
    Skipped(QueueStatus),
    Finished(Result<DownloadReport, RuntimeError>),
}

fn fingerprint(jobs: &[DownloadJob]) -> Result<[u8; 32], RuntimeError> {
    let mut ids = HashSet::new();
    let mut paths = HashSet::new();
    let mut hash = Sha256::new();
    hash.update(b"faylink-queue-v1");
    hash.update((jobs.len() as u64).to_be_bytes());
    for job in jobs {
        if !ids.insert(job.spec.id) || !paths.insert(&job.destination) {
            return Err(DownloadError::InvalidId.into());
        }
        for id in [
            job.spec.id.get(),
            job.spec.source.get(),
            job.spec.destination.get(),
        ] {
            hash.update(id.to_be_bytes());
        }
        hash.update([match job.spec.priority {
            Priority::Low => 0,
            Priority::Normal => 1,
            Priority::High => 2,
        }]);
        match job.spec.expected_sha256 {
            Some(digest) => {
                hash.update([1]);
                hash.update(digest);
            }
            None => hash.update([0]),
        }
        for value in [
            job.source.expose_to_adapter(),
            job.workspace.to_str().ok_or(DownloadError::Permission)?,
            job.destination.to_str().ok_or(DownloadError::Permission)?,
        ] {
            hash.update((value.len() as u64).to_be_bytes());
            hash.update(value.as_bytes());
        }
    }
    Ok(hash.finalize().into())
}

impl BatchScheduler {
    /// Retry an interrupted manifest without re-running recorded terminal jobs.
    /// An existing but unrecorded final output is marked NeedsReview; never
    /// overwrite or assert completion from existence alone.
    pub async fn download_persistent(
        &mut self,
        jobs: Vec<DownloadJob>,
        root: PathBuf,
        retry_failed: bool,
        cancel: &Cancellation,
    ) -> Result<Vec<QueueOutcome>, RuntimeError> {
        if jobs.is_empty() || jobs.len() > 1024 {
            return Err(DownloadError::Quota.into());
        }
        let digest = fingerprint(&jobs)?;
        let ids: Vec<_> = jobs.iter().map(|job| job.spec.id).collect();
        let (journal, statuses) = blocking(move || {
            let journal = Arc::new(QueueJournal::open(&root, digest, &ids)?);
            let mut statuses = Vec::new();
            for id in ids {
                let mut status = journal.status(id)?;
                if status == QueueStatus::Failed && retry_failed {
                    journal.transition(id, status, QueueStatus::Pending)?;
                    status = QueueStatus::Pending;
                }
                statuses.push(status);
            }
            Ok((journal, statuses))
        })
        .await?;
        let mut pending = Vec::new();
        let mut output: Vec<_> = statuses.iter().map(|s| QueueOutcome::Skipped(*s)).collect();
        let mut indexes = Vec::new();
        for (index, (job, status)) in jobs.into_iter().zip(statuses).enumerate() {
            if status == QueueStatus::Pending {
                pending.push(job);
                indexes.push(index);
            }
        }
        for (index, report) in indexes.into_iter().zip(
            self.download_all_inner(pending, cancel, Some(journal))
                .await,
        ) {
            output[index] = QueueOutcome::Finished(report);
        }
        Ok(output)
    }
}
