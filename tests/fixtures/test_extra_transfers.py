import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from extra_transfers import ExtraTransfers


class ExtraTransfersTest(unittest.TestCase):
    def wait_result(self, lane):
        deadline = time.monotonic() + 3
        while time.monotonic() < deadline:
            result = lane.poll()
            if result:
                return result
            time.sleep(.01)
        self.fail("missing transfer result")

    @patch("extra_transfers.download_hls")
    def test_bounded_cancel_and_reuse(self, hls):
        def task(engine, url, dest, *, max_tasks, cancel, progress, digest_file):
            self.assertEqual(max_tasks, 2)
            progress("parts", 1, 2)
            if cancel.wait(2):
                raise InterruptedError()
            raise AssertionError("cancellation not received")
        hls.side_effect = task
        with tempfile.TemporaryDirectory() as work:
            dest = Path(work) / "video.ts"
            lane = ExtraTransfers("engine")
            lane.start("hls", "https://example.org/index.m3u8", dest)
            with self.assertRaises(ValueError):
                lane.start("hls", "https://example.org/index.m3u8", dest)
            lane.cancel()
            self.assertEqual(self.wait_result(lane), ("cancelled", 0))
            self.assertFalse(lane.active)
            self.assertFalse(dest.exists())
            hls.side_effect = None
            hls.return_value = 188
            lane.start("hls", "https://example.org/index.m3u8", dest)
            self.assertEqual(self.wait_result(lane), ("completed", 188))

    @patch("extra_transfers.download_ftp")
    def test_latest_progress_is_bounded_and_real(self, ftp):
        ready, finish = threading.Event(), threading.Event()

        def run(url, output, *, progress, **kwargs):
            for count in range(1000):
                progress("receive", count, None)
            ready.set()
            finish.wait(3)
            return 999

        ftp.side_effect = run
        with tempfile.TemporaryDirectory() as work:
            lane = ExtraTransfers("engine")
            lane.start("ftp", "ftps://example.org/file", Path(work) / "file")
            try:
                self.assertTrue(ready.wait(2))
                self.assertEqual(lane.snapshot(), ("receive", 999, None))
            finally:
                finish.set()
            self.assertEqual(self.wait_result(lane), ("completed", 999))

    def test_preflight(self):
        with tempfile.TemporaryDirectory() as work:
            lane = ExtraTransfers("engine")
            output = Path(work) / "file.ts"
            for source, kind in (("ftp://example.org/a", "ftp"),
                                 ("https://example.org/a?secret=x", "hls"),
                                 ("https://example.org/a", "unknown")):
                with self.assertRaises(ValueError):
                    lane.start(kind, source, output)
            self.assertFalse(lane.active)


if __name__ == "__main__":
    unittest.main()
