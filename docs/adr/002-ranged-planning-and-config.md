# ADR-002 — Ranged lease planning and versioned policy

Status: accepted for v0.1 second increment.

## Decision
- Separate deterministic segment planner from the pure engine coordinator. Each planner partitions a known-size representation into non-overlapping half-open intervals. Each slot tracks its durable prefix and at most one live lease.
- Allocate only unleased tails, with bounded slots and monotone lease generations. An old worker must be joined before a lease is released; future storage must reject stale writes independently. Do not cut a live worker's range. The cap includes completed slots; more sophisticated compaction and live handoff are deferred.
- On pause, stop issuance then drain all workers. On resume, re-probe and reject altered length or strong representation identity. The adapter must scope identity to the effective origin and validate HTTP details. Do not start verification until coverage is exact and leases are released.
- Use task/source/destination identifiers rather than storing credentials or filesystem paths in domain metadata. Actual source resolution, authorization and destination validation belong to the application/adapters.
- Use Serde/TOML for config rather than a bespoke parser; restrict schema v1, reject unknown/duplicate/missing keys, limit input to 64 KiB, and validate typed policy. Centralize defaults in crates/config/defaults.toml. Lock dependencies in Cargo.lock.

## Consequences
No I/O or actual persistence in the coordinator. Its progress acknowledgment assumes bytes were synchronized and the checkpoint committed externally. Task-scoped lease generations are not durable epochs. Only one active session per task is allowed by the future application. No unvalidated source mixing; no sequential fallback yet. Exact dependency MSRV and security audit are pending. Core planning remains standard-library-only.
