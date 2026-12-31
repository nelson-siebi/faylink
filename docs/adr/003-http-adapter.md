# ADR-003 — Strict HTTP transport adapter

Status: accepted for the first v0.2 increment.

## Decision
Use Reqwest 0.12 with Rustls and HTTP/2 enabled, default features disabled. Keep it isolated in protocol-http and expose only existing ProtocolAdapter/ByteStream contracts. Tokio is required by the concrete adapter at runtime; no runtime dependency leaks into the domain. Use GET bytes=0-0 rather than trusting HEAD or Accept-Ranges. Check 206 Content-Range, known total, exact bounds, Content-Length if present, identity encoding and strong ETag. Read one byte and require EOF in probe; require exact length and EOF for ranged streams. For known-length sequential streams enforce length; for unknown-length streams rely on valid HTTP framing and EOF. No automatic full-response-to-range fallback.

A scoped token includes a SHA-256 of the canonical URL, a hash of URL + size + ETag, and the raw validated ETag. Reject a token for another URL before sending conditional headers; compare the response token again. It is not a security credential or a substitute for source authorization. A token contains the opaque ETag, which should not be exposed in public logs. Signed URL renewal is not supported.

The client has configurable connect (15 s default) and idle (30 s default) timeouts, cooperative cancellation before/after I/O, no automatic redirect, no proxy and no automatic retries. Refuse embedded URL userinfo. Classify temporary HTTP errors for a future retry controller; Retry-After handling is still pending.

## Alternatives
Raw TCP/HTTP parsing would increase security and protocol risks. The blocking Reqwest client would couple the ports to blocking I/O. The current async client permits bounded caller buffers and multiple independent ranges.

## Limits and next steps
One transport chunk may be retained between reads; actual memory must be benchmarked. Cancellation is not instant while awaiting I/O, but idle/connect timeouts bound stalled operations. No total transfer deadline. Local explicitly authorized use only; no remote-worker SSRF filter, browser credentials, redirect support, proxy support or host policy yet. TLS configured with normal verification; integration tests cover local HTTP not HTTPS/HTTP2. No file writes, persistent checkpointing or full CLI in this increment. Add storage, crash recovery and orchestration before claiming a usable downloader.
