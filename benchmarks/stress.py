"""Large bounded-memory loopback transfer with a deterministic connection cut."""
import argparse
import hashlib
import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import pathlib
import re
import shutil
import socket
import subprocess
import tempfile
import threading
import time

BLOCK = bytes(range(256)) * 4096
MIB = len(BLOCK)


def run(binary, size_mib):
    size = size_mib * MIB
    expected = hashlib.sha256()
    for _ in range(size_mib):
        expected.update(BLOCK)
    digest = expected.hexdigest()
    lock = threading.Lock()
    cut = False

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def do_GET(self):
            nonlocal cut
            raw = self.headers.get("Range")
            match = re.fullmatch(r"bytes=(\d+)-(\d+)", raw or "")
            if not match:
                self.send_error(400)
                return
            start, end = map(int, match.groups())
            if not (0 <= start <= end < size):
                self.send_error(416)
                return
            length = end - start + 1
            self.send_response(206)
            self.send_header("Content-Length", str(length))
            self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
            self.send_header("ETag", f'"stress-{size}"')
            self.end_headers()
            if length == 1:
                self.wfile.write(BLOCK[start % MIB:start % MIB + 1])
                return
            with lock:
                interrupt = not cut
                cut = True
            limit = min(length // 2, 4 * MIB) if interrupt else length
            sent = 0
            try:
                while sent < limit:
                    offset = (start + sent) % MIB
                    count = min(limit - sent, MIB - offset)
                    self.wfile.write(BLOCK[offset:offset + count])
                    sent += count
                    time.sleep(0.001)
                if interrupt:
                    self.wfile.flush()
                    time.sleep(0.15)
                    self.close_connection = True
                    self.connection.shutdown(socket.SHUT_WR)
            except (BrokenPipeError, ConnectionResetError, OSError):
                self.close_connection = True

        def log_message(self, *_):
            pass

    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        root = pathlib.Path(tmp)
        if shutil.disk_usage(root).free < size * 2 + 256 * MIB:
            raise RuntimeError("Insufficient disk space for stress test")
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        output = root / "large.bin"
        url = f"http://127.0.0.1:{server.server_port}/large"
        try:
            before = time.perf_counter()
            result = subprocess.run(
                [str(binary.resolve()), "--fixed-workers", "--checkpoint-bytes", str(MIB),
                 "1", url, str(output), str(root / "state"), digest],
                text=True, capture_output=True, timeout=600, check=True,
            )
            elapsed = time.perf_counter() - before
            actual = hashlib.sha256()
            with output.open("rb") as file:
                while chunk := file.read(MIB):
                    actual.update(chunk)
            assert output.stat().st_size == size and actual.hexdigest() == digest
            assert cut
            resumed = re.search(r"(\d+) resumed,", result.stdout)
            attempts = re.search(r"attempts (\d+)", result.stdout)
            assert resumed and int(resumed.group(1)) > 0
            assert attempts and int(attempts.group(1)) >= 2
            print(json.dumps({"bytes": size, "seconds": elapsed, "sha256": digest,
                              "connection_cut": cut, "cli": result.stdout.strip()}, indent=2))
        finally:
            server.shutdown()
            thread.join(timeout=5)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--faylink", type=pathlib.Path, required=True)
    parser.add_argument("--size-mib", type=int, default=2048, choices=range(16, 4097))
    args = parser.parse_args()
    run(args.faylink, args.size_mib)
