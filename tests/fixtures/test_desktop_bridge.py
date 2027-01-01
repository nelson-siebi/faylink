"""Real process-level desktop bridge integration; opt-in in hosted CI."""
import json
import os
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SUFFIX = ".exe" if os.name == "nt" else ""


@unittest.skipUnless(os.getenv("FAYLINK_TEST_DESKTOP_BRIDGE") == "1", "requires built bridge")
class DesktopBridgeTest(unittest.TestCase):
    def test_real_transfer_and_redacted_view(self):
        fixture = subprocess.Popen(
            ["python", str(ROOT / "tests/fixtures/http_server.py"), "--port", "0"],
            stdout=subprocess.PIPE, text=True,
        )
        try:
            base = fixture.stdout.readline().strip()
            with tempfile.TemporaryDirectory() as work:
                root = Path(work)
                manifest = root / "tasks.tsv"
                destination = root / "result.bin"
                manifest.write_text("", encoding="utf-8")
                bridge = subprocess.Popen(
                    [str(ROOT / f"target/debug/faylink-desktop-bridge{SUFFIX}"),
                     str(ROOT / f"target/debug/faylink{SUFFIX}"),
                     str(manifest), str(root / "queue"), "1"],
                    stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
                    encoding="utf-8",
                )
                try:
                    def call(command):
                        bridge.stdin.write(json.dumps(command) + "\n")
                        bridge.stdin.flush()
                        line = bridge.stdout.readline(1024 * 1024 + 1)
                        self.assertTrue(line.endswith("\n"))
                        self.assertNotIn("not-in-view", line)
                        self.assertNotIn(str(destination), line)
                        return json.loads(line)

                    view = call({"op": "refresh"})
                    self.assertTrue(view["ok"])
                    self.assertEqual(view["protocol"], 2)
                    self.assertEqual(view["rows"], [])
                    # Authorize after the engine has started, with a complete
                    # atomic replacement. This must not require a restart.
                    replacement = root / "replacement.tsv"
                    replacement.write_text(
                        f"1\t{base}/file?secret=not-in-view\t{destination}\t{root / 'state'}\n",
                        encoding="utf-8",
                    )
                    os.replace(replacement, manifest)
                    view = call({"op": "submit", "task": "1"})
                    self.assertTrue(view["ok"])
                    expires = time.monotonic() + 15
                    while view["rows"][0]["state"] != "Completed":
                        self.assertLess(time.monotonic(), expires)
                        time.sleep(0.05)
                        view = call({"op": "refresh", "task": "1"})
                        self.assertTrue(view["ok"])
                    self.assertEqual(view["rows"][0]["bytes"], "8192")
                    self.assertEqual(destination.read_bytes(), bytes(range(256)) * 32)
                    bridge.stdin.write('{"op":"shutdown"}\n')
                    bridge.stdin.flush()
                    self.assertEqual(bridge.wait(timeout=20), 0)
                finally:
                    if bridge.poll() is None:
                        bridge.kill()
                        bridge.wait()
                    bridge.stdin.close()
                    bridge.stdout.close()
        finally:
            fixture.kill()
            fixture.wait()
            fixture.stdout.close()


if __name__ == "__main__":
    unittest.main()
