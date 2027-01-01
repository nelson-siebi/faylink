"""Install an extracted Faylink candidate for the current user, without elevation."""
import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path, PurePosixPath

MAX_METADATA = 1024 * 1024


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def load_metadata(source):
    with (source / "BUILD.json").open("rb") as stream:
        data = stream.read(MAX_METADATA + 1)
    if len(data) > MAX_METADATA:
        raise ValueError("metadata too large")
    meta = json.loads(data)
    if not isinstance(meta, dict):
        raise ValueError("invalid metadata")
    if (not meta.get("candidate") or not re.fullmatch(r"[a-f0-9]{40}", meta.get("commit", ""))
            or meta.get("system") != platform.system().lower()
            or meta.get("architecture") != platform.machine().lower()):
        raise ValueError("incompatible candidate")
    files = meta.get("files")
    if not isinstance(files, dict) or not 1 <= len(files) <= 100:
        raise ValueError("missing file checksums")
    suffix = ".exe" if os.name == "nt" else ""
    required = {f"faylink{suffix}", f"faylink-desktop-bridge{suffix}", "desktop.py",
                "local_catalog.py", "native_notices.py", "install.py"}
    if meta.get("desktop", {}).get("standalone"):
        required.update({f"faylink-desktop{suffix}", f"faylink-setup{suffix}"})
    if not required.issubset(files):
        raise ValueError("incomplete desktop package")
    for name, expected in files.items():
        parts = PurePosixPath(name).parts
        if (not isinstance(expected, str)
                or not re.fullmatch(r"[A-Za-z0-9_.-]+(?:/[A-Za-z0-9_.-]+)*", name)
                or any(part in {".", ".."} for part in name.split("/"))
                or name == "BUILD.json" or not re.fullmatch(r"[a-f0-9]{64}", expected)):
            raise ValueError("invalid file metadata")
        path = source.joinpath(*parts)
        if (not path.is_file() or any(source.joinpath(*parts[:i]).is_symlink()
                                    for i in range(1, len(parts) + 1))
                or digest(path) != expected):
            raise ValueError("candidate file verification failed")
    return meta


def install_payload(source, root):
    source, root = Path(source).resolve(), Path(root).resolve()
    meta = load_metadata(source)
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    target = root / meta["commit"]
    if target.exists() or target.is_symlink():
        if not target.is_dir() or target.is_symlink() or load_metadata(target) != meta:
            raise ValueError("existing installation differs")
        return target
    staging = Path(tempfile.mkdtemp(prefix=".install-", dir=root))
    try:
        for name in meta["files"]:
            parts = PurePosixPath(name).parts
            dest = staging.joinpath(*parts)
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source.joinpath(*parts), dest)
        shutil.copy2(source / "BUILD.json", staging / "BUILD.json")
        load_metadata(staging)
        # An existing version is never silently replaced.
        if target.exists() or target.is_symlink():
            raise ValueError("version already exists")
        staging.rename(target)
    finally:
        if staging.exists():
            shutil.rmtree(staging)
    return target


def launch_command(target):
    suffix = ".exe" if os.name == "nt" else ""
    if load_metadata(target).get("desktop", {}).get("standalone"):
        return [str(target / f"faylink-desktop{suffix}")]
    python = Path(sys.executable).resolve()
    if os.name == "nt" and python.with_name("pythonw.exe").is_file():
        python = python.with_name("pythonw.exe")
    return [str(python), str(target / "desktop.py"),
            "--engine", str(target / f"faylink{suffix}"),
            "--bridge", str(target / f"faylink-desktop-bridge{suffix}")]


def desktop_quote(value):
    # Desktop Entry Exec escaping, not shell quoting.
    if any(ord(ch) < 32 for ch in value):
        raise ValueError("invalid shortcut path")
    return '"' + value.replace("\\", "\\\\\\\\").replace('"', '\\"').replace("$", "\\$").replace("`", "\\`").replace("%", "%%") + '"'


def create_shortcut(target):
    command = launch_command(target)
    name = "Faylink-" + target.name[:12]
    if os.name == "nt":
        start = Path(os.environ["APPDATA"]) / "Microsoft" / "Windows" / "Start Menu" / "Programs"
        start.mkdir(parents=True, exist_ok=True)
        link = start / (name + ".lnk")
        if link.exists():
            return link
        powershell = shutil.which("powershell.exe")
        if not powershell:
            raise ValueError("PowerShell not available")
        script = (
            "$s=New-Object -ComObject WScript.Shell;"
            "$l=$s.CreateShortcut($env:FAYLINK_SHORTCUT);"
            "$l.TargetPath=$env:FAYLINK_PYTHON;"
            "$l.Arguments=$env:FAYLINK_ARGUMENTS;"
            "$l.WorkingDirectory=$env:FAYLINK_WORKDIR;$l.Save()"
        )
        subprocess.run([powershell, "-NoProfile", "-NonInteractive", "-Command", script],
                       env=dict(os.environ, FAYLINK_SHORTCUT=str(link), FAYLINK_PYTHON=command[0],
                                FAYLINK_ARGUMENTS=subprocess.list2cmdline(command[1:]),
                                FAYLINK_WORKDIR=str(target)), check=True, timeout=15)
    else:
        start = Path(os.getenv("XDG_DATA_HOME", Path.home() / ".local" / "share")) / "applications"
        start.mkdir(parents=True, exist_ok=True)
        link = start / (name.lower() + ".desktop")
        if not link.exists():
            with link.open("x", encoding="utf-8") as stream:
                stream.write("[Desktop Entry]\nType=Application\nName=Faylink\n"
                             "Categories=Network;FileTransfer;\nTerminal=false\nExec="
                             + " ".join(map(desktop_quote, command)) + "\n")
            link.chmod(0o644)
    return link


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    frozen = getattr(sys, "frozen", False)
    parser.add_argument("--source", type=Path, default=Path(sys.executable if frozen else __file__).resolve().parent)
    parser.add_argument("--root", type=Path)
    parser.add_argument("--no-shortcut", action="store_true")
    args = parser.parse_args()
    if platform.system() not in ("Windows", "Linux"):
        parser.error("Windows and Linux only")
    try:
        if not load_metadata(args.source).get("desktop", {}).get("standalone"):
            if frozen:
                raise ValueError("frozen installer requires standalone desktop")
            import tkinter  # noqa: F401 -- check prerequisite before legacy installation
        root = args.root or (Path(os.environ["LOCALAPPDATA"]) / "Faylink" / "versions"
                             if os.name == "nt" else
                             Path(os.getenv("XDG_DATA_HOME", Path.home() / ".local" / "share")) / "faylink" / "versions")
        target = install_payload(args.source, root)
        print("Installed:", target)
        print("Launch:", subprocess.list2cmdline(launch_command(target)))
        if not args.no_shortcut:
            print("Shortcut:", create_shortcut(target))
    except (OSError, ValueError, ImportError, KeyError, subprocess.SubprocessError):
        parser.exit(1, "Installation failed; verify archive integrity, platform, Python/Tk and destination.\n")


if __name__ == "__main__":
    main()
