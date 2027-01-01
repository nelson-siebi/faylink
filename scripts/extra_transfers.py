"""Bounded optional transfer lane; no durable queue or shared rate claims."""
import os
import queue
import threading
from pathlib import Path

from local_catalog import validate_url, validate_file_name
from media_hls import download_hls
from media_dash import download_dash
from protocol_ftp import download_ftp, parse_source


class ExtraTransfers:
    def __init__(self, engine):
        self.engine = Path(engine)
        self.result = queue.Queue(maxsize=1)
        self.cancel_event = threading.Event()
        self.active = False

    def start(self, kind, url, output, *, allow_plaintext=False):
        if self.active:
            raise ValueError("one extra transfer at a time")
        if kind in ("hls", "dash"):
            validate_url(url)
        elif kind == "ftp":
            scheme, *_ = parse_source(url)
            if scheme == "ftp" and not allow_plaintext:
                raise ValueError("plaintext opt-in required")
        else:
            raise ValueError("unsupported extra protocol")
        output = Path(output)
        validate_file_name(output.name, windows=os.name == "nt")
        if output.exists() or output.is_symlink() or not output.parent.is_dir():
            raise ValueError("choose a new destination")
        if kind == "hls" and output.suffix.lower() != ".ts":
            raise ValueError("choose a .ts destination")
        if kind == "dash" and output.suffix.lower() != ".mp4":
            raise ValueError("choose a .mp4 destination")
        self.cancel_event.clear()
        self.active = True
        threading.Thread(target=self._run, args=(kind, url, output, allow_plaintext), daemon=True).start()

    def _run(self, kind, url, output, allow_plaintext):
        try:
            if kind == "hls":
                count = download_hls(self.engine, url, output, max_tasks=2, cancel=self.cancel_event)
            elif kind == "dash":
                count = download_dash(self.engine, url, output, cancel=self.cancel_event)
            else:
                count = download_ftp(url, output, allow_plaintext=allow_plaintext, cancel=self.cancel_event)
            result = ("completed", count)
        except InterruptedError:
            result = ("cancelled", 0)
        except Exception:
            # Never expose source URLs, local paths or credential-bearing errors.
            result = ("failed", 0)
        self.result.put_nowait(result)

    def cancel(self):
        self.cancel_event.set()

    def poll(self):
        try:
            result = self.result.get_nowait()
        except queue.Empty:
            return None
        self.active = False
        return result
