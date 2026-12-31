# ADR-005 — Local download runtime

Status: accepted v0.2 development increment; integrated CI passed Linux/Windows, pending macOS.

## Composition

- `faylink-runtime` depends on the existing modules; domain, planner and coordinator remain I/O-free. A runtime instance allows one active task at a time; each wave is bounded by the validated per-origin worker budget. No cross-instance/global scheduler yet.
- Restore durable coverage from SQLite into a new planner, preserving already committed bytes and respecting a changed worker budget. The new storage epoch prevents stale generation reuse. Task restoration enters recovery, then probes and validates the same source identity and size.
- Claim all worker leases in generation order. Each worker uses a bounded buffer, validates range and exact body termination, dispatches storage operations via Tokio's blocking pool and serializes checkpoint read/modify/commit. Commit data before acknowledging progress; do not commit a worker's final buffer until EOF/framing are valid.
- Stop siblings cooperatively and join workers before returning failure. Resume by rerunning the same task and workspace, not by accepting uncommitted bytes. Storage checkpoint revision is a monotonically increasing persistence sequence; coordinator lifecycle transitions have their own in-memory revision.
- For unsupported or unvalidated ranges, use a fresh bounded sequential stream into a destination-directory temporary file; validate length if known and optional trusted SHA-256, sync and publish without overwrite. Never combine sequential bytes with ranged partials. If a previously supported range is ignored, require a matching re-probe token and size and a conditional sequential request; other failures must not trigger fallback.
- CLI is intentionally minimal. Local user supplies the source, trusted directories and task ID. Output parent must be outside the state workspace. Resource IDs are temporary aliases of the task ID; no persistent source registry.

## Limits

Per-buffer durable commits favor correctness over performance and will need measurement
and checkpoint batching policy. No automatic retry or global queue, partial cleanup,
atomic Completed/file transition, or signal-aware pause CLI; ordinary cancellation
is cooperative, final publication is a blocking operation, and killing the process
relies on storage recovery. Unknown-size sequential streams are bounded in memory
but not by a task disk quota. A missing strong validator means no safe cross-process
resume. A digest computed locally is not independent proof of authenticity without
an expected digest. Trusted local paths only; no remote gateway or race-resistant sandbox.

## Validation

Loopback fixture covers concurrent ranged reconstruction, genuine interrupted HTTP body,
new-session resume, weak/no-range/unknown/empty and ignored-range fallback,
representation changes, malformed ranges, expected digest mismatch, cancelled requests,
existing destination and development CLI.
Rust compiler unavailable in the resumed local environment; first hosted Linux build, lint and all 58 registered tests passed, with format differences corrected in the next candidate. Eight Python fixture tests passed locally. The corrected runtime commit 84b1204 passed all checks and the cross-process CLI resume test on Linux and Windows (CI 53020373182); macOS runtime job was queued at publication.
