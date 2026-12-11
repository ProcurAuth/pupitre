# SPDX-License-Identifier: MIT OR Apache-2.0
"""The proxy that removes a path prefix: it gives the path below the prefix, and 404 outside it."""
import http.client
import http.server
import threading
import unittest

import support  # noqa: F401  (sets the path)
from harness.prefix_proxy import PrefixProxy, below


class Echo(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = ("path=%s host=%s" % (self.path, self.headers.get("Host"))).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Location", "runs/1")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


class BelowTest(unittest.TestCase):
    def test_the_path_below_the_prefix(self):
        self.assertEqual(below("/pupitre", "/pupitre/api/session"), "/api/session")
        self.assertEqual(below("/pupitre", "/pupitre/"), "/")
        self.assertEqual(below("/pupitre", "/pupitre"), "/")
        self.assertEqual(below("/pupitre", "/pupitre/?a=b"), "/?a=b")
        self.assertEqual(below("/pupitre", "/pupitre?a=b"), "/?a=b")

    def test_a_path_outside_the_prefix_gives_none(self):
        for target in ("/", "/api/session", "/pupitrex/api", "/static/x/y.css"):
            self.assertIsNone(below("/pupitre", target), target)


class ProxyTest(unittest.TestCase):
    def test_the_proxy_removes_the_prefix_keeps_the_host_and_notes_a_miss(self):
        upstream = http.server.HTTPServer(("127.0.0.1", 0), Echo)
        thread = threading.Thread(target=upstream.serve_forever, daemon=True)
        thread.start()
        try:
            with PrefixProxy("/pupitre", "127.0.0.1", upstream.server_address[1]) as proxy:
                def get(path):
                    connection = http.client.HTTPConnection("127.0.0.1", proxy.port, timeout=5)
                    connection.request("GET", path, headers={"Host": "console.example.test"})
                    answer = connection.getresponse()
                    result = answer.status, answer.read().decode(), dict(answer.getheaders())
                    connection.close()
                    return result

                status, body, headers = get("/pupitre/api/session")
                self.assertEqual((status, body), (200, "path=/api/session host=console.example.test"))
                self.assertEqual(headers["Location"], "runs/1")
                self.assertEqual(get("/pupitre/")[1], "path=/ host=console.example.test")
                self.assertEqual(get("/api/session")[0], 404)
                self.assertEqual(proxy.misses, ["GET /api/session"])
        finally:
            upstream.shutdown()
            upstream.server_close()

    def test_a_prefix_needs_a_leading_slash_and_no_slash_at_the_end(self):
        for bad in ("pupitre", "/pupitre/", ""):
            with self.assertRaises(ValueError):
                PrefixProxy(bad, "127.0.0.1")


if __name__ == "__main__":
    unittest.main()
