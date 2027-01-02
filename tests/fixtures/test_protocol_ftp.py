import ftplib
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from protocol_ftp import parse_source, download_ftp, FTPTransferError


class FTPTest(unittest.TestCase):
    def test_parse(self):
        self.assertEqual(parse_source("ftps://example.org/a%20b.bin"), ("ftps", "example.org", 21, "/a b.bin"))
        for url in ("ftp://user:pass@example.org/a", "ftp://example.org/a%0d%0aDELE%20a", "ftp://example.org/a?token=1", "ftp://example.org/", "https://example.org/a"):
            with self.assertRaises(ValueError):
                parse_source(url)

    @patch("protocol_ftp.ftplib.FTP_TLS")
    def test_authentication_and_redaction(self, factory):
        client = factory.return_value
        client.retrbinary.side_effect = lambda command, receive, **kwargs: receive(b"data")
        with tempfile.TemporaryDirectory() as directory:
            dest = Path(directory) / "result"
            credentials = ("fixture-user", "fixture-password")
            with self.assertRaises(ValueError):
                download_ftp("ftp://example.org/a", dest, credentials=credentials, allow_plaintext=True)
            factory.assert_not_called()
            for bad in (("x\r\n", "y"), ("x", ""), ("x", "z"*1025)):
                with self.assertRaises(ValueError):
                    download_ftp("ftps://example.org/a", dest, credentials=bad)
            self.assertEqual(download_ftp("ftps://example.org/a", dest, credentials=credentials), 4)
            self.assertEqual(dest.read_bytes(), b"data")
            client.login.assert_called_once_with(*credentials)
            client.login.side_effect = ftplib.error_perm("530 fixture-password")
            with self.assertRaises(FTPTransferError) as error:
                download_ftp("ftps://example.org/a", dest.with_name("failed"), credentials=credentials)
            self.assertNotIn("fixture-password", str(error.exception))
            self.assertFalse(dest.with_name("failed").exists())

    @patch("protocol_ftp.ftplib.FTP_TLS")
    def test_tls_transfer_and_limits(self, factory):
        client = factory.return_value
        client.retrbinary.side_effect = lambda command, receive, **kwargs: (receive(b"abc"), receive(b"def"))
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "result.bin"
            with self.assertRaises(ValueError):
                download_ftp("ftp://example.org/a", path)
            self.assertEqual(download_ftp("ftps://example.org/a", path), 6)
            self.assertEqual(path.read_bytes(), b"abcdef")
            client.prot_p.assert_called_once()
            self.assertFalse(client.trust_server_pasv_ipv4_address)
            with self.assertRaises(ValueError):
                download_ftp("ftps://example.org/a", path)
            failed = path.with_name("limited.bin")
            with self.assertRaises(ValueError):
                download_ftp("ftps://example.org/a", failed, max_bytes=4)
            self.assertFalse(failed.exists())
            self.assertEqual(list(Path(directory).iterdir()), [path])
            client.close.assert_called()


if __name__ == "__main__":
    unittest.main()
