"""Optional anonymous FTP / explicit FTPS transfer candidate."""
import argparse
import ftplib
import os
import ssl
import tempfile
import time
from pathlib import Path
from urllib.parse import unquote, urlsplit

from local_catalog import validate_file_name

MAX_BYTES = 16 * 1024**3


def parse_source(url):
    if not url or len(url) > 8192 or not url.isascii() or any(ord(c) <= 32 or ord(c) == 127 for c in url):
        raise ValueError("invalid URL")
    parsed = urlsplit(url)
    if parsed.scheme not in ("ftp", "ftps") or not parsed.hostname or parsed.username is not None or parsed.password is not None or "?" in url or "#" in url:
        raise ValueError("only anonymous direct FTP or explicit FTPS")
    path = unquote(parsed.path, errors="strict")
    if not path.startswith("/") or path.endswith("/") or any(ord(c) < 32 or ord(c) == 127 for c in path):
        raise ValueError("invalid remote file")
    port = parsed.port or 21
    if not 1 <= port <= 65535:
        raise ValueError("invalid port")
    return parsed.scheme, parsed.hostname, port, path


def download_ftp(url, output, *, max_bytes=MAX_BYTES, timeout=1800, allow_plaintext=False, cancel=None):
    def check_cancel():
        if cancel is not None and cancel.is_set():
            raise InterruptedError("cancelled")
    check_cancel()
    scheme, host, port, source = parse_source(url)
    if scheme == "ftp" and not allow_plaintext:
        raise ValueError("plaintext requires explicit opt-in")
    output = Path(output).absolute()
    validate_file_name(output.name, windows=os.name == "nt")
    if output.exists() or output.is_symlink() or not output.parent.is_dir():
        raise ValueError("choose a new destination")
    if not 1 <= max_bytes <= MAX_BYTES or not 1 <= timeout <= 86400:
        raise ValueError("invalid limits")
    deadline = time.monotonic() + timeout
    client = (ftplib.FTP_TLS(context=ssl.create_default_context(), timeout=min(timeout, 15))
              if scheme == "ftps" else ftplib.FTP(timeout=min(timeout, 15)))
    try:
        client.connect(host, port)
        check_cancel()
        client.login("anonymous", "anonymous@invalid")
        if scheme == "ftps":
            client.prot_p()  # Require encrypted data; no fallback.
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
                client.retrbinary("RETR " + source, receive, blocksize=64 * 1024)
                if time.monotonic() > deadline:
                    raise TimeoutError("transfer deadline")
                stream.flush()
                os.fsync(stream.fileno())
            check_cancel()
            os.link(staged, output)
            return count
    finally:
        client.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source")
    parser.add_argument("output", type=Path)
    parser.add_argument("--max-bytes", type=int, default=MAX_BYTES)
    parser.add_argument("--timeout", type=int, default=1800)
    parser.add_argument("--allow-plaintext-ftp", action="store_true")
    args = parser.parse_args()
    try:
        count = download_ftp(args.source, args.output, max_bytes=args.max_bytes, timeout=args.timeout,
                             allow_plaintext=args.allow_plaintext_ftp)
        print("Bytes transferred:", count)
    except (OSError, ValueError, ftplib.Error):
        parser.exit(1, "FTP transfer refused or failed; verify authorization, URL, TLS and destination.\n")


if __name__ == "__main__":
    main()
