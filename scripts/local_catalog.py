"""Bounded, single-writer local catalog for explicitly authorized direct URLs."""
import csv
import os
import re
import tempfile
import uuid
from pathlib import Path
from urllib.parse import urlsplit

MAX_CATALOG = 1024 * 1024
MAX_TASKS = 1024
SESSION_MARKER = "faylink-session-source"


def read_catalog(path):
    with Path(path).open("rb") as stream:
        data = stream.read(MAX_CATALOG + 1)
    if len(data) > MAX_CATALOG:
        raise ValueError("catalog too large")
    contents = data.decode("utf-8")
    if any(sign in contents for sign in ("\v", "\f", "\x85", "\u2028", "\u2029", "\x1c", "\x1d", "\x1e")):
        raise ValueError("invalid catalog line separators")
    result = {}
    for fields in csv.reader(contents.splitlines(), delimiter="\t", quoting=csv.QUOTE_NONE):
        if not fields or not any(fields):
            continue
        if not 4 <= len(fields) <= 6 or not 1 <= len(fields[0]) <= 32:
            raise ValueError("invalid catalog")
        if any(ch not in "0123456789abcdefABCDEF" for ch in fields[0]):
            raise ValueError("invalid task")
        task = int(fields[0], 16)
        if not 0 < task < 2**128 or len(result) >= MAX_TASKS:
            raise ValueError("invalid task")
        key = f"{task:032x}"
        if key in result:
            raise ValueError("duplicate task")
        result[key] = Path(fields[2]).name
    return data, result


def catalog(path):
    return read_catalog(path)[1]


def session_tasks(path):
    data, _ = read_catalog(path)
    return {f"{int(fields[0], 16):032x}"
            for fields in csv.reader(data.decode("utf-8").splitlines(), delimiter="\t", quoting=csv.QUOTE_NONE)
            if fields and len(fields) >= 2 and fields[1] == SESSION_MARKER}


def validate_session_url(url):
    if (not url.isascii() or len(url) > 4096 or not url.startswith("https://")
            or "?" not in url or "#" in url or any(ord(ch) <= 32 or ord(ch) == 127 or ch == "\\" for ch in url)):
        raise ValueError("only direct HTTPS session URLs")
    parts = urlsplit(url)
    if not parts.hostname or parts.username is not None or parts.password is not None:
        raise ValueError("invalid HTTPS session URL")
    _ = parts.port
    return url


def validate_url(url):
    if not 1 <= len(url.encode("utf-8")) <= 4096 or any(
        ord(ch) <= 32 or ord(ch) == 127 or ch == "\\" for ch in url
    ):
        raise ValueError("invalid URL")
    parts = urlsplit(url)
    if (parts.scheme not in {"http", "https"} or not parts.hostname
            or parts.username is not None or parts.password is not None
            or "?" in url or "#" in url):
        raise ValueError("only direct HTTP(S) links without credentials, query or fragment")
    # Force validation of malformed port values.
    _ = parts.port
    return url


def validate_file_name(name, *, windows=False):
    if not name or name in {".", ".."} or any(ord(ch) < 32 or ord(ch) == 127 for ch in name):
        raise ValueError("invalid filename")
    if windows and (
        name.endswith((" ", ".")) or any(ch in '<>:"/\\|?*' for ch in name)
        or re.fullmatch(r"(CON|PRN|AUX|NUL|COM[1-9¹²³]|LPT[1-9¹²³])", name.split(".")[0].rstrip().upper())
    ):
        raise ValueError("reserved Windows filename")


def validate_new_destination(destination):
    destination = Path(destination).absolute()
    validate_file_name(destination.name, windows=os.name == "nt")
    if os.name == "nt" and destination.drive.startswith(("\\\\?\\", "\\\\.\\")):
        raise ValueError("device path not allowed")
    if destination.exists() or destination.is_symlink() or not destination.parent.is_dir():
        raise ValueError("choose a new destination")
    return destination


def add_download(path, url, destination, workspace_root, priority="normal", *, session=False):
    if session:
        validate_session_url(url)
        url = SESSION_MARKER
    else:
        url = validate_url(url)
    destination = Path(destination)
    validate_file_name(destination.name, windows=os.name == "nt")
    if os.name == "nt" and destination.drive.startswith(("\\\\?\\", "\\\\.\\")):
        raise ValueError("device path not allowed")
    if not destination.is_absolute() or not destination.parent.is_dir():
        raise ValueError("invalid destination")
    if destination.exists() or destination.is_symlink():
        raise ValueError("destination already exists")
    if priority not in ("low", "normal", "high"):
        raise ValueError("invalid priority")
    path = Path(path)
    original, names = read_catalog(path)
    if len(names) >= MAX_TASKS:
        raise ValueError("catalog full")
    task = uuid.uuid4().hex
    while task in names:
        task = uuid.uuid4().hex
    workspace = Path(workspace_root).resolve() / task
    fields = [task, url, str(destination), str(workspace), "", priority]
    if any(any(ord(ch) < 32 or ord(ch) in (127, 133, 8232, 8233) for ch in field) for field in fields):
        raise ValueError("invalid path")
    line = ("\t".join(fields) + "\n").encode("utf-8")
    updated = original + (b"\n" if original and not original.endswith(b"\n") else b"") + line
    if len(updated) > MAX_CATALOG:
        raise ValueError("catalog full")
    write_catalog(path, updated)
    return task


def write_catalog(path, data):
    # No network access and no external writer. Publish only complete records.
    fd, temporary = tempfile.mkstemp(prefix=".catalog-", dir=path.parent)
    try:
        with os.fdopen(fd, "wb") as stream:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, path)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)


def revoke_download(path, task):
    """Remove only the authorization record; never delete user/partial files.

    The caller must establish that the task is absent from a fresh engine
    snapshot, including terminal rows, before invoking this single-writer port.
    """
    path = Path(path)
    original, names = read_catalog(path)
    if task not in names:
        return False
    kept = []
    removed = 0
    for line in original.splitlines(keepends=True):
        raw_id = line.split(b"\t", 1)[0]
        try:
            key = f"{int(raw_id, 16):032x}"
        except ValueError:
            key = None
        if key == task:
            removed += 1
        else:
            kept.append(line)
    if removed != 1:
        raise ValueError("ambiguous authorization record")
    write_catalog(path, b"".join(kept))
    return True


def take_browser_proposal(inbox):
    """Atomically claim one bounded, non-secret browser proposal for review."""
    inbox = Path(inbox)
    pending = inbox / "pending"
    if not pending.is_file():
        return None
    fd, claim = tempfile.mkstemp(prefix=".review-", dir=inbox)
    os.close(fd)
    try:
        try:
            os.replace(pending, claim)
        except FileNotFoundError:
            return None
        if Path(claim).is_symlink():
            raise ValueError("invalid browser proposal")
        with open(claim, "rb") as stream:
            raw = stream.read(4097)
        if len(raw) > 4096:
            raise ValueError("oversized browser proposal")
        return validate_url(raw.decode("utf-8"))
    finally:
        os.unlink(claim)
