# ADR-018 — Async process supervision (candidate)

Retain the private inherited pipe transport and stable v1 wire protocol. Add
AsyncProcessClient with one bounded channel and one blocking I/O worker per
child; the supervisor retains ownership of the child process. The two clients
share request creation, response validation, capability generation and process
configuration. No new dependencies.

Operations, startup handshake and graceful shutdown have configurable deadlines
(1–300 seconds in typical use; any nonzero duration up to 300 seconds accepted).
On timeout, I/O/protocol error or cancellation of a started request, invalidate
the session, terminate the child and reap off the executor. A mutation may have
committed before losing its response: reopen the persistent queue and reconcile,
never automatically replay. A remote typed error leaves the session usable.

The executable launch itself is a short synchronous OS call; the pipe I/O is
off the executor. The executable must be trusted and must not pass its control
pipes to unrelated descendants. This is not a Windows installed service or
multi-client named pipe. Tests cover a real transfer, a hung startup, and
abandoned requests.
