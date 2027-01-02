"""Opt-in digest-bound media staging; no source URLs or credentials in bindings."""
import hashlib
import json
import re
import sqlite3
import tempfile
from contextlib import contextmanager
from pathlib import Path

MAX_DIGEST_BYTES = 128 * 1024


def load_digests(path, count):
    with Path(path).open("rb") as stream:
        raw = stream.read(MAX_DIGEST_BYTES + 1)
    if len(raw) > MAX_DIGEST_BYTES:
        raise ValueError("digest list too large")
    values = raw.decode("ascii").splitlines()
    if len(values) != count or any(not re.fullmatch(r"[0-9a-fA-F]{64}", v) for v in values):
        raise ValueError("expected one SHA-256 per ordered resource")
    return [v.lower() for v in values]


def verify_part(path, expected, limit):
    if path.is_symlink() or not path.is_file() or not 0 < path.stat().st_size <= limit:
        raise ValueError("invalid cached fragment")
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != expected:
            raise ValueError("cached fragment digest mismatch")


@contextmanager
def media_workspace(output, source, segments, digest_file=None):
    if digest_file is None:
        with tempfile.TemporaryDirectory(prefix=".faylink-media-", dir=output.parent) as folder:
            yield Path(folder), None
        return
    expected = load_digests(digest_file, len(segments))
    binding = hashlib.sha256(json.dumps([str(output), source, segments, expected], ensure_ascii=True,
                                       separators=(",", ":")).encode()).hexdigest()
    # Dedicated visible sibling, tied to the exact new output path.
    key = hashlib.sha256(str(output).encode()).hexdigest()[:24]
    root = output.parent / (".faylink-media-resume-" + key)
    try:
        root.mkdir(mode=0o700)
        new = True
    except FileExistsError:
        new = False
    if root.is_symlink() or not root.is_dir():
        raise ValueError("invalid media workspace")
    marker = root / "binding.sha256"
    if new:
        with marker.open("x", encoding="ascii") as stream:
            stream.write(binding)
    if marker.is_symlink() or not marker.is_file() or marker.stat().st_size != 64 or marker.read_text("ascii") != binding:
        raise ValueError("media resume identity mismatch")
    lock = sqlite3.connect(root / "owner.sqlite", timeout=0)
    try:
        lock.execute("BEGIN IMMEDIATE")
        yield root, expected
    except sqlite3.Error:
        raise ValueError("media resume workspace busy") from None
    finally:
        lock.close()
