//! Bounded batch scheduler; reservations are conservative caps for entire tasks.
use crate::{blocking, DownloadJob, DownloadReport, Runtime, RuntimeError};
use faylink_config::NetworkConfig;
use faylink_contracts::Cancellation;
use faylink_domain::{DownloadError, Priority};
use faylink_storage::queue::{QueueJournal, QueueStatus};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};
use tokio::task::{Id, JoinSet};

pub struct BatchScheduler {
    runtime: Runtime,
    max_tasks: u32,
}

struct Pending {
    index: usize,
    job: DownloadJob,
    origin: String,
}

struct Reservation {
    index: usize,
    origin: String,
    workers: u32,
}

impl BatchScheduler {
    pub fn new(runtime: Runtime, max_tasks: u32) -> Option<Self> {
        if max_tasks == 0 || max_tasks > runtime.config.global_workers() {
            return None;
        }
        Some(Self { runtime, max_tasks })
    }

    /// Results preserve input order, including per-job errors. No failure
    /// cancels unrelated jobs. Stable priority order, skipping saturated origins.
    pub async fn download_all(
        &mut self,
        jobs: Vec<DownloadJob>,
        cancel: &Cancellation,
    ) -> Vec<Result<DownloadReport, RuntimeError>> {
        self.download_all_inner(jobs, cancel, None).await
    }

    pub(crate) async fn download_all_inner(
        &mut self,
        jobs: Vec<DownloadJob>,
        cancel: &Cancellation,
        journal: Option<Arc<QueueJournal>>,
    ) -> Vec<Result<DownloadReport, RuntimeError>> {
        let count = jobs.len();
        if count > 1024 {
            return (0..count)
                .map(|_| Err(DownloadError::Quota.into()))
                .collect();
        }
        let mut results: Vec<_> = (0..count).map(|_| None).collect();
        let mut queue = VecDeque::new();
        let mut ids = HashSet::new();
        let mut paths = HashSet::new();
        for (index, job) in jobs.into_iter().enumerate() {
            if !ids.insert(job.spec.id) || !paths.insert(job.destination.clone()) {
                results[index] = Some(Err(DownloadError::InvalidId.into()));
                continue;
            }
            match self.runtime.adapter.origin_key(&job.source) {
                Ok(origin) => queue.push_back(Pending { index, job, origin }),
                Err(error) => results[index] = Some(Err(error.into())),
            }
        }
        // Stable priority order within this finite batch; active jobs are not revoked.
        queue
            .make_contiguous()
            .sort_by_key(|pending| match pending.job.spec.priority {
                Priority::High => 0,
                Priority::Normal => 1,
                Priority::Low => 2,
            });
        let config = self.runtime.config;
        let global_cap = config.global_workers();
        let origin_cap = config.origin_workers();
        let fair_share = (global_cap / self.max_tasks).max(1);
        let mut reserved = 0u32;
        let mut origins: HashMap<String, u32> = HashMap::new();
        let mut active: HashMap<Id, Reservation> = HashMap::new();
        let mut workers = JoinSet::new();
        while !queue.is_empty() || !active.is_empty() {
            if cancel.is_cancelled() {
                for pending in queue.drain(..) {
                    results[pending.index] = Some(Err(DownloadError::Cancelled.into()));
                }
            }
            while active.len() < self.max_tasks as usize && reserved < global_cap {
                let Some(position) = queue
                    .iter()
                    .position(|p| origins.get(&p.origin).copied().unwrap_or(0) < origin_cap)
                else {
                    break;
                };
                let pending = queue.remove(position).expect("position exists");
                let origin_used = origins.entry(pending.origin.clone()).or_default();
                let quota = fair_share
                    .min(global_cap - reserved)
                    .min(origin_cap - *origin_used);
                *origin_used += quota;
                reserved += quota;
                let mut runtime = self.runtime.clone();
                runtime.config = NetworkConfig::new(
                    global_cap,
                    quota,
                    config.min_segment_bytes(),
                    config.measurement_window(),
                    config.buffer_bytes(),
                )
                .expect("bounded reservation");
                let token = cancel.clone();
                let Pending { index, job, origin } = pending;
                let journal = journal.clone();
                let handle = workers
                    .spawn(async move { run_job(&mut runtime, &job, &token, journal).await });
                active.insert(
                    handle.id(),
                    Reservation {
                        index,
                        origin,
                        workers: quota,
                    },
                );
            }
            let Some(joined) = workers.join_next_with_id().await else {
                break;
            };
            let (id, result) = match joined {
                Ok(pair) => pair,
                Err(error) => (error.id(), Err(RuntimeError::Worker)),
            };
            let reservation = active.remove(&id).expect("tracked task");
            reserved -= reservation.workers;
            let used = origins
                .get_mut(&reservation.origin)
                .expect("tracked origin");
            *used -= reservation.workers;
            if *used == 0 {
                origins.remove(&reservation.origin);
            }
            results[reservation.index] = Some(result);
        }
        results
            .into_iter()
            .map(|r| r.unwrap_or(Err(RuntimeError::Worker)))
            .collect()
    }
}

async fn run_job(
    runtime: &mut Runtime,
    job: &DownloadJob,
    cancel: &Cancellation,
    journal: Option<Arc<QueueJournal>>,
) -> Result<DownloadReport, RuntimeError> {
    let Some(journal) = journal else {
        return runtime.download(job, cancel).await;
    };
    let id = job.spec.id;
    let start = Arc::clone(&journal);
    let destination = job.destination.clone();
    blocking(move || {
        if std::fs::symlink_metadata(&destination).is_ok() {
            start.transition(id, QueueStatus::Pending, QueueStatus::NeedsReview)?;
            return Err(DownloadError::Permission.into());
        }
        start.transition(id, QueueStatus::Pending, QueueStatus::Running)?;
        Ok(())
    })
    .await?;
    let result = runtime.download(job, cancel).await;
    let destination = job.destination.clone();
    let success = result.is_ok();
    let cancelled = matches!(
        &result,
        Err(RuntimeError::Transfer(DownloadError::Cancelled))
    );
    blocking(move || {
        let next = if success {
            QueueStatus::Completed
        } else if std::fs::symlink_metadata(&destination).is_ok() {
            QueueStatus::NeedsReview
        } else if cancelled {
            QueueStatus::Pending
        } else {
            QueueStatus::Failed
        };
        journal.transition(id, QueueStatus::Running, next)?;
        Ok(())
    })
    .await?;
    result
}
