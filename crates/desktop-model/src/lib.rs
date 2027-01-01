//! UI-independent queue state. The SDK remains the source of truth.
//! A stale list is visible, but mutations are disabled until reconciliation.
use faylink_domain::{Priority, TaskId};
use faylink_runtime::client::{ClientSnapshot, ClientState};
use std::{collections::BTreeMap, time::Instant};

pub mod metrics;
pub mod notifications;
use metrics::{RatePolicy, TransferMeter, TransferMetrics};
use notifications::{Notice, NoticePolicy, NoticeQueue};

pub const MAX_ROWS: usize = 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QueueFilter {
    #[default]
    All,
    Active,
    Attention,
    Finished,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Actions {
    pub attach_source: bool,
    pub cancel: bool,
    pub reprioritize: bool,
    pub forget: bool,
    pub pause: bool,
    pub resume: bool,
}

impl Actions {
    fn for_state(state: ClientState, pause_supported: bool) -> Self {
        use ClientState::*;
        Self {
            attach_source: state == AwaitingSource,
            cancel: matches!(state, AwaitingSource | Queued | Running)
                || (pause_supported && state == Paused),
            reprioritize: matches!(state, AwaitingSource | Queued)
                || (pause_supported && state == Paused),
            pause: pause_supported && matches!(state, AwaitingSource | Queued | Running),
            resume: pause_supported && state == Paused,
            forget: matches!(
                state,
                Completed | CompletedPreviously | NeedsReview | Cancelled | Failed
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshError {
    Capacity,
    Duplicate,
}

#[derive(Default)]
pub struct QueueModel {
    rows: BTreeMap<u128, ClientSnapshot>,
    selected: Option<TaskId>,
    poll_after: Option<u128>,
    fresh: bool,
    pause_supported: bool,
    rate_policy: RatePolicy,
    meters: BTreeMap<u128, TransferMeter>,
    notices: NoticeQueue,
}

fn group(state: ClientState) -> QueueFilter {
    use ClientState::*;
    match state {
        Queued | Running | Cancelling | Pausing => QueueFilter::Active,
        AwaitingSource | Paused | NeedsReview | Failed => QueueFilter::Attention,
        Completed | CompletedPreviously | Cancelled => QueueFilter::Finished,
    }
}

fn priority(value: Priority) -> u8 {
    match value {
        Priority::High => 0,
        Priority::Normal => 1,
        Priority::Low => 2,
    }
}

impl QueueModel {
    /// Replace the entire authoritative list atomically. Duplicate IDs or
    /// excess rows mark the previous list stale without partially replacing it.
    pub fn reconcile(&mut self, snapshots: Vec<ClientSnapshot>) -> Result<(), RefreshError> {
        let was_fresh = self.fresh;
        self.fresh = false;
        if !was_fresh {
            self.meters.clear();
        }
        if snapshots.len() > MAX_ROWS {
            self.meters.clear();
            return Err(RefreshError::Capacity);
        }
        let mut next = BTreeMap::new();
        for row in snapshots {
            if next.insert(row.task.get(), row).is_some() {
                self.meters.clear();
                return Err(RefreshError::Duplicate);
            }
        }
        if self
            .selected
            .is_some_and(|id| !next.contains_key(&id.get()))
        {
            self.selected = None;
        }
        self.meters.retain(|key, _| {
            next.get(key)
                .is_some_and(|row| row.state == ClientState::Running)
        });
        if was_fresh {
            for (key, row) in &next {
                if let Some(previous) = self.rows.get(key) {
                    self.notices.transition(row.task, previous.state, row.state);
                }
            }
        }
        self.rows = next;
        self.fresh = true;
        Ok(())
    }

    /// Apply a single progress response only after a fresh full list.
    /// Callers must serialize polling with mutations through the SDK.
    pub fn update_progress(&mut self, task: TaskId, snapshot: ClientSnapshot) -> bool {
        self.update_progress_at(task, snapshot, Instant::now())
    }

    pub fn update_progress_at(
        &mut self,
        task: TaskId,
        snapshot: ClientSnapshot,
        observed_at: Instant,
    ) -> bool {
        if !self.fresh || task != snapshot.task {
            return false;
        }
        let Some(row) = self.rows.get_mut(&task.get()) else {
            return false;
        };
        let policy = self.rate_policy;
        self.meters
            .entry(task.get())
            .or_insert_with(|| TransferMeter::new(policy))
            .observe(snapshot.state, snapshot.progress, observed_at);
        self.notices.transition(task, row.state, snapshot.state);
        *row = snapshot;
        true
    }

    /// Replacing the policy intentionally clears already queued notices.
    pub fn set_notice_policy(&mut self, policy: NoticePolicy) {
        self.notices = NoticeQueue::new(policy);
    }

    /// Returns notices plus the number lost to the bounded delivery queue.
    pub fn take_notices(&mut self) -> (Vec<Notice>, u64) {
        self.notices.drain()
    }

    pub fn set_rate_policy(&mut self, policy: RatePolicy) {
        self.rate_policy = policy;
        self.meters.clear();
    }

    pub fn transfer_metrics(&self, task: TaskId, now: Instant) -> Option<TransferMetrics> {
        if !self.fresh || self.rows.get(&task.get())?.state != ClientState::Running {
            return None;
        }
        self.meters.get(&task.get())?.metrics(now)
    }

    /// Keep a stale list for display if the SDK loses contact.
    pub fn disconnected(&mut self) {
        self.fresh = false;
        self.meters.clear();
    }

    /// Set from the SDK's negotiated protocol, never from a UI preference.
    pub fn set_protocol_version(&mut self, version: u16) {
        self.pause_supported = version == faylink_runtime::control::CONTROL_VERSION;
    }

    pub fn is_fresh(&self) -> bool {
        self.fresh
    }

    pub fn select(&mut self, task: Option<TaskId>) -> bool {
        if task.is_some_and(|id| !self.rows.contains_key(&id.get())) {
            return false;
        }
        self.selected = task;
        true
    }

    pub fn selected(&self) -> Option<TaskId> {
        self.selected
    }

    pub fn actions(&self, task: TaskId) -> Actions {
        if !self.fresh {
            return Actions::default();
        }
        self.rows
            .get(&task.get())
            .map_or_else(Actions::default, |row| {
                Actions::for_state(row.state, self.pause_supported)
            })
    }

    /// Poll the selected task first, then rotate through running tasks.
    /// At most the caller's budget is returned, including the selected row.
    pub fn poll_targets(&mut self, selected: Option<TaskId>, budget: usize) -> Vec<TaskId> {
        let budget = budget.min(MAX_ROWS);
        let mut targets = Vec::new();
        if !self.fresh || budget == 0 {
            return targets;
        }
        if let Some(task) = selected.filter(|task| self.rows.contains_key(&task.get())) {
            targets.push(task);
        }
        let active: Vec<_> = self
            .rows
            .values()
            .filter(|row| row.state == ClientState::Running && Some(row.task) != selected)
            .map(|row| row.task)
            .collect();
        let start =
            active.partition_point(|task| self.poll_after.is_some_and(|last| task.get() <= last));
        for task in active.iter().cycle().skip(start).take(active.len()) {
            if targets.len() >= budget {
                break;
            }
            targets.push(*task);
            self.poll_after = Some(task.get());
        }
        targets
    }

    /// Fixed presentation order, not a claim about actual scheduler order.
    /// No progress percentage, speed or ETA is fabricated from terminal bytes.
    pub fn rows(&self, filter: QueueFilter) -> Vec<&ClientSnapshot> {
        let mut rows: Vec<_> = self
            .rows
            .values()
            .filter(|row| filter == QueueFilter::All || group(row.state) == filter)
            .collect();
        rows.sort_by_key(|row| (priority(row.priority), row.task.get()));
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(value: u128) -> TaskId {
        TaskId::new(value).unwrap()
    }

    fn row(value: u128, state: ClientState, priority: Priority) -> ClientSnapshot {
        ClientSnapshot {
            task: id(value),
            state,
            priority,
            bytes: (state == ClientState::Completed).then_some(123),
            progress: None,
        }
    }

    #[test]
    fn progress_poll_is_bounded_selected_first_and_fair() {
        let mut model = QueueModel::default();
        model
            .reconcile(
                (1..=5)
                    .map(|key| row(key, ClientState::Running, Priority::Normal))
                    .collect(),
            )
            .unwrap();
        assert_eq!(
            model.poll_targets(Some(id(5)), 3),
            vec![id(5), id(1), id(2)]
        );
        assert_eq!(
            model.poll_targets(Some(id(5)), 3),
            vec![id(5), id(3), id(4)]
        );
        assert!(model.poll_targets(None, 0).is_empty());
        model.disconnected();
        assert!(model.poll_targets(None, 3).is_empty());
    }

    #[test]
    fn filter_and_order_are_deterministic() {
        let mut model = QueueModel::default();
        model
            .reconcile(vec![
                row(3, ClientState::Running, Priority::Low),
                row(2, ClientState::Queued, Priority::High),
                row(1, ClientState::Failed, Priority::Normal),
            ])
            .unwrap();
        assert_eq!(
            model
                .rows(QueueFilter::Active)
                .iter()
                .map(|r| r.task)
                .collect::<Vec<_>>(),
            vec![id(2), id(3)]
        );
        assert_eq!(model.rows(QueueFilter::Attention)[0].task, id(1));
        assert!(model.rows(QueueFilter::Finished).is_empty());
    }

    #[test]
    fn stale_refresh_never_enables_mutations() {
        let mut model = QueueModel::default();
        assert!(!model.is_fresh());
        model
            .reconcile(vec![row(1, ClientState::Queued, Priority::Normal)])
            .unwrap();
        assert!(model.select(Some(id(1))));
        assert!(model.actions(id(1)).cancel);
        assert!(model.actions(id(1)).reprioritize);
        assert_eq!(
            model.reconcile(vec![
                row(2, ClientState::Running, Priority::Normal),
                row(2, ClientState::Failed, Priority::Low),
            ]),
            Err(RefreshError::Duplicate)
        );
        assert_eq!(model.selected(), Some(id(1)));
        assert_eq!(model.rows(QueueFilter::All).len(), 1);
        assert_eq!(model.actions(id(1)), Actions::default());
        model.reconcile(vec![]).unwrap();
        assert_eq!(model.selected(), None);
        assert!(model.is_fresh());
    }

    #[test]
    fn actions_follow_real_service_capabilities() {
        let mut model = QueueModel::default();
        model
            .reconcile(vec![
                row(1, ClientState::AwaitingSource, Priority::Normal),
                row(2, ClientState::Running, Priority::Normal),
                row(3, ClientState::CompletedPreviously, Priority::Normal),
                row(4, ClientState::Cancelling, Priority::Normal),
            ])
            .unwrap();
        assert!(model.actions(id(1)).attach_source);
        assert!(!model.actions(id(2)).reprioritize);
        assert!(model.actions(id(3)).forget);
        assert_eq!(model.actions(id(4)), Actions::default());
        model.disconnected();
        assert_eq!(model.actions(id(3)), Actions::default());
    }
    #[test]
    fn progress_updates_require_fresh_matching_task() {
        use faylink_runtime::client::{ClientPhase, ClientProgress};
        let mut model = QueueModel::default();
        model
            .reconcile(vec![row(1, ClientState::Running, Priority::Normal)])
            .unwrap();
        let mut update = row(1, ClientState::Running, Priority::Normal);
        update.progress = Some(ClientProgress {
            attempt: 2,
            phase: ClientPhase::Transferring,
            mode: None,
            bytes: 42,
            total: None,
            durable_bytes: None,
        });
        assert!(!model.update_progress(id(2), update.clone()));
        assert!(model.update_progress(id(1), update.clone()));
        assert_eq!(
            model.rows(QueueFilter::Active)[0].progress.unwrap().bytes,
            42
        );
        model.disconnected();
        assert!(!model.update_progress(id(1), update));
    }
    #[test]
    fn pause_actions_require_negotiated_protocol() {
        let mut model = QueueModel::default();
        model
            .reconcile(vec![
                row(1, ClientState::Running, Priority::Normal),
                row(2, ClientState::Paused, Priority::Normal),
                row(3, ClientState::Pausing, Priority::Normal),
            ])
            .unwrap();
        assert!(!model.actions(id(1)).pause);
        assert!(!model.actions(id(2)).resume);
        model.set_protocol_version(2);
        assert!(model.actions(id(1)).pause);
        assert!(model.actions(id(2)).resume);
        assert!(model.actions(id(2)).cancel);
        assert_eq!(model.actions(id(3)), Actions::default());
        model.disconnected();
        assert!(!model.actions(id(2)).resume);
    }

    #[test]
    fn notifications_use_authoritative_transitions_without_reconnect_storm() {
        use crate::notifications::NoticeKind;
        let mut model = QueueModel::default();
        model
            .reconcile(vec![row(1, ClientState::Completed, Priority::Normal)])
            .unwrap();
        assert!(model.take_notices().0.is_empty());
        model
            .reconcile(vec![row(1, ClientState::Running, Priority::Normal)])
            .unwrap();
        model.update_progress(id(1), row(1, ClientState::Completed, Priority::Normal));
        assert_eq!(model.take_notices().0[0].kind, NoticeKind::Completed);
        model
            .reconcile(vec![row(1, ClientState::Completed, Priority::Normal)])
            .unwrap();
        assert!(model.take_notices().0.is_empty());
        model.disconnected();
        model
            .reconcile(vec![row(1, ClientState::Failed, Priority::Normal)])
            .unwrap();
        assert!(model.take_notices().0.is_empty());
    }

    #[test]
    fn notice_queue_is_bounded_and_reports_overflow() {
        let mut model = QueueModel::default();
        model.set_notice_policy(NoticePolicy::new(1, true, true, false).unwrap());
        model
            .reconcile(vec![
                row(1, ClientState::Running, Priority::Normal),
                row(2, ClientState::Running, Priority::Normal),
            ])
            .unwrap();
        model
            .reconcile(vec![
                row(1, ClientState::Completed, Priority::Normal),
                row(2, ClientState::Failed, Priority::Normal),
            ])
            .unwrap();
        let (notices, dropped) = model.take_notices();
        assert_eq!(dropped, 1);
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].task, id(2));
    }
}
