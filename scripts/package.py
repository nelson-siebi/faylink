"""Build a native candidate archive. No installer, external service or signing."""
import argparse
import importlib.util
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


def package(binary, output, commit, *, system=None, machine=None, desktop_bridge=None, browser_host=None, frozen_dir=None):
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
    if browser_host is not None and (
        desktop_bridge is None or not browser_host.is_file() or browser_host.stat().st_size == 0
    ):
        raise ValueError("missing browser host or desktop bridge")
    if frozen_dir is not None and desktop_bridge is None:
        raise ValueError("standalone desktop requires desktop bridge")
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
            shutil.copyfile(ROOT / "scripts" / "media_hls.py", staging / "media_hls.py")
            shutil.copyfile(ROOT / "scripts" / "media_resume.py", staging / "media_resume.py")
            shutil.copyfile(ROOT / "scripts" / "media_dash.py", staging / "media_dash.py")
            shutil.copyfile(ROOT / "scripts" / "extra_transfers.py", staging / "extra_transfers.py")
            shutil.copyfile(ROOT / "scripts" / "extra_journal.py", staging / "extra_journal.py")
            shutil.copyfile(ROOT / "scripts" / "protocol_ftp.py", staging / "protocol_ftp.py")
            shutil.copyfile(ROOT / "scripts" / "private_https.py", staging / "private_https.py")
            shutil.copyfile(ROOT / "scripts" / "native_notices.py", staging / "native_notices.py")
            shutil.copyfile(ROOT / "scripts" / "install.py", staging / "install.py")
            shutil.copyfile(ROOT / "docs" / "INSTALL_CANDIDATE.md", staging / "INSTALL_CANDIDATE.md")
            shutil.copyfile(ROOT / "docs" / "DESKTOP_CANDIDATE.md", staging / "DESKTOP_CANDIDATE.md")
            shutil.copyfile(ROOT / "docs" / "MEDIA_CANDIDATE.md", staging / "MEDIA_CANDIDATE.md")
            shutil.copyfile(ROOT / "docs" / "FTP_CANDIDATE.md", staging / "FTP_CANDIDATE.md")
            metadata["desktop"] = {
                "bridge": bridge_name,
                "bridge_sha256": digest(bridge),
                "launcher": "desktop.py",
                "launcher_sha256": digest(staging / "desktop.py"),
                "catalog_sha256": digest(staging / "local_catalog.py"),
                "notices_sha256": digest(staging / "native_notices.py"),
                "requires": "Python 3 with Tkinter",
            }
        if frozen_dir is not None:
            suffix = ".exe" if system == "windows" else ""
            names = ["faylink-desktop", "faylink-setup"]
            if browser_host is not None:
                names.append("faylink-register-browser")
            for program in names:
                filename = program + suffix
                source = frozen_dir / filename
                if not source.is_file() or not source.stat().st_size:
                    raise ValueError("missing standalone executable")
                shutil.copyfile(source, staging / filename)
                (staging / filename).chmod(0o755)
                executables.add(filename)
            metadata["desktop"]["standalone"] = True
            metadata["desktop"]["requires"] = "System GUI libraries; bundled Python/Tk"
        if browser_host is not None:
            host_name = "faylink-browser-host.exe" if system == "windows" else "faylink-browser-host"
            host = staging / host_name
            shutil.copyfile(browser_host, host)
            host.chmod(0o755)
            executables.add(host_name)
            shutil.copyfile(ROOT / "scripts" / "register_browser.py", staging / "register_browser.py")
            shutil.copyfile(ROOT / "docs" / "BROWSER_CANDIDATE.md", staging / "BROWSER_CANDIDATE.md")
            # Import by file path so package.py can also be used as a fixture module.
            spec = importlib.util.spec_from_file_location("build_extensions", ROOT / "scripts" / "build_extensions.py")
            builder = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(builder)
            builder.build(staging / "browser")
            metadata["browser"] = {"host": host_name, "host_sha256": digest(host)}
        metadata["files"] = {
            path.relative_to(staging).as_posix(): digest(path)
            for path in sorted(staging.rglob("*")) if path.is_file()
        }
        (staging / "BUILD.json").write_text(
            json.dumps(metadata, indent=2) + "\n", encoding="utf-8"
        )
        files = sorted(path for path in staging.rglob("*") if path.is_file())
        if system == "windows":
            archive = output / f"{name}.zip"
            with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as writer:
                for path in files:
                    writer.write(path, path.relative_to(staging).as_posix())
        else:
            archive = output / f"{name}.tar.gz"
            with tarfile.open(archive, "w:gz") as writer:
                for path in files:
                    # Use portable archive permissions rather than host chmod.
                    info = writer.gettarinfo(str(path), arcname=path.relative_to(staging).as_posix())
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
    parser.add_argument("--browser", action="store_true", help="include the built browser native host and extension")
    parser.add_argument("--frozen-dir", type=Path, help="include standalone launcher and installer executables")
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
    host = ROOT / "target" / "release" / ("faylink-browser-host.exe" if os.name == "nt" else "faylink-browser-host") if args.browser else None
    archive, checksum = package(binary, args.output, args.commit, desktop_bridge=bridge, browser_host=host, frozen_dir=args.frozen_dir)
    print(archive)
    print(checksum)


if __name__ == "__main__":
    main()
