# Faylink local control API v1 — developer contract

Use LocalControl from faylink-runtime. A trusted local transport calls
handle_frame with a complete UTF-8 JSON frame, maximum 16 KiB. Maximum response
256 KiB. Generate a fresh random 32-byte capability using OS randomness,
pass it to LocalControl::new and transmit it securely; never use the example
placeholder or log it.

Request shape:

    {"version":1,"request_id":42,"token":"<64 hexadecimal digits>","command":{"op":"list"}}

Commands:
- list: no other fields.
- submit, status, cancel, forget: task = exactly 32 hexadecimal digits,
  nonzero; submit resolves a trusted job through the injected JobResolver.
- reprioritize: task and priority = low, normal or high.

Responses: version, request_id (null on unauthenticated/malformed request),
status = ok or error. Success contains tasks (a bounded list of snapshots);
error contains a stable code. State names: awaiting_source, queued, running,
cancelling, completed, completed_previously, needs_review, cancelled, failed.
Completed bytes are a decimal string, null otherwise. No URL/path/token
returned. Do not equate completed_previously with a file existence check.

A transport and executable daemon are not yet provided. Use a user-private
local transport; never bind this protocol to a public network endpoint.
See ADR-013 for the trust boundary and outstanding production requirements.

## Stream framing

Use framing::serve_private_stream with an authorized duplex stream. Each
JSON message is prefixed by a 4-byte big-endian length (not a line delimiter).
The receiver validates length before allocating; zero and oversized frames
terminate the session. Deadlines are configurable. Re-query status if a
mutation times out; timeout is not a rollback. Peer authorization and OS
socket/pipe ownership remain the transport caller's responsibility.

Unix hosts can bind PrivateUnixControl in an existing trusted user-private
directory, then invoke serve_one. The socket is owner-only and peer UID
checked before framing; still supply a fresh random capability. Windows
named-pipe transport and executable composition remain unimplemented.

## Portable child-process transport

Spawn faylink with --control-stdio MANIFEST.tsv and optional --queue-state
DIR, using inherited private stdin/stdout pipes (not a terminal). First send
32 fresh random raw capability bytes, then use the length-prefixed v1 JSON
frames with that capability encoded in hex. No token in argv or environment.
The child accepts only manifest-authorized task IDs. EOF requests orderly
shutdown; the supervising parent owns timeouts and process lifetime.

## Rust client
Use `faylink_runtime::client::ProcessClient::spawn(executable, manifest, queue_state, max_tasks)` from a dedicated blocking worker. Methods: list, submit, status, cancel, reprioritize, forget, shutdown. Typed remote codes and states; protocol errors invalidate the session. No per-call deadline yet.

## Async Rust client
Use `async_client::AsyncProcessClient::spawn` with `ProcessDeadlines` for async interfaces. A timeout/cancelled request invalidates the process session; recover persistent state and reconcile before retrying. Remote errors do not poison a healthy session.

## Optional Windows foreground host (candidate)
Requires PowerShell 7.2+ and the local executable. Run:
```powershell
pwsh -NoProfile -File scripts/windows-host.ps1 -Executable target/release/faylink.exe -Manifest authorized.tsv -PipeName YOUR_RANDOM_PRIVATE_NAME -QueueState state
```
Connect locally to `\\.\pipe\YOUR_RANDOM_PRIVATE_NAME` as the same Windows
user. Read the 32-byte capability from the pipe, then use v1 framing. Disconnect
and reconnect without stopping the engine during the configured host idle
window. Never distribute the pipe name publicly or elevate the host. This
candidate requires Windows integration and separate ACL security validation.

## Progress polling (V0.5 candidate)
Request `{"op":"progress","task":"<32-hex-task-id>"}`. Response contains a
normal snapshot and optional `progress` (attempt, phase, mode, bytes, total,
durable_bytes); byte counts are decimal strings, and unknown fields are null
where applicable. Legacy list/status omit this field. Progress is attempt-local
and best-effort, not a durable completion claim. Unknown or recovered progress
is omitted. Typed clients expose progress(task).

## Protocol 2 (V0.5 candidate)
Version 2 adds `pause` and `resume` (task ID only) and pausing/paused states.
A v2 client probes list and may fall back on a correlated unsupported-version
response from a v1 engine. V1 does not expose new pause states and explicitly
refuses requests that would require representing them. The Rust SDK disables
new commands after fallback. A pause is only confirmed by authoritative state
after worker join; a verified completion wins a race. Resume is explicit,
revalidates the manifest binding, preserves ranged checkpoints, and may
restart a sequential transfer. No arbitrary URL/path is accepted.
