"""Opt-in real Windows host integration test, run by Windows CI."""
import json
import os
import struct
import subprocess
import tempfile
import time
import unittest
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def exact(stream, size):
    result = bytearray()
    while len(result) < size:
        chunk = stream.read(size - len(result))
        if not chunk:
            raise EOFError("private stream ended")
        result.extend(chunk)
    return bytes(result)


def exchange(stream, token, command):
    data = json.dumps(
        dict(version=1, request_id=1, token=token.hex(), command=command)
    ).encode()
    stream.write(struct.pack(">I", len(data)) + data)
    size = struct.unpack(">I", exact(stream, 4))[0]
    if not 0 < size <= 262144:
        raise ValueError("invalid private frame")
    return json.loads(exact(stream, size))


@unittest.skipUnless(os.name == "nt" and os.getenv("FAYLINK_TEST_WINDOWS_HOST") == "1",
                     "opt-in Windows integration")
class WindowsHostTest(unittest.TestCase):
    def test_disconnect_and_reconnect(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            name = "faylink-test-" + uuid.uuid4().hex
            manifest = root / "authorized.tsv"
            manifest.write_text(
                f"1\thttp://127.0.0.1:1/file\t{root / 'out.bin'}\t{root / 'state'}\n",
                encoding="utf-8",
            )
            process = subprocess.Popen(
                ["pwsh", "-NoProfile", "-File", str(ROOT / "scripts/windows-host.ps1"),
                 "-Executable", str(ROOT / "target/debug/faylink.exe"),
                 "-Manifest", str(manifest), "-PipeName", name,
                 "-MaxTasks", "1", "-OperationSeconds", "5", "-IdleSeconds", "3"],
                stdout=subprocess.DEVNULL,
            )
            try:
                def connect():
                    expires = time.monotonic() + 15
                    while time.monotonic() < expires:
                        if process.poll() is not None:
                            self.fail(f"host exited: {process.returncode}")
                        try:
                            return open(chr(92) * 2 + "." + chr(92) + "pipe" + chr(92) + name, "r+b", buffering=0)
                        except OSError:
                            time.sleep(0.05)
                    self.fail("host did not create pipe")

                with connect() as stream:
                    token = exact(stream, 32)
                    self.assertEqual(exchange(stream, token, {"op": "list"})["status"], "ok")
                    denied = exchange(stream, token, {"op": "submit", "task": "f" * 32})
                    self.assertEqual(denied["code"], "source_rejected")
                with connect() as stream:
                    self.assertEqual(exact(stream, 32), token)
                    self.assertEqual(exchange(stream, token, {"op": "list"})["status"], "ok")
                self.assertEqual(process.wait(timeout=15), 0)
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()


if __name__ == "__main__":
    unittest.main()
