# ADR-013 — Authenticated local control protocol v1

Status: candidate; hosted CI required.

Transport-independent JSON frames are bounded to 16 KiB requests and 256 KiB
responses; 1–64 simultaneous calls are configurable, excess calls return busy.
A fresh 256-bit capability from the OS is injected by the composition root
(no default token). Hex token comparison uses constant-time equality, with no
token/error logging. The token grants full control of one service instance.
Unknown fields/operations, malformed IDs and unsupported versions are rejected.
The response contains only task ID, priority, state and optional completed byte
count (decimal string for exact JavaScript representation), never paths/URLs.

A submit command references an authorized task identifier. An injected
JobResolver supplies the trusted DownloadJob, and identity must match. No raw
URL/path intake or network listener. The resolver is part of the trust boundary.

The transport must enforce length before allocation, local OS user permissions,
timeouts, token generation/distribution and rate limiting. No remote exposure,
replay protection, production credential store or transport yet. This is a
protocol handler, not a fully running daemon.
