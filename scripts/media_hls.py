"""Authorized clear HLS VOD MPEG-TS assembly using Faylink's HTTP batch engine."""
import argparse
import math
import os
import subprocess
import tempfile
import time
from pathlib import Path
from urllib.parse import urljoin, urlsplit
from urllib.request import HTTPRedirectHandler, ProxyHandler, Request, build_opener

from local_catalog import validate_url, validate_new_destination
from native_notices import child_environment
from media_resume import media_workspace, verify_part


def check_cancel(cancel):
    if cancel is not None and cancel.is_set():
        raise InterruptedError("cancelled")

MAX_PLAYLIST = 1024 * 1024
MAX_SEGMENTS = 1024
MAX_OUTPUT = 16 * 1024**3
PACKET = 188


def origin(url):
    parts = urlsplit(validate_url(url))
    return (parts.scheme, parts.hostname, parts.port or (443 if parts.scheme == "https" else 80))


def parse_playlist(data, base, max_segments=MAX_SEGMENTS):
    if not 1 <= max_segments <= MAX_SEGMENTS or len(data) > MAX_PLAYLIST:
        raise ValueError("playlist limit")
    host = origin(base)
    lines = data.decode("utf-8-sig").splitlines()
    if not lines or lines[0] != "#EXTM3U":
        raise ValueError("invalid HLS header")
    pending, ended = False, False
    segments = []
    for line in lines[1:]:
        line = line.strip()
        if not line:
            continue
        if ended:
            raise ValueError("content after ENDLIST")
        if line == "#EXT-X-ENDLIST":
            if pending:
                raise ValueError("missing segment")
            ended = True
        elif line.startswith("#EXTINF:"):
            if pending:
                raise ValueError("missing segment")
            duration = float(line[8:].split(",", 1)[0])
            if not math.isfinite(duration) or duration <= 0:
                raise ValueError("invalid duration")
            pending = True
        elif line.startswith(("#EXT-X-VERSION:", "#EXT-X-TARGETDURATION:", "#EXT-X-MEDIA-SEQUENCE:")):
            if not line.split(":", 1)[1].isascii() or not line.split(":", 1)[1].isdigit():
                raise ValueError("invalid HLS metadata")
        elif line in ("#EXT-X-PLAYLIST-TYPE:VOD", "#EXT-X-INDEPENDENT-SEGMENTS"):
            pass
        elif line.startswith("#EXT"):
            # Fail closed on master/live/key/map/byte-range/discontinuity
            # and all other unimplemented HLS features.
            raise ValueError("unsupported HLS feature")
        elif line.startswith("#"):
            continue
        else:
            if not pending or len(segments) >= max_segments:
                raise ValueError("unexpected or excessive segment")
            url = urljoin(base, line)
            if origin(url) != host or not urlsplit(url).path.lower().endswith(".ts"):
                raise ValueError("unsupported segment source")
            segments.append(url)
            pending = False
    if not ended or pending or not segments:
        raise ValueError("only finite HLS VOD playlists")
    return segments


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def load_playlist(url, max_segments=MAX_SEGMENTS, *, cancel=None):
    check_cancel(cancel)
    validate_url(url)
    opener = build_opener(ProxyHandler({}), NoRedirect())
    with opener.open(Request(url, headers={"Accept-Encoding": "identity"}), timeout=15) as response:
        if response.status != 200 or response.headers.get("Content-Encoding", "identity").lower() != "identity":
            raise ValueError("unsupported playlist response")
        deadline = time.monotonic() + 30
        chunks = bytearray()
        while len(chunks) <= MAX_PLAYLIST:
            check_cancel(cancel)
            if time.monotonic() > deadline:
                raise TimeoutError("playlist deadline")
            chunk = response.read1(min(65536, MAX_PLAYLIST + 1 - len(chunks)))
            if not chunk:
                break
            chunks.extend(chunk)
        return parse_playlist(chunks, url, max_segments)


def assemble_ts(parts, target, max_output=MAX_OUTPUT, *, cancel=None, progress=None):
    total = 0
    with target.open("xb") as out:
        for part in parts:
            size = part.stat().st_size
            if size == 0 or size % PACKET or total + size > max_output:
                raise ValueError("invalid or oversized MPEG-TS")
            with part.open("rb") as stream:
                while True:
                    check_cancel(cancel)
                    data = stream.read(PACKET * 1024)
                    if not data:
                        break
                    if len(data) % PACKET or any(byte != 0x47 for byte in data[::PACKET]):
                        raise ValueError("invalid MPEG-TS sync")
                    total += len(data)
                    if total > max_output:
                        raise ValueError("output limit")
                    out.write(data)
                    if progress:
                        progress("assemble", total, None)
        out.flush()
        os.fsync(out.fileno())
    return total


