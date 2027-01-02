import os
import sys
import tempfile
import threading
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from media_dash import parse_mpd, assemble_mp4, download_dash
from http_server import DASH_MPD, DASH_INIT, DASH_SEG, build_server

BASE = "https://example.org/dash/index.mpd"


class DASHTest(unittest.TestCase):
    def test_parse_and_refusal(self):
        self.assertEqual(parse_mpd(DASH_MPD, BASE), ["https://example.org/dash/init.mp4", "https://example.org/dash/one.m4s"])
        for invalid in (
            DASH_MPD.replace(b'type="static"', b'type="dynamic"'),
            DASH_MPD.replace(b"<Representation>", b"<ContentProtection/><Representation>"),
            DASH_MPD.replace(b"one.m4s", b"https://other.example/one.m4s"),
            DASH_MPD.replace(b"one.m4s", b"one.m4s?token=x"),
            DASH_MPD.replace(b'<SegmentURL media=', b'<SegmentURL mediaRange="0-9" media='),
            b'<!DOCTYPE MPD [<!ENTITY a "x">]>' + DASH_MPD,
        ):
            with self.assertRaises(ValueError):
                parse_mpd(invalid, BASE)

    def test_assembly(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            init, segment, result = [root / name for name in ("init", "segment", "result")]
            init.write_bytes(DASH_INIT)
            segment.write_bytes(DASH_SEG)
            self.assertEqual(assemble_mp4([init, segment], result), len(DASH_INIT + DASH_SEG))
            self.assertEqual(result.read_bytes(), DASH_INIT + DASH_SEG)
            segment.write_bytes(b"bad")
            with self.assertRaises(ValueError):
                assemble_mp4([init, segment], root / "bad")

    @unittest.skipUnless(os.getenv("FAYLINK_TEST_MEDIA_DASH") == "1", "requires built engine")
    def test_real_engine(self):
        with build_server() as server, tempfile.TemporaryDirectory() as temp:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                suffix = ".exe" if os.name == "nt" else ""
                target = Path(temp) / "result.mp4"
                events = []
                self.assertEqual(download_dash(ROOT / f"target/debug/faylink{suffix}",
                    f"http://127.0.0.1:{server.server_port}/dash/index.mpd", target, timeout=30, progress=lambda *event: events.append(event)), len(DASH_INIT + DASH_SEG))
                self.assertEqual(target.read_bytes(), DASH_INIT + DASH_SEG)
                self.assertIn(("parts", 2, 2), events)
                self.assertEqual(events[-1], ("assemble", len(DASH_INIT + DASH_SEG), None))
            finally:
                server.shutdown()
                thread.join()

if __name__ == "__main__":
    unittest.main()
