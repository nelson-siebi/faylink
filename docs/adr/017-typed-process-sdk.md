# ADR-017 — Typed Rust process SDK

Candidate: `faylink_runtime::client::ProcessClient` supervises a trusted executable using the private inherited-pipe transport. It generates an OS-random capability, validates correlated, bounded response frames, exposes typed task states and remote error codes, and kills/reaps the child on unsuccessful session teardown. Explicit shutdown closes stdin and waits for orderly service shutdown. No credentials in arguments or environment.

Blocking SDK: use a dedicated worker thread. Per-operation deadlines and asynchronous process supervision are not yet provided. The manifest is trusted and local; no arbitrary URLs or paths can be submitted by the wire client. The SDK is not a standalone installed daemon or the Windows named pipe transport. Process integration tests cover transfer and persistent completed-task recovery. Hosted CI must validate the exact commit before promotion.
