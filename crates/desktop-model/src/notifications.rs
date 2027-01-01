//! Bounded, authoritative state-change notices. Delivery is a frontend concern.
use faylink_domain::TaskId;
use faylink_runtime::client::ClientState;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    Completed,
    Failed,
    NeedsReview,
    Paused,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notice {
    pub task: TaskId,
    pub kind: NoticeKind,
}

#[derive(Clone, Copy, Debug)]
pub struct NoticePolicy {
    capacity: usize,
    pub completed: bool,
    pub problems: bool,
    pub stopped: bool,
}

impl NoticePolicy {
    pub fn new(capacity: usize, completed: bool, problems: bool, stopped: bool) -> Option<Self> {
        if !(1..=256).contains(&capacity) {
            return None;
        }
        Some(Self {
            capacity,
            completed,
            problems,
            stopped,
        })
    }
}

impl Default for NoticePolicy {
    fn default() -> Self {
        Self::new(64, true, true, false).unwrap()
    }
}

pub(crate) struct NoticeQueue {
    policy: NoticePolicy,
    queue: VecDeque<Notice>,
    dropped: u64,
}

impl Default for NoticeQueue {
    fn default() -> Self {
        Self::new(NoticePolicy::default())
    }
}

impl NoticeQueue {
    pub(crate) fn new(policy: NoticePolicy) -> Self {
        Self {
            policy,
            queue: VecDeque::with_capacity(policy.capacity),
            dropped: 0,
        }
    }

    pub(crate) fn transition(&mut self, task: TaskId, old: ClientState, new: ClientState) {
        if old == new {
            return;
        }
        let kind = match new {
            ClientState::Completed if self.policy.completed => NoticeKind::Completed,
            ClientState::Failed if self.policy.problems => NoticeKind::Failed,
            ClientState::NeedsReview if self.policy.problems => NoticeKind::NeedsReview,
            ClientState::Paused if self.policy.stopped => NoticeKind::Paused,
            ClientState::Cancelled if self.policy.stopped => NoticeKind::Cancelled,
            _ => return,
        };
        // Keep the latest undelivered event per task, rather than producing
        // multiple notifications when a task changes rapidly.
        self.queue.retain(|notice| notice.task != task);
        if self.queue.len() >= self.policy.capacity {
            self.queue.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.queue.push_back(Notice { task, kind });
    }

    pub(crate) fn drain(&mut self) -> (Vec<Notice>, u64) {
        (
            self.queue.drain(..).collect(),
            std::mem::take(&mut self.dropped),
        )
    }
}
