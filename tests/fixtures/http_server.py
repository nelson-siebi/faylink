"""Loopback-only deterministic HTTP test origin, not a production server."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import re
import socket
from urllib.parse import urlsplit

DATA = bytes(range(256)) * 32
ETAG = '"fixture-v1"'
RANGE = re.compile(r"bytes=([0-9]{1,20})-([0-9]{1,20})?")


class FixtureHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_HEAD(self):
        self.respond(False)

    def do_GET(self):
        self.respond(True)

    def respond(self, send_body):
        path = urlsplit(self.path).path
        if path not in {"/file", "/no-range", "/changed", "/truncate", "/bad-range"}:
            self.send_error(404)
            return
        data = DATA[::-1] if path == "/changed" else DATA
        etag = '"fixture-v2"' if path == "/changed" else ETAG
        requested = self.headers.get("Range")
        validator = self.headers.get("If-Range")
        status = 200
        bounds = None
        if requested and path != "/no-range" and (validator is None or validator == etag):
            match = RANGE.fullmatch(requested)
            if not match:
                self.send_error(400)
                return
            start = int(match[1])
            end = min(int(match[2]) if match[2] else len(data) - 1, len(data) - 1)
            if start > end or start >= len(data):
                self.send_response(416)
                self.send_header("Content-Range", f"bytes */{len(data)}")
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            bounds = (start, end)
            status = 206
        body = data if bounds is None else data[bounds[0]:bounds[1] + 1]
        self.send_response(status)
        self.send_header("ETag", etag)
        self.send_header("Accept-Ranges", "none" if path == "/no-range" else "bytes")
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Length", str(len(body)))
        if bounds:
            start, end = bounds
            if path == "/bad-range":
                start += 1
            self.send_header("Content-Range", f"bytes {start}-{end}/{len(data)}")
        if path == "/truncate":
            self.send_header("Connection", "close")
        self.end_headers()
        if send_body:
            self.wfile.write(body[:len(body)//2] if path == "/truncate" else body)
        if path == "/truncate":
            self.close_connection = True
            try:
                self.connection.shutdown(socket.SHUT_WR)
            except OSError:
                pass

    def log_message(self, *_args):
        pass


def build_server(port=0):
    return ThreadingHTTPServer(("127.0.0.1", port), FixtureHandler)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=0)
    args = parser.parse_args()
    with build_server(args.port) as server:
        print(f"http://127.0.0.1:{server.server_port}", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass
