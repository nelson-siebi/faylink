"""Optional anonymous FTP / authenticated explicit FTPS transfer candidate."""
import argparse
import ftplib
import getpass
import sys
import warnings
import os
import ssl
import tempfile
import time
from pathlib import Path
from urllib.parse import unquote, urlsplit

from local_catalog import validate_new_destination

MAX_BYTES = 16 * 1024**3


def parse_source(url):
    if not url or len(url) > 8192 or not url.isascii() or any(ord(c) <= 32 or ord(c) == 127 for c in url):
        raise ValueError("invalid URL")
    parsed = urlsplit(url)
    if parsed.scheme not in ("ftp", "ftps") or not parsed.hostname or parsed.username is not None or parsed.password is not None or "?" in url or "#" in url:
        raise ValueError("only direct FTP or explicit FTPS without URL credentials")
    path = unquote(parsed.path, errors="strict")
    if not path.startswith("/") or path.endswith("/") or any(ord(c) < 32 or ord(c) == 127 for c in path):
        raise ValueError("invalid remote file")
    port = parsed.port or 21
    if not 1 <= port <= 65535:
        raise ValueError("invalid port")
    return parsed.scheme, parsed.hostname, port, path


def validate_credentials(credentials):
    if credentials is None:
        return
    if not isinstance(credentials, tuple) or len(credentials) != 2:
        raise ValueError("invalid credentials")
    for value in credentials:
        if not isinstance(value, str) or not value or len(value.encode("utf-8")) > 1024 or any(ord(c) < 32 or ord(c) == 127 for c in value):
            raise ValueError("invalid credentials")


class FTPTransferError(OSError):
    """Sanitized protocol failure; server response text is never exposed."""


def download_ftp(url, output, *, max_bytes=MAX_BYTES, timeout=1800, allow_plaintext=False, cancel=None, credentials=None, progress=None):
    def check_cancel():
        if cancel is not None and cancel.is_set():
            raise InterruptedError("cancelled")
    check_cancel()
    scheme, host, port, source = parse_source(url)
    validate_credentials(credentials)
    if scheme != "ftps" and credentials is not None:
        raise ValueError("credentials require FTPS")
    if scheme == "ftp" and not allow_plaintext:
        raise ValueError("plaintext requires explicit opt-in")
    output = validate_new_destination(output)
    if not 1 <= max_bytes <= MAX_BYTES or not 1 <= timeout <= 86400:
        raise ValueError("invalid limits")
    deadline = time.monotonic() + timeout
    client = (ftplib.FTP_TLS(context=ssl.create_default_context(), timeout=min(timeout, 15))
              if scheme == "ftps" else ftplib.FTP(timeout=min(timeout, 15)))
    try:
        if progress:
            progress("connect", 0, None)
        client.connect(host, port)
        check_cancel()
        client.login(*(credentials or ("anonymous", "anonymous@invalid")))
        check_cancel()
        if scheme == "ftps":
            client.prot_p()  # Require encrypted data; no fallback.
        check_cancel()
        if progress:
            progress("receive", 0, None)
        client.set_pasv(True)
        client.trust_server_pasv_ipv4_address = False
        with tempfile.TemporaryDirectory(prefix=".faylink-ftp-", dir=output.parent) as directory:
            staged = Path(directory) / "download"
            count = 0
            with staged.open("xb") as stream:
                def receive(block):
                    nonlocal count
                    check_cancel()
                    if time.monotonic() > deadline:
                        raise TimeoutError("transfer deadline")
                    if count + len(block) > max_bytes:
                        raise ValueError("file size limit")
                    stream.write(block)
                    count += len(block)
                    if progress:
                        progress("receive", count, None)
                client.retrbinary("RETR " + source, receive, blocksize=64 * 1024)
                if time.monotonic() > deadline:
                    raise TimeoutError("transfer deadline")
                stream.flush()
                os.fsync(stream.fileno())
            check_cancel()
            os.link(staged, output)
            return count
    except InterruptedError:
        raise
    except ftplib.all_errors:
        raise FTPTransferError("FTP transfer failed") from None
    finally:
        client.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source")
    parser.add_argument("output", type=Path)
    parser.add_argument("--max-bytes", type=int, default=MAX_BYTES)
    parser.add_argument("--timeout", type=int, default=1800)
    parser.add_argument("--allow-plaintext-ftp", action="store_true")
    parser.add_argument("--authenticate", action="store_true", help="prompt privately for FTPS credentials in a terminal")
    args = parser.parse_args()
    try:
        credentials = None
        if args.authenticate:
            if parse_source(args.source)[0] != "ftps" or not sys.stdin.isatty() or not sys.stderr.isatty():
                raise ValueError("authenticated FTPS requires a private interactive terminal")
            with warnings.catch_warnings():
                warnings.simplefilter("error", getpass.GetPassWarning)
                try:
                    credentials = (getpass.getpass("FTPS user: "), getpass.getpass("FTPS password: "))
                except getpass.GetPassWarning:
                    raise ValueError("private terminal input unavailable") from None
        count = download_ftp(args.source, args.output, max_bytes=args.max_bytes, timeout=args.timeout,
                             allow_plaintext=args.allow_plaintext_ftp, credentials=credentials)
        print("Bytes transferred:", count)
    except (OSError, ValueError, ftplib.Error):
        parser.exit(1, "FTP transfer refused or failed; verify authorization, URL, TLS and destination.\n")


if __name__ == "__main__":
    main()
