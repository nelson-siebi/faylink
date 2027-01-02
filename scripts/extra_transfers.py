"""Bounded optional transfer lane; no durable queue or shared rate claims."""
import queue
import threading
from pathlib import Path

from local_catalog import validate_url, validate_new_destination
from media_hls import download_hls
from media_dash import download_dash
from protocol_ftp import download_ftp, parse_source, validate_credentials


class ExtraTransfers:
    def __init__(self, engine):
        self.engine = Path(engine)
        self.result = queue.Queue(maxsize=1)
        self.cancel_event = threading.Event()
        self.active = False
        self._progress_lock = threading.Lock()
        self._snapshot = ("connect", 0, None)

    def start(self, kind, url, output, *, allow_plaintext=False, credentials=None):
        if self.active:
            raise ValueError("one extra transfer at a time")
        validate_credentials(credentials)
        if credentials is not None and kind != "ftp":
            raise ValueError("credentials only supported for FTPS")
        if kind in ("hls", "dash"):
            validate_url(url)
        elif kind == "ftp":
            scheme, *_ = parse_source(url)
            if credentials is not None and scheme != "ftps":
                raise ValueError("credentials require FTPS")
            if scheme == "ftp" and not allow_plaintext:
                raise ValueError("plaintext opt-in required")
        else:
            raise ValueError("unsupported extra protocol")
        output = validate_new_destination(output)
        if kind == "hls" and output.suffix.lower() != ".ts":
            raise ValueError("choose a .ts destination")
        if kind == "dash" and output.suffix.lower() != ".mp4":
            raise ValueError("choose a .mp4 destination")
        self.cancel_event.clear()
        self._report("connect", 0, None)
        self.active = True
        threading.Thread(target=self._run, args=(kind, url, output, allow_plaintext, credentials), daemon=True).start()

    def _run(self, kind, url, output, allow_plaintext, credentials):
        try:
            if kind == "hls":
                count = download_hls(self.engine, url, output, max_tasks=2, cancel=self.cancel_event, progress=self._report)
            elif kind == "dash":
                count = download_dash(self.engine, url, output, cancel=self.cancel_event, progress=self._report)
            else:
                count = download_ftp(url, output, allow_plaintext=allow_plaintext, cancel=self.cancel_event, credentials=credentials, progress=self._report)
            result = ("completed", count)
        except InterruptedError:
            result = ("cancelled", 0)
        except Exception:
            # Never expose source URLs, local paths or credential-bearing errors.
            result = ("failed", 0)
        self.result.put_nowait(result)

    def _report(self, phase, done, total):
        with self._progress_lock:
            self._snapshot = (phase, done, total)

    def snapshot(self):
        with self._progress_lock:
            return self._snapshot

    def cancel(self):
        self.cancel_event.set()

    def poll(self):
        try:
            result = self.result.get_nowait()
        except queue.Empty:
            return None
        self.active = False
        return result
