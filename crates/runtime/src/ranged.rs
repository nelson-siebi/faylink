use crate::{
    blocking,
    policy::{prefer_error, AdaptiveController},
    progress::Reporter,
    DownloadJob, DownloadReport, ProgressPhase, Runtime, RuntimeError, TransferMode,
};
use faylink_contracts::{Cancellation, SourceMetadata, TransferRequest};
use faylink_domain::{DownloadError, SegmentRange, TaskState};
use faylink_engine::{TaskLease, TransferSession};
use faylink_storage::StorageSession;
use std::sync::{Arc, Mutex};
use tokio::task::JoinSet;

pub(super) async fn download(
    runtime: &Runtime,
    job: &DownloadJob,
    meta: &SourceMetadata,
    cancel: &Cancellation,
    controller: &mut AdaptiveController,
    reporter: &Reporter,
) -> Result<DownloadReport, RuntimeError> {
    let total = meta.byte_len.ok_or(DownloadError::InvalidResponse)?;
    let validator = meta
        .strong_validator
        .clone()
        .ok_or(DownloadError::SourceChanged)?;
    let root = job.workspace.clone();
    let task = job.spec.id;
    let token = validator.clone();
    let (storage, epoch, checkpoint) = blocking(move || {
        let storage = StorageSession::open(&root, task, total, &token)?;
        let epoch = storage.epoch()?;
        let checkpoint = storage.checkpoint()?;
        Ok((Arc::new(storage), epoch, checkpoint))
    })
    .await?;
    let mut session = TransferSession::restore(job.spec, runtime.config, total, &checkpoint)?;
    session.begin_probe()?;
    session.accept_probe(SourceMetadata {
        byte_len: Some(total),
        range_supported: true,
        strong_validator: Some(validator.clone()),
    })?;
    let resumed_bytes = session.durable_bytes();
    reporter.transferring(TransferMode::Ranged, Some(total), resumed_bytes);
    let context = Arc::new(WorkerContext {
        adapter: Arc::clone(&runtime.adapter),
        source: Arc::clone(&job.source),
        validator,
        storage: Arc::clone(&storage),
        epoch,
        buffer_bytes: runtime.config.buffer_bytes() as usize,
        checkpoint_bytes: runtime.checkpoint_bytes,
        bandwidth: runtime.bandwidth.clone(),
        reporter: reporter.clone(),
        // Serialize read-modify-commit of the shared range set; file I/O runs
        // in the blocking pool, not on asynchronous networking threads.
        checkpoint_gate: Mutex::new(()),
        cancel: cancel.clone(),
        stop: Cancellation::default(),
    });
    let wave_bytes = if runtime.adaptive {
        runtime
            .config
            .min_segment_bytes()
            .saturating_mul(4)
            .clamp(4096, 8 * 1024 * 1024)
    } else {
        u64::MAX
    };
    loop {
        cancel.check()?;
        let mut leases = Vec::new();
        while let Some(lease) = session.acquire_bounded(controller.target(), wave_bytes)? {
            leases.push(lease);
        }
        if leases.is_empty() {
            break;
        }
        // Claim in planner generation order before any worker starts.
        let claimed = leases.clone();
        let disk = Arc::clone(&storage);
        blocking(move || {
            for task_lease in claimed {
                let lease = task_lease.lease();
                disk.claim(epoch, lease.generation(), lease.range())?;
            }
            Ok(())
        })
        .await?;
        let wave_workers = leases.len() as u32;
        let wave_size = leases
            .iter()
            .map(|lease| lease.lease().range().byte_len())
            .sum();
        controller.started(wave_workers);
        let started = std::time::Instant::now();
        let mut workers = JoinSet::new();
        for lease in leases {
            let context = Arc::clone(&context);
            workers.spawn(async move {
                context.transfer(lease).await?;
                Ok::<TaskLease, RuntimeError>(lease)
            });
        }
        let mut error = None;
        while let Some(result) = workers.join_next().await {
            let result = match result {
                Ok(Ok(lease)) => session
                    .acknowledge_durable(lease, lease.lease().range().end())
                    .and_then(|()| session.worker_stopped(lease))
                    .map_err(RuntimeError::from),
                Ok(Err(err)) => Err(err),
                Err(_) => Err(RuntimeError::Worker),
            };
            if let Err(err) = result {
                context.stop.cancel();
                // Do not let sibling cancellation obscure the root failure.
                // A source/integrity failure also takes priority over fallback.
                let replace = error.as_ref().is_none_or(|old| prefer_error(old, &err));
                if replace {
                    error = Some(err);
                }
            }
        }
        cancel.check()?;
        if let Some(err) = error {
            return Err(err);
        }
        controller.observe(wave_size, started.elapsed(), wave_workers);
    }
    session.begin_verification()?;
    reporter.phase(ProgressPhase::Verifying);
    cancel.check()?;
    let destination = job.destination.clone();
    let expected = job.spec.expected_sha256;
    let cancellation = cancel.clone();
    let sha256 = blocking(move || {
        let mut cp = storage.checkpoint()?;
        cp.generation = epoch;
        cp.revision = next_revision(cp.revision)?;
        cp.state = TaskState::Verifying;
        storage.commit_checkpoint(&cp)?;
        cancellation.check()?;
        match storage.publish_cancelable(&destination, expected, &cancellation) {
            Ok(digest) => Ok(digest),
            Err(faylink_storage::StorageError::Cancelled) => Err(DownloadError::Cancelled.into()),
            Err(error) => Err(error.into()),
        }
    })
    .await?;
    Ok(DownloadReport {
        mode: TransferMode::Ranged,
        bytes: total,
        resumed_bytes,
        sha256,
        attempts: 1,
        peak_workers: controller.peak_workers,
    })
}

