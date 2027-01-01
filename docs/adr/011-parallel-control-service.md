# ADR-011 — Parallel dynamic dispatch

Status: candidate; hosted CI required.

Batch and dynamic services share the same bounded reservation policy. The
dynamic service accepts an explicit maximum task count and tracks each worker
by join ID, including panics and cancellation. Stable priorities apply among
eligible queued tasks; saturated origins do not block other origins. The
original start() API remains single-task; start_parallel() is opt-in. Runtime
clones share payload pacing and origin cooldown. Reservations are per service
instance; do not claim cross-process or system-wide limits.

An instrumented real HTTP test measures global and per-origin active adapter
operations across six tasks and two origins. Dynamic durable recovery is the
next increment.
