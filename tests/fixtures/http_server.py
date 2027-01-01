"""Loopback-only deterministic HTTP test origin, not a production server."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import re
import socket
import time
import threading
from urllib.parse import urlsplit

DATA = bytes(range(256)) * 32
HLS_A = (b"\x47" + b"a" * 187) * 16
HLS_B = (b"\x47" + b"b" * 187) * 16
HLS_PLAYLIST = b"#EXTM3U\n#EXTINF:5,\na.ts\n#EXTINF:5,\nb.ts\n#EXT-X-ENDLIST\n"
DASH_MPD = b'<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static"><Period><AdaptationSet mimeType="video/mp4"><Representation><SegmentList><Initialization sourceURL="init.mp4"/><SegmentURL media="one.m4s"/></SegmentList></Representation></AdaptationSet></Period></MPD>'
def box(kind, payload):
    return (len(payload)+8).to_bytes(4, "big") + kind + payload
DASH_INIT = box(b"ftyp", b"synthetic") + box(b"moov", b"synthetic")
DASH_SEG = box(b"moof", b"synthetic") + box(b"mdat", b"synthetic")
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
        if path == "/redirect":
            self.send_response(302)
            self.send_header("Location", "/file")
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        if path == "/slow":
            time.sleep(0.4)
            self.send_response(200)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        if path in {"/retry-once", "/retry-deferred", "/unavailable", "/retry-after"}:
            with self.server.interrupt_lock:
                first = path not in self.server.interrupted
                self.server.interrupted.add(path)
            if first or path in {"/retry-deferred", "/unavailable"}:
                self.send_response(429 if path != "/unavailable" else 503)
                if path == "/retry-deferred":
                    self.send_header("Retry-After", "3600")
                elif path == "/retry-after":
                    self.send_header("Retry-After", "1")
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
        if path not in {"/file", "/no-range", "/changed", "/truncate", "/bad-range", "/weak", "/empty", "/ignore-after-probe", "/change-after-probe", "/bad-after-probe", "/unknown", "/interrupt-once", "/interrupt-large", "/retry-once", "/retry-deferred", "/unavailable", "/retry-after", "/bench", "/paced", "/interrupt-change", "/hls/index.m3u8", "/hls/a.ts", "/hls/b.ts", "/dash/index.mpd", "/dash/init.mp4", "/dash/one.m4s"}:
            self.send_error(404)
            return
        requested = self.headers.get("Range")
        changed = path == "/changed" or (path == "/change-after-probe" and requested != "bytes=0-0")
        if path == "/interrupt-change":
            with self.server.interrupt_lock:
                changed = path in self.server.interrupted
        data = b"" if path == "/empty" else DATA[::-1] if changed else DATA
        if path.startswith("/hls/"):
            data = {"/hls/index.m3u8": HLS_PLAYLIST, "/hls/a.ts": HLS_A, "/hls/b.ts": HLS_B}[path]
        if path.startswith("/dash/"):
            data = {"/dash/index.mpd": DASH_MPD, "/dash/init.mp4": DASH_INIT, "/dash/one.m4s": DASH_SEG}[path]
        if path == "/interrupt-large":
            data = DATA * 256
        if path == "/bench":
            data = DATA * 1024
        if path == "/paced":
            data = DATA * 16
        etag = '"fixture-v2"' if changed else 'W/"fixture-v1"' if path == "/weak" else ETAG
        ignore = path in {"/no-range", "/unknown"} or (path == "/ignore-after-probe" and requested != "bytes=0-0")
        validator = self.headers.get("If-Range")
        status = 200
        bounds = None
        if requested and not ignore and (validator is None or validator == etag):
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
        self.send_header("Accept-Ranges", "none" if ignore else "bytes")
        self.send_header("Content-Type", "application/octet-stream")
        if path != "/unknown":
            self.send_header("Content-Length", str(len(body)))
        if bounds:
            start, end = bounds
            if path == "/bad-range" or (path == "/bad-after-probe" and requested != "bytes=0-0"):
                start += 1
            self.send_header("Content-Range", f"bytes {start}-{end}/{len(data)}")
        interrupt = False
        if path in {"/interrupt-once", "/interrupt-large", "/interrupt-change"} and requested != "bytes=0-0":
            with self.server.interrupt_lock:
                interrupt = path not in self.server.interrupted
                self.server.interrupted.add(path)
        if path in {"/truncate", "/unknown"} or interrupt:
            self.send_header("Connection", "close")
        self.end_headers()
        if send_body:
            try:
                if path == "/paced" and len(body) > 1:
                    for offset in range(0, len(body), 1024):
                        self.wfile.write(body[offset:offset+1024])
                        self.wfile.flush()
                        time.sleep(0.002)
                else:
                    self.wfile.write(body[:len(body)//2] if path == "/truncate" or interrupt else body)
            except (BrokenPipeError, ConnectionResetError):
                return
            if interrupt:
                # Let the client receive a real partial body before closing.
                self.wfile.flush()
                time.sleep(0.1)
        if path in {"/truncate", "/unknown"} or interrupt:
            self.close_connection = True
            try:
                self.connection.shutdown(socket.SHUT_WR)
            except OSError:
                pass

    def log_message(self, *_args):
        pass


def build_server(port=0):
    server = ThreadingHTTPServer(("127.0.0.1", port), FixtureHandler)
    server.interrupted = set()
    server.interrupt_lock = threading.Lock()
    return server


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
