//! Pure orchestration for validated ranged transfers. No I/O or worker runtime.
//! V0.2 will connect this state to actual protocol/storage implementations.
use faylink_config::NetworkConfig;
use faylink_contracts::{DurableCheckpoint, SourceMetadata};
use faylink_domain::{DownloadError, Task, TaskId, TaskSpec, TaskState};
use faylink_segment::{Lease, PlanError, SegmentPlanner};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineError {
    Domain(DownloadError),
    Plan(PlanError),
    UnsupportedTransfer,
    SourceChanged,
    WrongState,
    WorkersActive,
    Incomplete,
    WrongTask,
}

impl From<DownloadError> for EngineError {
    fn from(value: DownloadError) -> Self {
        Self::Domain(value)
    }
}

impl From<PlanError> for EngineError {
    fn from(value: PlanError) -> Self {
        Self::Plan(value)
    }
}

/// Scoped to an active task session; a future persisted session epoch is required
/// before leases can survive process boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskLease {
    task: TaskId,
    lease: Lease,
}

impl TaskLease {
    pub fn task(self) -> TaskId {
        self.task
    }
    pub fn lease(self) -> Lease {
        self.lease
    }
}

pub struct TransferSession {
    task: Task,
    spec: TaskSpec,
    config: NetworkConfig,
    plan: Option<SegmentPlanner>,
    validator: Option<String>,
}

impl TransferSession {
    pub fn new(spec: TaskSpec, config: NetworkConfig) -> Self {
        Self {
            task: Task::new(spec.id),
            spec,
            config,
            plan: None,
            validator: None,
        }
    }

    /// Recover from storage-validated durable ranges. No worker survives restart.
    pub fn restore(
        spec: TaskSpec,
        config: NetworkConfig,
        total: u64,
        checkpoint: &DurableCheckpoint,
    ) -> Result<Self, EngineError> {
        if checkpoint.task != spec.id {
            return Err(EngineError::WrongTask);
        }
        if checkpoint.generation == 0 {
            if !checkpoint.durable_ranges.is_empty() {
                return Err(EngineError::WrongState);
            }
            return Ok(Self::new(spec, config));
        }
        let mut task = Task::restore(spec.id, checkpoint.state, checkpoint.revision)?;
        if matches!(task.state(), TaskState::Paused | TaskState::Recovering) {
            task.transition(TaskState::Queued)?;
        }
        if task.state() != TaskState::Queued {
            return Err(EngineError::WrongState);
        }
        let validator = checkpoint
            .strong_validator
            .clone()
            .filter(|v| !v.is_empty())
            .ok_or(EngineError::UnsupportedTransfer)?;
        let plan = SegmentPlanner::restore(
            total,
            config.origin_workers(),
            config.min_segment_bytes(),
            &checkpoint.durable_ranges,
        )?;
        Ok(Self {
            task,
            spec,
            config,
            plan: Some(plan),
            validator: Some(validator),
        })
    }

    pub fn state(&self) -> TaskState {
        self.task.state()
    }
    pub fn revision(&self) -> u64 {
        self.task.revision()
    }
    pub fn spec(&self) -> TaskSpec {
        self.spec
    }
    pub fn durable_bytes(&self) -> u64 {
        self.plan.as_ref().map_or(0, SegmentPlanner::durable_bytes)
    }
    pub fn active_workers(&self) -> usize {
        self.plan.as_ref().map_or(0, SegmentPlanner::active_count)
    }

    fn require(&self, expected: TaskState) -> Result<(), EngineError> {
        if self.state() != expected {
            return Err(EngineError::WrongState);
        }
        Ok(())
    }

    pub fn begin_probe(&mut self) -> Result<(), EngineError> {
        self.require(TaskState::Queued)?;
        self.task.transition(TaskState::Probing)?;
        Ok(())
    }

    /// Adapter must independently validate a strong validator scoped to origin
    /// and representation; this method does not parse HTTP headers.
    /// Unknown sizes and servers without ranges need a separate sequential path.
    pub fn accept_probe(&mut self, meta: SourceMetadata) -> Result<(), EngineError> {
        self.require(TaskState::Probing)?;
        let total = meta.byte_len.ok_or(EngineError::UnsupportedTransfer)?;
        let validator = meta
            .strong_validator
            .filter(|v| !v.trim().is_empty())
            .ok_or(EngineError::UnsupportedTransfer)?;
        if !meta.range_supported {
            return Err(EngineError::UnsupportedTransfer);
        }
        if let Some(plan) = &self.plan {
            if plan.total() != total || self.validator.as_deref() != Some(validator.as_str()) {
                return Err(EngineError::SourceChanged);
            }
            self.task.transition(TaskState::Downloading)?;
        } else {
            let plan = SegmentPlanner::new(
                total,
                self.config.origin_workers(),
                self.config.min_segment_bytes(),
            )?;
            self.task.transition(TaskState::Downloading)?;
            self.plan = Some(plan);
            self.validator = Some(validator);
        }
        Ok(())
    }

