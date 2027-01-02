# Faylink — Project status

## 2026-12-31 — v0.2 HTTP transport increment
- Six modular crates: domain, contracts, config, segment, engine, protocol-http.
- Added Reqwest/Rustls HTTP adapter implementing the existing async ports, strict range probing, scoped strong ETag identity, exact length checks, sequential path for sources without usable ranges, and configurable idle/connect timeouts.
- Added real loopback HTTP integration tests with concurrent range requests and exact-byte reconstruction, valid sequential known/unknown/empty files, incorrect or ignored ranges, changed/weak validators, truncated data, redirect rejection, wrong-resource token rejection, cancellation and idle timeout.
- Local Linux Rust 1.101.0: 39 Rust tests (including 7 real HTTP integration tests) and 7 Python fixture self-tests. Build, formatting and Clippy checked. This is transport validation, not a full downloader.
- First v0.1 CI passed Windows/Linux/macOS; second v0.1 run 52976068313 was queued at last check; latest v0.2 hosted CI pending.
- V1/V2 specification and Apache-2.0 LICENSE preserved. Faylink remains provisional.

## 2026-12-31 — v0.2 durable storage increment
- Added seventh crate: storage, isolated from HTTP and the pure core.
- Exclusive per-task OS lock; persisted monotonically increasing session epoch; bounded, non-overlapping worker leases; checked positional writes.
- SQLite FULL synchronous rollback-journal checkpoints after payload sync; only committed ranges are trusted after restart. Stored source-token digest and exact total size must match caller-supplied identity.
- SHA-256 verification (optional expected digest), independent temporary-file copy and no-clobber publication; incomplete data cannot publish. See ADR-004.
- Previous local Linux storage test run passed 11 registered tests (including one subprocess helper). Python fixture tests rerun: 7 passed. Fresh Rust workspace validation after portability edits is pending hosted CI because the resumed local environment no longer contains Cargo.
- HTTP CI run 52977245576: Linux and Windows successful, macOS cancelled (overall failure). Second v0.1 CI run 52976068313 had the same outcome. Do not treat either as full cross-platform validation.

## 2026-12-31 — v0.2 local runtime increment
- Storage CI run 53019239855: Linux, Windows and macOS successful.
- Eighth crate: runtime, joining protocol, pure coordinator, planner, and storage with bounded concurrent range workers and blocking I/O dispatch.
- Ranged sessions restore durable coverage and bind planner generations to the current storage epoch. Each checked buffer is synced and committed before acknowledgment. Sibling workers join on failure; final bytes are not committed until EOF is validated.
- Fresh sequential fallback supports no-range, weak or absent validators, unknown length and empty files. Ignored ranges permit a fresh sequential request only after same-representation verification; no mixing of partial bytes.
- Development CLI accepts task ID, URL, destination, workspace and optional expected SHA-256. No overwrite; output parent must be outside workspace.
- Added real loopback HTTP-to-disk tests (parallel exact bytes, interrupted HTTP connection and resume, sequential modes, invalid ranges, source changes, cancellation, hash and no-overwrite, CLI) and planner restore tests.
- Local environment no longer contains Rust/Cargo. Existing Python fixture suite passed; new disconnect behavior independently verified with Python HTTP client. First runtime candidate CI 53020168677: Linux Clippy and all 58 registered Rust tests passed; the formatting check identified five mechanical diffs. A second candidate includes those corrections, a Windows-only import fix, an added cross-process CLI resume scenario and eight Python fixture tests. Second runtime candidate commit `84b1204c9203006b1398f94f686681d09a8a1367`, CI run 53020373182: Linux passed all 59 registered Rust tests (one child-process harness), Windows passed 58 (Unix symlink test excluded), both passed format, Clippy and all 8 Python tests. The cross-process CLI resume scenario passed on both. macOS runtime job was queued at publication; verify current run.