fn next_revision(revision: u64) -> Result<u64, RuntimeError> {
    revision
        .checked_add(1)
        .ok_or(DownloadError::RevisionExhausted.into())
}

struct WorkerContext {
    adapter: Arc<dyn faylink_contracts::ProtocolAdapter>,
    source: Arc<faylink_contracts::SourceRef>,
    validator: String,
    storage: Arc<StorageSession>,
    epoch: u64,
    buffer_bytes: usize,
    checkpoint_bytes: usize,
    bandwidth: Option<Arc<crate::bandwidth::Bandwidth>>,
    checkpoint_gate: Mutex<()>,
    reporter: Reporter,
    cancel: Cancellation,
    stop: Cancellation,
}

impl WorkerContext {
    fn check(&self) -> Result<(), RuntimeError> {
        self.cancel.check()?;
        self.stop.check()?;
        Ok(())
    }

    async fn transfer(self: Arc<Self>, task_lease: TaskLease) -> Result<(), RuntimeError> {
        self.check()?;
        let lease = task_lease.lease();
        let range = lease.range();
        let mut stream = self
            .adapter
            .open(
                TransferRequest {
                    source: &self.source,
                    range: Some(range),
                    expected_validator: Some(&self.validator),
                },
                &self.cancel,
            )
            .await?;
        let mut cursor = range.start();
        while cursor < range.end() {
            self.check()?;
            let limit = (range.end() - cursor).min(self.checkpoint_bytes as u64) as usize;
            let mut buffer = vec![0; limit];
            let mut filled = 0;
            while filled < limit {
                self.check()?;
                let maximum = (limit - filled).min(self.buffer_bytes);
                let reserved = match &self.bandwidth {
                    Some(budget) => budget.reserve(maximum, &self.cancel, &self.stop).await?,
                    None => maximum,
                };
                let read_end = filled + reserved;
                let count = stream
                    .read(&mut buffer[filled..read_end], &self.cancel)
                    .await?;
                if count == 0 || count > read_end - filled {
                    return Err(DownloadError::InvalidResponse.into());
                }
                if let Some(budget) = &self.bandwidth {
                    budget.refund(reserved - count)?;
                }
                filled += count;
            }
            let end = cursor + filled as u64;
            // Do not mark the final bytes durable until the stream's EOF and
            // framing have been validated by the adapter.
            if end == range.end() && stream.read(&mut [0], &self.cancel).await? != 0 {
                return Err(DownloadError::InvalidResponse.into());
            }
            self.check()?;
            let written = SegmentRange::new(cursor, end)?;
            let context = Arc::clone(&self);
            blocking(move || context.persist(lease.generation(), written, &buffer)).await?;
            cursor = end;
        }
        let context = Arc::clone(&self);
        blocking(move || {
            context.storage.release(context.epoch, lease.generation())?;
            Ok(())
        })
        .await
    }

    fn persist(
        &self,
        generation: u64,
        range: SegmentRange,
        bytes: &[u8],
    ) -> Result<(), RuntimeError> {
        let _guard = self
            .checkpoint_gate
            .lock()
            .map_err(|_| RuntimeError::Worker)?;
        self.check()?;
        self.storage
            .write_at(self.epoch, generation, range, bytes)?;
        let mut cp = self.storage.checkpoint()?;
        cp.generation = self.epoch;
        cp.revision = next_revision(cp.revision)?;
        cp.state = TaskState::Downloading;
        cp.durable_ranges.push(range);
        self.storage.commit_checkpoint(&cp)?;
        self.reporter.advance(range.byte_len());
        Ok(())
    }
}