    pub fn acquire(&mut self, budget: u32) -> Result<Option<TaskLease>, EngineError> {
        self.acquire_bounded(budget, u64::MAX)
    }

    pub fn acquire_bounded(
        &mut self,
        budget: u32,
        max_bytes: u64,
    ) -> Result<Option<TaskLease>, EngineError> {
        self.require(TaskState::Downloading)?;
        let task = self.task.id();
        Ok(self
            .plan
            .as_mut()
            .ok_or(EngineError::WrongState)?
            .acquire_bounded(budget, max_bytes)?
            .map(|lease| TaskLease { task, lease }))
    }

    fn plan_for_worker(&mut self, lease: TaskLease) -> Result<&mut SegmentPlanner, EngineError> {
        if lease.task != self.task.id() {
            return Err(EngineError::WrongTask);
        }
        if !matches!(self.state(), TaskState::Downloading | TaskState::Pausing) {
            return Err(EngineError::WrongState);
        }
        self.plan.as_mut().ok_or(EngineError::WrongState)
    }

    /// Caller must first sync actual bytes and commit their checkpoint.
    pub fn acknowledge_durable(
        &mut self,
        lease: TaskLease,
        through: u64,
    ) -> Result<(), EngineError> {
        self.plan_for_worker(lease)?
            .acknowledge_durable(lease.lease, through)?;
        Ok(())
    }

    /// Caller must have joined/stopped the worker, including pending writes.
    pub fn worker_stopped(&mut self, lease: TaskLease) -> Result<(), EngineError> {
        self.plan_for_worker(lease)?.release(lease.lease)?;
        Ok(())
    }

    pub fn request_pause(&mut self) -> Result<(), EngineError> {
        if matches!(self.state(), TaskState::Pausing | TaskState::Paused) {
            return Ok(());
        }
        self.require(TaskState::Downloading)?;
        self.task.transition(TaskState::Pausing)?;
        Ok(())
    }

    /// External runtime must commit the paused task state durably.
    pub fn acknowledge_paused(&mut self) -> Result<(), EngineError> {
        if self.state() == TaskState::Paused {
            return Ok(());
        }
        self.require(TaskState::Pausing)?;
        if self.active_workers() != 0 {
            return Err(EngineError::WorkersActive);
        }
        self.task.transition(TaskState::Paused)?;
        Ok(())
    }

    pub fn resume(&mut self) -> Result<(), EngineError> {
        self.require(TaskState::Paused)?;
        self.task.transition(TaskState::Queued)?;
        Ok(())
    }

