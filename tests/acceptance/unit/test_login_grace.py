# SPDX-License-Identifier: MIT OR Apache-2.0
"""The scenario `volume.login_grace` (11.16): the page holds its signature until sshd has closed the connection.

OpenSSH 9.8 and later closes a silent connection after `LoginGraceTime` plus a random time of up to 4 s. A fixed page
delay of 5 s then lets the connection live in some runs. The tests use fakes: no Docker runs.
"""
import unittest
from unittest import mock

import support  # noqa: F401  (sets the path)
from scenarios import common, volume

STALE = "sshd[1]: Timeout before authentication for connection from 192.0.2.1 (an older scenario)"
CLOSED = "sshd[2]: Timeout before authentication for connection from 192.0.2.1 to 192.0.2.2, pid = 7"


class FakePage:
    def __init__(self, calls):
        self.calls = calls

    def status(self, run):
        self.calls.append(("status", run))
        return {"waiting": 1, "held": True}

    def hold(self, run, on):
        self.calls.append(("hold", on))


class FakeStarted:
    def __init__(self, calls, run):
        self.id = run
        self.page = FakePage(calls)


class FakeClient:
    def events(self, run):
        return [{"kind": "host_result", "host": "host-a", "status": "unreachable"}]


class FakeInstance:
    def client(self):
        return FakeClient()


class FakeLab:
    """The journal of host-a. The line of the close comes at the `after`-th read of the journal."""

    def __init__(self, calls, after):
        self.calls = calls
        self.after = after
        self.reads = 0

    def host_sshd_config(self, host, text):
        self.calls.append(("sshd", host, text))

    def host_ssh_journal(self, host):
        self.reads += 1
        lines = ["sshd[1]: Server listening on 0.0.0.0 port 22.", STALE]
        if self.reads >= self.after:
            lines.append(CLOSED)
        return "\n".join(lines) + "\n"


class FakeContext:
    def __init__(self, lab):
        self.lab = lab

    def volume(self):
        return FakeInstance()


class LoginGraceTest(unittest.TestCase):
    def run_scenario(self, after, ends):
        calls = []
        lab = FakeLab(calls, after)
        runs = []

        def start(ctx, playbook, mode, hosts, **kw):
            runs.append(kw)
            calls.append(("start", sorted(kw)))
            return FakeStarted(calls, "run-%d" % len(runs))

        def finish(ctx, started, timeout=150.0, inst=None):
            calls.append(("finish", started.id))
            return {"status": ends[started.id]}

        def quick(check, timeout, what, step=0.5):
            return common.wait_for(check, timeout, what, step=0.001)

        with mock.patch.object(volume, "start", start), mock.patch.object(volume, "finish", finish), mock.patch.object(volume, "wait_for", quick):
            volume.login_grace(FakeContext(lab))
        return calls, runs

    def test_p11_16_the_page_holds_the_signature_until_sshd_closes_the_connection(self):
        calls, runs = self.run_scenario(after=4, ends={"run-1": "failed", "run-2": "passed"})
        self.assertEqual(runs[0], {"hold": True}, "the first run holds the signature and has no fixed delay")
        self.assertEqual(runs[1], {"sign_delay_ms": 5000}, "the second run keeps the same page latency")
        self.assertEqual(calls[0], ("sshd", "host-a", "LoginGraceTime 2\n"))
        release = calls.index(("hold", False))
        self.assertGreater(release, calls.index(("status", "run-1")))
        self.assertLess(release, calls.index(("finish", "run-1")))

    def test_p11_16_a_line_of_an_older_scenario_does_not_count_as_the_close(self):
        lab_calls = []
        lab = FakeLab(lab_calls, 10 ** 9)
        started = FakeStarted(lab_calls, "run-1")

        def quick(check, timeout, what, step=0.5):
            return common.wait_for(check, 0.2, what, step=0.01)

        with mock.patch.object(volume, "start", lambda *a, **k: started), mock.patch.object(volume, "wait_for", quick):
            with self.assertRaises(common.Failure) as caught:
                volume.login_grace(FakeContext(lab))
        self.assertIn("LoginGraceTime", str(caught.exception))
        self.assertNotIn(("hold", False), lab_calls, "the page must not release the signature before the close")

    def test_p11_16_a_run_that_passes_with_a_held_signature_fails_the_scenario(self):
        with self.assertRaises(common.Failure) as caught:
            self.run_scenario(after=2, ends={"run-1": "passed", "run-2": "passed"})
        self.assertIn("expected 'failed', got 'passed'", str(caught.exception))


if __name__ == "__main__":
    unittest.main()
