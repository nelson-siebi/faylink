# Test strategy

Second increment: 30 Rust tests and 7 Python fixture self-tests passed locally on Linux (Rust 1.101.0), including range coverage, stale leases, pause/resume, changed source, configuration file bounds, and in-memory exact-byte reconstruction. First increment hosted CI passed; second increment CI pending. Remaining tests below are planned; fixture self-tests do not establish downloader correctness. Unit tests: state transitions, segment coverage without overlaps, configuration validation, rate limits. Integration: local HTTP fixture with 200/206/416, invalid Content-Range, missing/changed ETag, redirects, truncation, slow responses and retry limits. Fault injection: disconnects, process kill, disk full, partial writes and restart. Security: path traversal, symlinks, secret redaction, unauthorized IPC, malicious redirects and remote SSRF. Property/fuzz tests: range arithmetic, parsers and state transitions. Cross-platform CI: Linux, Windows, macOS; mobile lifecycle tests when mobile exists. Benchmarks: controlled bandwidth/latency/loss, multiple file sizes, concurrent tasks, CPU/RAM and foreground latency. Preserve raw results and environment. Gate releases on correctness before speed.


Run the commands in README. The fixture can be launched manually with `python tests/fixtures/http_server.py --port 0`; it prints the loopback URL. Endpoints: /file, /no-range, /changed, /truncate and /bad-range. It is a test-only origin, not a production HTTP service.

## v0.2 HTTP
39 Rust tests and 7 Python self-tests passed locally, including seven real HTTP adapter tests with the deterministic loopback fixture. TLS/HTTP2 and disk/crash integration are pending. Run cargo test -p faylink-protocol-http --locked (requires Python 3).

## v0.2 storage
11 registered storage tests passed in the prior local Linux environment (one subprocess helper), covering concurrent exact writes, stale/overlapping ranges, checkpoint coverage, lock/source checks, empty files, digest mismatch, symlink rejection, and abrupt child-process exit/restart. This is not a physical power-cut test. Fresh CI is required after portability changes. Next: disk-full, interrupted initialization, publication crash window, and real HTTP-to-disk recovery across processes.

## v0.2 runtime increment
Run `cargo test -p faylink-runtime --locked`. Seven integration tests exercise real local
HTTP-to-disk transfers, a deliberately disconnected ranged transfer followed by a new
runtime/session, no-range/unknown/weak/empty/ignored-range fallback, invalid responses,
digest mismatch, cancellation, no overwrite the actual CLI and a resume across two CLI processes after a larger disconnected body. Two planner tests cover
fragmented restore with reduced worker budget and invalid checkpoints. The fixture
disconnect is independently validated locally with Python; The first candidate passed 58 registered Rust tests and Clippy on Linux, but failed formatting. Corrected commit 84b1204: CI 53020373182 passed format, Clippy, 59 registered Rust tests on Linux and 58 on Windows (Unix-only symlink test excluded) and all 8 Python fixture tests on both. macOS runtime job queued at publication. The storage-only CI 53019239855 passed on all three platforms.
CI runs format, lint, test and Python checks independently after setup, so a failed
format check does not hide compile/test results; any failed check still fails the job.

## Network runtime increment
Add bounded retry/backoff, Retry-After delay, cancellation during backoff, adaptive policy and lease-window unit tests, real HTTP adaptive and batch exact-byte tests and batch CLI. CI builds a release binary and runs the synthetic verified loopback benchmark on Linux; aria2 optional, IDM not available by default. No speed claims based on one loopback run.

Follow-up measures live adapter operations under global and per-origin caps using two actual loopback origins; tests rejection of changed identity after reconnect. Benchmark records optional GNU time peak RSS and CPU in addition to verified wall time.

CI 53022445529 on corrected code 3483621: all Linux/Windows format, Clippy, Rust (68/67 registered) and Python (8 each) checks passed; macOS format/Clippy passed, Rust tests pending at last check. Both platforms passed measured live connection caps and source-change rejection. Release benchmark completed successfully on Linux; raw data in benchmarks/results/.

ADR-007: test du débit partagé entre HTTP segmenté/séquentiel, réouverture et verrou exclusif du journal, CLI multi-processus, manifeste modifié, fichier ambigu. Scénario de stress 2 Gio avec coupure, reprise et SHA-256. Premier candidat 37eaca1 (53057749603): tests Rust et Python et Clippy OK Linux/Windows, formatage à corriger. Suivi: test de priorité stable par observation des probes, vérification de la CI corrigée. Stress Linux 2 Gio réussi sur 37eaca1: coupure effective, 35 Mio repris, SHA-256 correct; preuves dans benchmarks/results/.