## 2026-12-31 — v0.2/v0.3 network runtime increment
- Adds bounded automatic reconnect with server-delay handling, source revalidation and cancellation-aware backoff.
- Adds shared-cap batch scheduler, ordered results, fault isolation, HTTP origin keys and batch TSV CLI.
- Adds bounded planner windows and deterministic adaptive policy, fixed baseline switch and measured-throughput feedback at wave boundaries.
- Groups durable checkpoint writes into configurable batches while preserving data-sync-before-SQLite ordering.
- Adds policy/planner and real HTTP retry, cancellation, adaptive, batch and CLI tests, plus a verified synthetic comparison harness for release Faylink, Python and optional aria2/external clients.
- Python fixture tests and baseline benchmark passed locally; Rust toolchain remains unavailable locally. First candidate 5e02cc3: Windows and Linux Rust tests and Clippy passed, format check required corrections. Follow-up adds instrumented live connection counts, source-change-on-reconnect coverage, separate-process Python baseline and optional GNU time RSS/CPU; Corrected commit `3483621dcfb133245b9126ed8f0d0b2251fd2c50` passed CI 53022445529 on Linux (68 registered Rust tests) and Windows (67, Unix-only test excluded), both formatting, Clippy and eight Python tests. macOS format and Clippy passed; its Rust tests were in progress at last check. Both Linux and Windows passed instrumented connection-limit and source-identity tests. The Linux release benchmark measured Faylink, Python and aria2; data and limits recorded in benchmarks/README.md, with no IDM result. IDM is not available in the local environment and is not measured.

## 2027-01-01 — shared bandwidth and persistent queue candidate
- Previous network runtime CI 53022445529 completed successfully on Linux, Windows and macOS.
- Shared application-read token bucket, stable task priority and SQLite persistent batch journal, explicit failed-task retry and conservative ambiguous-output handling.
- Large 2 GiB streaming stress scenario with a deliberate HTTP connection cut and digest verification; CI required to establish actual result.
- Python fixture tests passed locally; Rust toolchain unavailable in restored environment. Candidate 37eaca1 (CI 53057749603): Linux and Windows compile, Clippy, Rust tests and eight Python fixtures passed. Formatting failed; subsequent commit applies the exact CI rustfmt diff and adds a stable-dispatch priority test. macOS remains pending; Linux release 2 GiB stress passed (24.751 s, 35 MiB resumed, two attempts, eight peak workers, digest verified). Raw results in benchmarks/results/ci-53057749603-stress.json and ci-53057749603.json. Corrected commit 419dafe awaits its own CI.

## Next steps
1. Add disk-full, interrupted initialization and finalization recovery tests.
2. Verify shared-bandwidth/persistent-queue CI; next extend scheduler with progress events and automatic per-origin cooldown.
3. Complete HTTP-date Retry-After, explicit cancellation/failure transitions, redirect and source-refresh policy, HTTPS/HTTP2 integration testing, dependency audit/MSRV.
4. Only mark v0.2 completed when actual disk downloads, fallback, integrity and durable recovery are validated.

## Known limits
The preceding disk-writing engine, CLI, batch scheduler and adaptive controller passed CI on Linux, Windows and macOS; no production daemon/API or UI. HTTP adapter supports only explicitly authorized local use; do not expose it as a remote gateway without SSRF protections. TLS configured but not integration-tested. Redirects, proxies and credential forwarding disabled/unsupported. Cancellation remains cooperative. Planner lease IDs are task-session scoped; storage adds persisted epochs and an exclusive OS lock. Integration must bind both correctly. The planner only redistributes stopped/unleased tails. Durable progress acknowledgments still require external persistence. Synthetic loopback benchmarks exist; no WAN benchmarks or security audit.

Storage limits: known-size strong-validator transfers only; blocking serialized I/O, trusted local paths only, no automatic repair of interrupted initial creation, no DB-to-final-file atomic transaction, no physical power-loss tests, and directory syncing is Unix-only. Publication requires extra disk space.

Runtime limits: checkpoint batching, bounded retries and global/per-origin limits within a single scheduler. No resumable sequential path, progress UI, graceful CLI signal handler, cross-process scheduler. The candidate adds a shared application-read rate cap, not a wire-level or system-wide limiter. No atomic DB Completed/final-file protocol; verified partials remain until a future cleanup policy.

## 2027-01-01 — progress event candidate
- Previous queue commit 5a76a2b: CI 53058079754 green Linux and Windows (format, Clippy, tests, release stress on Linux); macOS also passed; push CI fully green. Separate PR CI 53058084555 was still running macOS at last check; main promotion was blocked pending this check.
- ADR-008: per-task bounded progress observation, attempt/phase transitions, durable ranged checkpoints versus temporary sequential data, coalesced updates. Unit and real HTTP tests added for lag, retries, cancellation and both transfer modes. Rust validation pending CI; local toolchain unavailable.
- Event stream is best effort, not authoritative queue state. No daemon/API or UI.

