# FTP candidate (ADR-041)
Optional independent Python CLI for user-authorized anonymous FTP and explicit FTPS (AUTH TLS on port 21 by default). FTPS validates certificates with the default trust store and requires encrypted data. Plain FTP is opt-in and offers no confidentiality or integrity guarantee. Only one direct file; no URL credentials, directory listing, recursive downloads, resume, or shared queue.
```sh
python scripts/protocol_ftp.py ftps://example.org/path/file.bin destination.bin
python scripts/protocol_ftp.py ftp://example.org/path/file.bin destination.bin --allow-plaintext-ftp
```
Limits: fresh destination only, no-clobber atomic publication, 16 GiB default maximum, bounded per-socket timeout and callback-based deadline (not a strict wall-clock deadline for DNS/control responses). Passive data host is the connected server. Failure removes temporary data. Separate from the Rust HTTP engine and desktop GUI; Python 3.11+ needed. Mock transport fixtures validate limits and publication, not actual FTP or TLS interoperability. Real network fixtures, core integration and credential support remain future work.

Real anonymous plain FTP loopback fixture now verifies exact bytes and failure after a partial server response without output. FTPS still has mock-only coverage.

## Authenticated explicit FTPS (ADR-045)

Optional username and password are entered in masked desktop prompts or via the CLI flag `--authenticate` (interactive terminal, no command-line secret). Both live in process memory for one attempt only, never in the manifest, queue, environment, disk or user-visible error messages. Nonanonymous credentials are refused on plaintext FTP, and userinfo in URLs remains forbidden. The default certificate trust/hostname checks and protected data channel are mandatory; no bypass setting. No automatic reconnect, credential vault, memory zeroization or OS swap guarantee.

The new local FTPS fixture generates an ephemeral certificate using OpenSSL, tests untrusted certificate rejection, authentication refusal and encrypted control/data transfer with exact bytes. CI runs it where OpenSSL is available; live backend interoperability still requires manual acceptance.
