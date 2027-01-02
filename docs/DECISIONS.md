# Architecture decisions

## Accepted project direction
- Rust/Tokio as primary stack; modular monolith initially.
- Core orchestration depends on contracts, not SQLite, FFmpeg, REST or GUI.
- Separate network control, segmentation, storage, scheduling, protocol adapters, media, security and events.
- Local-first, independent of Nelsius services. Optional Chrono integration through adapters or native bindings.
- Adaptive network policies, not fixed connection counts; token bucket alone cannot guarantee elimination of bufferbloat.
- Durable checkpoints, validated HTTP ranges and source identity; bounded streaming and safe file paths.
- No DRM circumvention; least-privilege credential handling.
- Faylink is provisional; trademark clearance pending. Existing repository LICENSE is Apache-2.0 and is preserved.

## Proposed implementation choices (validate before locking)
Reqwest/Hyper, Rustls, SQLite adapter, Tauri 2/Svelte, TypeScript WebExtensions, UniFFI, FFmpeg subprocess, tracing, Toxiproxy, GitHub Actions. HTTP/3 and WASM plugin isolation require experiments.

## Open decisions
MSRV, exact crate versions, API schema, IPC transport, checkpoint durability policy, numerical performance budgets, dependency licensing and distribution. Record rationale, alternatives and evidence for each decision before implementation.

## 2026-12-31 implementation notes
See [ADR-001](adr/001-modular-foundations.md). Start with standard-library-only foundation crates and object-safe boxed futures; choose concrete runtime and adapters only when building the actual engine. Do not treat port signatures as stable SDK contracts.

## Second increment
See [ADR-002](adr/002-ranged-planning-and-config.md): deterministic bounded leases, task-scoped coordination and strict versioned TOML via Serde. Standard-library-only domain/planner; config dependencies locked. Adapter durability and global scheduling remain open.

## v0.2 transport
See [ADR-003](adr/003-http-adapter.md): isolated Reqwest/Rustls adapter, strict range and representation checks, explicit sequential stream, scoped ETag tokens, no automatic redirect/retry. Storage and full engine composition still pending.

## v0.2 durable storage
See [ADR-004](adr/004-storage.md): bundled SQLite and per-task OS file locking, persisted session epochs, data-before-metadata sync ordering and no-clobber independent publication. Storage is synchronous internally and must be dispatched off the async runtime. Full finalization and unknown-length sequential persistence remain open.

## v0.2 local runtime
See [ADR-005](adr/005-local-runtime.md): single-task composition with bounded per-origin worker waves, checkpoint-first durable progress, validated recovery and fresh sequential fallback. Keep scheduler and adaptive controller as separate future increments.

## Network policy and scheduler
See [ADR-006](adr/006-retry-scheduler-adaptive.md): bounded retries, conservative batch reservations, adaptive bounded lease waves and checkpoint batching. Decisions are deterministic, configurable and independent of AI.

## Shared bandwidth and persistent queue
See [ADR-007](adr/007-persistent-queue-and-bandwidth.md): bounded application pacing and durable batch status without raw URL persistence.

## Progress observation
See [ADR-008](adr/008-progress-events.md): optional bounded, nonblocking local events with explicit lag and durable/temporary byte distinction.

## Origin cooldown and publication
See [ADR-009](adr/009-origin-cooldown-and-finalization.md): explicit shared server delays, bounded origin registry, cancellable verification/copy.

## Local control service
See [ADR-010](adr/010-local-control-service.md): bounded command actor with live queue mutation, single-task dispatch and authoritative in-memory snapshots.

## Parallel control service
See [ADR-011](adr/011-parallel-control-service.md): common reservation policy for both dispatchers.

## Dynamic journal
See [ADR-012](adr/012-dynamic-journal.md): durable bounded metadata with caller-provided job rebinding rather than plaintext secrets.

## Local control protocol
See [ADR-013](adr/013-control-protocol.md): strict bounded JSON, injected capability and trusted job resolver.

## Private stream framing
See [ADR-014](adr/014-private-framing.md): bounded length-prefixed duplex driver independent of the OS transport.

## Unix IPC adapter
See [ADR-015](adr/015-unix-control.md): owner-only Unix socket, peer UID, no-clobber endpoint and framed authenticated control.

## Portable child process
See [ADR-016](adr/016-inherited-control-process.md): inherited private pipes and binary bootstrap rather than an inadequately protected Windows named-pipe server.

