import os
import sys
import tempfile
import threading
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from media_hls import parse_playlist, assemble_ts, download_hls

BASE = "https://example.org/vod/list.m3u8"
CLEAR = b"#EXTM3U\n#EXT-X-VERSION:3\n#EXTINF:5,\na.ts\n#EXTINF:5,\nb.ts\n#EXT-X-ENDLIST\n"


class MediaHLSTest(unittest.TestCase):
    def test_clear_vod_and_rejections(self):
        self.assertEqual(parse_playlist(CLEAR, BASE), ["https://example.org/vod/a.ts", "https://example.org/vod/b.ts"])
        for bad in (
            CLEAR.replace(b"#EXTINF:5,", b"#EXT-X-KEY:METHOD=AES-128,URI=\"key\"\n#EXTINF:5,", 1),
            CLEAR.replace(b"#EXTINF:5,", b"#EXT-X-STREAM-INF:BANDWIDTH=1", 1),
            CLEAR.replace(b"#EXT-X-ENDLIST", b""),
            CLEAR.replace(b"a.ts", b"https://other.example/a.ts"),
            CLEAR.replace(b"a.ts", b"a.ts?token=x"),
            CLEAR.replace(b"a.ts", b"a.m4s"),
            CLEAR.replace(b"#EXTINF:5,", b"#EXT-X-BYTERANGE:188@0\n#EXTINF:5,", 1),
        ):
            with self.assertRaises(ValueError):
                parse_playlist(bad, BASE)
        with self.assertRaises(ValueError):
            parse_playlist(CLEAR, BASE, max_segments=1)

    def test_packet_assembly_and_limit(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            a, b = root / "a.ts", root / "b.ts"
            a.write_bytes(b"\x47" + b"a" * 187)
            b.write_bytes(b"\x47" + b"b" * 187)
            target = root / "result"
            self.assertEqual(assemble_ts([a, b], target), 376)
            self.assertEqual(target.read_bytes(), a.read_bytes() + b.read_bytes())
            with self.assertRaises(ValueError):
                assemble_ts([a, b], root / "limited", max_output=188)
            b.write_bytes(b"x" * 188)
            with self.assertRaises(ValueError):
                assemble_ts([a, b], root / "invalid")

    @unittest.skipUnless(os.getenv("FAYLINK_TEST_MEDIA_HLS") == "1", "requires built engine")
    def test_real_engine_clear_vod(self):
        from http_server import build_server, HLS_A, HLS_B
        with build_server() as server, tempfile.TemporaryDirectory() as work:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                suffix = ".exe" if os.name == "nt" else ""
                engine = ROOT / f"target/debug/faylink{suffix}"
                output = Path(work) / "result.ts"
                events = []
                count = download_hls(engine, f"http://127.0.0.1:{server.server_port}/hls/index.m3u8",
                                     output, timeout=30, progress=lambda *event: events.append(event))
                self.assertEqual(count, len(HLS_A + HLS_B))
                self.assertEqual(output.read_bytes(), HLS_A + HLS_B)
                self.assertIn(("parts", 2, 2), events)
                self.assertEqual(events[-1], ("assemble", count, None))
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    unittest.main()
