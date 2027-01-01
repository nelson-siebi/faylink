# ADR-015 — User-private Unix control socket

Status: candidate; hosted CI required.

Unix adapter creates control.sock only inside an existing trusted directory
with no group/other access. It refuses to overwrite an existing endpoint,
requires the socket owner to match the directory owner and sets socket mode
0600. It checks each accepted peer's OS UID against that owner before framed
control, then the injected capability authenticates each request. The
endpoint is removed on orderly drop only if the device/inode still matches.
No automatic stale socket deletion. Root must be controlled by the local
user, including its ancestors; this is not a defense against a malicious
same-user process that already has control of the directory.

One session per serve_one call; composition owner decides concurrency,
lifetime and token generation. Unix integration test uses a real socket,
checks permissions, duplicate bind and roundtrip. Windows named pipe and
standalone executable remain future work; no TCP listener.
