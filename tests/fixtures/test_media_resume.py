import hashlib
import os
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from media_hls import batch_fetch, download_hls
from media_resume import load_digests, media_workspace


class ResumeTest(unittest.TestCase):
    def test_digest_bound_cache_and_tamper(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            output = root / "video.ts"
            src = "https://example.org/list.m3u8"
            resources = ["https://example.org/1.ts", "https://example.org/2.ts"]
            data = [b"first", b"second"]
            hashes = [hashlib.sha256(x).hexdigest() for x in data]
            digest_file = root / "hashes.txt"
            digest_file.write_text("\n".join(hashes))
            with media_workspace(output, src, resources, digest_file) as (cache, expected):
                self.assertEqual(expected, hashes)
                for i, value in enumerate(data):
                    (cache / f"{i:06}.part").write_bytes(value)
                with self.assertRaises(ValueError):
                    with media_workspace(output, src, resources, digest_file):
                        pass
            with media_workspace(output, src, resources, digest_file) as (cache, expected):
                with patch("media_hls.subprocess.Popen") as engine:
                    parts = batch_fetch("unused", resources, cache, max_tasks=1, timeout=2, digests=expected)
                    engine.assert_not_called()
                    self.assertEqual([p.read_bytes() for p in parts], data)
                parts[1].write_bytes(b"changed")
                with self.assertRaises(ValueError):
                    batch_fetch("unused", resources, cache, max_tasks=1, timeout=2, digests=expected)
            with self.assertRaises(ValueError):
                with media_workspace(output, src, resources[::-1], digest_file):
                    pass
            self.assertNotIn(b"example.org", (cache / "binding.sha256").read_bytes())
            with self.assertRaises(ValueError):
                load_digests(digest_file, 1)

    @unittest.skipUnless(os.getenv("FAYLINK_TEST_MEDIA_HLS") == "1", "requires built engine")
    def test_reuses_verified_first_fragment_and_downloads_second(self):
        from http_server import build_server, HLS_A, HLS_B
        with build_server() as server, tempfile.TemporaryDirectory() as work:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                root = Path(work)
                base = f"http://127.0.0.1:{server.server_port}/hls/"
                url = base + "index.m3u8"
                output = root / "result.ts"
                digest_file = root / "hashes.txt"
                digest_file.write_text("\n".join(hashlib.sha256(x).hexdigest() for x in (HLS_A, HLS_B)))
                with media_workspace(output, url, [base+"a.ts", base+"b.ts"], digest_file) as (cache, _):
                    (cache / "000000.part").write_bytes(HLS_A)
                extension = ".exe" if os.name == "nt" else ""
                self.assertEqual(download_hls(ROOT / f"target/debug/faylink{extension}", url, output,
                                               digest_file=digest_file, timeout=30), len(HLS_A + HLS_B))
                self.assertEqual(output.read_bytes(), HLS_A + HLS_B)
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    unittest.main()
