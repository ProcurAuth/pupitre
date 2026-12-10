# SPDX-License-Identifier: MIT OR Apache-2.0
"""The Python side of the page client (8.12, 11.16).

The page client is `page_client.mjs`. It runs in the page image (Node 22) and uses the real modules of the page for the
key, the seal and the relay (11.8, 11.9, 11.11). This choice replaces a second copy of the crypto in Python: the tests
for the vectors of 11.16 stay in `tests/page/keybox/`, and the acceptance tests run the same code as the browser.

`PageClient` starts one container of the page image, sends it JSON lines and reads its answers and events. A hard
kill of the container is the loss of the tab. A new `PageClient` that gets the same channel is a reload (11.12).
"""
import json
import subprocess
import threading
import time

SCRIPT = "tests/acceptance/harness/page_client.mjs"


class PageError(RuntimeError):
    """The page client answered with `ok: false`."""

    def __init__(self, code: str, message: str) -> None:
        super().__init__("%s: %s" % (code, message))
        self.code = code


def docker_command(name: str, run_id: str, image: str, network: str, repo: str, uid: int, gid: int) -> list:
    """The command line that starts the page client container. It has no published port and no volume but the repository."""
    return [
        "docker", "run", "--rm", "--interactive", "--name", name, "--label", "pupitre-acc.run=%s" % run_id,
        "--network", network, "--user", "%d:%d" % (uid, gid), "--env", "HOME=/tmp",
        "--memory", "512m", "--pids-limit", "256",
        "--volume", "%s:/work:ro" % repo, "--workdir", "/work", image, "node", SCRIPT,
    ]


def key_policy(session: dict) -> dict:
    """The policy of the key worker from the session answer (5.8), as `keyPolicy` of the page builds it."""
    keys = session["keys"]
    policy = {"keyTypes": list(keys["types"]), "requirePassphrase": keys["require_passphrase"], "minKdfRounds": keys["min_kdf_rounds"]}
    if "rsa" in keys["types"]:
        policy["rsaMinBits"] = keys["rsa_min_bits"]
    return policy


class PageClient:
    """One page client process. The methods raise `PageError` for an answer with `ok: false`."""

    def __init__(self, command: list, name: str, log=None) -> None:
        self.name = name
        self.command = command
        self.log = log or (lambda text: None)
        self.events: list = []
        self._answers: dict = {}
        self._next = 0
        self._cond = threading.Condition()
        self._proc = None
        self._reader = None
        self._stderr = []

    # -- the process ----------------------------------------------------------------------------------------------

    def start(self) -> "PageClient":
        self._proc = subprocess.Popen(self.command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, bufsize=1)
        self._reader = threading.Thread(target=self._read, daemon=True)
        self._reader.start()
        threading.Thread(target=self._read_stderr, daemon=True).start()
        self.call("ping", timeout=120)
        return self

    def _read(self) -> None:
        for line in self._proc.stdout:
            try:
                message = json.loads(line)
            except ValueError:
                continue
            with self._cond:
                if "event" in message:
                    self.events.append(message)
                else:
                    self._answers[message.get("id")] = message
                self._cond.notify_all()
        with self._cond:
            self._answers["closed"] = True
            self._cond.notify_all()

    def _read_stderr(self) -> None:
        for line in self._proc.stderr:
            self._stderr.append(line)

    def stderr_text(self) -> str:
        return "".join(self._stderr)

    def alive(self) -> bool:
        return self._proc is not None and self._proc.poll() is None

    def call(self, op: str, timeout: float = 60.0, **fields) -> dict:
        """Send one request and wait for its answer."""
        with self._cond:
            self._next += 1
            ident = self._next
        self._proc.stdin.write(json.dumps({"id": ident, "op": op, **fields}) + "\n")
        self._proc.stdin.flush()
        deadline = time.monotonic() + timeout
        with self._cond:
            while ident not in self._answers:
                if self._answers.get("closed"):
                    raise PageError("closed", "the page client ended: " + self.stderr_text()[-500:])
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise PageError("timeout", "no answer to %s after %ss" % (op, timeout))
                self._cond.wait(remaining)
            answer = self._answers.pop(ident)
        if not answer.get("ok"):
            raise PageError(answer.get("code", "internal"), answer.get("message", ""))
        return {k: v for k, v in answer.items() if k not in ("id", "ok")}

    def kill(self) -> None:
        """Remove the container with no goodbye: the tab closes (11.12)."""
        subprocess.run(["docker", "kill", self.name], capture_output=True, check=False)
        if self._proc is not None:
            try:
                self._proc.wait(timeout=20)
            except subprocess.TimeoutExpired:
                self._proc.kill()

    def exit(self) -> None:
        if self.alive():
            try:
                self.call("exit", timeout=10)
            except PageError:
                pass
            try:
                self._proc.wait(timeout=15)
            except subprocess.TimeoutExpired:
                self.kill()

    # -- the operations of the page -------------------------------------------------------------------------------

    def unlock(self, key_text: str, passphrase: str, policy: dict) -> dict:
        return self.call("unlock", text=key_text, passphrase=passphrase, policy=policy)

    def new_channel(self) -> dict:
        return self.call("channel")

    def seal(self, password: str, seal_key: dict, run_request: dict) -> dict:
        return self.call("seal", password=password, seal_key=seal_key, run=run_request)["sealed"]

    def start_relay(self, base: str, run: str, channel: str, handle: str, answer: dict, max_per_host: int, after: int = 0, sign_delay_ms: int = 0, hold: bool = False) -> None:
        self.call(
            "start_relay", base=base, run=run, channel=channel, handle=handle, hosts=answer["hosts"], users=answer["users"],
            max_signatures=answer["max_signatures"], max_per_host=max_per_host, after=after, sign_delay_ms=sign_delay_ms, hold=hold,
        )

    def hold(self, run: str, on: bool) -> None:
        self.call("hold", run=run, on=on)

    def stop_relay(self, run: str, reason: str = "stopped") -> None:
        self.call("stop_relay", run=run, reason=reason)

    def status(self, run: str) -> dict:
        return self.call("status", run=run)

    def counts(self, run: str) -> dict:
        return self.call("counts", run=run)

    # -- the events -----------------------------------------------------------------------------------------------

    def replies(self, run: str = None) -> list:
        """The `reply` events: one for each sign request that the page answered."""
        with self._cond:
            return [e for e in self.events if e["event"] == "reply" and (run is None or e["run"] == run)]

    def wait_event(self, predicate, timeout: float = 60.0):
        """Wait until an event satisfies `predicate`. Return it, or raise `TimeoutError`."""
        deadline = time.monotonic() + timeout
        with self._cond:
            while True:
                for event in self.events:
                    if predicate(event):
                        return event
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError("no event for %s after %ss" % (self.name, timeout))
                self._cond.wait(remaining)
