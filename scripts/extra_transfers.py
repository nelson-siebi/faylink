"""Bounded optional transfer lane; durable attempt history, not a shared scheduler."""
import queue
import sqlite3
import threading
from pathlib import Path

from extra_journal import ExtraJournal
from local_catalog import validate_url, validate_new_destination
from media_hls import download_hls
from media_dash import download_dash
from private_https import download_private, validate_bearer
from protocol_ftp import download_ftp, parse_source, validate_credentials


class ExtraTransfers:
    def __init__(self, engine, journal_root=None):
        self.engine = Path(engine)
        self.result = queue.Queue(maxsize=1)
        self.cancel_event = threading.Event()
        self.active = False
        self._progress_lock = threading.Lock()
        self._snapshot = ("connect", 0, None)
        self.journal = None
        self.journal_error = False
        self.attempt = None
        if journal_root is not None:
            try:
                self.journal = ExtraJournal(journal_root)
            except (OSError, sqlite3.Error):
                self.journal_error = True

    def start(self, kind, url, output, *, allow_plaintext=False, credentials=None, digest_file=None, bearer=None):
        if self.active:
            raise ValueError("one extra transfer at a time")
        if self.journal_error:
            raise ValueError("optional transfer journal unavailable")
        if bearer is not None and kind != "https":
            raise ValueError("token only supported for HTTPS")
        if digest_file is not None and kind not in ("hls", "dash"):
            raise ValueError("digests only supported for media")
        validate_credentials(credentials)
        if credentials is not None and kind != "ftp":
            raise ValueError("credentials only supported for FTPS")
        if kind == "https":
            validate_bearer(url, bearer)
        elif kind in ("hls", "dash"):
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
        if self.journal is not None:
            try:
                self.attempt = self.journal.begin(kind, output)
            except (OSError, sqlite3.Error):
                self.journal_error = True
                raise ValueError("optional transfer journal unavailable") from None
        self.cancel_event.clear()
        self._report("connect", 0, None)
        self.active = True
        try:
            threading.Thread(target=self._run, args=(kind, url, output, allow_plaintext, credentials, digest_file, bearer), daemon=True).start()
        except RuntimeError:
            self.active = False
            self._record_result(("failed", 0))
            raise ValueError("cannot start transfer") from None

    def _run(self, kind, url, output, allow_plaintext, credentials, digest_file, bearer):
        try:
            if kind == "hls":
                count = download_hls(self.engine, url, output, max_tasks=2, cancel=self.cancel_event, progress=self._report, digest_file=digest_file)
            elif kind == "dash":
                count = download_dash(self.engine, url, output, cancel=self.cancel_event, progress=self._report, digest_file=digest_file)
            elif kind == "https":
                count = download_private(self.engine, url, output, bearer, cancel=self.cancel_event, progress=self._report)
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
        self._record_result(result)
        return result

    def _record_result(self, result):
        if self.journal is not None and self.attempt is not None:
            try:
                self.journal.finish(self.attempt, *result)
            except (OSError, sqlite3.Error, ValueError):
                self.journal_error = True
            self.attempt = None

    def history(self):
        if self.journal is None:
            return []
        try:
            return self.journal.history()
        except (OSError, sqlite3.Error):
            self.journal_error = True
            raise ValueError("history unavailable") from None

    def close(self):
        if self.journal is not None:
            self.journal.close()
            self.journal = None
