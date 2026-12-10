# SPDX-License-Identifier: MIT OR Apache-2.0
"""A small client of the HTTP API of Pupitre (part 5). It uses the Python standard library only.

It is a client that is not a browser: it sends neither `Sec-Fetch-Site` nor `Origin`, so it passes the write guard of 7.4.
"""
import http.client
import json
import time
import urllib.parse

FINAL = ("passed", "failed", "canceled", "lost")


class ApiError(Exception):
    """An answer with a status that the caller did not expect (5.4)."""

    def __init__(self, status: int, code: str, body, method: str = "", path: str = "") -> None:
        super().__init__("%s %s gave %d %s: %s" % (method, path, status, code, body))
        self.status = status
        self.code = code
        self.body = body


class Response:
    """An answer: the status, the headers (names in lower case), and the bytes of the body."""

    def __init__(self, status: int, headers: dict, body: bytes) -> None:
        self.status = status
        self.headers = headers
        self.body = body

    def json(self):
        return json.loads(self.body.decode("utf-8"))


class Client:
    """The client of one instance. `address` is the IP of the container, `host_header` the name that 7.4 lists."""

    def __init__(self, address: str, host_header: str, port: int = 8080, timeout: float = 30.0) -> None:
        self.address = address
        self.host_header = host_header
        self.port = port
        self.timeout = timeout

    # -- the transport --------------------------------------------------------------------------------------------

    def request(self, method: str, path: str, body=None, headers: dict = None, timeout: float = None) -> Response:
        """Send one request. `path` starts with `/`. The body is a JSON value."""
        send = dict(headers or {})
        data = None
        if body is not None:
            data = json.dumps(body, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
            send.setdefault("Content-Type", "application/json")
        send.setdefault("Accept", "application/json")
        send["Host"] = self.host_header
        connection = http.client.HTTPConnection(self.address, self.port, timeout=timeout or self.timeout)
        try:
            connection.request(method, path, body=data, headers=send)
            answer = connection.getresponse()
            payload = answer.read()
            return Response(answer.status, {k.lower(): v for k, v in answer.getheaders()}, payload)
        finally:
            connection.close()

    def call(self, method: str, path: str, body=None, headers: dict = None, expect=(200,), timeout: float = None) -> Response:
        """Send a request and check the status. An error answer raises `ApiError` with its code (5.4)."""
        answer = self.request(method, path, body=body, headers=headers, timeout=timeout)
        if answer.status not in expect:
            code, detail = "", answer.body[:300]
            try:
                detail = answer.json()
                code = detail.get("error", "")
            except (ValueError, AttributeError):
                pass
            raise ApiError(answer.status, code, detail, method, path)
        return answer

    # -- the routes -----------------------------------------------------------------------------------------------

    def session(self) -> dict:
        return self.call("GET", "/api/session").json()

    def seal_key(self) -> dict:
        return self.call("GET", "/api/seal-key").json()

    def tree(self) -> dict:
        return self.call("GET", "/api/tree").json()

    def start_run(self, request: dict, expect=(201,)) -> Response:
        return self.call("POST", "/api/runs", body=request, expect=expect)

    def get_run(self, run: str) -> dict:
        return self.call("GET", "/api/runs/%s" % run).json()

    def list_runs(self, inventory: str, playbook: str) -> dict:
        query = urllib.parse.urlencode({"inventory": inventory, "playbook": playbook, "limit": 200})
        return self.call("GET", "/api/runs?" + query).json()

    def cancel_run(self, run: str, expect=(200,)) -> Response:
        return self.call("POST", "/api/runs/%s/cancel" % run, expect=expect)

    def wait_run(self, run: str, until=FINAL, timeout: float = 180.0, step: float = 0.5) -> dict:
        """Poll a run until its status is in `until`. Return the record."""
        deadline = time.monotonic() + timeout
        record = self.get_run(run)
        while record["status"] not in until:
            if time.monotonic() >= deadline:
                raise TimeoutError("run %s has the status %s after %ss, expected one of %s" % (run, record["status"], timeout, list(until)))
            time.sleep(step)
            record = self.get_run(run)
        return record

    def events(self, run: str) -> list:
        """All events of a run (5.20), read page by page."""
        items: list = []
        after = 0
        while True:
            page = self.call("GET", "/api/runs/%s/events?after=%d" % (run, after)).json()
            items += page["items"]
            if not page["items"]:
                return items
            after = page["last_seq"]

    def output(self, run: str) -> bytes:
        """The stored output of a run (5.20), read page by page."""
        chunks: list = []
        offset = 0
        while True:
            answer = self.call("GET", "/api/runs/%s/output?offset=%d&limit=1048576" % (run, offset))
            chunks.append(answer.body)
            offset += len(answer.body)
            if not answer.body or offset >= int(answer.headers["x-pupitre-output-length"]):
                return b"".join(chunks)

    def put_key(self, name: str, document: dict, expect=(201,)) -> Response:
        return self.call("PUT", "/api/keys/%s" % name, body=document, headers={"If-None-Match": "*"}, expect=expect)

    def list_keys(self) -> dict:
        return self.call("GET", "/api/keys").json()

    def get_key(self, name: str) -> dict:
        return self.call("GET", "/api/keys/%s" % name).json()

    def delete_key(self, name: str) -> Response:
        return self.call("DELETE", "/api/keys/%s" % name)
