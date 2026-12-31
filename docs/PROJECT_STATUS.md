# Faylink — Project status

## 2026-12-31 — v0.2 HTTP transport increment
- Six modular crates: domain, contracts, config, segment, engine, protocol-http.
- Added Reqwest/Rustls HTTP adapter implementing the existing async ports, strict range probing, scoped strong ETag identity, exact length checks, sequential path for sources without usable ranges, and configurable idle/connect timeouts.
- Added real loopback HTTP integration tests with concurrent range requests and exact-byte reconstruction, valid sequential known/unknown/empty files, incorrect or ignored ranges, changed/weak validators, truncated data, redirect rejection, wrong-resource token rejection, cancellation and idle timeout.
- Local Linux Rust 1.101.0: 39 Rust tests (including 7 real HTTP integration tests) and 7 Python fixture self-tests. Build, formatting and Clippy checked. This is transport validation, not a full downloader.
- First v0.1 CI passed Windows/Linux/macOS; second v0.1 run 52976068313 was queued at last check; latest v0.2 hosted CI pending.
- V1/V2 specification and Apache-2.0 LICENSE preserved. Faylink remains provisional.

## Next steps
1. Implement storage adapter: positional writes, ownership and persisted session epochs, sync/checkpoint ordering, recovery and safe finalization. Add crash and fault-injection tests.
2. Compose transport, planner, coordinator and storage with a minimal CLI; implement sequential fallback at coordinator level and bounded concurrency across tasks.
3. Add retry/backoff with Retry-After, explicit cancellation/failure transitions, redirect and source-refresh policy, HTTPS/HTTP2 integration testing, dependency audit/MSRV.
4. Only mark v0.2 completed when actual disk downloads, fallback, integrity and durable recovery are validated.

## Known limits
No disk-writing download engine, persistent checkpoints, worker runtime, global scheduler, network controller, production CLI/API or UI. HTTP adapter supports only explicitly authorized local use; do not expose it as a remote gateway without SSRF protections. TLS configured but not integration-tested. Redirects, proxies and credential forwarding disabled/unsupported. Cancellation remains cooperative. Lease IDs are scoped to one task session, not process restarts; application must prevent duplicate active sessions. The planner only redistributes stopped/unleased tails. Durable progress acknowledgments still require external persistence. No benchmarks or security audit.
