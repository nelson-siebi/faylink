# ADR-004 — Durable task storage

Status: accepted for v0.2 development, full integration pending.

## Design

- Keep file and SQLite details in `faylink-storage`, implementing the storage and checkpoint ports. The pure engine does not depend on SQLite.
- Use one trusted local directory per task ID, not user-supplied URL or filename. Hold an OS file lock for the session; advance a persisted epoch at every open. Bind each strictly increasing lease generation to that epoch and a non-overlapping range. A stale worker cannot write after release or reopen.
- Bound leases to 256 and checkpoint ranges to 1024. Serialize seek/write operations; enforce byte length and contiguous progress within each lease.
- Use bundled SQLite rollback journal and FULL synchronous commits. Sync payload before committing an exact range set; a checkpoint may neither invent unwritten bytes nor discard durable ones. After restart only committed ranges are valid; re-download every other byte.
- Require known total size and caller-supplied strong source token. Persist its SHA-256 digest rather than the raw token. Reject mismatches. The caller must establish that the source token really is strong, scoped and current.
- Final publication requires full committed coverage and no live leases. Copy to a temporary file in the trusted destination directory, compute SHA-256, optionally validate expected digest, sync and persist without overwriting. Retain the partial file. Sync directories on Unix. No Completed DB transition yet.

## Trade-offs and limits

SQLite avoids writing a custom transaction format. Synchronous, serialized writes simplify durability and offset correctness, but can block an async runtime: composition must use a bounded blocking pool. Copy publication may need extra disk space. This is not a secure sandbox for untrusted paths; symlink checks alone do not eliminate path races. Unknown-length or unvalidated sequential downloads need a separate policy. No guaranteed recovery from a crash during initial session creation, final publication/DB split, filesystem corruption or physical power loss; handle these before release. Windows directory-sync equivalent remains open. MSRV and dependency review are not finalized.

## Evidence and follow-up

Prior local Linux storage suite passed 11 registered tests (one child-process harness). Tests exercise abrupt process exit and recovery, range ownership, exact bytes and hash mismatch, no overwrite and symlinks. Cross-platform CI after portability edits is pending. Next compose the HTTP adapter, planner, task coordinator and storage, then validate actual interrupted HTTP downloads, bounded concurrency, sequential fallback, disk-full and finalization recovery.
