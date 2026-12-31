# ADR-009 — Explicit server cooldown and cancellable publication

Status: candidate; hosted CI required.

A bounded 1,024-origin registry is shared by runtime clones, keyed by the
adapter's canonical origin (never URLs containing credentials). A known
Retry-After deadline is extended, never shortened; expired entries are removed.
Waits are cancellation-aware and limited by the configured retry maximum.
Instructions longer than that maximum, unknown/malformed delays or registry
exhaustion fail closed. An unknown delay stays deferred until the runtime is
recreated; HTTP-date parsing is not implemented. Cooldown is checked before
each attempt; in-flight requests are not revoked. Waiting tasks conservatively
retain scheduler reservations. This is not a distributed limiter.

The storage copy/verification phase now checks the cancellation token between
64 KiB copies and immediately before no-clobber publication. Cancellation is
mapped to the runtime cancellation state. A completed checkpoint stays
available for a new publication attempt. The rename cannot be rolled back
once committed. A simulated StorageFull writer tests the error mapping; an
actual disk-full filesystem/power-loss test is still required. No claim of
atomic output and queue metadata.
