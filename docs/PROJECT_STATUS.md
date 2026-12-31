# Faylink — Project status

## 2026-12-31 — v0.1 foundations, second increment
- V1 and V2 specifications and Apache-2.0 LICENSE preserved. Faylink remains a provisional brand.
- Five crates: domain, contracts, config, segment, engine. Domain and segment have no third-party dependencies; config uses Serde and TOML (locked).
- Added resource IDs, priority, optional expected SHA-256, strict schema-versioned TOML loading, and single-source default policy.
- Added a bounded range planner with lease generations, nonoverlap, durable-prefix acknowledgment, safe release and redistribution of unleased tails.
- Added a pure ranged-transfer coordinator: probe metadata, allocate leases, drain workers before pause, revalidate source on resume, and require full acknowledged coverage before verification.
- Local Linux (Rust 1.101.0): build, rustfmt, Clippy (warnings denied), 30 Rust tests and 7 Python fixture tests passed. The reconstruction test is in-memory, not a real network transfer or durability test.
- First increment's hosted CI run 52974980320 concluded successfully. Hosted CI for this second increment is not yet verified.

## Next steps
1. Implement HTTP/HTTPS adapter: HEAD/Range probing, strong representation validator scoped to effective origin, validated Content-Range, bounded streaming, explicit sequential fallback and cancellation/timeouts. Integrate the existing HTTP fixture.
2. Implement storage adapter: positional writes, ownership and persisted session epochs, sync/checkpoint ordering, recovery and safe finalization. Add crash and fault-injection tests.
3. Compose the adapters with the coordinator and deliver a minimal CLI. Add retry/backoff, explicit cancel/failure transitions, global and per-origin scheduling across tasks. Establish MSRV and dependency audit.
4. Only mark v0.2 completed when actual downloads, safe fallback and crash recovery are validated.

## Known limits
No real HTTP client, worker runtime, persistent checkpoints, filesystem safety validation, global scheduler, network controller, production CLI/API or UI. The coordinator supports only known-size ranged representations with adapter-validated strong identity; other modes need the sequential adapter. Lease IDs are scoped to one task session, not process restarts; the application must prevent duplicate active sessions per task. The planner bounds the total number of slots (including completed slots) and only redistributes stopped/unleased tails. Durable acknowledgments are caller preconditions, not evidence of actual disk persistence. The fixture simulates a changed source via a separate endpoint. Performance and security are not yet validated.