    /// Verification itself and finalization are not implemented in this increment.
    pub fn begin_verification(&mut self) -> Result<(), EngineError> {
        self.require(TaskState::Downloading)?;
        if !self.plan.as_ref().is_some_and(SegmentPlanner::is_complete) {
            return Err(EngineError::Incomplete);
        }
        self.task.transition(TaskState::Verifying)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use faylink_domain::{Priority, ResourceId};
    use std::time::Duration;

    fn session(id: u128) -> TransferSession {
        TransferSession::new(
            TaskSpec {
                id: TaskId::new(id).unwrap(),
                source: ResourceId::new(1).unwrap(),
                destination: ResourceId::new(2).unwrap(),
                priority: Priority::Normal,
                expected_sha256: None,
            },
            NetworkConfig::new(4, 4, 10, Duration::from_secs(1), 1024).unwrap(),
        )
    }

    fn metadata(total: u64, validator: &str) -> SourceMetadata {
        SourceMetadata {
            byte_len: Some(total),
            range_supported: true,
            strong_validator: Some(validator.into()),
        }
    }

    fn started(id: u128) -> TransferSession {
        let mut s = session(id);
        s.begin_probe().unwrap();
        s.accept_probe(metadata(100, "v1")).unwrap();
        s
    }

    #[test]
    fn pauses_only_after_workers_stop_and_resumes_tail() {
        let mut s = started(1);
        let l = s.acquire(1).unwrap().unwrap();
        s.acknowledge_durable(l, 35).unwrap();
        s.request_pause().unwrap();
        assert_eq!(s.request_pause(), Ok(()));
        assert_eq!(s.acquire(4), Err(EngineError::WrongState));
        assert_eq!(s.acknowledge_paused(), Err(EngineError::WorkersActive));
        s.worker_stopped(l).unwrap();
        s.acknowledge_paused().unwrap();
        assert_eq!(s.acknowledge_paused(), Ok(()));
        s.resume().unwrap();
        s.begin_probe().unwrap();
        s.accept_probe(metadata(100, "v1")).unwrap();
        let next = s.acquire(1).unwrap().unwrap();
        assert_eq!(next.lease().range().start(), 35);
        assert_eq!(s.durable_bytes(), 35);
        assert_eq!(
            s.acknowledge_durable(l, 40),
            Err(EngineError::Plan(PlanError::StaleLease))
        );
    }

    #[test]
    fn changed_source_cannot_resume() {
        let mut s = started(1);
        s.request_pause().unwrap();
        s.acknowledge_paused().unwrap();
        s.resume().unwrap();
        s.begin_probe().unwrap();
        assert_eq!(
            s.accept_probe(metadata(100, "v2")),
            Err(EngineError::SourceChanged)
        );
        assert_eq!(
            s.accept_probe(metadata(101, "v1")),
            Err(EngineError::SourceChanged)
        );
        assert_eq!(s.state(), TaskState::Probing);
    }

    #[test]
    fn incomplete_transfer_cannot_verify() {
        let mut s = started(1);
        assert_eq!(s.begin_verification(), Err(EngineError::Incomplete));
        let l = s.acquire(1).unwrap().unwrap();
        s.acknowledge_durable(l, 100).unwrap();
        assert_eq!(s.begin_verification(), Err(EngineError::Incomplete));
        s.worker_stopped(l).unwrap();
        s.begin_verification().unwrap();
        assert_eq!(s.state(), TaskState::Verifying);
    }

    #[test]
    fn rejects_unverified_or_unsupported_source() {
        let mut s = session(1);
        s.begin_probe().unwrap();
        let mut m = metadata(100, "");
        assert_eq!(s.accept_probe(m), Err(EngineError::UnsupportedTransfer));
        m = metadata(100, "v1");
        m.range_supported = false;
        assert_eq!(s.accept_probe(m), Err(EngineError::UnsupportedTransfer));
        m = metadata(100, "v1");
        m.byte_len = None;
        assert_eq!(s.accept_probe(m), Err(EngineError::UnsupportedTransfer));
        assert_eq!(s.state(), TaskState::Probing);
    }

    #[test]
    fn rejects_lease_from_another_task() {
        let mut a = started(1);
        let mut b = started(2);
        let lease = a.acquire(1).unwrap().unwrap();
        b.acquire(1).unwrap().unwrap();
        assert_eq!(
            b.acknowledge_durable(lease, 50),
            Err(EngineError::WrongTask)
        );
        assert_eq!(b.durable_bytes(), 0);
    }
    #[test]
    fn interrupted_ranged_session_reconstructs_exact_bytes_in_memory() {
        let src: Vec<u8> = (0..100).collect();
        let mut dst = vec![0; src.len()];
        let mut s = started(1);
        let first = s.acquire(1).unwrap().unwrap();
        dst[..27].copy_from_slice(&src[..27]);
        s.acknowledge_durable(first, 27).unwrap();
        // Simulate received but uncommitted bytes; next worker must overwrite them.
        dst[27..35].fill(255);
        s.worker_stopped(first).unwrap();
        let mut leases = Vec::new();
        while let Some(lease) = s.acquire(4).unwrap() {
            assert!(lease.lease().range().start() >= 27);
            leases.push(lease);
        }
        assert_eq!(leases.len(), 4);
        for lease in leases.into_iter().rev() {
            let r = lease.lease().range();
            let bounds = r.start() as usize..r.end() as usize;
            dst[bounds.clone()].copy_from_slice(&src[bounds]);
            s.acknowledge_durable(lease, r.end()).unwrap();
            s.worker_stopped(lease).unwrap();
        }
        assert_eq!(dst, src);
        assert_eq!(s.durable_bytes(), 100);
        s.begin_verification().unwrap();
        assert_eq!(s.state(), TaskState::Verifying);
    }
}
