#!/usr/bin/env python3
"""Verify identical bytes and compare local end-to-end wall time, not WAN speeds."""
import argparse
import hashlib
import json
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import threading
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tests" / "fixtures"))
from http_server import DATA, build_server  # noqa: E402

SIZE = 8 * 1024 * 1024
EXPECTED = hashlib.sha256(DATA * 1024).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--faylink", type=Path)
    parser.add_argument("--repeats", type=int, default=3, choices=range(1, 11))
    parser.add_argument("--aria2", default=shutil.which("aria2c"))
    parser.add_argument("--external-label", default="external")
    parser.add_argument("--external-command", nargs="+",
                        help="foreground command with literal {url} and {destination} placeholders")
    args = parser.parse_args()
    clients = [("python-urllib", [sys.executable, str(Path(__file__).with_name("python_client.py").resolve()), "{url}", "{destination}"])]
    if args.faylink:
        binary = args.faylink.resolve(strict=True)
        for label, flags in (
            ("faylink-adaptive", []),
            ("faylink-fixed", ["--fixed-workers"]),
            ("faylink-checkpoint-64k", ["--fixed-workers", "--checkpoint-bytes", "65536"]),
        ):
            clients.append((label, [str(binary), "--no-retry", *flags, "1",
                                    "{url}", "{destination}", "{workspace}"]))
    if args.aria2:
        clients.append(("aria2", [args.aria2, "--file-allocation=none",
                                  "--allow-overwrite=false", "--auto-file-renaming=false",
                                  "--max-connection-per-server=8", "--split=8", "--min-split-size=1M",
                                  "--summary-interval=0", "--console-log-level=warn",
                                  "--dir={parent}", "--out={name}", "{url}"]))
    if args.external_command:
        clients.append((args.external_label, args.external_command))
    rows = []
    with build_server() as server, tempfile.TemporaryDirectory() as tmp:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        url = f"http://127.0.0.1:{server.server_port}/bench"
        try:
            for index in range(args.repeats):
                order = clients[index % len(clients):] + clients[:index % len(clients)]
                for label, command in order:
                    folder = Path(tmp) / str(len(rows))
                    folder.mkdir()
                    destination = folder / "download.bin"
                    values = {"url": url, "destination": str(destination),
                              "workspace": str(folder / "state"), "parent": str(folder),
                              "name": destination.name}
                    argv = [arg.format(**values) for arg in command]
                    metrics_file = folder / "metrics.txt"
                    gnu_time = Path("/usr/bin/time")
                    measured = platform.system() == "Linux" and gnu_time.is_file()
                    if measured:
                        argv = [str(gnu_time), "-f", "%M %U %S", "-o", str(metrics_file), *argv]
                    start = time.perf_counter()
                    subprocess.run(argv, check=True, timeout=120,
                                   stdout=subprocess.PIPE, stderr=subprocess.PIPE)
                    seconds = time.perf_counter() - start
                    metrics = {}
                    if measured:
                        rss, user, system = metrics_file.read_text().strip().split()
                        metrics = {"peak_rss_kib": int(rss), "cpu_user_seconds": float(user),
                                   "cpu_system_seconds": float(system)}
                    digest = hashlib.sha256(destination.read_bytes()).hexdigest()
                    if destination.stat().st_size != SIZE or digest != EXPECTED:
                        raise RuntimeError(f"{label} produced incorrect bytes")
                    rows.append({"client": label, "repeat": index + 1,
                                 "bytes": SIZE, "seconds": round(seconds, 6),
                                 "mib_per_second": round(SIZE / 1048576 / seconds, 3),
                                 "sha256": digest, **metrics})
        finally:
            server.shutdown()
            thread.join(timeout=5)
    print(json.dumps({"environment": platform.platform(), "fixture": "loopback synthetic 8 MiB",
                      "note": "end-to-end wall time; includes startup/disk work; durability policies differ",
                      "excluded": ([] if args.aria2 else ["aria2 unavailable"]) + ([] if args.external_command else ["IDM/external client not supplied"]),
                      "results": rows}, indent=2))


if __name__ == "__main__":
    main()
