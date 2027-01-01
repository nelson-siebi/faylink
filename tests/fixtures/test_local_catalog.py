import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from local_catalog import add_download, catalog, validate_url, validate_file_name, revoke_download, session_tasks, validate_session_url, take_browser_proposal


class CatalogTest(unittest.TestCase):
    def test_create_and_preserve_previous_entries(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            path = root / "tasks.tsv"
            path.write_bytes(b"")
            first = add_download(path, "https://example.org/a", root / "a", root / "work")
            second = add_download(path, "http://example.org/b", root / "b", root / "work")
            self.assertNotEqual(first, second)
            self.assertEqual(catalog(path), {first: "a", second: "b"})
            self.assertIn(str((root / "work").resolve() / first), path.read_text())

    def test_reject_secrets_controls_and_existing_file(self):
        for url in ("file:///tmp/test", "https://u:p@example.org/a", "https://example.org/a?key=x",
                    "https://example.org/a#fragment", "https://example.org/a\n", "http://example.org:99999/a"):
            with self.subTest(url=url), self.assertRaises(ValueError):
                validate_url(url)
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            path = root / "tasks.tsv"
            path.write_bytes(b"")
            destination = root / "existing"
            destination.write_bytes(b"unchanged")
            with self.assertRaises(ValueError):
                add_download(path, "https://example.org/a", destination, root / "work")
            self.assertEqual(path.read_bytes(), b"")
            self.assertEqual(destination.read_bytes(), b"unchanged")

    def test_windows_device_and_stream_names_refused(self):
        for name in ("CON", "nul.txt", "COM1.log", "LPT²", "file:stream", "name.", "name "):
            with self.subTest(name=name), self.assertRaises(ValueError):
                validate_file_name(name, windows=True)
        validate_file_name("archive.zip", windows=True)

    def test_revoke_preserves_other_authorization_and_files(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            path = root / "tasks.tsv"
            path.write_bytes(b"")
            a = add_download(path, "https://example.org/a", root / "a", root / "work")
            b = add_download(path, "https://example.org/b", root / "b", root / "work")
            (root / "a").write_bytes(b"do not delete")
            self.assertTrue(revoke_download(path, a))
            self.assertFalse(revoke_download(path, a))
            self.assertEqual(catalog(path), {b: "b"})
            self.assertEqual((root / "a").read_bytes(), b"do not delete")
            self.assertTrue(revoke_download(path, b))
            self.assertEqual(path.read_bytes(), b"")

    def test_temporary_url_never_written_to_catalog(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            path = root / "tasks.tsv"
            path.write_bytes(b"")
            secret = "https://example.org/file?token=not-persisted"
            task = add_download(path, secret, root / "a", root / "state", session=True)
            self.assertEqual(session_tasks(path), {task})
            self.assertNotIn(b"not-persisted", path.read_bytes())
            self.assertNotIn(b"https://", path.read_bytes())
            for bad in ("http://example.org/?token=x", "https://u:p@example.org/?x",
                        "https://@example.org/?x", "https://example.org/?x#foo"):
                with self.assertRaises(ValueError):
                    validate_session_url(bad)

    def test_browser_proposal_claim_and_validation(self):
        with tempfile.TemporaryDirectory() as work:
            inbox = Path(work)
            self.assertIsNone(take_browser_proposal(inbox))
            (inbox / "pending").write_text("https://example.org/file")
            self.assertEqual(take_browser_proposal(inbox), "https://example.org/file")
            self.assertIsNone(take_browser_proposal(inbox))
            for raw in (b"https://example.org/?token=x", b"x" * 4097):
                (inbox / "pending").write_bytes(raw)
                with self.assertRaises(ValueError):
                    take_browser_proposal(inbox)
                self.assertFalse((inbox / "pending").exists())
                self.assertEqual(list(inbox.iterdir()), [])
