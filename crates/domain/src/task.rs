use crate::DownloadError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TaskId(u128);

impl TaskId {
    pub fn new(value: u128) -> Result<Self, DownloadError> {
        if value == 0 {
            return Err(DownloadError::InvalidId);
        }
        Ok(Self(value))
    }

    pub fn get(self) -> u128 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Queued,
    Probing,
    Downloading,
    Verifying,
    Finalizing,
    Completed,
    Pausing,
    Paused,
    RetryWait,
    NeedsAuth,
    NeedsSource,
    Failed,
    Canceled,
    Recovering,
}

impl TaskState {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Canceled)
    }

    fn permits(self, next: Self) -> bool {
        use TaskState::*;
        matches!(
            (self, next),
            (Queued, Probing | Paused | Canceled | Failed)
                | (
                    Probing,
                    Downloading | Pausing | RetryWait | NeedsAuth | NeedsSource | Failed | Canceled
                )
                | (
                    Downloading,
                    Verifying | Pausing | RetryWait | NeedsAuth | NeedsSource | Failed | Canceled
                )
                | (Verifying, Finalizing | Failed | Canceled)
                | (Finalizing, Completed | Failed)
                | (Pausing, Paused | Failed)
                | (Paused, Queued | Canceled)
                | (RetryWait, Queued | Paused | Failed | Canceled)
                | (NeedsAuth | NeedsSource, Queued | Paused | Canceled | Failed)
                | (Recovering, Queued | Paused | Completed | Failed)
        )
    }
}

/// State machine. The orchestrator must stop workers and persist checkpoints
/// before acknowledging Paused or Canceled; this type only validates transitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    id: TaskId,
    state: TaskState,
    revision: u64,
}

impl Task {
    pub fn new(id: TaskId) -> Self {
        Self {
            id,
            state: TaskState::Queued,
            revision: 0,
        }
    }

    pub fn id(&self) -> TaskId {
        self.id
    }

    pub fn state(&self) -> TaskState {
        self.state
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Restore persisted state into recovery rather than pretending workers survived.
    pub fn restore(id: TaskId, state: TaskState, revision: u64) -> Result<Self, DownloadError> {
        if state.is_terminal()
            || state == TaskState::Paused
            || state == TaskState::Queued
            || state == TaskState::Recovering
        {
            return Ok(Self {
                id,
                state,
                revision,
            });
        }
        Ok(Self {
            id,
            state: TaskState::Recovering,
            revision: revision
                .checked_add(1)
                .ok_or(DownloadError::RevisionExhausted)?,
        })
    }

    pub fn transition(&mut self, next: TaskState) -> Result<bool, DownloadError> {
        if self.state == next {
            return Ok(false);
        }
        if !self.state.permits(next) {
            return Err(DownloadError::IllegalTransition);
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or(DownloadError::RevisionExhausted)?;
        self.state = next;
        self.revision = revision;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> Task {
        Task::new(TaskId::new(1).unwrap())
    }

    #[test]
    fn success_path_and_terminal_state() {
        let mut t = task();
        for state in [
            TaskState::Probing,
            TaskState::Downloading,
            TaskState::Verifying,
            TaskState::Finalizing,
            TaskState::Completed,
        ] {
            assert_eq!(t.transition(state), Ok(true));
        }
        assert_eq!(t.revision(), 5);
        assert_eq!(
            t.transition(TaskState::Queued),
            Err(DownloadError::IllegalTransition)
        );
        assert_eq!(t.revision(), 5);
    }

    #[test]
    fn pause_is_idempotent_and_resume_is_explicit() {
        let mut t = task();
        t.transition(TaskState::Probing).unwrap();
        t.transition(TaskState::Downloading).unwrap();
        t.transition(TaskState::Pausing).unwrap();
        t.transition(TaskState::Paused).unwrap();
        assert_eq!(t.transition(TaskState::Paused), Ok(false));
        assert_eq!(t.revision(), 4);
        t.transition(TaskState::Queued).unwrap();
        assert_eq!(t.revision(), 5);
    }

    #[test]
    fn restores_inflight_task_safely() {
        let t = Task::restore(TaskId::new(2).unwrap(), TaskState::Downloading, 9).unwrap();
        assert_eq!(t.state(), TaskState::Recovering);
        assert_eq!(t.revision(), 10);
    }

    #[test]
    fn overflow_does_not_mutate_state() {
        let mut t = Task::restore(TaskId::new(2).unwrap(), TaskState::Queued, u64::MAX).unwrap();
        assert_eq!(
            t.transition(TaskState::Probing),
            Err(DownloadError::RevisionExhausted)
        );
        assert_eq!(t.state(), TaskState::Queued);
        assert_eq!(t.revision(), u64::MAX);
    }

    #[test]
    fn cannot_skip_verification() {
        let mut t = task();
        assert_eq!(
            t.transition(TaskState::Completed),
            Err(DownloadError::IllegalTransition)
        );
        assert_eq!(t.revision(), 0);
        assert!(TaskId::new(0).is_err());
    }
}
