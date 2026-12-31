# ADR-008 — Bounded local progress observation

Status: implemented candidate; hosted CI required.

A runtime optionally accepts a cloneable ProgressBus, backed by a bounded Tokio
broadcast ring (1–4096 events). The scheduler inherits the bus through runtime
clones. Consumers subscribe before dispatch; lag is explicit and the stream is
not an authoritative task journal or replayable event log. No observer can
block transfer I/O. Progress payloads contain task ID, attempt, phase, mode,
bytes, optional total and optional durable bytes; never URL, paths or credentials.

The ranged path reports ranges only after data and checkpoint commits; the
sequential path reports temporary-file writes, with no resumable-byte claim.
Completed is emitted only after publication succeeds. Updates are coalesced
at 100 ms, with forced phase and attempt transitions. Retry resets attempt
counters and can recover a durable range prefix. Terminal runtime completion
does not assert that a separate queue journal transaction has succeeded.
No scheduler pending/skip events yet; returned outcomes remain authoritative.

Alternatives rejected for now: unbounded event channels, synchronous callbacks
in the network path, and pretending a temporary sequential write is durable.
UI, service API, rate/ETA estimation and durable event replay are future work.