## 2027-01-01 — server cooldown and finalization candidate
- Shared cooldown on explicit server Retry-After, isolated per origin, checked before each attempt. Long/unknown delay defers without retrying prematurely; existing in-flight transfers are not stopped.
- Cancellable ranged finalization; disk-full error injection in the copy writer and cancellation/reopen/publication recovery tests. Physical disk-full and crash at rename are still untested.
- Hosted validation pending; code saved in the v0.3-progress branch alongside ADR-008.

## 2027-01-01 — in-process control candidate
- Typed local service handle: bounded live queue, stable priority dispatch, cancellation, terminal history, explicit forgetting and shutdown. It does not expose a server or store its registry persistently. Single active task (parallel ranged workers permitted); existing multi-task batch scheduler remains available.
- Real HTTP integration test submits tasks during an active transfer, changes dispatch priority, cancels and forgets a queued task, rejects overflow and shuts down. Hosted Rust CI required.

### Validation follow-up
- ADR-008 commit 760fda0: Linux and Windows compile, Clippy and Rust/Python tests passed; rustfmt reported one import wrap, corrected in follow-up.
- ADR-009 commit 0da53ff: Windows and Linux test failure on cancellation-republication fixture (attempted Verifying while a lease remained active); fix commits Downloading checkpoint then releases lease before Verifying. Cooldown/other runtime tests passed on Windows; formatting from CI applied.
- Latest service and corrected storage candidate remain subject to exact hosted CI. Do not treat this branch as a release.

- ADR-010 commit 106e6a1: dynamic service integration test passed on Windows; known recovery-fixture failure and formatting corrected subsequently.

## Parallel service candidate — 2027-01-01
- Previous queue commit 5a76a2b promoted to main after both push and PR CI passed all three platforms. Progress commit a8e6bf3 passed Linux and Windows; macOS still running at last check.
- ADR-011: share the existing reservation policy across batch and dynamic dispatch; opt-in parallel service, per-task cancellation and join tracking, instrumented two-origin HTTP tests. Hosted validation pending.

ADR-012: dynamic SQLite journal storage candidate independently implements capacity, priority, transitions, exclusive recovery and terminal forgetting. Service integration is pending; no raw URLs or paths in the database.

ADR-012 service integration candidate: optional persistent parallel actor with bounded list, metadata-first mutations, matching job rebind, restored priority, conservative existing-output review and orderly shutdown recovery. Integration test reopens service twice, rejects mismatched binding and checks no plaintext test secret in database. Hosted CI pending; caller must reattach authorized source/path after restart.

## Validation follow-up
- Progress/service commit a8e6bf3: full CI 53059141257 green on Windows, Linux and macOS; promoted to main.
- Dynamic parallel and persistent actor commit 28ef042: CI 53060010237 passed Clippy, Rust tests, Python tests on all three OS and Linux release/stress; only rustfmt failed. Follow-up applies exact CI formatting; validate the corrected head.

ADR-013 candidate implements authenticated versioned JSON control handler with bounded frames/concurrent calls and redacted task snapshots, plus negative authentication, malformed input, wrong version and resolver tests. No IPC listener or production secret store. Hosted CI pending.

ADR-014 candidate: bounded length-prefixed stream driver with deadlines and in-memory duplex test. No public listener or OS socket/pipe composition. Hosted CI pending.

ADR-015 candidate: actual private Unix socket adapter, directory/socket permissions, peer UID and real socket integration test. Windows named pipe, token distribution and executable service still pending. Hosted CI required.

Validation follow-up: ADR-013–015 combined commit 043bcf2 (CI 53069401908) passed Windows and Linux compile, Clippy, Rust/Python tests and Linux release/stress; only formatting failed. Applied exact CI rustfmt diff; macOS still running at last check.

ADR-016 candidate: actual executable control-stdio mode for Windows/Linux/macOS, trusted manifest resolver, optional durable queue, random-capability bootstrap and real process/HTTP test. Hosted CI pending. No independently installed OS service yet.

ADR-017: typed ProcessClient SDK implemented; exact hosted CI pending.

