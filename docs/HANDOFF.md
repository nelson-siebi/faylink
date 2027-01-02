# Reprise du projet

1. Lire AGENTS.md puis ARCHITECTURE_V2.md, DECISIONS.md, ROADMAP.md et PROJECT_STATUS.md.
2. Inspecter la branche main, les commits et les fichiers réels. La V1 Gemini est une archive, non normative.
3. La V0.2 comprend transport HTTP, stockage et nouveau runtime local indépendant (ADR-003, ADR-004, ADR-005). Les tests HTTP vers disque, y compris reprise entre deux processus CLI, ont réussi sous Linux et Windows (CI 53020373182); la CI réseau ultérieure 53022445529 a validé également macOS.
4. Prochaine tâche: valider le lot ADR-007, puis ajouter événements de progression, erreurs disque, reprise de finalisation et tests HTTPS. Les écritures et SQLite utilisent spawn_blocking. Le runtime conserve les checkpoints après publication; ne pas prétendre avoir un nettoyage ou un état Completed atomique. Respecter les préconditions de durabilité et les limites des leases. Ne pas anticiper les interfaces graphiques.
5. Mettre à jour l'état du projet et les décisions après chaque lot, en distinguant prévu, implémenté et testé.
6. Nom Faylink provisoire; fichier LICENSE Apache-2.0 existant, préservé. Aucun compte Nelsius obligatoire.

Lot ADR-006: retries, batch scheduler, adaptation et checkpoints regroupés, validés sur Linux, Windows et macOS (CI 53022445529; 68 tests Rust enregistrés sur Unix, 67 sur Windows). Le benchmark Linux release a réellement mesuré Faylink, Python et aria2; résultats bruts dans benchmarks/results/ et analyse dans benchmarks/README.md. La comparaison IDM nécessite un environnement autorisé avec le logiciel installé; ne pas inventer de résultats.

2027-01-01: ADR-007 ajoute le plafond partagé, priorités et journal SQLite de lots. Branche v0.3-persistent-queue, PR #3. Premier candidat 37eaca1: tests Linux/Windows et Clippy OK, formatage à corriger; suivi applique le diff rustfmt et ajoute un test effectif de priorité. Stress Linux 2 Gio réussi sur 37eaca1: 24,751 s, 35 Mio repris, deux tentatives et SHA-256 correct. Résultats bruts dans benchmarks/results/. Vérifier la CI du dernier commit avant fusion. Le manifeste doit être conservé; aucun daemon ou IPC opérationnel.

ADR-008 candidate (branch v0.3-progress): optional bounded progress bus, real HTTP tests for ranged/sequential, retry and cancellation, lag test. Validate latest CI before promotion; consumers must subscribe before dispatch and reconcile dropped events against authoritative results. No daemon or GUI.

ADR-009 candidate on v0.3-progress: shared origin cooldown, cancellable copy and publication, simulated disk-full error and recovery tests. Validate the latest exact CI; actual disk-full and atomic output/journal consistency remain open. Next: dynamic in-process control and eventually authenticated local IPC.

ADR-010 candidate in v0.3-progress: in-process typed command actor for dynamic queue, single active download, status and cancellation/priority control. Dynamic registry is volatile; persistent finite batch remains separate. Validate latest CI and continue with parallel service scheduler and durable queue before IPC.

CI note: queue push CI 53058079754 is fully green; separate PR CI had macOS in progress and default branch promotion was blocked. Latest candidate branch v0.3-progress contains three new implementation commits and the follow-up fixes; check exact head CI before promotion.

ADR-011: parallel control service candidate, shared reservation policy with batch scheduler; verify hosted CI. Prior queue 5a76a2b is on main after push/PR CI green. Dynamic persistence and IPC are next.

ADR-012 storage candidate: new dynamic_queue module with durable metadata and tests; wire to service commands, requiring trusted job rebinding on reopen.

ADR-012 integration: ServiceHandle::start_persistent requires existing trusted journal directory. list() exposes AwaitingSource/CompletedPreviously/NeedsReview snapshots; submit matching job to rebind pending after restart. Explicit cancellation persists, orderly shutdown leaves pending tasks for reattachment. No raw URL/path persistence, no autonomous credential resolver. See integration test and await exact CI.

