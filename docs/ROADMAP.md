# Roadmap

v0.2 increments: strict HTTP adapter and separate durable storage implemented. HTTP CI succeeded on Linux and Windows, macOS was cancelled. Storage CI passed Linux/Windows/macOS; local runtime and development CLI passed Linux/Windows, with macOS runtime CI pending. Full recovery/finalization, scheduler and retry policy remain open. No release tag yet.

| Version | Scope | Exit criteria |
|---|---|---|
| v0.1 | Rust workspace, domain/contracts, config, CI | Build, fmt, lint and tests pass; dependency boundaries documented |
| v0.2 | HTTP/HTTPS streaming, ranges, storage, resume | Correct bytes under interruptions, ignored ranges, changed validators and disk errors |
| v0.3 | Adaptive network controller | Reproducible throughput and latency benchmarks; bounded resources |
| v0.4 | Daemon, IPC/API, CLI | Versioned commands/events, authentication and negative security tests |
| v0.5 | Desktop | Accessible UI, pause/resume, queue, progress |
| v0.6 | Browser integration | Browser-specific adapters, scoped credentials, native messaging |
| v0.7 | Media and plugins | Non-DRM HLS/DASH, isolated adapters, FFmpeg optional |
| v0.8 | Mobile and remote | OS lifecycle tests, secure pairing, optional remote execution |
| v0.9 | Stabilization | Security review, cross-platform and comparative benchmarks |
| v1.0 | Stable release | Signed distribution, docs, upgrade/recovery tests, license and brand resolved |

Benchmark against IDM, aria2, FDM and native browsers under identical controlled conditions. Report throughput, CPU, memory, latency, recovery and integrity; publish methodology and raw results. No superiority claims until measured.

Network-runtime increment: bounded retry, batch worker reservation, adaptive wave controller, checkpoint batching and synthetic benchmark harness implemented; hosted Linux/Windows/macOS validation passed (53022445529). v0.3 is not complete: actual WAN throughput, latency, resource and stability evidence remains required.

2027-01-01: shared bandwidth, dispatch priorities, persistent finite queue and 2 GiB interrupted transfer scenario implemented as a candidate. Validate CI before promotion; daemon/IPC and dynamic priorities remain open.

Progress increment: ADR-008 implements a local bounded subscription API, attempt and transfer phases, and durable/temporary byte distinction. Hosted validation pending; next add per-origin cooldown, disk fault tests, and an asynchronous command/control boundary.

ADR-009 candidate: shared origin cooldown and cancellable finalization; remaining scheduler optimization: avoid reserving worker budget for cooling origins, HTTP-date Retry-After support and actual filesystem fault tests. Dynamic queue/control boundary remains next.

ADR-010 builds an in-process control boundary with dynamic queue operations; next integrate parallel scheduling and durable registry, then authenticated local IPC with versioned commands. No server API yet.

ADR-011 candidate: parallel control service with shared reservation logic; next persist dynamic scheduling metadata and add local IPC contract.

ADR-012 dynamic journal storage implemented as candidate; integrate with the parallel service.

Dynamic persistence candidate wired into parallel service; next authenticated local API/IPC and authorized source resolver (automatic retrieval is not yet provided).

ADR-013: local control protocol v1 candidate; remaining v0.4 work is user-private IPC transport, token lifecycle, daemon composition, CLI client and security integration tests.

ADR-014 candidate: private-stream framing; next executable composition and OS-authorized transport, process integration and secret lifecycle.

ADR-015 candidate: Unix-domain socket transport; next Windows named pipe and standalone process composition with secure token lifecycle.

ADR-016 candidate: portable executable via private inherited pipes. Next typed Rust SDK, process lifecycle and independent OS service/owner-only Windows named-pipe adapter.

ADR-017: typed Rust SDK candidate with real subprocess recovery test. Next: async supervision, owner-only Windows named-pipe transport and independently managed daemon, then platform packaging.

ADR-018: bounded asynchronous process supervisor. Next: release artifacts and independent private OS transport; do not automatically replay mutations after timeout.

ADR-019: candidate packaging automation; verify artifact presence on all OS, then consider signed installer/distribution and cross-architecture coverage.

ADR-020: optional Windows foreground named-pipe host candidate; validate actual Windows ACL enforcement and reconnection, then service installation and native adapter if justified.

ADR-021 V0.5 foundation (separate branch): typed queue view-model; next live progress snapshot API, durable pause/resume, accessible UI and real end-to-end testing.

ADR-022: live progress polling candidate; next durable pause/resume, control capability discovery and desktop presentation.

ADR-023 is a design only for durable pause/resume, schema migration and race semantics; no UI button yet.

ADR-023 storage migration candidate; next wire pause/resume into service actor before control/UI.

ADR-023 actor candidate; next versioned control API and desktop capability negotiation, plus race and sequential tests.

ADR-024: v2 control and client capability negotiation; next verify full matrix, sequential restart and completion race tests, then desktop speed/ETA.

ADR-025: real observed-rate/ETA model; next graphical presentation and notifications after CI.

ADR-026: notification state model; next graphical shell with real engine integration and in-app delivery.

ADR-027: local presentation bridge; next graphical shell and real process integration test.

Desktop candidate: first real native shell, manifest-only; next improve native accessibility, dynamic source entry, multi-row progress, packaging and end-to-end acceptance.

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

ADR-048 candidate: local SQLite attempt history for HLS/DASH/FTP, bounded 128 records, exclusive per-profile owner, running attempts become interrupted at restart, no inference from output existence. Desktop history and explicit retry with fresh source/credentials; no URL or secret persisted. Retry starts from zero; native common scheduler and validated partial media reuse still deferred. Local journal/secret/exclusive lock tests pass; hosted GUI/packaging pending.

ADR-049: reproducible ten-file concurrent release benchmark with configured payload rate, SHA-256 exactness, foreground loopback latency, HTTP request peak and optional GNU time CPU/RSS metrics. Local harness smoke with synthetic client passes; real release measurement pending CI. No WAN or IDM ranking.

ADR-050 candidate: opt-in HLS/DASH resume with trusted ordered SHA-256 sidecar (DASH initialization first), exact source/order/output/digest binding, exclusive staging owner, verify cached and newly downloaded parts; engine checkpoints retained. Ordinary media still restart from zero. Temporary assembly no-clobber; resume cache retained for manual cleanup, including after success. Unit fixtures pass, real engine partial-cache fixture awaiting hosted CI.

ADR-051 candidate: authorized HTTPS Bearer one-shot via exact-URL scoped Rust HTTP adapter, sensitive header, no redirects/proxy, masked desktop token via bounded private inherited stdin, fresh temporary workspace, sanitized failures, no secret in history. SQLite history migration preserves existing records. Local Python tests pass; hosted Rust request-scope and plaintext refusal tests pending. No token vault, arbitrary headers/cookies or cross-process resume for bearer jobs. Real authenticated server acceptance still needed.

Validation checkpoint: dcc82d9 run 53288649934 passed Windows/Linux. ADR-052 candidate: combined desktop task table for HTTP and optional jobs, common filtering and selection, protocol-aware retry/cancel, no optional IDs sent to Rust HTTP control. Optional jobs remain one separate scheduler lane; no unified worker/rate quota claim. Local suite passes; hosted GUI fixture extended. Physical acceptance, independent security review and signing remain explicit gates.

ADR-053 candidate: dedicated dependency security audit workflow checks Cargo.lock via RustSec and pinned PyInstaller requirement via pip-audit, archives raw reports and tool versions. Manual dispatch and dependency-change triggers. No suppressed findings; actual scan pending hosted results. Independent review/signing still required.
