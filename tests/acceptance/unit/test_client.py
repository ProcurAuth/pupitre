# SPDX-License-Identifier: MIT OR Apache-2.0
"""The HTTP client of the harness, against a local server on 127.0.0.1."""
import json
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer

import support  # noqa: F401  (sets the path)
from harness.client import ApiError, Client


class Handler(BaseHTTPRequestHandler):
    seen = []
    runs = {"r1": ["running", "running", "passed"]}

    def log_message(self, *args):
        pass

    def reply(self, status, body):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        Handler.seen.append((self.command, self.path, dict(self.headers)))
        if self.path == "/api/runs/r1":
            states = Handler.runs["r1"]
            self.reply(200, {"id": "r1", "status": states.pop(0) if len(states) > 1 else states[0]})
        elif self.path == "/api/session":
            self.reply(200, {"ok": True})
        else:
            self.reply(404, {"error": "not_found"})

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        body = json.loads(self.rfile.read(length) or b"null")
        Handler.seen.append((self.command, self.path, dict(self.headers), body))
        self.reply(409, {"error": "host_busy", "hosts": []})


class ClientTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = HTTPServer(("127.0.0.1", 0), Handler)
        cls.thread = threading.Thread(target=cls.server.serve_forever, daemon=True)
        cls.thread.start()
        cls.client = Client("127.0.0.1", "pupitre.example.invalid", port=cls.server.server_port, timeout=5)

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()

    def test_the_request_is_not_a_browser_request(self):
        self.client.session()
        headers = {k.lower(): v for k, v in Handler.seen[-1][2].items()}
        self.assertEqual(headers["host"], "pupitre.example.invalid")
        self.assertNotIn("origin", headers)
        self.assertNotIn("sec-fetch-site", headers)

    def test_an_error_answer_raises_with_its_code(self):
        with self.assertRaises(ApiError) as caught:
            self.client.call("GET", "/api/missing")
        self.assertEqual((caught.exception.status, caught.exception.code), (404, "not_found"))

    def test_an_expected_status_gives_the_answer(self):
        answer = self.client.start_run({"x": 1}, expect=(409,))
        self.assertEqual(answer.status, 409)
        self.assertEqual(answer.json()["error"], "host_busy")

    def test_wait_run_polls_until_a_final_status(self):
        Handler.runs["r1"] = ["running", "running", "passed"]
        record = self.client.wait_run("r1", timeout=10, step=0.01)
        self.assertEqual(record["status"], "passed")

    def test_wait_run_times_out(self):
        Handler.runs["r1"] = ["running"]
        with self.assertRaises(TimeoutError):
            self.client.wait_run("r1", timeout=0.3, step=0.05)


if __name__ == "__main__":
    unittest.main()
