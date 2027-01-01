# ADR-025 — Observed transfer metrics (candidate)

A desktop-only bounded sample window estimates bytes/sec from observed
attempt-local progress deltas and monotonic time. Configurable policy controls
sample count, minimum interval and maximum gap. Previously downloaded bytes
are not counted as new work. A retry, counter rollback, mode/total change,
pause, disconnect or stale gap resets the window. A zero rate or unknown
total yields no ETA; no rate before two useful samples.

This is the observed payload/checkpoint delivery rate, not socket throughput.
ETA is for remaining payload only and excludes verification/publication.
Neither value is persisted or sent to the engine as a policy decision.
Per-task meters are limited by the bounded queue and cleared on stale state.
Deterministic tests use injected monotonic timestamps. Hosted CI pending.
