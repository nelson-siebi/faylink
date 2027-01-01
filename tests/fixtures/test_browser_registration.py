import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from register_browser import manifest, FIREFOX_ID


class BrowserRegistrationTest(unittest.TestCase):
    def test_exact_origin_only(self):
        with tempfile.TemporaryDirectory() as work:
            host = Path(work) / "host"
            host.write_bytes(b"fixture")
            value = manifest(host, "a" * 32)
            self.assertEqual(value["allowed_origins"], ["chrome-extension://" + "a" * 32 + "/"])
            self.assertEqual(value["path"], str(host.resolve()))
            with self.assertRaises(ValueError):
                manifest(host, "*")

    def test_firefox_exact_extension_only(self):
        with tempfile.TemporaryDirectory() as work:
            host = Path(work) / "host"
            host.write_bytes(b"fixture")
            value = manifest(host, FIREFOX_ID, "firefox")
            self.assertEqual(value["allowed_extensions"], [FIREFOX_ID])
            self.assertNotIn("allowed_origins", value)
            with self.assertRaises(ValueError):
                manifest(host, "*", "firefox")
