# Security

This repository is in early development and has no production-ready release. Please report suspected vulnerabilities privately to the repository owner via a private channel or GitHub private vulnerability reporting if enabled. Do not post credentials, sensitive URLs, user files or working exploit details in public issues. Include affected commit, impact, reproducible evidence with synthetic data, and suggested mitigation if known.

See architecture V2 section 10 for the threat model. Current foundation tests do not constitute a security audit.

## Desktop/browser candidate boundary

Only trusted local profile paths and executables are supported. The desktop
and engine use inherited private pipes; the browser host is a one-shot
native-message process registered to one exact extension origin. It publishes
one proposal and never executes a download. User confirmation and a new
destination are required; normal browser downloads are never intercepted.
Query/fragment/userinfo URLs are intentionally rejected for newly entered links.
The default catalog is local plaintext and may still contain private paths or
sensitive URL path components; keep it private. Trusted legacy manifests are
not a secret store. No remote access or local web listener is enabled.

New desktop file names reject Windows device names and alternate streams.
The installer verifies complete packaged file hashes and rejects unsafe relative
paths; checksum metadata is not cryptographic publisher authentication.
Install only artifacts from a trusted run. Do not expose or share local profile
directories; the OS account and its filesystem permissions are the boundary.
An adversarial same-user process or compromised browser/extension can tamper
with that boundary. OS ACL/reparse point race testing, dependency/security audit,
signed updates/installers, real browser acceptance and credential vault support
are required before a production release. Tests use only synthetic local files
and controlled loopback HTTP.

ADR-045: optional explicit FTPS authentication accepts credentials through masked
local UI/interactive terminal input only, never URL userinfo, command-line
secrets, or a persistent catalog. TLS certificate and hostname verification and
encrypted data channels are required; plaintext FTP remains anonymous opt-in.
Server error messages are not surfaced. Process memory (including OS swap and
crash dump exposure) is not a secure vault; no memory erasure guarantee.

ADR-051: explicit HTTPS Bearer mode binds a sensitive Authorization header to
one exact direct HTTPS URL (no query, fragment, userinfo, redirects or proxy).
The GUI sends the token over a bounded inherited pipe, never as a CLI
argument or SQLite field. Native engine creates a fresh temporary workspace;
no cross-process resume for bearer downloads. A forced termination may leave
temporary partial data; no memory erasure or OS swap guarantee. Server
authentication scope and trust must still be tested with a real authorized
HTTPS endpoint before public release.

## Dependency audit gate (ADR-053)

The dedicated Dependency security audit workflow checks the exact Cargo.lock
against RustSec and resolves/audits the pinned PyInstaller build requirement
against the Python advisory service. It stores raw JSON and tool versions;
the advisory databases and tool versions are time-dependent. Findings or
scanner failures block declaring the dependency audit successful. The workflow
runs when dependency/build inputs change and can be invoked manually. Its
success is not an independent penetration test, proof of application security,
or a substitute for code signing; reviewed findings and physical acceptance
remain release gates.
