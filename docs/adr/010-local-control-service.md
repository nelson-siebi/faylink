# ADR-010 — Bounded in-process control service

Status: candidate; hosted CI required.

A separate runtime service actor accepts typed commands over a bounded Tokio
channel. It owns a bounded task registry (1–1024 entries including terminal
snapshots) and dispatches one active task initially. Queued tasks may be added,
reprioritized and cancelled while an active transfer executes. FIFO ties are
preserved. Duplicate task IDs and duplicate active/queued lexical destination
paths are rejected. Terminal snapshots can be explicitly forgotten; shutdown
cancels work and joins the active worker.

The public handle provides submit/status/reprioritize/cancel/forget/shutdown.
It is in-process only and assumes trusted authorized paths and sources. The
registry is authoritative within this actor but not persisted across restarts;
the existing manifest-bound queue is separate. Progress remains a best-effort
stream. This does not yet expose an IPC transport, multi-task service scheduling,
dynamic durable manifest edits or remote access. The existing batch scheduler
remains the parallel high-throughput entry point. A service's one active task
may still use the full bounded range-worker budget.