Validation update: a8e6bf3 is on main (all OS green). Dynamic service commit 28ef042 passed compile, Clippy, Rust/Python tests and Linux stress; only formatting failed and follow-up applies exact rustfmt diff. Check corrected CI before promotion.

ADR-013 candidate: transport-independent LocalControl v1, strict JSON and injected per-service random capability, authorized JobResolver. See CONTROL_API_V1.md. Next add user-private IPC framing/transport and composition executable; no public network binding. Validate exact head CI.

ADR-014: private duplex framing driver with length and deadline limits, integration test. Next OS-protected socket/pipe adapter, token lifecycle and process-level tests; do not expose this protocol publicly.

ADR-015 candidate: Unix-only PrivateUnixControl socket adapter and integration test. Caller supplies trusted existing private directory, random capability and session lifetime. Windows named pipe, executable and process integration next. Do not expose public network listener.

ADR-013–015 combined 043bcf2 passed Linux and Windows compile, lint and tests (CI 53069401908), apart from rustfmt. Follow-up applies exact CI formatting. Verify corrected head and macOS results.

ADR-016 candidate: --control-stdio is portable inherited-pipe child process, capability bootstrap and authorized TSV resolver. See CONTROL_API_V1.md. Parent sends 32 random bytes, then framing; EOF orderly shutdown. Windows named pipe and independent daemon remain open; next typed SDK supervising child.

ADR-017 candidate: typed synchronous Rust ProcessClient, OS-random capability, response validation, structured remote errors and child cleanup. See docs/adr/017-typed-process-sdk.md. Prioritize async supervision/deadlines, independent owner-only IPC and release packaging next.

SDK startup now verifies a successful list response before returning the client; the integration test includes rejection of an unknown manifest task. Formatting and exact hosted CI still require confirmation.

Validation checkpoint: run 53069120027 is green on Linux/Windows/macOS; 53070279167 green on Linux/Windows, macOS pending. Run 53070443658 Windows child-process test passed, only fmt failed. Run 53070522648 SDK Linux Clippy/tests passed; other jobs pending. Apply any remaining exact fmt hunks from completed job logs, then verify exact head and promote only if fully green. Main remains the previously validated release.

ADR-018 candidate: AsyncProcessClient maintains child handle outside one blocking I/O thread; closes and kills on timeout or cancellation. Tests exercise real transfer, hung handshake and cancelled request. See ADR-018.

ADR-019 candidate archives: script scripts/package.py, Python unit tests, CI archives after successful per-platform checks. Verify three artifacts and checksums; no signing or installation.

ADR-020: scripts/windows-host.ps1 uses .NET ACL, one session at a time, retained child, bounded frames and idle shutdown. Windows-only opt-in test in CI; validate exact CI, ACL security review, SCM installation still open.

Validation checkpoint: d49bd48 CI 53071081126 Linux/Windows Clippy and tests passed, including async child tests; only rustfmt failed. Exact Windows rustfmt hunks applied. Await current branch run for all OS and the optional Windows host. Do not merge until the exact head passes. V0.5 desktop must build on live progress, pause/resume and change notification contracts rather than inventing unsupported buttons.

ADR-021 V0.5 seed: crates/desktop-model; consumes actual SDK snapshots, no invented controls. Validate V0.4 separately and rebase/merge without losing its future fixes.

ADR-022: service progress polling and typed SDK; no progress values in legacy list/status (strict SDK compatibility), desktop model accepts matching fresh responses. Validate exact hosted CI; pause/resume next.

ADR-023 planned: do not confuse pause and cancel. See migration, publication race and recovery acceptance criteria before implementation.

Progress wire regression tests now cover absent legacy field, unknown totals, malformed/overflowing counts and durable count invariant. Exact CI required.

CI 53113545538: progress tests passed on Windows/Linux; exact rustfmt corrections applied, await latest head.

ADR-023 storage implemented as candidate: DynamicJournal adds Pausing/Paused, preserves v1 metadata and rejects newer schema. Exact CI required; next actor transitions and binding revalidation.

