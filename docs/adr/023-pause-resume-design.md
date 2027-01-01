# ADR-023 — Durable pause/resume design (planned, not implemented)

Pause is distinct from cancellation. Never implement it by labelling an
existing Cancelled record as Paused in the UI. A pause must release workers
and preserve validated ranged checkpoints; a sequential transfer may need to
restart, and the UI must explicitly disclose that. Resume requires the same
authorized binding; no URL/path or raw credentials enter the persisted queue.

Proposed durable states: Pausing and Paused. Queued -> Paused is a metadata-only
transaction. Running -> Pausing commits intent before signalling the worker.
On worker join, Pausing -> Paused only when no output publication ambiguity
exists; a verified completed transfer wins the race, and a conflicting output
moves to NeedsReview. On restart, interrupted Pausing requires conservative
reconciliation, not automatic transfer. Resume -> Pending only after binding
validation and explicit request. Reprioritization of a paused task may be
allowed independently of resume; explicit cancellation of paused tasks remains
terminal. Retain the job's authorized binding in memory when possible; after
restart re-resolve through the trusted resolver. Do not retain unbounded buffers.

Storage schema v2 needs a transactional migration of the existing CHECK
constraint and version metadata, bounded row validation, preservation of
positions and task fingerprints, and rejection of unknown newer schema.
The old engine must refuse a newer journal. Test v1 migration, rollback on
invalid rows, interrupted pause, completion/pause race, cancellation from
paused state, restart/rebind mismatch, sequential restart, and byte-exact ranged
resume under slow fixture. Only after these tests add pause/resume API and
desktop action; old clients must not receive new state schemas without
capability/version negotiation.
