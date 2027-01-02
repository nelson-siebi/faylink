# Faylink desktop candidate (V0.5)

This optional Tk native shell is a first real integration of the Rust engine,
SDK, presentation model, observed rate/ETA and notices. It is not a mock:
the Add action submits a trusted manifest ID to the engine, pause/resume and
other buttons use actual negotiated capabilities, and state is polled through
the Rust bridge. The selected task and up to 15 other running tasks get detailed progress per refresh; other running tasks rotate through the bounded polling budget. Unpolled rows have no fresh progress value. Search and state filters are local presentation only.

Prerequisites: Rust stable for source builds, Python 3 with Tkinter; no remote service, account or
network listener. Build on the local machine:

```sh
cargo build --locked -p faylink-runtime --bin faylink
cargo build --locked -p faylink-desktop-model --bin faylink-desktop-bridge
python scripts/desktop.py --bridge target/debug/faylink-desktop-bridge --engine target/debug/faylink --manifest authorized.tsv --queue-state queue
```

On Windows use the corresponding .exe paths. Manifest format: task hex ID,
authorized URL, destination, workspace, optional expected SHA-256 and
priority, separated by tabs. The manifest is trusted local input; the shell
only shows task IDs and output basenames. Never distribute it if URLs contain
credentials. The optional queue directory contains durable metadata, not raw
URLs. The new-link dialog atomically adds a user-authorized direct HTTP(S) URL and a selected destination to the local manifest. For now dynamic links with query strings, fragments or userinfo are refused rather than risking durable secret storage. A trusted pre-existing manifest is still supported; protect its contents.

The bridge uses bounded JSON lines on inherited stdin/stdout, spawns the
engine through the supervised SDK, reconciles all rows before displaying
actions, and emits redacted notices. On errors or disconnection, controls
are disabled. Exit requests orderly shutdown; the parent can terminate a
hung bridge. A pause on a sequential transfer may restart it from zero.

Current limitations: prototype GUI, no resident system tray or signed native installers, no accessibility or visual OS test yet. Python syntax and fixture tests
are local; actual bridge transfer test runs on the two priority hosted CI runners.
Do not claim a graphical production release until native UI acceptance tests.

## Running an extracted candidate archive

Validated V0.5 CI archives include the engine, bridge and desktop.py. Verify
the archive SHA-256, extract it, then invoke from that directory:

```sh
python desktop.py --bridge ./faylink-desktop-bridge --engine ./faylink --manifest authorized.tsv --queue-state queue
```

On Windows use faylink-desktop-bridge.exe and faylink.exe. Python with Tkinter
is still required. These are unsigned candidate ZIP/tar.gz archives with the per-user install.py script, not
self-contained native installers; BUILD.json also contains the bridge/launcher hashes.

Omit --manifest and --queue-state for a fresh desktop profile under ~/.faylink; it starts with an empty local catalog. The UI is the only supported catalog writer while the engine is active. Do not edit the manifest concurrently.

Native system notices are opt-in per session, aggregated and anonymized; Linux uses notify-send if available, Windows uses a bounded PowerShell shell balloon. OS settings can suppress delivery; in-app task state is always authoritative. Interactive verification is still required.

See INSTALL_CANDIDATE.md for per-user shortcut installation and BROWSER_CANDIDATE.md for explicit extension registration.

The desktop "Oublier le lien" action revokes an unused authorization only after a fresh engine snapshot shows no corresponding task. To remove a completed task, first use Retirer, then revoke the link. Downloaded and partial files are not deleted.

## Temporary HTTPS links (candidate)
The manually entered query-bearing URL is carried only over inherited private pipes, not the manifest or command line. A trusted catalog marker binds its destination and task ID. No arbitrary source override of normal entries; default resolvers reject the session operation. Same exact URL is required to resume; the existing binding and validator hashes are retained, not the URL itself. No cookie/header collection, HTTP secrets, URL rotation, or bypass of authentication. No memory zeroization guarantee; OS swap/crash dumps and server-controlled validators remain outside this claim. The browser continues to reject query-bearing proposals. Hosted Rust and process fixtures pending.

ADR-042 adds a separate HLS / FTP panel to the desktop (including the standalone bundle). One additional transfer at a time, no shared bandwidth limit, no durable history/resume. Cancel is cooperative and may wait for network calls; once publication occurs the task is completed.

ADR-046: optional lane reports actual completed fragments, assembled bytes or received FTP bytes. Counters are not durable checkpoints or an overall byte percentage.

ADR-048: optional desktop transfers have a separate persistent SQLite history
under the queue profile's optional directory. The history contains only local
destination, protocol, state, completed byte count and update time. It retains
the latest 128 attempts. The exclusive owner lock prevents a second desktop
from incorrectly marking a live transfer interrupted. On next open, a record
left running is interrupted, never marked complete from output existence.
Relancer asks for the authorized source/credentials again and starts a new
attempt from zero at the original destination, refusing existing files.
This does not yet unify the Rust scheduler or provide partial-media resume.

ADR-052 presents optional protocol records in the main task table along with
HTTP tasks, with common search/status filters and appropriate retry/cancel
actions. Optional tasks do not support HTTP pause/priority/forget and their
identifiers never reach HTTP control messages. The single optional worker lane
is still independent of the Rust HTTP scheduler; no shared rate/worker quota
is implied. The separate history dialog remains available.
