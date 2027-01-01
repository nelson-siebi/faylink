"""Run the actual extracted installer and bundled GUI in an isolated profile."""
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def main():
    archives = [p for p in (ROOT / "dist").iterdir() if p.name.endswith((".zip", ".tar.gz"))]
    if len(archives) != 1:
        raise RuntimeError("expected exactly one candidate archive")
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        extract = root / "extract"
        shutil.unpack_archive(archives[0], extract)
        suffix = ".exe" if os.name == "nt" else ""
        versions = root / "versions"
        subprocess.run([str(extract / f"faylink-setup{suffix}"), "--root", str(versions), "--no-shortcut"],
                       check=True, timeout=60)
        installed, = versions.iterdir()
        manifest = root / "manifest.tsv"
        manifest.write_bytes(b"")
        subprocess.run([str(installed / f"faylink-desktop{suffix}"), "--check-startup",
                        "--manifest", str(manifest), "--queue-state", str(root / "queue")],
                       check=True, timeout=65)


if __name__ == "__main__":
    main()
