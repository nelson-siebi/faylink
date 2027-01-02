"""Ephemeral loopback FTPS fixture. No persistent certificates or real credentials."""
import shutil
import socket
import socketserver
import ssl
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from protocol_ftp import download_ftp, FTPTransferError

DATA = bytes(range(256)) * 32


class Handler(socketserver.BaseRequestHandler):
    def handle(self):
        channel = self.request
        channel.settimeout(4)
        reader = channel.makefile("rb")
        listener = None
        encrypted = private = authenticated = False
        try:
            channel.sendall(b"220 loopback fixture\r\n")
            while line := reader.readline(4096):
                command, _, arg = line.rstrip(b"\r\n").partition(b" ")
                if command == b"AUTH" and arg == b"TLS" and not encrypted:
                    channel.sendall(b"234 TLS ready\r\n")
                    reader.close()
                    channel = self.server.context.wrap_socket(channel, server_side=True)
                    reader = channel.makefile("rb")
                    encrypted = True
                    continue
                if not encrypted:
                    reply = b"530 TLS required\r\n"
                elif command == b"USER" and arg == b"test-user":
                    reply = b"331 password required\r\n"
                elif command == b"PASS" and arg == b"fixture-only":
                    authenticated = True
                    reply = b"230 logged in\r\n"
                elif command == b"PBSZ" and authenticated:
                    reply = b"200 PBSZ 0\r\n"
                elif command == b"PROT" and arg == b"P" and authenticated:
                    private = True
                    reply = b"200 protected data\r\n"
                elif command == b"TYPE" and private:
                    reply = b"200 binary\r\n"
                elif command == b"PASV" and private:
                    listener = socket.socket()
                    listener.bind(("127.0.0.1", 0))
                    listener.listen(1)
                    listener.settimeout(4)
                    port = listener.getsockname()[1]
                    reply = f"227 Entering Passive Mode (127,0,0,1,{port // 256},{port % 256})\r\n".encode()
                elif command == b"RETR" and listener and private and authenticated:
                    channel.sendall(b"150 opening\r\n")
                    with listener.accept()[0] as raw:
                        raw.settimeout(4)
                        with self.server.context.wrap_socket(raw, server_side=True) as data:
                            data.sendall(DATA)
                            data.unwrap().close()
                    listener.close()
                    listener = None
                    reply = b"226 complete\r\n"
                else:
                    reply = b"530 refused\r\n"
                channel.sendall(reply)
        except (OSError, EOFError):
            pass
        finally:
            reader.close()
            channel.close()
            if listener:
                listener.close()


@unittest.skipUnless(shutil.which("openssl"), "requires openssl for ephemeral TLS certificate")
class FTPSLoopbackTest(unittest.TestCase):
    def test_auth_tls_trust_and_exact_bytes(self):
        with tempfile.TemporaryDirectory() as temp:
            folder = Path(temp)
            cert, key = folder / "cert.pem", folder / "ephemeral.pem"
            config = folder / "openssl.cnf"
            config.write_text("[req]\ndistinguished_name=dn\nprompt=no\nx509_extensions=ext\n[dn]\nCN=loopback-fixture\n[ext]\nsubjectAltName=IP:127.0.0.1\nbasicConstraints=critical,CA:TRUE\n", encoding="ascii")
            subprocess.run([shutil.which("openssl"), "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
                            "-config", str(config), "-keyout", str(key), "-out", str(cert)],
                           check=True, timeout=30, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            context.load_cert_chain(cert, key)
            trusted = ssl.create_default_context(cafile=str(cert))
            with socketserver.ThreadingTCPServer(("127.0.0.1", 0), Handler) as server:
                server.daemon_threads = True
                server.context = context
                worker = threading.Thread(target=server.serve_forever, daemon=True)
                worker.start()
                try:
                    url = f"ftps://127.0.0.1:{server.server_address[1]}/file.bin"
                    credentials = ("test-user", "fixture-only")
                    with self.assertRaises(FTPTransferError):
                        download_ftp(url, folder / "untrusted", credentials=credentials, timeout=10)
                    self.assertFalse((folder / "untrusted").exists())
                    with patch("protocol_ftp.ssl.create_default_context", return_value=trusted):
                        with self.assertRaises(FTPTransferError):
                            download_ftp(url, folder / "denied", credentials=("wrong", "wrong"), timeout=10)
                        self.assertFalse((folder / "denied").exists())
                        self.assertEqual(download_ftp(url, folder / "file.bin", credentials=credentials, timeout=10), len(DATA))
                    self.assertEqual((folder / "file.bin").read_bytes(), DATA)
                finally:
                    server.shutdown()
                    worker.join()


if __name__ == "__main__":
    unittest.main()
