# ADR-027 — Local desktop presentation bridge (candidate)

A small Rust binary in the presentation crate owns AsyncProcessClient and
QueueModel. It accepts bounded JSON line commands through parent-owned stdin
and returns bounded redacted views on stdout. It launches the existing engine
with a trusted manifest and persistent queue path. No socket or public listener,
no arbitrary URLs/paths or tokens on the UI wire. The engine is still the
authoritative scheduler and resolver. Selected-row progress is polled; the
full list is refreshed before displaying actions. Mutations reconcile after
responses; a failure leaves the model stale and disables actions.

This is a local host-facing integration boundary for an optional lightweight
desktop shell, not the public engine IPC protocol or a new download engine.
It uses existing workspace dependencies only. Actual frontend and process
integration tests follow; no production readiness claim.
