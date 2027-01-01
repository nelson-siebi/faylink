"""Build a native candidate archive. No installer, external service or signing."""
import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import tarfile
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def package(binary, output, commit, *, system=None, machine=None, desktop_bridge=None):
    if not re.fullmatch(r"[a-f0-9]{40}", commit):
        raise ValueError("invalid git commit")
    system = system or platform.system().lower()
    machine = machine or platform.machine().lower()
    if system not in {"windows", "linux", "darwin"}:
        raise ValueError("unsupported platform")
    if not re.fullmatch(r"[a-z0-9_]+", machine):
        raise ValueError("invalid architecture")
    if not binary.is_file() or binary.stat().st_size == 0:
        raise ValueError("missing executable")
    if desktop_bridge is not None and (
        not desktop_bridge.is_file() or desktop_bridge.stat().st_size == 0
    ):
        raise ValueError("missing desktop bridge")
    name = f"faylink-{system}-{machine}-{commit[:12]}"
    executable = "faylink.exe" if system == "windows" else "faylink"
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as work:
        staging = Path(work)
        installed = staging / executable
        shutil.copyfile(binary, installed)
        installed.chmod(0o755)
        executables = {executable}
        for doc in ("README.md", "SECURITY.md"):
            shutil.copyfile(ROOT / doc, staging / doc)
        if system == "windows":
            shutil.copyfile(ROOT / "scripts" / "windows-host.ps1", staging / "windows-host.ps1")
        license_file = ROOT / "LICENSE"
        if license_file.is_file():
            shutil.copyfile(license_file, staging / "LICENSE")
        metadata = {
            "commit": commit,
            "system": system,
            "architecture": machine,
            "executable": executable,
            "sha256": digest(installed),
            "candidate": True,
        }
        if desktop_bridge is not None:
            bridge_name = "faylink-desktop-bridge.exe" if system == "windows" else "faylink-desktop-bridge"
            bridge = staging / bridge_name
            shutil.copyfile(desktop_bridge, bridge)
            bridge.chmod(0o755)
            executables.add(bridge_name)
            shutil.copyfile(ROOT / "scripts" / "desktop.py", staging / "desktop.py")
            shutil.copyfile(ROOT / "scripts" / "local_catalog.py", staging / "local_catalog.py")
            shutil.copyfile(ROOT / "scripts" / "native_notices.py", staging / "native_notices.py")
            shutil.copyfile(ROOT / "docs" / "DESKTOP_CANDIDATE.md", staging / "DESKTOP_CANDIDATE.md")
            metadata["desktop"] = {
                "bridge": bridge_name,
                "bridge_sha256": digest(bridge),
                "launcher": "desktop.py",
                "launcher_sha256": digest(staging / "desktop.py"),
                "catalog_sha256": digest(staging / "local_catalog.py"),
                "notices_sha256": digest(staging / "native_notices.py"),
                "requires": "Python 3 with Tkinter",
            }
        (staging / "BUILD.json").write_text(
            json.dumps(metadata, indent=2) + "\n", encoding="utf-8"
        )
        files = sorted(staging.iterdir())
        if system == "windows":
            archive = output / f"{name}.zip"
            with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as writer:
                for path in files:
                    writer.write(path, path.name)
        else:
            archive = output / f"{name}.tar.gz"
            with tarfile.open(archive, "w:gz") as writer:
                for path in files:
                    # Use portable archive permissions rather than host chmod.
                    info = writer.gettarinfo(str(path), arcname=path.name)
                    info.mode = 0o755 if path.name in executables else 0o644
                    with path.open("rb") as stream:
                        writer.addfile(info, stream)
    checksum = archive.with_name(archive.name + ".sha256")
    checksum.write_text(f"{digest(archive)}  {archive.name}\n", encoding="ascii")
    return archive, checksum


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--desktop", action="store_true", help="include the built desktop bridge and launcher")
    parser.add_argument("--output", type=Path, default=ROOT / "dist")
    parser.add_argument("--commit", default=os.environ.get("GITHUB_SHA"))
    args = parser.parse_args()
    if not args.commit:
        parser.error("--commit or GITHUB_SHA is required")
    binary = args.binary or ROOT / "target" / "release" / (
        "faylink.exe" if os.name == "nt" else "faylink"
    )
    subprocess.run([str(binary.resolve()), "--help"], check=True, timeout=15)
    bridge = None
    if args.desktop:
        bridge = ROOT / "target" / "release" / (
            "faylink-desktop-bridge.exe" if os.name == "nt" else "faylink-desktop-bridge"
        )
    archive, checksum = package(binary, args.output, args.commit, desktop_bridge=bridge)
    print(archive)
    print(checksum)


if __name__ == "__main__":
    main()