- ADR-017: typed process SDK with OS-random bootstrap and strict response validation (candidate).

- ADR-018: asynchronous supervised child sessions with explicit deadlines and cancellation invalidation.

- ADR-019: native checksum-verified CI candidate archives, no automatic production release.

- ADR-020: optional managed Windows pipe host with protected owner DACL and explicit network deny.

- ADR-021: UI-independent bounded desktop queue model, stale state gates all mutations.

- ADR-022: bounded attempt-local progress slots and additive single-task progress polling.

- ADR-023 (planned): durable pause/resume requires explicit journal state migration and race tests.

- ADR-024: protocol v2 pause/resume with read-only negotiation and explicit legacy capabilities.

- ADR-025: bounded attempt-local observed transfer statistics, no invented wire throughput.

- ADR-026: bounded task-state notices, no reconnect storm or remote delivery dependency.

- ADR-027: bounded parent-owned desktop presentation bridge, no public listener.

- ADR-027 frontend: optional Tk shell, Rust retains all state and transfer logic.

- ADR-028: Windows and Linux delivery gates; defer macOS product validation without removing portable engine code.

- ADR-029: single-writer local manifest reloads for user-authorized direct HTTP(S) links, with an empty catalog allowed only in control mode; atomically publish each new entry and reject query/userinfo/fragment links in the desktop dialog until secret handling exists.

- ADR-030: bounded rotating progress polling and authoritative UI filters, never present unpolled estimates as fresh.

- ADR-031: consent-first native browser messaging with a bounded one-slot local inbox and exact registered extension origin.

- ADR-032: opt-in bounded native notice delivery, aggregated counts only, no file names or URLs; failure never changes task state.

- ADR-033: per-user versioned install script with full payload checksum validation, no elevation or automatic overwrite; separate durable user data.

- ADR-034: optional browser download event permission; proposal only, no automatic cancellation or duplicate transfer without desktop confirmation.

- ADR-035: optional standalone Python/Tk distribution alongside source launcher, platform-specific build and extracted installer/GUI smoke gates.

- ADR-036: generate Chromium and Firefox variants from shared source, with exact per-browser native messaging authorization.

- ADR-037: separate task history from local URL authorization revocation; never delete downloaded bytes.

- ADR-038: explicit memory-only HTTPS session URL binding to a catalog-authorized task, with same-URL resume and no destination from wire.

- ADR-039: opt-in automatic review of browser inbox, atomic bounded claim, no cancellation or duplication without explicit desktop confirmation.

- ADR-040: narrow authorized clear HLS VOD CLI, bounded parsing, existing engine batches and ordered no-clobber assembly.

- ADR-041: independent anonymous FTP/explicit FTPS candidate CLI, plaintext opt-in, verified TLS, bounded no-clobber publication; core integration requires real protocol tests.

- ADR-042: isolated optional desktop protocol lane, one task, cooperative cancellation, wait on shutdown; separate from durable HTTP scheduler until native adapter integration.

- ADR-043: narrow static DASH SegmentList pipeline reuses existing batch helper; no decryption, unknown manifest features fail closed.

- ADR-044: masked explicit temporary URL entry; common optional-transfer output validation; real loopback FTP tests and explicit beta acceptance gates.

- ADR-045: one-attempt masked memory-only explicit FTPS credentials, TLS required, server errors sanitized; no vault or insecure fallback.

- ADR-046: optional lane progress reports observed counts/bytes via one latest-only snapshot, never fabricated rate, percentage or ETA.

- ADR-047: opt-in HTTP representation cap in adapter, validated at probe and open; media batch derives strict per-resource bounds, unknown lengths refused.

- ADR-048: persistent optional-protocol attempt history with exclusive SQLite ownership, interrupted state recovery and explicit reauthorization; no secret persistence, no byte-resume claim.

- ADR-049: verify concurrent download integrity and observable foreground latency under bounded configured load, archive raw reports without performance claims.

- ADR-050: checksum-bound optional media resume, no unverifiable cached reuse, opt-in staging and exact identity.

- ADR-051: explicit one-shot HTTPS Bearer authorization bound to exact URL and fresh temporary workspace; never persist credentials or permit redirect.

- ADR-052: unified desktop projection and protocol-aware controls over separate execution lanes; no fabricated global quota.

- ADR-053: separate time-dependent dependency advisory scan, raw evidence and fail-closed reporting; not a substitute for independent security review.
