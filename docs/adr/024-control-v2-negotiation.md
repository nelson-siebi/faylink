# ADR-024 — Versioned pause/resume control (candidate)

Protocol 2 adds pausing/paused states and explicit pause/resume operations.
Resume resolves only a trusted local manifest binding; no arbitrary source/path
is accepted. V1 accepts legacy requests and rejects new operations or snapshots
that would misrepresent paused state. The old schema cannot express a paused
queue: an explicit unsupported_version response requires upgrading the client.
No automatic resume on reconnect.

The SDK probes v2 with a read-only list before mutation. On a correlated,
explicit v1 unsupported-version response it falls back to v1 and disables
v2-only capabilities, including progress polling in the new SDK. Other errors
do not cause fallback. V2 responses echo version; malformed and unauthorized
responses remain deliberately uncorrelated. The desktop model enables pause
and resume only after negotiated v2 and a fresh authoritative queue.

Journal schema v2 is not backward readable by old binaries. Test the actual
v1 downgrade, authenticated v2 pause and resume, legacy refusal, and recovery.
No production promotion before migration/worker/IPC tests pass.
