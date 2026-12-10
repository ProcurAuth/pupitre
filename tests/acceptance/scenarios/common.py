# SPDX-License-Identifier: MIT OR Apache-2.0
"""The frame of the scenarios: the registry, the context that holds the lab, and the checks.

A scenario is a function of the context. It raises `Failure` (or `AssertionError`) when a check fails, and `Skip` when it
cannot run, for example when a local image is missing. After a scenario that has `scan`, the context searches the lab for
the private key, the passphrase and the vault password (8.12). A secret that is found is a failure of the scenario.
"""
import fnmatch
import time
import traceback

from harness import scan
from harness.client import ApiError
from harness.flow import Flow
from harness.report import FAIL, OK, SKIP

REGISTRY: list = []

PLAYBOOKS = ("status", "deploy", "slow", "hold", "vault/site", "vault/hold", "vault/slow", "sandbox/probe")


class Failure(AssertionError):
    """A check of a scenario failed."""


class Skip(Exception):
    """A scenario cannot run here. The text says why."""


class Scenario:
    def __init__(self, fn, name: str, group: str, scan: bool, description: str) -> None:
        self.fn = fn
        self.name = name
        self.group = group
        self.scan = scan
        self.description = description


def scenario(name: str, group: str, scan: bool = True):
    """Register a scenario. With `scan`, the context searches the lab for the secrets after it."""

    def register(fn):
        REGISTRY.append(Scenario(fn, name, group, scan, (fn.__doc__ or "").strip().splitlines()[0] if fn.__doc__ else ""))
        return fn

    return register


def expect(condition, text: str) -> None:
    if not condition:
        raise Failure(text)


def expect_equal(actual, wanted, text: str) -> None:
    if actual != wanted:
        raise Failure("%s: expected %r, got %r" % (text, wanted, actual))


def wait_for(check, timeout: float, what: str, step: float = 0.5):
    """Call `check()` until it gives a true value. Return the value. Raise `Failure` after `timeout` seconds."""
    deadline = time.monotonic() + timeout
    last = None
    while True:
        try:
            last = check()
        except ApiError as error:
            last = error
            value = None
        else:
            value = last
        if value:
            return value
        if time.monotonic() >= deadline:
            raise Failure("timeout after %ss while waiting for %s (last: %r)" % (timeout, what, last))
        time.sleep(step)


def api_code(call) -> tuple:
    """Run a call that must fail with an `ApiError`. Return (status, code, body)."""
    try:
        call()
    except ApiError as error:
        return error.status, error.code, error.body
    raise Failure("the call did not fail")


def host_result_states(events: list) -> dict:
    """The last state of each host from the events of a run (4.27): the event `stats`, else the last `host_result`."""
    states: dict = {}
    for event in events:
        if event.get("kind") == "host_result":
            states[event.get("host")] = event.get("status")
    return states


class Context:
    """The lab, the report and the shared instances of one acceptance run."""

    def __init__(self, lab, args, log) -> None:
        self.lab = lab
        self.args = args
        self.log = log
        self.flow = None
        self.volume_instance = None
        self.pg_instances: dict = {}
        self.table: list = []
        self.hosts_fresh = False
        self.extra_pages: list = []
        self.vault_runs: set = set()  # runs whose raw files may hold the vault password (7.13 item 13)

    # -- shared parts ---------------------------------------------------------------------------------------------

    def hosts(self):
        """Start the host containers one time."""
        if not self.hosts_fresh:
            self.lab.start_hosts()
            self.hosts_fresh = True

    def page(self) -> Flow:
        if self.flow is None:
            self.flow = Flow(self.lab, "page")
        return self.flow

    def volume(self):
        """The instance of the profile `volume`: SQLite and the folder of the fixture. It is also the runner node."""
        if self.volume_instance is None:
            self.hosts()
            self.volume_instance = self.lab.start_instance("v1", "volume")
        return self.volume_instance

    def postgres(self):
        """PostgreSQL and the instances `p2` and `p1`, on one database. `p2` starts first and takes the lease."""
        if not self.pg_instances:
            self.hosts()
            self.lab.start_postgres()
            second = self.lab.make_instance("p2", "postgres", execute=True)
            self.lab.import_volume(second)
            second.start()
            second.wait_ready()
            first = self.lab.make_instance("p1", "postgres", execute=True)
            first.start()
            first.wait_ready()
            self.pg_instances = {"p1": first, "p2": second}
        return self.pg_instances

    # -- the cleaning ---------------------------------------------------------------------------------------------

    def cancel_live(self, inst) -> None:
        """Stop each live run of the lab pair list and wait until none is live."""
        client = inst.client()
        for name in PLAYBOOKS:
            try:
                items = client.list_runs("lab", "playbooks/%s.yml" % name)["items"]
            except ApiError:
                continue
            for item in items:
                if item["status"] in ("starting", "running"):
                    try:
                        client.cancel_run(item["id"], expect=(200, 409))
                    except ApiError:
                        pass
                    try:
                        client.wait_run(item["id"], timeout=60)
                    except TimeoutError:
                        pass

    def clean_hosts(self) -> None:
        """Remove the marks that the playbooks write on the hosts, and stop a leftover `sleep`."""
        for host in ("host-a", "host-b", "host-c"):
            if self.hosts_fresh:
                self.lab.docker.exec(self.lab.host(host), ["sh", "-c", "pkill -x sleep; rm -f /tmp/pupitre-acc-*; rm -rf /etc/pupitre-acc"], user="0", check=False)

    # -- the run --------------------------------------------------------------------------------------------------

    def run(self, report, selected=None) -> list:
        """Run the scenarios in order. A scenario that fails never stops the next one."""
        for item in REGISTRY:
            if selected and not any(item.group == s or fnmatch.fnmatchcase(item.name, s) for s in selected):
                continue
            started = time.monotonic()
            status, detail = OK, ""
            try:
                item.fn(self)
                problems = self._scan(item)
                if problems:
                    status, detail = FAIL, "secrets found after the scenario:\n" + "\n".join(problems)
            except Skip as error:
                status, detail = SKIP, str(error)
            except AssertionError as error:
                status, detail = FAIL, "%s" % error
            except Exception:  # a defect of the harness or of Docker: report it with the traceback
                status, detail = FAIL, traceback.format_exc()
            finally:
                self._after(item)
            seconds = time.monotonic() - started
            self.table.append((item.name, status, seconds, detail))
            if status == OK:
                report.ok(item.name, "%.0fs" % seconds)
            elif status == SKIP:
                report.skip(item.name, detail)
            else:
                report.fail(item.name, detail)
        return self.table

    def _scan(self, item) -> list:
        if not item.scan:
            return []
        return scan.scan_lab(self.lab, list(self.lab.instances.values()), raw_runs=self.vault_runs)

    def _after(self, item) -> None:
        """Leave the shared parts clean for the next scenario."""
        if self.volume_instance is not None and self.volume_instance.alive():
            self.cancel_live(self.volume_instance)
        for inst in self.pg_instances.values():
            if inst.alive():
                self.cancel_live(inst)
        self.clean_hosts()
        if self.hosts_fresh:
            self.lab.reset_sshd()
        for page in self.extra_pages:
            page.kill()
        self.extra_pages = []
