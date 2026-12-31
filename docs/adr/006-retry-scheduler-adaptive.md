# ADR-006 — Retry, batch scheduling, adaptive network policy

Status: accepted development increment; Linux/Windows hosted CI passed on 3483621; macOS Rust tests pending at last check. Linux release benchmark completed with aria2 and Python; see benchmarks/README.md.

- Runtime retries transient transport failures and valid Retry-After delay-seconds
  from 429/503. Default: four total attempts, exponential 250 ms base with 30 s
  cap. Never retry early if a server delay exceeds the cap or cannot be parsed.
  HTTP-date Retry-After is deferred (not interpreted). Source changes, integrity,
  malformed responses, permissions, storage and cancellation are terminal.
  A re-probe must match a previously established strong source identity.
  Cancellation is checked during backoff at most every 50 ms; pending HTTP I/O
  remains bounded by transport timeout. Sequential retries restart from zero.
- Batch scheduler uses explicit global/per-origin worker reservations and a
  maximum concurrent task count. HTTP origin key is canonical URL origin,
  not a query or credentials; unknown adapters share a conservative bucket.
  A batch is capped at 1024 tasks, preserving input order and isolating failures.
  Reservations are held for task lifetime including retry waits; this deliberately
  trades utilization for a simple hard cap. No cross-process or cross-scheduler cap.
  FIFO with skip when an origin is saturated, no persistent queue/priority yet.
- Adaptive controller starts at at most two workers, measures useful durable
  bytes per elapsed wave (including disk), increases when measured throughput
  improves and backs off on regression or transient failure. The validated
  measurement window and origin cap are explicit. The policy changes only between
  bounded lease waves, never revoking a live worker. Tiny files may finish before
  a useful measurement; the result is heuristic, not a latency or congestion guarantee.
  Fixed mode preserves baseline whole-tail leases. No AI or network service.
- Checkpoint batches default to 256 KiB (configurable 1 KiB–1 MiB) independently
  of bounded network reads. This reduces sync/SQLite operations while preserving
  data-before-metadata ordering; at most an uncommitted batch per worker is lost
  on failure. Memory per range worker is bounded by the checkpoint size plus
  the transport's own buffer; no promise of lower peak RSS without measurement.
- CLI flags allow retry/fixed-worker/checkpoint and TOML network config selection.
  TSV batch files are size/count limited, locally trusted, and not logged.
  Source URLs on CLI or manifest may contain sensitive tokens; protect files.
- Benchmark is synthetic loopback, identical 8 MiB data, fresh workspace/output,
  rotated order, SHA-256 verification. Separate child processes, optional GNU time
  per-client peak RSS and CPU on Linux. Report end-to-end wall time, not WAN
  performance. Different clients have different durability/finalization policies.
  Compare release adaptive/fixed/checkpoint baselines, Python and aria2 when
  installed; proprietary IDM must be supplied as an authorized foreground
  external command on a suitable Windows environment. Do not rank unavailable clients.

Future: global rate limiting and per-origin cooldown, jitter and HTTP-date parsing,
priority/persistent queue, checkpoint batching experiments under network loss,
latency-aware policy, managed disk quota, finalization protocol, HTTPS and HTTP/2
integration tests, real controlled WAN benchmarks and repeated controlled CPU/RSS measurement.
