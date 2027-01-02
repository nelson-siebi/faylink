"""Reproducible bounded multi-file transfer and foreground latency benchmark."""
import argparse
import hashlib
import json
import math
import re
import shutil
import subprocess
import tempfile
import threading
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

MIB = 1024 * 1024


def summary(values):
    ordered = sorted(values)
    if not ordered:
        return {"samples": 0}
    return {"samples": len(ordered), "p50_ms": round(ordered[math.ceil(len(ordered) * .50) - 1], 3),
            "p95_ms": round(ordered[math.ceil(len(ordered) * .95) - 1], 3), "max_ms": round(ordered[-1], 3)}


def run(binary, tasks=10, size_mib=2, parallel=3, rate_mib=4):
    size = size_mib * MIB
    if not 1 <= tasks <= 32 or not 1 <= size_mib <= 64 or not 1 <= parallel <= tasks or not 1 <= rate_mib <= 64:
        raise ValueError("invalid benchmark settings")
    blocks = [bytes((i,)) * MIB for i in range(1, tasks + 1)]
    digests = []
    for block in blocks:
        digest = hashlib.sha256()
        for _ in range(size_mib):
            digest.update(block)
        digests.append(digest.hexdigest())
    guard = threading.Lock()
    active = peak = 0

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def do_GET(self):
            nonlocal active, peak
            if self.path == "/ping":
                self.send_response(200)
                self.send_header("Content-Length", "2")
                self.end_headers()
                self.wfile.write(b"ok")
                return
            match = re.fullmatch(r"/file/(\d+)", self.path)
            bounds = re.fullmatch(r"bytes=(\d+)-(\d+)", self.headers.get("Range", ""))
            if not match or not bounds:
                self.send_error(400)
                return
            index, start, end = int(match[1]), int(bounds[1]), int(bounds[2])
            if not 1 <= index <= tasks or not 0 <= start <= end < size:
                self.send_error(416)
                return
            with guard:
                active += 1
                peak = max(peak, active)
            try:
                length = end - start + 1
                self.send_response(206)
                self.send_header("Content-Length", str(length))
                self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
                self.send_header("ETag", f'"concurrent-{index}-{size}"')
                self.end_headers()
                while length:
                    count = min(length, 65536)
                    self.wfile.write(blocks[index - 1][:count])
                    length -= count
            except OSError:
                self.close_connection = True
            finally:
                with guard:
                    active -= 1

        def log_message(self, *_):
            pass

    with tempfile.TemporaryDirectory() as work, ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        root = Path(work)
        if shutil.disk_usage(root).free < tasks * size * 2 + 64 * MIB:
            raise RuntimeError("insufficient disk space")
        base = f"http://127.0.0.1:{server.server_port}"
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        stop = threading.Event()
        samples = []
        failures = []

        def ping():
            start = time.perf_counter()
            with opener.open(base + "/ping", timeout=2) as response:
                if response.read(3) != b"ok":
                    raise RuntimeError("invalid ping response")
            return (time.perf_counter() - start) * 1000

        def foreground():
            while not stop.is_set() and len(samples) + len(failures) < 600:
                try:
                    samples.append(ping())
                except (OSError, RuntimeError):
                    failures.append(1)
                stop.wait(.1)

        worker = threading.Thread(target=foreground, daemon=True)
        try:
            idle = [ping() for _ in range(10)]
            manifest = root / "tasks.tsv"
            files = [root / f"{i}.bin" for i in range(1, tasks+1)]
            manifest.write_text("\n".join(
                f"{i:x}\t{base}/file/{i}\t{file}\t{root / 'state'}\t{digests[i-1]}"
                for i, file in enumerate(files, 1)) + "\n", encoding="utf-8")
            command = [str(binary.resolve()), "--max-tasks", str(parallel), "--rate-limit", str(rate_mib*MIB),
                       "--batch", str(manifest)]
            timing = root / "process.txt"
            if Path("/usr/bin/time").is_file():
                command = ["/usr/bin/time", "-f", "%M %U %S", "-o", str(timing)] + command
            worker.start()
            start = time.perf_counter()
            subprocess.run(command, check=True, timeout=240, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            elapsed = time.perf_counter() - start
            stop.set()
            worker.join(timeout=3)
            for file, expected in zip(files, digests):
                with file.open("rb") as stream:
                    assert hashlib.file_digest(stream, "sha256").hexdigest() == expected
                assert file.stat().st_size == size
            stats = {"tasks": tasks, "parallel_task_limit": parallel, "bytes": tasks*size,
                     "configured_payload_bytes_per_second": rate_mib*MIB, "wall_seconds": round(elapsed, 3),
                     "observed_payload_bytes_per_second": round(tasks*size/elapsed),
                     "peak_simultaneous_http_requests": peak, "idle_ping": summary(idle),
                     "loaded_ping": summary(samples), "ping_errors": len(failures), "all_digests_verified": True}
            if timing.exists():
                rss, user, system = timing.read_text().strip().split()
                stats.update(peak_rss_kib=int(rss), cpu_user_seconds=float(user), cpu_system_seconds=float(system))
            return stats
        finally:
            stop.set()
            if worker.is_alive():
                worker.join(timeout=3)
            server.shutdown()
            thread.join(timeout=5)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--faylink", type=Path, required=True)
    parser.add_argument("--tasks", type=int, default=10)
    parser.add_argument("--size-mib", type=int, default=2)
    parser.add_argument("--parallel", type=int, default=3)
    parser.add_argument("--rate-mib", type=int, default=4)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    report = json.dumps(run(args.faylink, args.tasks, args.size_mib, args.parallel, args.rate_mib), indent=2)
    print(report)
    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(report + "\n", encoding="utf-8")