Validation checkpoint: dynamic persistence candidate 796b67a (run 53069120027) passed all three OS. The combined local control candidate f844815 passed Windows and Linux including stress; macOS pending. Portable executable 4e6ef09 passed Windows Clippy and all tests (including the real child process transfer); formatting only failed. SDK 59456f1 passed Linux Clippy and workspace tests and macOS/Windows Clippy; full matrix and exact follow-up head remain pending. Do not mark the candidate production-ready until all three OS are green.

ADR-018 candidate: async supervised process SDK, shared wire validation, bounded worker, configurable operation/shutdown deadlines, cancellation invalidation and real/negative process tests. Hosted CI pending.

ADR-019 candidate: per-platform release build, --help smoke test, SHA-256 and packaged CI artifacts after successful runner validation. No signed installer or production release.

ADR-020 candidate: optional Windows user host with explicit owner ACL and Network SID deny, reconnect and bounded forwarding; Windows integration CI pending. No SCM installation or cross-account security test yet.

Validation checkpoint: ADR-018 candidate d49bd48 (run 53071081126) passed Clippy, workspace tests on Linux and Windows, and Linux stress; only formatting failed. Real async transfer, hung startup and cancelled request passed on Windows. The exact rustfmt output has been applied. macOS, packaged archives and Windows user-host integration are still pending. Local 10 Python tests pass; Windows host test is skipped on this Linux environment.

ADR-021 V0.5 seed branch: desktop-model crate with bounded authoritative reconciliation, filters, selection and stale action gating. No graphical frontend, live progress or pause/resume yet.

ADR-022 V0.5 candidate: bounded coalesced latest per-task progress slot, additive authenticated progress operation and typed SDK, desktop row update; CI pending.

Progress candidate 679aa7b: Windows/Linux Clippy and tests passed, including real progress and protocol tests (CI 53113545538); only rustfmt failed. Exact Windows formatting applied. macOS pending.

ADR-023 storage candidate: transactional v1->v2 migration with validated bounded rows, Pausing/Paused and conservative crash recovery. Runtime wiring next; no public pause API yet.

ADR-023 runtime candidate: pause intent before cancel signal, confirmed pause after worker join, matching authorized resume, paused cancellation and restart/rebind tests. V1 wire explicitly refuses pause-state projection until V2 negotiation.

ADR-024 candidate: protocol v2 negotiation, authenticated pause/resume via trusted manifest, legacy refusal for new states, typed sync/async clients and capability-gated desktop actions. Hosted CI pending.

ADR-025: desktop observed-rate and payload-ETA module, configurable bounded sampling and stale/retry resets. CI pending.

Validation: V0.4 commit 752525f passed all three OS in CI 53113146386 and was fast-forwarded to main. Progress commit f8c26b3 passed all OS. Pause journal ef2a428 and actor eb4b886 passed non-format checks on all OS; exact rustfmt applied. V2 negotiation and metrics awaiting exact CI.

ADR-026: bounded desktop notification model with explicit policy, authoritative transitions and overflow tracking. CI pending; native delivery not implemented.

ADR-027: local Rust presentation bridge candidate connects async SDK, queue model, progress/ETA and notifications. Frontend and process test next.

ADR-027 first optional Tk desktop shell implemented, with actual Rust bridge process transfer test in CI. GUI not visually validated in this headless environment.

Validation: V2, metrics and notification tests passed on Windows (CI 53153233315), only formatting failed. Exact CI hunks applied. Additional sequential restart and pre-existing destination tests added; desktop bridge exact run pending.

V0.5 candidate packaging includes desktop bridge and launcher, docs and separate SHA-256 metadata; CI verification pending.

Platform priority (owner decision): Windows and Linux are the required V0.5+ delivery and CI targets. macOS is deferred, not declared unsupported by the core; no macOS packaging or release blockers for this milestone.

ADR-029 candidate: live authorized catalog reload, fresh empty profile, direct URL + user-selected new destination, no restart. Python catalog tests pass; hosted empty-catalog and live-add integration must pass. Query-bearing links are deferred until credential handling. Only one local catalog writer is supported.

Desktop multi-row candidate: bounded rotating progress polling, selected task first, search/state filters, real per-row percentage and active task count. Unit test covers fairness and stale gating; hosted Rust/GUI integration pending.

