# Faylink — Project status

## 2026-12-31 — v0.1 foundations, first increment
- Preserved V1 and V2 specifications and existing Apache-2.0 LICENSE. Faylink remains a provisional brand.
- Added Cargo workspace (domain, contracts, config), lockfile, state machine, half-open ranges, typed errors, cancellation and object-safe adapter ports.
- Added a loopback-only deterministic HTTP fixture and seven fixture self-tests. No HTTP client or download engine yet.
- Added CI workflow for Linux, Windows and macOS; remote execution is not yet verified.
- Local Linux validation with Rust 1.101.0: build, rustfmt check, Clippy with warnings denied, 12 Rust unit tests and 7 Python fixture tests passed. These are foundation tests, not downloader performance tests.

## Next steps
1. Verify CI on actual hosted runners and establish MSRV; pin CI dependencies before release.
2. Add versioned config loading, domain source/destination/priority metadata, and refine checkpoint ownership and cancellation interfaces.
3. Add segment planner, deterministic engine orchestration tests and adapter integration with the fixture.
4. v0.2: HTTP client with range validation, bounded streaming, file storage, durable checkpoints, crash recovery. Do not claim completion until integration and fault injection pass.

## Known limits
No persistence, worker orchestration, network control, desktop/mobile UI, production API, or benchmarks. Current cancellation is a cooperative flag, not a wake-up mechanism. SourceRef is opaque, not a URL validator or secret vault. The fixture simulates a changed source via a separate endpoint. Security and OS durability are not validated.
