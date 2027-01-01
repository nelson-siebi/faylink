//! Bounded, best-effort local observation; never a durable task journal.
use crate::TransferMode;
use faylink_domain::TaskId;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::broadcast;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressPhase {
    Probing,
    Transferring,
    Verifying,
    RetryWaiting,
    OriginWaiting,
    Completed,
    Failed,
    Cancelled,
}

/// Bytes are attempt-local. Only ranged checkpoints survive a restart.
/// Unknown lengths and unknown durable counts are represented by None.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgressEvent {
    pub task: TaskId,
    pub attempt: u32,
    pub phase: ProgressPhase,
    pub mode: Option<TransferMode>,
    pub bytes: u64,
    pub total: Option<u64>,
    pub durable_bytes: Option<u64>,
}

#[derive(Clone)]
pub struct ProgressBus {
    sender: broadcast::Sender<ProgressEvent>,
}

impl ProgressBus {
    pub fn new(capacity: usize) -> Option<Self> {
        if !(1..=4096).contains(&capacity) {
            return None;
        }
        let (sender, _) = broadcast::channel(capacity);
        Some(Self { sender })
    }

    /// Subscribe before dispatch. Slow receivers receive an explicit Lagged
    /// error; this stream is not a source of authoritative terminal state.
    pub fn subscribe(&self) -> broadcast::Receiver<ProgressEvent> {
        self.sender.subscribe()
    }
}

/// Latest coalesced observation for one task, bounded by the service registry.
#[derive(Clone, Default)]
pub(crate) struct ProgressSlot(Arc<Mutex<Option<ProgressEvent>>>);

impl ProgressSlot {
    pub(crate) fn latest(&self) -> Option<ProgressEvent> {
        self.0.lock().ok().and_then(|event| *event)
    }

    fn set(&self, event: ProgressEvent) {
        if let Ok(mut latest) = self.0.lock() {
            *latest = Some(event);
        }
    }
}

struct State {
    event: ProgressEvent,
    emitted: Instant,
}

struct Observer {
    bus: Option<ProgressBus>,
    slot: Option<ProgressSlot>,
    state: Mutex<State>,
}

#[derive(Clone)]
pub(crate) struct Reporter(Option<Arc<Observer>>);

impl Reporter {
    pub(crate) fn new(
        bus: Option<&ProgressBus>,
        task: TaskId,
        slot: Option<&ProgressSlot>,
    ) -> Self {
        if bus.is_none() && slot.is_none() {
            return Self(None);
        }
        Self(Some(Arc::new(Observer {
            bus: bus.cloned(),
            slot: slot.cloned(),
            state: Mutex::new(State {
                event: ProgressEvent {
                    task,
                    attempt: 1,
                    phase: ProgressPhase::Probing,
                    mode: None,
                    bytes: 0,
                    total: None,
                    durable_bytes: None,
                },
                emitted: Instant::now(),
            }),
        })))
    }

    fn update(&self, force: bool, update: impl FnOnce(&mut ProgressEvent)) {
        let Some(inner) = &self.0 else {
            return;
        };
        let Ok(mut state) = inner.state.lock() else {
            return;
        };
        update(&mut state.event);
        if force || state.emitted.elapsed() >= Duration::from_millis(100) {
            if let Some(slot) = &inner.slot {
                slot.set(state.event);
            }
            if let Some(bus) = &inner.bus {
                let _ = bus.sender.send(state.event);
            }
            state.emitted = Instant::now();
        }
    }

    pub(crate) fn attempt(&self, number: u32) {
        self.update(true, |event| {
            event.attempt = number;
            event.phase = ProgressPhase::Probing;
            event.mode = None;
            event.bytes = 0;
            event.total = None;
            event.durable_bytes = None;
        });
    }

    pub(crate) fn transferring(&self, mode: TransferMode, total: Option<u64>, resumed: u64) {
        self.update(true, |event| {
            event.phase = ProgressPhase::Transferring;
            event.mode = Some(mode);
            event.total = total;
            event.bytes = resumed;
            event.durable_bytes = (mode == TransferMode::Ranged).then_some(resumed);
        });
    }

    pub(crate) fn advance(&self, bytes: u64) {
        self.update(false, |event| {
            event.bytes = event.bytes.saturating_add(bytes);
            if let Some(durable) = &mut event.durable_bytes {
                *durable = event.bytes;
            }
        });
    }

    pub(crate) fn phase(&self, phase: ProgressPhase) {
        self.update(true, |event| event.phase = phase);
    }

    pub(crate) fn completed(&self, bytes: u64) {
        self.update(true, |event| {
            event.phase = ProgressPhase::Completed;
            event.bytes = bytes;
            event.total = Some(bytes);
            event.durable_bytes = Some(bytes);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_bus_reports_lag_without_blocking_sender() {
        assert!(ProgressBus::new(0).is_none());
        assert!(ProgressBus::new(4097).is_none());
        let bus = ProgressBus::new(1).unwrap();
        let mut receiver = bus.subscribe();
        let reporter = Reporter::new(Some(&bus), TaskId::new(1).unwrap(), None);
        reporter.attempt(1);
        reporter.phase(ProgressPhase::Failed);
        assert!(matches!(
            receiver.try_recv(),
            Err(broadcast::error::TryRecvError::Lagged(1))
        ));
        assert_eq!(receiver.try_recv().unwrap().phase, ProgressPhase::Failed);
    }
}
