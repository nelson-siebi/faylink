# ADR-014 — Private stream framing

Status: candidate; hosted CI required.

A transport-independent Tokio AsyncRead + AsyncWrite driver serves a private
duplex stream. Each frame has a four-byte big-endian unsigned byte length;
requests are bounded before allocation and responses are bounded before write.
Clean EOF between frames ends the session; truncation or invalid size closes
it with an error. Read/operation/write deadlines are configurable up to 300 s.
A timeout can leave an acknowledged or in-flight command at the service; the
client must reconcile against status. No public socket listener or implicit
peer authorization is introduced.

An in-memory duplex integration test exercises authenticated request/response
and oversized-header rejection. The next step is OS-protected socket/pipe
composition, token lifecycle and process-level tests.
