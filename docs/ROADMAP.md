# Roadmap

v0.2 first increment: strict HTTP adapter implemented and tested with real loopback traffic. v0.1 foundations exist; first hosted CI passed, second pending at last check. v0.2 storage, recovery, orchestration and CLI remain open. No release tag yet.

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
