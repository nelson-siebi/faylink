# ADR-021 — Desktop queue model (V0.5 seed)

A new presentation-only Rust crate consumes typed SDK snapshots, preserving
the modular engine boundary. It atomically reconciles the full bounded queue,
filters/sorts independently of real scheduling, preserves valid selection, and
disables mutation actions whenever state is stale. State capabilities reflect
only currently implemented server operations. No UI toolkit or dependency on
external accounts. No invented live progress, pause/resume, speed or ETA.

The next increment must expose real live progress from the runtime, implement
durable pause/resume semantics and reconcile IPC timeouts, then create an
accessible, low-resource desktop frontend. This separate V0.5 branch is not
eligible for main until the V0.4 base is fully validated. Hosted CI pending.
