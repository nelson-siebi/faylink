"""Real loopback-only FTP protocol fixture; synthetic data, no external server."""
import socket
import socketserver
import sys
import tempfile
import threading
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from protocol_ftp import download_ftp, FTPTransferError

DATA = bytes(range(256)) * 64


class Handler(socketserver.StreamRequestHandler):
    def handle(self):
        self.connection.settimeout(3)
        listener = None
        try:
            self.wfile.write(b"220 test fixture\r\n")
            while line := self.rfile.readline(1024):
                command, _, arg = line.rstrip(b"\r\n").partition(b" ")
                if command == b"USER":
                    reply = b"331 password\r\n"
                elif command == b"PASS":
                    reply = b"230 anonymous\r\n"
                elif command == b"TYPE":
                    reply = b"200 binary\r\n"
                elif command == b"PASV":
                    if listener:
                        listener.close()
                    listener = socket.socket()
                    listener.bind(("127.0.0.1", 0))
                    listener.listen(1)
                    listener.settimeout(3)
                    port = listener.getsockname()[1]
                    reply = f"227 Entering Passive Mode (127,0,0,1,{port // 256},{port % 256})\r\n".encode()
                elif command == b"RETR" and listener:
                    self.wfile.write(b"150 opening\r\n")
                    with listener.accept()[0] as channel:
                        channel.settimeout(3)
                        channel.sendall(DATA if arg == b"/file.bin" else DATA[:1024])
                    listener.close()
                    listener = None
                    reply = b"226 complete\r\n" if arg == b"/file.bin" else b"426 interrupted\r\n"
                else:
                    reply = b"502 unsupported\r\n"
                self.wfile.write(reply)
        except (OSError, TimeoutError):
            pass
        finally:
            if listener:
                listener.close()


class FTPRealTest(unittest.TestCase):
    def test_real_passive_transfer_and_failure(self):
        with socketserver.ThreadingTCPServer(("127.0.0.1", 0), Handler) as server, tempfile.TemporaryDirectory() as temp:
            server.daemon_threads = True
            worker = threading.Thread(target=server.serve_forever, daemon=True)
            worker.start()
            try:
                base = f"ftp://127.0.0.1:{server.server_address[1]}"
                dest = Path(temp) / "file.bin"
                events = []
                self.assertEqual(download_ftp(base + "/file.bin", dest, allow_plaintext=True, timeout=10,
                                               progress=lambda *event: events.append(event)), len(DATA))
                self.assertEqual(events[-1], ("receive", len(DATA), None))
                self.assertEqual(dest.read_bytes(), DATA)
                with self.assertRaises(FTPTransferError):
                    download_ftp(base + "/broken.bin", Path(temp) / "broken.bin", allow_plaintext=True, timeout=10)
                self.assertEqual(list(Path(temp).iterdir()), [dest])
            finally:
                server.shutdown()
                worker.join()


if __name__ == "__main__":
    unittest.main()
