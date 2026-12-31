import http.client
import threading
import unittest

from http_server import DATA, ETAG, build_server


class FixtureTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = build_server()
        cls.thread = threading.Thread(target=cls.server.serve_forever, daemon=True)
        cls.thread.start()

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()
        cls.thread.join(timeout=5)

    def request(self, path, *, headers=None, method="GET"):
        conn = http.client.HTTPConnection("127.0.0.1", self.server.server_port, timeout=5)
        self.addCleanup(conn.close)
        conn.request(method, path, headers=headers or {})
        return conn.getresponse()

    def test_full_and_head(self):
        r = self.request("/file")
        self.assertEqual(r.status, 200)
        self.assertEqual(r.read(), DATA)
        r = self.request("/file", method="HEAD")
        self.assertEqual(r.getheader("Content-Length"), str(len(DATA)))
        self.assertEqual(r.read(), b"")

    def test_partial(self):
        r = self.request("/file", headers={"Range": "bytes=4-15", "If-Range": ETAG})
        self.assertEqual(r.status, 206)
        self.assertEqual(r.getheader("Content-Range"), f"bytes 4-15/{len(DATA)}")
        self.assertEqual(r.read(), DATA[4:16])

    def test_unsatisfiable(self):
        r = self.request("/file", headers={"Range": f"bytes={len(DATA)}-"})
        self.assertEqual(r.status, 416)
        self.assertEqual(r.getheader("Content-Range"), f"bytes */{len(DATA)}")
        self.assertEqual(r.read(), b"")

    def test_ignored_range(self):
        r = self.request("/no-range", headers={"Range": "bytes=3-5"})
        self.assertEqual(r.status, 200)
        self.assertEqual(r.read(), DATA)

    def test_changed_validator(self):
        r = self.request("/changed", headers={"Range": "bytes=3-5", "If-Range": ETAG})
        self.assertEqual(r.status, 200)
        self.assertNotEqual(r.getheader("ETag"), ETAG)
        self.assertEqual(r.read(), DATA[::-1])

    def test_truncated_body(self):
        r = self.request("/truncate")
        with self.assertRaises(http.client.IncompleteRead):
            r.read()

    def test_disconnect_once_then_resume(self):
        r = self.request("/interrupt-once", headers={"Range": "bytes=0-0"})
        self.assertEqual(r.read(), DATA[:1])
        r = self.request("/interrupt-once", headers={"Range": f"bytes=0-{len(DATA)-1}"})
        with self.assertRaises(http.client.IncompleteRead) as interrupted:
            r.read()
        prefix = interrupted.exception.partial
        self.assertEqual(prefix, DATA[:len(DATA)//2])
        r = self.request("/interrupt-once", headers={"Range": f"bytes={len(prefix)}-{len(DATA)-1}"})
        self.assertEqual(r.status, 206)
        self.assertEqual(prefix + r.read(), DATA)

    def test_incorrect_range_metadata(self):
        r = self.request("/bad-range", headers={"Range": "bytes=4-15"})
        self.assertEqual(r.status, 206)
        self.assertEqual(r.getheader("Content-Range"), f"bytes 5-15/{len(DATA)}")
        self.assertEqual(r.read(), DATA[4:16])


if __name__ == "__main__":
    unittest.main()
