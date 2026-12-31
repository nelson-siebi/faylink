//! Deterministic lease planner for a known-size representation.
//! Callers must serialize operations and stop a worker before releasing its lease.
use faylink_domain::SegmentRange;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    InvalidPolicy,
    StaleLease,
    InvalidProgress,
    GenerationExhausted,
}

/// Unique within a planner lifetime; persist a separate session epoch across restarts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lease {
    generation: u64,
    range: SegmentRange,
}

impl Lease {
    pub fn generation(self) -> u64 {
        self.generation
    }

    pub fn range(self) -> SegmentRange {
        self.range
    }
}

#[derive(Debug)]
struct Slot {
    range: SegmentRange,
    durable_end: u64,
    lease: Option<Lease>,
}

/// Bounded by max_slots, regardless of file size or retry count.
/// Progress is acknowledged only after external data sync and checkpoint commit.
pub struct SegmentPlanner {
    slots: Vec<Slot>,
    total: u64,
    max_slots: usize,
    min_segment: u64,
    generation: u64,
}

impl SegmentPlanner {
    pub fn new(total: u64, max_slots: u32, min_segment: u64) -> Result<Self, PlanError> {
        if !(1..=256).contains(&max_slots) || min_segment == 0 {
            return Err(PlanError::InvalidPolicy);
        }
        let slots = if total == 0 {
            Vec::new()
        } else {
            vec![Slot {
                range: SegmentRange::new(0, total).expect("nonzero total"),
                durable_end: 0,
                lease: None,
            }]
        };
        Ok(Self {
            slots,
            total,
            max_slots: max_slots as usize,
            min_segment,
            generation: 0,
        })
    }

    pub fn total(&self) -> u64 {
        self.total
    }

