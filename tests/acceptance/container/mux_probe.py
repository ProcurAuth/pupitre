# SPDX-License-Identifier: MIT OR Apache-2.0
"""A fake master of the protocol PROTOCOL.mux of OpenSSH. It runs in the runner image, with the real `ssh` client.

It listens on a Unix socket, speaks version 4, records the message that the client sends, answers with a fixed reply,
and prints one JSON line for each case. Python standard library only.
"""
import json
import os
import socket
import struct
import subprocess
import sys
import tempfile
import threading

MUX_MSG_HELLO = 0x00000001
MUX_C_NEW_SESSION = 0x10000002
MUX_C_ALIVE_CHECK = 0x10000004
MUX_C_TERMINATE = 0x10000005
MUX_C_OPEN_FWD = 0x10000006
MUX_C_NEW_STDIO_FWD = 0x10000008
MUX_C_STOP_LISTENING = 0x10000009
MUX_S_OK = 0x80000001
MUX_S_PERMISSION_DENIED = 0x80000002
MUX_S_ALIVE = 0x80000005


def read_exact(conn, count):
    data = b""
    while len(data) < count:
        chunk = conn.recv(count - len(data))
        if not chunk:
            raise EOFError("the client closed the socket")
        data += chunk
    return data


def read_packet(conn):
    (length,) = struct.unpack(">I", read_exact(conn, 4))
    return read_exact(conn, length)


def write_packet(conn, *fields):
    body = b"".join(struct.pack(">I", f) if isinstance(f, int) else struct.pack(">I", len(f)) + f for f in fields)
    conn.sendall(struct.pack(">I", len(body)) + body)


def serve_once(path, replies, seen):
    """Accept one client, do the hello, then read one request for each function of `replies` and answer it.

    Each function gets the request id and gives the fields of the answer. The types of the requests go to `seen["types"]`.
    """
    server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    server.bind(path)
    server.listen(1)

    def run():
        conn, _ = server.accept()
        try:
            conn.settimeout(10)
            hello = read_packet(conn)
            seen["hello_type"], seen["hello_version"] = struct.unpack(">II", hello[:8])
            write_packet(conn, MUX_MSG_HELLO, 4)
            seen["types"] = []
            for reply in replies:
                request = read_packet(conn)
                kind, request_id = struct.unpack(">II", request[:8])
                seen["types"].append(kind)
                fields = reply(request_id)
                if fields is not None:
                    write_packet(conn, *fields)
            try:
                conn.recv(1)
            except OSError:
                pass
        except (EOFError, OSError) as error:
            seen["error"] = str(error)
        finally:
            conn.close()

    thread = threading.Thread(target=run, daemon=True)
    thread.start()
    return server, thread


def case(name, ssh_args, *replies):
    folder = tempfile.mkdtemp(prefix="mux")
    path = os.path.join(folder, "sock")
    seen = {}
    server, thread = serve_once(path, replies, seen)
    base = ["ssh", "-F", "/dev/null", "-o", "ControlMaster=no", "-o", "ControlPath=" + path, "-o", "ProxyCommand=false", "-o", "BatchMode=yes"]
    result = subprocess.run(base + ssh_args, capture_output=True, text=True, timeout=30)
    thread.join(5)
    server.close()
    return {"case": name, "seen": seen, "code": result.returncode, "stdout": result.stdout, "stderr": result.stderr}


def main():
    cases = [
        case("session", ["-l", "user", "host.example.invalid", "true"], lambda rid: [MUX_S_ALIVE, rid, 4242], lambda rid: [MUX_S_PERMISSION_DENIED, rid, b"no"]),
        case("alive", ["-O", "check", "-l", "user", "host.example.invalid"], lambda rid: [MUX_S_ALIVE, rid, 4242]),
        case("stop", ["-O", "stop", "-l", "user", "host.example.invalid"], lambda rid: [MUX_S_OK, rid]),
        case("terminate", ["-O", "exit", "-l", "user", "host.example.invalid"], lambda rid: [MUX_S_OK, rid]),
        case("forward", ["-O", "forward", "-L", "127.0.0.1:2222:127.0.0.1:9", "-l", "user", "host.example.invalid"], lambda rid: [MUX_S_PERMISSION_DENIED, rid, b"no"]),
        case("stdio", ["-W", "127.0.0.1:9", "-l", "user", "host.example.invalid"], lambda rid: [MUX_S_ALIVE, rid, 4242], lambda rid: [MUX_S_PERMISSION_DENIED, rid, b"no"]),
    ]
    print(json.dumps(cases))


if __name__ == "__main__":
    sys.exit(main())
