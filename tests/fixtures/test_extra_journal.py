import sqlite3
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from extra_journal import ExtraJournal, MAX_RECORDS
from extra_transfers import ExtraTransfers


class JournalTest(unittest.TestCase):
    def test_exclusive_recovery_and_no_false_completion(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            first = ExtraJournal(root)
            attempt = first.begin("hls", root / "result.ts")
            try:
                with self.assertRaises(sqlite3.Error):
                    ExtraJournal(root)
                self.assertEqual(first.history()[0]["state"], "running")
                (root / "result.ts").write_bytes(b"unknown origin")
            finally:
                first.close()
            recovered = ExtraJournal(root)
            try:
                row = recovered.history()[0]
                self.assertEqual(row["id"], attempt)
                self.assertEqual(row["state"], "interrupted")
                self.assertEqual(row["bytes"], 0)
                self.assertEqual((root / "result.ts").read_bytes(), b"unknown origin")
                for i in range(MAX_RECORDS + 5):
                    item = recovered.begin("ftp", root / f"{i}.bin")
                    recovered.finish(item, "completed", i)
                self.assertEqual(len(recovered.history()), MAX_RECORDS)
            finally:
                recovered.close()

    @patch("extra_transfers.download_ftp", return_value=4)
    def test_credentials_and_source_not_persisted(self, ftp):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            lane = ExtraTransfers("engine", root / "journal")
            try:
                lane.start("ftp", "ftps://example.org/private-source", root / "output",
                           credentials=("fixture-user", "fixture-secret"))
                until = time.monotonic() + 3
                result = None
                while result is None and time.monotonic() < until:
                    result = lane.poll()
                    time.sleep(.01)
                self.assertEqual(result, ("completed", 4))
                self.assertEqual(lane.history()[0]["state"], "completed")
                self.assertEqual(lane.history()[0]["bytes"], 4)
                self.assertEqual(set(lane.history()[0]), {"id", "kind", "destination", "state", "bytes", "updated"})
                for path in (root / "journal").glob("*.sqlite*"):
                    raw = path.read_bytes()
                    for secret in (b"private-source", b"fixture-secret", b"fixture-user"):
                        self.assertNotIn(secret, raw)
            finally:
                lane.close()


if __name__ == "__main__":
    unittest.main()
