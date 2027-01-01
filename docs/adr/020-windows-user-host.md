# ADR-020 — Optional Windows user host (candidate)

PowerShell 7.2+ hosts the existing Rust child without adding unsafe code or
dependencies to the core. It creates a one-instance, asynchronous Windows named
pipe using .NET NamedPipeServerStreamAcl.Create with a protected DACL: owner
SID allowed, Network SID denied. No inherited handles. Do not use
CurrentUserOnly here: it overrides the supplied DACL. Do not elevate the host.

One local same-user client at a time; the host retains the child across
disconnects, supplies a fresh OS-random in-memory session capability at
connection, forwards only bounded v1 frames, drains responses before accepting
another client, and stops after configurable idle timeout. No listening TCP
port. Child I/O failure is fatal, not replayed. A client timeout is not a
rollback. Trusted manifest and optional queue state remain local.

Use an unpredictable pipe name distributed to the trusted same-user client.
A same-user attacker, including differently elevated processes, is outside
this trust boundary. This is a foreground user host, not Windows Service
Control Manager registration. PowerShell dependence is optional; the Rust
inherited-process SDK remains the default. Windows CI will test reconnect and
manifest authorization; cross-user/remote denial, crash cleanup, installer
and security review remain release gates. Do not claim production readiness.

References:
- https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipes
- https://learn.microsoft.com/en-us/dotnet/api/system.io.pipes.namedpipeserverstreamacl.create
