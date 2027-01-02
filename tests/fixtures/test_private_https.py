import json
import os
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from private_https import validate_bearer, download_private
from extra_journal import ExtraJournal


class PrivateHttpsTest(unittest.TestCase):
    def test_preflight_and_pipe_only(self):
        for url, token in (("http://example.org/file", "abc"), ("https://example.org/file?x=1", "abc"),
                           ("https://example.org/file", "abc\r\n"), ("https://u:p@example.org/file", "abc")):
            with self.assertRaises(ValueError):
                validate_bearer(url, token)
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            engine, output = root / "engine", root / "out"
            engine.touch()
            with patch("private_https.subprocess.Popen") as popen:
                child = popen.return_value.__enter__.return_value
                child.poll.return_value = 0
                child.returncode = 0
                def write(data):
                    self.assertEqual(json.loads(data)["token"], "fixture-token")
                    output.write_bytes(b"test")
                child.stdin.write.side_effect = write
                self.assertEqual(download_private(engine, "https://example.org/file", output, "fixture-token"), 4)
                self.assertEqual(popen.call_args.args[0], [str(engine), "--private-bearer-stdio"])
                self.assertNotIn("fixture-token", repr(popen.call_args.kwargs))

    def test_existing_journal_migrates_without_loss(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            with sqlite3.connect(root / "history.sqlite") as db:
                db.execute("CREATE TABLE attempts (id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL CHECK(kind IN ('hls','dash','ftp')), destination TEXT NOT NULL, state TEXT NOT NULL, bytes INTEGER NOT NULL, updated INTEGER NOT NULL)")
                db.execute("INSERT INTO attempts VALUES(1,'ftp','existing','completed',4,0)")
            db.close()
            journal = ExtraJournal(root)
            try:
                item = journal.begin("https", root / "private")
                journal.finish(item, "completed", 5)
                self.assertEqual([x["kind"] for x in journal.history()], ["https", "ftp"])
            finally:
                journal.close()

    @unittest.skipUnless(os.getenv("FAYLINK_TEST_MEDIA_HLS") == "1", "requires built engine")
    def test_engine_refuses_plaintext_without_exposing_token(self):
        with tempfile.TemporaryDirectory() as folder:
            destination = Path(folder) / "result"
            suffix = ".exe" if os.name == "nt" else ""
            result = subprocess.run([str(ROOT / f"target/debug/faylink{suffix}"), "--private-bearer-stdio"],
                                    input=json.dumps({"url":"http://127.0.0.1:1/file", "token":"fixture-token",
                                                      "destination":str(destination)}), text=True, capture_output=True, timeout=10)
            self.assertNotEqual(result.returncode, 0)
            self.assertNotIn("fixture-token", result.stdout + result.stderr)
            self.assertFalse(destination.exists())


if __name__ == "__main__":
    unittest.main()
