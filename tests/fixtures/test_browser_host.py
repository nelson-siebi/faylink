"""Native-message process fixture with isolated user profile; no browser required."""
import json
import os
import struct
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


@unittest.skipUnless(os.getenv("FAYLINK_TEST_BROWSER_HOST") == "1", "requires built native host")
class NativeHostTest(unittest.TestCase):
    def test_bounded_single_pending_proposal(self):
        with tempfile.TemporaryDirectory() as work:
            inbox = Path(work) / ".faylink" / "browser-inbox"
            inbox.mkdir(parents=True)
            env = dict(os.environ, HOME=work, USERPROFILE=work)
            suffix = ".exe" if os.name == "nt" else ""
            binary = ROOT / f"target/debug/faylink-browser-host{suffix}"

            def send(value):
                data = json.dumps(value).encode()
                result = subprocess.run([str(binary)], input=struct.pack("=I", len(data)) + data,
                                        capture_output=True, env=env, check=True, timeout=5)
                count, = struct.unpack("=I", result.stdout[:4])
                self.assertEqual(count, len(result.stdout[4:]))
                return json.loads(result.stdout[4:])

            self.assertFalse(send({"url": "https://example.org/file?secret=x"})["ok"])
            self.assertTrue(send({"url": "https://example.org/file"})["ok"])
            self.assertFalse(send({"url": "https://example.org/second"})["ok"])
            self.assertEqual((inbox / "pending").read_text(), "https://example.org/file")
            (inbox / "pending").unlink()
            self.assertTrue(send({"url": "https://example.org/second"})["ok"])

if __name__ == "__main__":
    unittest.main()