ADR-031 candidate: explicit Chromium-family browser link proposal, exact per-user origin registration, one pending local inbox, desktop confirmation, no cookies/interception. Native host subprocess CI and real browser acceptance pending; Firefox and automatic capture deferred. See BROWSER_CANDIDATE.md.

Validation checkpoint: cb7d0f9 CI 53154342283 fully green on Windows/Linux, promoted to main. Dynamic entry c1a99f2 real bridge integration passed both OS; Windows Python test assertion compared unresolved short path with canonical path, corrected. Native notices candidate: opt-in bounded worker, Windows shell balloon and Linux notify-send, counts only; actual OS delivery requires interactive acceptance.

ADR-033 candidate: full desktop/browser archives with per-file hashes, current-user versioned installer, Windows Start Menu and Linux desktop entries. Local package/tamper tests pass; real runner release archive, shortcut and GUI acceptance still required. Python/Tk 3.11+ prerequisite; no signing or bundled runtime.

Graphical smoke fixture: actual Tk window against real Rust child, mocked user input only; asserts byte exact download from empty profile, row completion, search/filter and orderly process shutdown. CI Windows/Linux required; visual manual acceptance still open.

Security hardening: reserved Windows device and alternate-stream destination names rejected by desktop catalog, installer path-traversal/tamper fixtures, explicit threat boundary in SECURITY.md. Local 18 tests passed, four platform/display/native executable tests skipped pending hosted CI. Production security audit, signing and credential vault still open.

Validation checkpoint: 0690964 run 53155172487 passed all checks on Windows/Linux, including graphical and package tests, promoted to main. ADR-034 candidate: Chromium opt-in automatic proposal for new eligible downloads, no cancel/pause or credential access. Three Node browser contract tests pass; actual browser acceptance remains required.

ADR-035 candidate: standalone per-OS desktop, setup and browser registration binaries with bundled Python/Tk, default relative engine paths, per-file checksum verification, extracted actual-binary startup smoke after packaging. Local synthetic archive and tamper tests pass; PyInstaller build and hosted runtime tests pending. No signing, macOS, or system-level install.

ADR-036 candidate: shared browser implementation with Firefox MV3 manifest and exact per-user native host extension ID registration; packaged both variants; local registration/hash/manifest consistency fixtures pass. Real Firefox acceptance and signing pending.

ADR-037 candidate: explicit revocation of unused local authorization from desktop only when absent from fresh engine rows; terminal task must first be forgotten. Atomic rewrite, no output or partial file deletion. Local unit test passes; real GUI forget/revoke CI fixture extended.

Validation checkpoint: f93f1eb CI 53192020568 all Windows/Linux checks and extracted standalone installer/GUI startup passed; promotion to main rejected by publication control, branch retained. ADR-038 candidate: local catalog session marker, HTTPS query URL via private pipe, resolver default deny, no source override of ordinary tasks, exact URL re-entry for restart/resume. Python catalog fixture passed; Rust and process checks pending. No general credential vault or cookies.

ADR-039 candidate: opt-in desktop auto-review of browser proposals through event loop, bounded atomic single-slot claim, user confirms URL and destination; original browser transfer unchanged. Unit fixture passes, real GUI transfer fixture extended. Automatic destructive cancellation deliberately absent.

ADR-040 candidate: optional clear finite same-origin HLS MPEG-TS CLI via existing Rust batch engine, strict parser and no-clobber assembly. Local parser/assembly fixtures pass; hosted exact-byte Rust integration pending. See MEDIA_CANDIDATE.md. DASH, live, protected content, playback validation and GUI integration are not implemented.

ADR-041 candidate: optional anonymous FTP and explicit FTPS CLI, TLS certificate verification, plaintext opt-in, bounded transfer and no-clobber publication. Mock fixtures pass; real FTP/TLS interoperability and core/desktop integration pending. See FTP_CANDIDATE.md.

Validation checkpoint: commit 6979650 run 53193405382 fully passed Windows and Linux, promoted to main without force. ADR-042 candidate: optional HLS/FTP desktop lane with one concurrent task, independent of persistent HTTP queue, no fabricated progress, cooperative cancellation, wait on close and no-clobber final output. HLS uses up to two HTTP tasks separately from the main scheduler; no shared bandwidth or resume guarantees. Local controller fixtures pass; hosted real GUI HLS synthetic transfer pending.