    pub fn active_count(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.lease.is_some())
            .count()
    }

    pub fn durable_bytes(&self) -> u64 {
        self.slots
            .iter()
            .map(|slot| slot.durable_end - slot.range.start())
            .sum()
    }

    pub fn is_complete(&self) -> bool {
        self.durable_bytes() == self.total && self.active_count() == 0
    }

    pub fn durable_ranges(&self) -> Vec<SegmentRange> {
        self.slots
            .iter()
            .filter_map(|slot| SegmentRange::new(slot.range.start(), slot.durable_end).ok())
            .collect()
    }

    /// Split only unleased tails. Never reassign bytes while an old worker owns them.
    /// Lowering target does not revoke active leases; it prevents new allocation.
    pub fn acquire(&mut self, target_workers: u32) -> Result<Option<Lease>, PlanError> {
        let target = (target_workers as usize).min(self.max_slots);
        if self.active_count() >= target {
            return Ok(None);
        }
        let desired_pending = target - self.active_count();
        while self.slots.len() < self.max_slots {
            let pending = self
                .slots
                .iter()
                .filter(|s| s.lease.is_none() && s.durable_end < s.range.end())
                .count();
            if pending >= desired_pending {
                break;
            }
            let candidate = self
                .slots
                .iter()
                .enumerate()
                .filter(|(_, s)| {
                    s.lease.is_none() && (s.range.end() - s.durable_end) / 2 >= self.min_segment
                })
                .max_by_key(|(_, s)| s.range.end() - s.durable_end)
                .map(|(i, _)| i);
            let Some(i) = candidate else { break };
            let s = &mut self.slots[i];
            let midpoint = s.durable_end + (s.range.end() - s.durable_end) / 2;
            let (left, right) = s.range.split_at(midpoint).expect("interior split");
            s.range = left;
            self.slots.insert(
                i + 1,
                Slot {
                    range: right,
                    durable_end: right.start(),
                    lease: None,
                },
            );
        }
        let Some(slot) = self
            .slots
            .iter_mut()
            .filter(|s| s.lease.is_none() && s.durable_end < s.range.end())
            .max_by_key(|s| s.range.end() - s.durable_end)
        else {
            return Ok(None);
        };
        let generation = self
            .generation
            .checked_add(1)
            .ok_or(PlanError::GenerationExhausted)?;
        let lease = Lease {
            generation,
            range: SegmentRange::new(slot.durable_end, slot.range.end()).expect("pending range"),
        };
        slot.lease = Some(lease);
        self.generation = generation;
        Ok(Some(lease))
    }

    /// Must be called only after durable storage and checkpoint acknowledgment.
    /// Duplicate progress acknowledgments are idempotent.
    pub fn acknowledge_durable(&mut self, lease: Lease, through: u64) -> Result<(), PlanError> {
        let slot = self
            .slots
            .iter_mut()
            .find(|s| s.lease == Some(lease))
            .ok_or(PlanError::StaleLease)?;
        if through < slot.durable_end || through > lease.range.end() {
            return Err(PlanError::InvalidProgress);
        }
        slot.durable_end = through;
        Ok(())
    }

    /// Only after the old worker has stopped writing. Unacknowledged bytes are retried.
    pub fn release(&mut self, lease: Lease) -> Result<(), PlanError> {
        let slot = self
            .slots
            .iter_mut()
            .find(|s| s.lease == Some(lease))
            .ok_or(PlanError::StaleLease)?;
        slot.lease = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedules_exact_nonoverlapping_coverage() {
        for total in 0..128 {
            for workers in 1..9 {
                let mut p = SegmentPlanner::new(total, 8, 3).unwrap();
                let mut leases = Vec::new();
                while let Some(lease) = p.acquire(workers).unwrap() {
                    assert!(leases
                        .iter()
                        .all(|old: &Lease| !old.range().overlaps(lease.range())));
                    leases.push(lease);
                }
                assert!(leases.len() <= workers as usize);
                for l in leases {
                    p.acknowledge_durable(l, l.range().end()).unwrap();
                    p.release(l).unwrap();
                }
                assert!(p.is_complete());
                assert_eq!(p.durable_bytes(), total);
                let mut cursor = 0;
                for r in p.durable_ranges() {
                    assert_eq!(r.start(), cursor);
                    cursor = r.end();
                }
                assert_eq!(cursor, total);
            }
        }
    }

    #[test]
    fn release_retries_only_unacknowledged_tail() {
        let mut p = SegmentPlanner::new(100, 4, 10).unwrap();
        let a = p.acquire(1).unwrap().unwrap();
        p.acknowledge_durable(a, 31).unwrap();
        p.release(a).unwrap();
        let b = p.acquire(1).unwrap().unwrap();
        assert_eq!(b.range().start(), 31);
        assert_ne!(a.generation(), b.generation());
        assert_eq!(p.acknowledge_durable(a, 40), Err(PlanError::StaleLease));
        assert_eq!(p.release(a), Err(PlanError::StaleLease));
    }

    #[test]
    fn live_range_is_not_split_until_released() {
        let mut p = SegmentPlanner::new(100, 4, 10).unwrap();
        let a = p.acquire(1).unwrap().unwrap();
        assert!(p.acquire(4).unwrap().is_none());
        p.acknowledge_durable(a, 20).unwrap();
        p.release(a).unwrap();
        let mut leases = Vec::new();
        while let Some(l) = p.acquire(4).unwrap() {
            assert!(l.range().start() >= 20);
            leases.push(l);
        }
        assert_eq!(leases.len(), 4);
        assert_eq!(p.durable_bytes(), 20);
    }

    #[test]
    fn rejects_bad_progress_and_waits_for_worker_exit() {
        let mut p = SegmentPlanner::new(10, 1, 1).unwrap();
        let l = p.acquire(1).unwrap().unwrap();
        p.acknowledge_durable(l, 4).unwrap();
        assert_eq!(p.acknowledge_durable(l, 3), Err(PlanError::InvalidProgress));
        assert_eq!(
            p.acknowledge_durable(l, 11),
            Err(PlanError::InvalidProgress)
        );
        p.acknowledge_durable(l, 10).unwrap();
        assert!(!p.is_complete());
        p.release(l).unwrap();
        assert!(p.is_complete());
    }

    #[test]
    fn handles_maximum_size_and_zero_budget() {
        let mut p = SegmentPlanner::new(u64::MAX, 8, 1).unwrap();
        assert!(p.acquire(0).unwrap().is_none());
        let mut leases = Vec::new();
        while let Some(l) = p.acquire(8).unwrap() {
            leases.push(l);
        }
        for l in leases {
            p.acknowledge_durable(l, l.range().end()).unwrap();
            p.release(l).unwrap();
        }
        assert_eq!(p.durable_bytes(), u64::MAX);
        assert!(p.is_complete());
        assert!(SegmentPlanner::new(1, 0, 1).is_err());
    }

    #[test]
    fn reducing_budget_does_not_revoke_existing_lease() {
        let mut p = SegmentPlanner::new(100, 4, 1).unwrap();
        let a = p.acquire(4).unwrap().unwrap();
        let b = p.acquire(4).unwrap().unwrap();
        assert!(p.acquire(1).unwrap().is_none());
        p.release(a).unwrap();
        assert!(p.acquire(1).unwrap().is_none());
        p.release(b).unwrap();
        assert!(p.acquire(1).unwrap().is_some());
    }
}
