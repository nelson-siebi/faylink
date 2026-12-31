# ADR-007 — Shared bandwidth and persistent batch journal

Status: development candidate; hosted verification required.

- Runtime clones share one optional token bucket, configured in bytes/s (1 to
  1 GiB/s). Burst is at most 64 KiB or 0.1 s of the configured rate (minimum one
  byte). Reserve before body reads, refund unused grants, check cancellation
  and sibling stop during waits. This limits application payload grants, not
  socket prefetch, HTTP headers, probes, other programs, or router traffic.
  No guarantee of weighted fairness or sub-second wire throughput.
- Stable high/normal/low dispatch priority for finite batches; skip saturated
  origins while preserving FIFO within priority. No revocation of active jobs.
- Persistent finite batch journal uses SQLite FULL synchronous rollback journal
  and exclusive filesystem lock in a trusted directory. Immutable manifest
  fingerprint binds ordered IDs, resources, priority, expected digest, URL and
  paths. Store the fingerprint and task statuses, not raw URLs or paths.
  Re-supply the exact manifest on restart; incomplete Running becomes Pending.
  Completed is skipped; Failed only retries via explicit option. An existing
  unrecorded final output becomes NeedsReview instead of treating existence as
  proof of successful publication. No automatic deletion or overwrite.
- This is preparation for a daemon, not a daemon/API or multi-process global
  scheduler. Journal final status and output publication are not one atomic
  transaction; crash recovery conservatively flags ambiguous output. A completed
  output subsequently changed/deleted is not automatically revalidated.
- Stream generated 2 GiB benchmark with deterministic connection drop and
  verified SHA-256, using bounded server generation and chunked hash. Synthetic
  loopback latency, not real WAN packet loss. CI requires at least one resumed
  attempt with nonzero recovered bytes; no claim until observed.
