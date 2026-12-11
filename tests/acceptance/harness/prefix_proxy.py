# SPDX-License-Identifier: MIT OR Apache-2.0
"""A small reverse proxy that removes a path prefix, as an edge proxy does (5.2, 5.28).

It listens on 127.0.0.1, takes a request below `prefix`, and sends it to `address:port` with the path below the prefix.
The bare prefix gives `/`. A request outside the prefix gets 404 from the proxy and goes in `misses`. The header `Host`
stays as the client sent it. It uses the Python standard library only.
"""
import http.client
import http.server
import threading

HOP = {"connection", "keep-alive", "transfer-encoding", "te", "trailer", "upgrade", "proxy-authenticate", "proxy-authorization"}


def below(prefix: str, target: str):
    """The path that the proxy sends for `target`, or None when `target` is not below `prefix`."""
    path, mark, query = target.partition("?")
    tail = None
    if path == prefix:
        tail = "/"
    elif path.startswith(prefix + "/"):
        tail = path[len(prefix):]
    return None if tail is None else tail + mark + query


class PrefixProxy:
    """The proxy of one prefix, for example `/pupitre`. Use it as a context manager or call `start` and `stop`."""

    def __init__(self, prefix: str, address: str, port: int = 8080) -> None:
        if not prefix.startswith("/") or prefix.endswith("/"):
            raise ValueError("the prefix needs a leading / and no / at the end")
        self.prefix = prefix
        self.misses: list = []
        proxy = self

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def do_any(self):
                path = below(proxy.prefix, self.path)
                if path is None:
                    proxy.misses.append("%s %s" % (self.command, self.path))
                    self.send_response(404)
                    self.send_header("Content-Length", "0")
                    self.end_headers()
                    return
                length = int(self.headers.get("Content-Length") or 0)
                body = self.rfile.read(length) if length else None
                headers = {k: v for k, v in self.headers.items() if k.lower() not in HOP}
                connection = http.client.HTTPConnection(address, port, timeout=60)
                try:
                    connection.request(self.command, path, body=body, headers=headers)
                    answer = connection.getresponse()
                    payload = answer.read()
                    self.send_response(answer.status)
                    for key, value in answer.getheaders():
                        if key.lower() not in HOP and key.lower() != "content-length":
                            self.send_header(key, value)
                    self.send_header("Content-Length", str(len(payload)))
                    self.end_headers()
                    if self.command != "HEAD":
                        self.wfile.write(payload)
                finally:
                    connection.close()

            do_GET = do_HEAD = do_POST = do_PUT = do_PATCH = do_DELETE = do_any

            def log_message(self, *args):
                pass

        self._server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)

    @property
    def port(self) -> int:
        return self._server.server_address[1]

    def start(self) -> "PrefixProxy":
        self._thread.start()
        return self

    def stop(self) -> None:
        self._server.shutdown()
        self._server.server_close()
        self._thread.join(timeout=5)

    def __enter__(self) -> "PrefixProxy":
        return self.start()

    def __exit__(self, *exc) -> None:
        self.stop()
