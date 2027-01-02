"""One-shot authorized HTTPS Bearer job via the native engine's private pipe."""
import json
import re
import subprocess
import time
from pathlib import Path

from local_catalog import validate_url, validate_new_destination
from native_notices import child_environment


def validate_bearer(url, token):
    validate_url(url)
    if not url.startswith("https://") or not url.isascii() or len(url) > 4096:
        raise ValueError("direct HTTPS required")
    if not isinstance(token, str) or not re.fullmatch(r"[A-Za-z0-9._~+/=-]{1,4096}", token):
        raise ValueError("invalid private token")


def download_private(engine, url, output, token, *, cancel=None, progress=None, timeout=1800):
    validate_bearer(url, token)
    output = validate_new_destination(output)
    payload = json.dumps({"url": url, "token": token, "destination": str(output)}, ensure_ascii=False).encode()
    if len(payload) > 16 * 1024:
        raise ValueError("private request too large")
    if cancel is not None and cancel.is_set():
        raise InterruptedError("cancelled")
    if progress:
        progress("connect", 0, None)
    with subprocess.Popen([str(Path(engine).resolve(strict=True)), "--private-bearer-stdio"],
                          stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                          env=child_environment(), creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0)) as process:
        try:
            process.stdin.write(payload)
            process.stdin.close()
            deadline = time.monotonic() + timeout
            while process.poll() is None:
                if cancel is not None and cancel.is_set():
                    raise InterruptedError("cancelled")
                if time.monotonic() >= deadline:
                    raise TimeoutError("private transfer timeout")
                time.sleep(.1)
            if process.returncode or not output.is_file():
                raise ValueError("private transfer failed")
            return output.stat().st_size
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