ADR-023 actor candidate: in-process pause/resume with persisted intent, conservative publication check and retained binding. Tests cover durable ranged resume after restart and queued pause/cancel. Next V2 control negotiation and sequential restart tests.

ADR-024 candidate: v2 list handshake with explicit v1 fallback, pause/resume commands and desktop capability gating. Verify exact CI; v1 cannot represent paused states.

ADR-025 candidate: crates/desktop-model/src/metrics.rs with deterministic sample tests; rate/ETA hidden for stale/paused/unknown data. CI pending.

V0.4 752525f is now on main, all three CI jobs green. V0.5 f8c26b3 green; migration/actor tests passed apart from formatting. Latest V2/metrics candidate pending.

ADR-026 candidate: model notices from authoritative task state, coalesced and bounded; frontend delivery next.

ADR-027 candidate: faylink-desktop-bridge binary, trusted manifest, queue state, redacted presentation JSON lines. Build and process-test before distribution.

Desktop candidate: scripts/desktop.py, setup in docs/DESKTOP_CANDIDATE.md; validate bridge integration, GUI UI/UX and release packaging next.

V2 protocol, rate/ETA, notifications tested on Windows (53153233315), exact rustfmt applied. Sequential restart and existing destination tests added; do not claim full V0.5 green before bridge CI.

V0.5 archive candidate includes engine + desktop bridge + launcher; check native artifacts after CI. Python/Tk required, no installer yet.

CI checkpoint: bridge integration passed on Windows and Linux (53153504781 and 53153583270); the Windows tests for sequential restart and occupied destination also passed. Remaining rustfmt hunks applied; exact head CI still required, including macOS and the desktop archives. No GUI visual acceptance test performed yet.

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

Validation checkpoint: 7a6eb48 failed only rustfmt; exact CI formatting applied. Main promotion not performed.

ADR-048 candidate: local SQLite attempt history for HLS/DASH/FTP, bounded 128 records, exclusive per-profile owner, running attempts become interrupted at restart, no inference from output existence. Desktop history and explicit retry with fresh source/credentials; no URL or secret persisted. Retry starts from zero; native common scheduler and validated partial media reuse still deferred. Local journal/secret/exclusive lock tests pass; hosted GUI/packaging pending.

ADR-049: reproducible ten-file concurrent release benchmark with configured payload rate, SHA-256 exactness, foreground loopback latency, HTTP request peak and optional GNU time CPU/RSS metrics. Local harness smoke with synthetic client passes; real release measurement pending CI. No WAN or IDM ranking.

ADR-050 candidate: opt-in HLS/DASH resume with trusted ordered SHA-256 sidecar (DASH initialization first), exact source/order/output/digest binding, exclusive staging owner, verify cached and newly downloaded parts; engine checkpoints retained. Ordinary media still restart from zero. Temporary assembly no-clobber; resume cache retained for manual cleanup, including after success. Unit fixtures pass, real engine partial-cache fixture awaiting hosted CI.

ADR-051 candidate: authorized HTTPS Bearer one-shot via exact-URL scoped Rust HTTP adapter, sensitive header, no redirects/proxy, masked desktop token via bounded private inherited stdin, fresh temporary workspace, sanitized failures, no secret in history. SQLite history migration preserves existing records. Local Python tests pass; hosted Rust request-scope and plaintext refusal tests pending. No token vault, arbitrary headers/cookies or cross-process resume for bearer jobs. Real authenticated server acceptance still needed.

Validation checkpoint: dcc82d9 run 53288649934 passed Windows/Linux. ADR-052 candidate: combined desktop task table for HTTP and optional jobs, common filtering and selection, protocol-aware retry/cancel, no optional IDs sent to Rust HTTP control. Optional jobs remain one separate scheduler lane; no unified worker/rate quota claim. Local suite passes; hosted GUI fixture extended. Physical acceptance, independent security review and signing remain explicit gates.

ADR-053 candidate: dedicated dependency security audit workflow checks Cargo.lock via RustSec and pinned PyInstaller requirement via pip-audit, archives raw reports and tool versions. Manual dispatch and dependency-change triggers. No suppressed findings; actual scan pending hosted results. Independent review/signing still required.
