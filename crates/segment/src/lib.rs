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

/// Bounded by max_slots (including restored fragments), regardless of file size.
/// Progress is acknowledged only after external data sync and checkpoint commit.
pub struct SegmentPlanner {
    slots: Vec<Slot>,
    total: u64,
    max_slots: usize,
    max_workers: usize,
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
            max_workers: max_slots as usize,
            min_segment,
            generation: 0,
        })
    }

    /// Restore a canonical, sorted durable range set without re-leasing committed bytes.
    /// Existing fragmentation may exceed the current worker count, but not the
    /// checkpoint bound. Only the configured number of workers can be active.
    pub fn restore(
        total: u64,
        max_workers: u32,
        min_segment: u64,
        durable: &[SegmentRange],
    ) -> Result<Self, PlanError> {
        let mut plan = Self::new(total, max_workers, min_segment)?;
        if durable.len() > 1024
            || durable.iter().any(|r| r.end() > total)
            || durable.windows(2).any(|p| p[0].end() > p[1].start())
        {
            return Err(PlanError::InvalidProgress);
        }
        if durable.is_empty() {
            return Ok(plan);
        }
        let mut slots = Vec::new();
        if durable[0].start() > 0 {
            slots.push(Slot {
                range: SegmentRange::new(0, durable[0].start()).expect("nonempty prefix"),
                durable_end: 0,
                lease: None,
            });
        }
        for (i, range) in durable.iter().enumerate() {
            let end = durable.get(i + 1).map_or(total, |next| next.start());
            slots.push(Slot {
                range: SegmentRange::new(range.start(), end).expect("validated extent"),
                durable_end: range.end(),
                lease: None,
            });
        }
        plan.max_slots = plan.max_slots.max(slots.len());
        plan.slots = slots;
        Ok(plan)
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
        self.acquire_bounded(target_workers, u64::MAX)
    }

    /// Issue only a bounded prefix of an unleased tail, enabling policy updates
    /// at safe wave boundaries without revoking a live worker.
    pub fn acquire_bounded(
        &mut self,
        target_workers: u32,
        max_bytes: u64,
    ) -> Result<Option<Lease>, PlanError> {
        if max_bytes == 0 {
            return Err(PlanError::InvalidPolicy);
        }
        let target = (target_workers as usize).min(self.max_workers);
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
            range: SegmentRange::new(
                slot.durable_end,
                slot.durable_end
                    .saturating_add(max_bytes)
                    .min(slot.range.end()),
            )
            .expect("pending range"),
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
    fn bounded_windows_allow_safe_budget_changes() {
        let mut p = SegmentPlanner::new(100, 4, 1).unwrap();
        let mut rounds = 0;
        while !p.is_complete() {
            let target = if rounds == 0 { 1 } else { 4 };
            let mut leases = Vec::new();
            while let Some(lease) = p.acquire_bounded(target, 7).unwrap() {
                assert!(lease.range().byte_len() <= 7);
                leases.push(lease);
            }
            assert!(!leases.is_empty());
            for lease in leases {
                p.acknowledge_durable(lease, lease.range().end()).unwrap();
                p.release(lease).unwrap();
            }
            rounds += 1;
            assert!(rounds <= 100);
        }
        assert_eq!(p.durable_bytes(), 100);
    }

    #[test]
    fn restored_fragmented_plan_respects_new_worker_budget() {
        let durable = [
            SegmentRange::new(10, 20).unwrap(),
            SegmentRange::new(30, 40).unwrap(),
            SegmentRange::new(50, 60).unwrap(),
        ];
        let mut plan = SegmentPlanner::restore(70, 1, 1, &durable).unwrap();
        assert_eq!(plan.durable_bytes(), 30);
        while let Some(lease) = plan.acquire(8).unwrap() {
            assert!(durable.iter().all(|r| !r.overlaps(lease.range())));
            assert!(plan.acquire(8).unwrap().is_none());
            plan.acknowledge_durable(lease, lease.range().end())
                .unwrap();
            plan.release(lease).unwrap();
        }
        assert!(plan.is_complete());
        assert_eq!(plan.durable_bytes(), 70);
    }

    #[test]
    fn restore_rejects_unsorted_overlapping_or_out_of_bounds_ranges() {
        let a = SegmentRange::new(5, 10).unwrap();
        let b = SegmentRange::new(0, 7).unwrap();
        assert!(SegmentPlanner::restore(20, 1, 1, &[a, b]).is_err());
        assert!(SegmentPlanner::restore(20, 1, 1, &[b, a]).is_err());
        assert!(SegmentPlanner::restore(8, 1, 1, &[a]).is_err());
    }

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
