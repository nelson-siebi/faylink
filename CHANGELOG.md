# Changelog

## Unreleased — v0.1 foundations
- Add three independent Rust foundation crates and lockfile.
- Add validated ranges and task state transitions, typed policy defaults, object-safe adapter contracts and shared cancellation.
- Add local HTTP fixture and tests, CI workflow, ADR and contributor documentation.
- Local validation: 12 Rust and 7 Python tests passed; formatting and Clippy passed. Hosted CI pending verification. No downloader release yet.

### Second increment
- Add bounded segment planner and ranged transfer coordinator.
- Add strict versioned TOML policy and task metadata.
- Local validation: 30 Rust + 7 Python tests passed; build, formatting and Clippy passed. First increment hosted CI succeeded; latest CI pending.

## Unreleased — v0.2 HTTP transport increment
- Add isolated HTTP adapter with strict response validation, scoped ETag tokens, sequential stream, timeouts and cancellation checks.
- Add real concurrent HTTP range and negative integration tests.
- Local validation: 39 Rust + 7 Python tests; no full disk downloader or release yet.

## Unreleased — v0.2 durable storage increment
- Add isolated SQLite checkpoint and file storage adapter with exclusive locks, persisted epochs and checked leases.
- Add crash/reopen coverage and verified no-overwrite publication.
- Prior local storage suite: 11 registered tests; new hosted CI pending. Full HTTP-to-disk integration is still open.

## Unreleased — v0.2 local runtime increment
- Compose protocol, planner, coordinator and storage; restore durable ranges and stream fresh sequential fallback safely.
- Add development CLI with optional digest and no-clobber publication.
- Add real HTTP interruption/restart, exact-byte, negative and CLI tests. Runtime commit 84b1204 passed 59 Rust tests on Linux, 58 on Windows and 8 Python tests on both, plus formatting and Clippy; macOS runtime CI pending. Storage CI passed all three platforms.

## Unreleased — network runtime increment
- Bounded retry and Retry-After handling, batch scheduler with shared worker caps, adaptive bounded waves, checkpoint batching and batch CLI.
- Add retry/policy/planner/batch tests and reproducible synthetic benchmarks. CI 53022445529: 68/67 Rust tests on Linux/Windows, eight Python tests each, format and Clippy passed. macOS test pending at last check. Linux release benchmarks for Faylink, aria2 and Python are recorded with raw results; no IDM measurement.

## Unreleased — shared bandwidth and persistent queue
- Add shared payload rate limit, stable priority and durable manifest-bound queue journal. Add interrupted 2 GiB stress harness. First candidate passed Linux/Windows Clippy and tests but failed formatting. Follow-up applies rustfmt and adds stable-dispatch test; final hosted validation pending.

## Unreleased — local progress events
- Optional bounded progress subscription with task, attempt, phase, transfer mode, total and durable bytes. Progress is coalesced; lag is explicit. Hosted CI pending.

## Unreleased — origin cooldown and finalization
- Share explicit server cooldown across runtime clones; defer unknown or excessive wait.
- Honor cancellation during ranged publication; simulate disk-full in copy writer and test cancelled finalization recovery.

## Unreleased — local control service
- Add bounded in-process dynamic queue, live priority and cancellation commands, task snapshots and orderly shutdown.

## Unreleased — parallel dynamic service
- Shared worker quotas across both dispatchers; configurable parallel active tasks, origin-local and global reservations, individual cancellation and join tracking.

## Unreleased — persistent dynamic queue
- Optional SQLite-backed service registry with recoverable pending metadata, durable priority and cancellation, source rebinding, list and terminal snapshots, ambiguous-output review.

## Unreleased — local control protocol
- Bounded authenticated JSON command handler, version checks, stable redacted responses, explicit authorized resolver and strict negative tests.

## Unreleased — private stream framing
- Length-prefixed bounded duplex JSON sessions with configurable deadlines and oversize rejection.

## Unreleased — Unix control socket
- User-private Unix domain socket adapter with owner/peer UID checks, restrictive permissions and no-clobber endpoint lifecycle.

## Unreleased — portable control process
- Executable --control-stdio mode for private parent-child IPC, trusted manifest and optional persistent queue.

## Unreleased — Rust process SDK
- Typed local client, capability generation, response validation, safe child cleanup and persistent recovery integration test.

## Unreleased — asynchronous process client
- Bounded worker, startup/operation/shutdown deadlines, cancellation invalidation and typed shared protocol.

## Unreleased — candidate packages
- CI creates platform-native archives with build metadata and SHA-256 after checks pass.

