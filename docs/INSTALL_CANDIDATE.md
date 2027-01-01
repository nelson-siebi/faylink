# Desktop candidate installation (Windows/Linux)

Download the candidate archive and its SHA-256 file from the same trusted
GitHub Actions run. Independently verify the archive checksum before
extracting. A checksum detects altered bytes but is not a signature.

After extracting to a new directory, use Python 3.11+ with Tkinter:

```sh
python install.py
```

The installer validates the OS and architecture, all packaged file hashes and
safe relative paths, then copies the complete candidate into a versioned
per-user directory. It creates a Start Menu shortcut on Windows and a desktop
application entry on Linux. No administrator or background service is needed.
Linux may need python3-tk and optionally libnotify/notify-send. The installer
prints a direct launch command if a shortcut cannot be created; alternatively
run the archive's desktop.py directly with explicit --engine and --bridge.

Version folders are not overwritten; install a new candidate alongside the
old one. The queue and catalog live separately under ~/.faylink and are not
deleted. Before upgrading, stop the running desktop and back up the local
profile. Browser native host registration remains a separate opt-in action
documented in BROWSER_CANDIDATE.md; use the installed host executable path
and the actual extension ID. Remove an old registration explicitly before upgrading it.

To uninstall, close the app and remove the version-specific Start Menu or
.desktop shortcut and version directory printed by the installer; keep the
user profile unless you intentionally want to lose queue data. No automatic
updates, signed installers, MSIX/DEB packages or bundled Python/Tk yet.
The installer is a per-user installation script, not a signed native installer.

## Standalone candidate (new build option)

When the verified archive BUILD.json declares desktop.standalone, the
distribution contains bundled Python/Tk and three platform-native executables.
On Windows, run faylink-setup.exe from the extracted directory, or run
faylink-desktop.exe directly without installing. On Linux run
./faylink-setup or ./faylink-desktop. Keep the engine and bridge in the same
directory; any required system GUI libraries must be installed. Register a
browser with faylink-register-browser (append .exe on Windows), using the same
arguments as register_browser.py. All bundled binaries are checksummed.

CI builds locally per OS using PyInstaller 6.22.3, then extracts the candidate,
executes the actual bundled installer into a temporary version directory and
starts the bundled GUI against its real engine and bridge. Source-level GUI
transfer tests remain separate. The bundle is unsigned; no claim of support
for every Linux distribution, Defender acceptance, self-update or installer
signature. Standalone validation is pending until both hosted runs pass.
