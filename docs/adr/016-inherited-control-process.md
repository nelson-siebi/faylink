# ADR-016 — Portable private child-process control

Status: candidate; hosted CI required.

Use inherited stdin/stdout pipes as the initial Windows-compatible (and Unix)
IPC transport. The parent owns both handles and transmits a fresh 32-byte
capability as a binary bootstrap, followed by bounded length-prefixed JSON.
No token in command-line arguments, environment or files; no public socket or
Windows named-pipe ACL dependency. The child uses the authorized local TSV
manifest as its resolver, and optionally the dynamic SQLite queue. Only known
task IDs are accepted; stdout contains protocol frames only.

The blocking stdio driver runs on the blocking pool; runtime downloads
continue independently of requests. EOF closes the session and requests
orderly service shutdown. Blocking inherited pipes have no idle deadline;
the parent controls the child and must terminate it if unresponsive.
This is a supervised child process, not an installed OS daemon or
multi-client named-pipe service. The standalone named-pipe transport needs
explicit owner-only ACLs before being enabled. Process-level HTTP integration
test verifies submit, status, bytes and EOF shutdown.