ADR-043 candidate: single-track clear static DASH SegmentList, same-origin complete fMP4 initialization and fragments via shared HTTP batch helper, strict XML rejection and structural assembly; desktop .mpd routing. Local synthetic parser and assembly tests pass; real-engine hosted fixture pending. No multi-track muxing, DRM, live, template expansion or playback verification.

ADR-044 candidate: masked private HTTPS entry, shared optional-module destination validation, actual anonymous FTP loopback transfer and interrupted transfer rejection, beta acceptance checklist with verified baseline artifacts. Local fixtures pass; hosted validation of latest commits pending. No credential vault, rotated signed URLs, bearer headers or cookie integration.

Validation checkpoint: d3a9dd5 CI 53195300526 fully passed Windows/Linux, and was fast-forwarded to main. ADR-045 candidate: authenticated explicit FTPS using masked memory-only credentials, no plaintext credential use, sanitized server errors, no URL or CLI arguments for secrets; real ephemeral local TLS fixture passes, hosted CI pending. No persistent vault, HTTP bearer/cookies or signed-link rotation yet.

ADR-046 candidate: bounded latest-only progress snapshot for optional desktop lane; media reports completed fragments (not byte percentage), assembly bytes and FTP received bytes. Unit and real loopback FTP fixtures pass; extended HLS/DASH engine fixtures pending hosted CI. No fabricated ETA or shared scheduler.

ADR-047 candidate: opt-in strict HTTP representation size limit checks both probe and every open, rejects unknown sizes. Media batch divides output budget among all resources, including DASH initialization, preserving a conservative bound on accepted representation sizes (not a total disk or wire-byte quota). Rust/CLI integration fixtures added; hosted CI required, Rust toolchain absent locally.

Validation checkpoint: 3e7e452 CI 53233361783 and 42cbff6 CI 53233251270 succeeded on Windows/Linux. 7a6eb48 CI 53233520189 failed only rustfmt, exact reported formatting applied. Main promotion blocked by publication control; main remains on d3a9dd5.

ADR-048 candidate: local SQLite attempt history for HLS/DASH/FTP, bounded 128 records, exclusive per-profile owner, running attempts become interrupted at restart, no inference from output existence. Desktop history and explicit retry with fresh source/credentials; no URL or secret persisted. Retry starts from zero; native common scheduler and validated partial media reuse still deferred. Local journal/secret/exclusive lock tests pass; hosted GUI/packaging pending.

ADR-049: reproducible ten-file concurrent release benchmark with configured payload rate, SHA-256 exactness, foreground loopback latency, HTTP request peak and optional GNU time CPU/RSS metrics. Local harness smoke with synthetic client passes; real release measurement pending CI. No WAN or IDM ranking.

ADR-050 candidate: opt-in HLS/DASH resume with trusted ordered SHA-256 sidecar (DASH initialization first), exact source/order/output/digest binding, exclusive staging owner, verify cached and newly downloaded parts; engine checkpoints retained. Ordinary media still restart from zero. Temporary assembly no-clobber; resume cache retained for manual cleanup, including after success. Unit fixtures pass, real engine partial-cache fixture awaiting hosted CI.

ADR-051 candidate: authorized HTTPS Bearer one-shot via exact-URL scoped Rust HTTP adapter, sensitive header, no redirects/proxy, masked desktop token via bounded private inherited stdin, fresh temporary workspace, sanitized failures, no secret in history. SQLite history migration preserves existing records. Local Python tests pass; hosted Rust request-scope and plaintext refusal tests pending. No token vault, arbitrary headers/cookies or cross-process resume for bearer jobs. Real authenticated server acceptance still needed.

Validation checkpoint: dcc82d9 run 53288649934 passed Windows/Linux. ADR-052 candidate: combined desktop task table for HTTP and optional jobs, common filtering and selection, protocol-aware retry/cancel, no optional IDs sent to Rust HTTP control. Optional jobs remain one separate scheduler lane; no unified worker/rate quota claim. Local suite passes; hosted GUI fixture extended. Physical acceptance, independent security review and signing remain explicit gates.

ADR-053 candidate: dedicated dependency security audit workflow checks Cargo.lock via RustSec and pinned PyInstaller requirement via pip-audit, archives raw reports and tool versions. Manual dispatch and dependency-change triggers. No suppressed findings; actual scan pending hosted results. Independent review/signing still required.