## Unreleased — optional Windows host
- User-scoped named pipe host with explicit ACL, sequential reconnect and bounded transport.

## Unreleased — V0.5 desktop seed
- UI-independent queue model with authoritative reconciliation, filtering and safe stale-state behavior.

## Unreleased — live desktop progress
- Bounded latest per-task observation, additive control progress command, typed client and queue model updates.

## Unreleased — pause journal foundation
- Transactional v1-to-v2 dynamic queue migration and explicit pause intent states.

## Unreleased — pause/resume actor
- In-process pause intent, matching explicit resume, paused cancellation and recovery tests.

## Unreleased — control protocol v2
- Negotiated pause/resume and capability-gated desktop actions; trusted source binding only.

## Unreleased — observed transfer metrics
- Bounded configurable rate sampling and remaining payload ETA, reset on pause/retry/disconnection.

## Unreleased — desktop notices
- Configurable bounded state-transition notifications and duplicate/reconnect suppression.

## Unreleased — desktop presentation bridge
- Rust UI bridge using the existing typed SDK and queue model.

## Unreleased — desktop candidate
- Optional lightweight Tk shell with actual engine actions and progress, process integration tests.

## Unreleased — desktop candidate archives
- Native artifacts include the bridge, launcher and hashes when all runner checks pass.

- Desktop direct HTTP(S) entry with atomic local authorization and empty profile support (candidate).

- Multi-row progress, active/attention/finished filters, search and queue summaries (candidate).

- Chromium-family manual link proposal via native messaging (candidate).

- Optional system notification adapter on Windows/Linux (candidate).

- Versioned desktop/browser packaging and Windows/Linux per-user installation script (candidate).

- Desktop filename and installer manifest path hardening with negative tests.

- Optional Chromium automatic link proposals with reversible permission and browser contract tests.

- Standalone desktop, installer and browser registration build candidate; extracted startup CI gate.

- Firefox temporary add-on candidate and exact per-user native host registration.

- Explicit local link revocation after authoritative task removal (no file deletion).

- Manually authorized HTTPS query links without plaintext URL storage in catalog (candidate).

- Automatic browser proposal review in desktop (opt-in, original browser transfer untouched).

### Authorized HLS candidate
- Optional clear MPEG-TS HLS VOD CLI uses existing HTTP batch engine with strict parser and no-clobber assembly; synthetic fixtures included. Hosted integration pending.

### FTP candidate
- Optional anonymous FTP and explicit FTPS CLI with plaintext opt-in, byte limit and atomic no-clobber publication. Mock fixtures only; integration pending.

### Optional protocol desktop lane
- HLS and FTP/FTPS UI with bounded single task, status, cooperative cancellation, and safe shutdown; independent of the durable HTTP queue.

### DASH candidate
- Add static single-track SegmentList support in CLI and optional desktop lane, strict XML checks, reuse HTTP batch transport and no-clobber fMP4 assembly.

### Beta preparation
- Masked private HTTPS URL entry, common optional-protocol destination checks, actual FTP loopback exact bytes and interruption fixture; beta acceptance checklist with verified baseline artifacts.

### Authenticated FTPS
- Add masked one-attempt credentials to desktop and interactive CLI, refuse plaintext and sanitize protocol failures; real loopback TLS trust and exact-byte fixture.

### Optional transfer progress
- Display manifest, complete fragments, assembled bytes and FTP received bytes; bounded single snapshot, no estimated percent or ETA.

### Media resource safety
- Add optional strict HTTP size cap and apply it to each segment, with known-size-only acceptance and CLI integration fixtures; DASH initialization counts toward batch size.

### Optional transfer history
- Persist bounded metadata-only attempt history; detect interruption after restart and offer explicit retry with a fresh source. Preserve existing outputs and do not infer completion from file presence.

### Concurrent performance validation
- Add configurable multi-file loopback benchmark with hash verification, foreground latency, HTTP concurrency and optional client RSS/CPU; CI publishes raw JSON.

### Verified media resume
- Add opt-in SHA-256-bound persistent fragment staging for HLS/DASH, validated cached fragments and no-clobber assembly.

### Private HTTPS Bearer
- Add one-shot native HTTPS authentication via private stdin, masked desktop entry, metadata-only history and migration; no persistent credential vault or restart resume.

### Unified desktop task view
- Show HTTP and optional protocol records together, preserving protocol-specific controls and safely routing retry/cancel.

### Dependency audit
- Add dedicated GitHub Actions advisory scan for Rust lockfile and desktop build requirement; upload reports and tool versions.