def batch_fetch(engine, segments, root, *, max_tasks, timeout, cancel=None, progress=None, digests=None):
    """Download ordered resources with the existing engine; caller owns staging."""
    if not 1 <= len(segments) <= MAX_SEGMENTS:
        raise ValueError("invalid batch count")
    # Conservative per-resource bound: aggregate declared payload cannot exceed MAX_OUTPUT.
    limit = MAX_OUTPUT // len(segments)
    parts = [root / f"{i:06d}.part" for i in range(len(segments))]
    rows = []
    for i, (source, part) in enumerate(zip(segments, parts), 1):
        check_cancel(cancel)
        if digests is not None and (part.exists() or part.is_symlink()):
            verify_part(part, digests[i - 1], limit)
            continue
        fields = [f"{i:x}", source, str(part), str(root / "workspaces")]
        if digests is not None:
            fields.append(digests[i - 1])
        if any(any(ord(ch) < 32 for ch in field) for field in fields):
            raise ValueError("invalid manifest field")
        rows.append("\t".join(fields))
    if not rows:
        if progress:
            progress("parts", len(parts), len(parts))
        return parts
    # Manifest is temporary, even when fragment checkpoints persist.
    manifest_file = tempfile.NamedTemporaryFile(prefix="faylink-segments-", suffix=".tsv", dir=root, delete=False)
    manifest = Path(manifest_file.name)
    manifest_file.close()
    manifest.write_text("\n".join(rows) + "\n", encoding="utf-8")
    try:
        check_cancel(cancel)
        command = [str(engine), "--max-tasks", str(max_tasks), "--max-resource-bytes", str(limit), "--batch", str(manifest)]
        deadline = time.monotonic() + timeout
        next_report = 0.0
        if progress:
            progress("parts", 0, len(parts))
        with subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL, env=child_environment(),
                              creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0)) as process:
            try:
                while process.poll() is None:
                    check_cancel(cancel)
                    if time.monotonic() >= deadline:
                        raise TimeoutError("batch deadline")
                    if progress and time.monotonic() >= next_report:
                        progress("parts", sum(part.is_file() for part in parts), len(parts))
                        next_report = time.monotonic() + 0.5
                    time.sleep(0.1)
                if process.returncode:
                    raise subprocess.CalledProcessError(process.returncode, command[:1])
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()
    
    finally:
        manifest.unlink(missing_ok=True)
    if digests is not None:
        for part, expected in zip(parts, digests):
            check_cancel(cancel)
            verify_part(part, expected, limit)
    if progress:
        progress("parts", sum(part.is_file() for part in parts), len(parts))
    return parts


def download_hls(engine, url, output, *, max_segments=MAX_SEGMENTS, max_tasks=4, timeout=1800, cancel=None, progress=None, digest_file=None):
    engine, output = Path(engine).resolve(strict=True), validate_new_destination(output)
    if output.suffix.lower() != ".ts":
        raise ValueError("choose a new .ts destination")
    if not 1 <= max_tasks <= 16 or not 1 <= timeout <= 86400:
        raise ValueError("invalid transfer limits")
    if progress:
        progress("manifest", 0, None)
    segments = load_playlist(url, max_segments, cancel=cancel)
    with media_workspace(output, url, segments, digest_file) as (root, digests):
        parts = batch_fetch(engine, segments, root, max_tasks=max_tasks, timeout=timeout, cancel=cancel, progress=progress, digests=digests)
        with tempfile.TemporaryDirectory(prefix=".faylink-assembly-", dir=output.parent) as directory:
            combined = Path(directory) / "assembled.ts"
            if progress:
                progress("assemble", 0, None)
            count = assemble_ts(parts, combined, cancel=cancel, progress=progress)
            check_cancel(cancel)
            os.link(combined, output)
            return count


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("playlist", help="direct authorized unencrypted VOD playlist URL")
    parser.add_argument("output", type=Path)
    parser.add_argument("--engine", type=Path, required=True)
    parser.add_argument("--max-segments", type=int, default=MAX_SEGMENTS)
    parser.add_argument("--max-tasks", type=int, default=4)
    parser.add_argument("--timeout", type=int, default=1800)
    parser.add_argument("--resume-digests", type=Path, help="trusted SHA-256 list in resource order; retains verified staging")
    args = parser.parse_args()
    try:
        print("Bytes assembled:", download_hls(args.engine, args.playlist, args.output,
                                               max_segments=args.max_segments, max_tasks=args.max_tasks, timeout=args.timeout, digest_file=args.resume_digests))
    except (OSError, ValueError, subprocess.SubprocessError):
        parser.exit(1, "HLS transfer refused or failed; verify authorization, clear VOD format, destination and engine.\n")


if __name__ == "__main__":
    main()
