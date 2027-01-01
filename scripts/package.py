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


def package(binary, output, commit, *, system=None, machine=None):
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
    name = f"faylink-{system}-{machine}-{commit[:12]}"
    executable = "faylink.exe" if system == "windows" else "faylink"
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as work:
        staging = Path(work)
        installed = staging / executable
        shutil.copyfile(binary, installed)
        installed.chmod(0o755)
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
                    info.mode = 0o755 if path.name == executable else 0o644
                    with path.open("rb") as stream:
                        writer.addfile(info, stream)
    checksum = archive.with_name(archive.name + ".sha256")
    checksum.write_text(f"{digest(archive)}  {archive.name}\n", encoding="ascii")
    return archive, checksum


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--output", type=Path, default=ROOT / "dist")
    parser.add_argument("--commit", default=os.environ.get("GITHUB_SHA"))
    args = parser.parse_args()
    if not args.commit:
        parser.error("--commit or GITHUB_SHA is required")
    binary = args.binary or ROOT / "target" / "release" / (
        "faylink.exe" if os.name == "nt" else "faylink"
    )
    subprocess.run([str(binary.resolve()), "--help"], check=True, timeout=15)
    archive, checksum = package(binary, args.output, args.commit)
    print(archive)
    print(checksum)


if __name__ == "__main__":
    main()
