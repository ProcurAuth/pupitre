# SPDX-License-Identifier: MIT OR Apache-2.0
"""The frame of the scenarios: the registry, the selection, the scan after a scenario, and the table of the results."""
import io
import unittest

import support  # noqa: F401  (sets the path)
import scenarios
from scenarios import common
from harness.client import ApiError
from harness.report import FAIL, OK, SKIP, Report


class FakeLab:
    def __init__(self):
        self.instances = {}


class Args:
    pass


class FrameTest(unittest.TestCase):
    def setUp(self):
        self.saved = list(common.REGISTRY)
        common.REGISTRY.clear()

    def tearDown(self):
        common.REGISTRY[:] = self.saved

    def context(self):
        ctx = common.Context(FakeLab(), Args(), lambda text: None)
        ctx._after = lambda item: None
        ctx._scan = lambda item: []
        return ctx

    def test_the_status_of_each_kind_of_end(self):
        @common.scenario("t.pass", "t")
        def passing(ctx):
            """Pass."""

        @common.scenario("t.fail", "t")
        def failing(ctx):
            """Fail."""
            common.expect(False, "a check failed")

        @common.scenario("t.skip", "t")
        def skipping(ctx):
            """Skip."""
            raise common.Skip("no image")

        @common.scenario("t.crash", "t")
        def crashing(ctx):
            """Crash."""
            {}["x"]

        report = Report(io.StringIO())
        table = self.context().run(report)
        self.assertEqual([(name, status) for name, status, _s, _d in table], [("t.pass", OK), ("t.fail", FAIL), ("t.skip", SKIP), ("t.crash", FAIL)])
        self.assertIn("a check failed", table[1][3])
        self.assertIn("KeyError", table[3][3])
        self.assertTrue(report.failed)

    def test_a_failure_never_stops_the_next_scenario(self):
        order = []

        @common.scenario("t.one", "t")
        def one(ctx):
            order.append(1)
            raise common.Failure("no")

        @common.scenario("t.two", "t")
        def two(ctx):
            order.append(2)

        self.context().run(Report(io.StringIO()))
        self.assertEqual(order, [1, 2])

    def test_the_selection_takes_a_name_a_glob_or_a_group(self):
        ran = []
        for name, group in (("a.one", "a"), ("a.two", "a"), ("b.one", "b")):
            common.REGISTRY.append(common.Scenario(lambda ctx, n=name: ran.append(n), name, group, True, ""))
        for selected, expected in ((["a.one"], ["a.one"]), (["a"], ["a.one", "a.two"]), (["*.one"], ["a.one", "b.one"]), (["nothing"], [])):
            del ran[:]
            self.context().run(Report(io.StringIO()), selected)
            self.assertEqual(ran, expected, selected)

    def test_a_secret_found_after_a_scenario_is_a_failure_without_the_secret(self):
        @common.scenario("t.leak", "t")
        def leaking(ctx):
            """Pass, then leak."""

        ctx = self.context()
        ctx._scan = lambda item: ["v1 runner/runs/x/ssh.json: the vault password"]
        table = ctx.run(Report(io.StringIO()))
        self.assertEqual(table[0][1], FAIL)
        self.assertIn("secrets found after the scenario", table[0][3])

    def test_a_scenario_without_scan_is_not_scanned(self):
        scanned = []

        @common.scenario("t.noscan", "t", scan=False)
        def quiet(ctx):
            """No scan."""

        ctx = common.Context(FakeLab(), Args(), lambda text: None)
        ctx._after = lambda item: None
        original = common.scan.scan_lab
        common.scan.scan_lab = lambda *a, **k: scanned.append(1) or ["leak"]
        try:
            table = ctx.run(Report(io.StringIO()))
        finally:
            common.scan.scan_lab = original
        self.assertEqual((table[0][1], scanned), (OK, []))

    def test_the_cleaning_runs_after_each_scenario(self):
        cleaned = []

        @common.scenario("t.clean", "t")
        def fails(ctx):
            """Fail."""
            raise common.Failure("no")

        ctx = common.Context(FakeLab(), Args(), lambda text: None)
        ctx._after = lambda item: cleaned.append(item.name)
        ctx._scan = lambda item: []
        ctx.run(Report(io.StringIO()))
        self.assertEqual(cleaned, ["t.clean"])


class HelpersTest(unittest.TestCase):
    def test_wait_for_returns_the_value_and_times_out_with_the_last_state(self):
        values = iter([None, 0, "done"])
        self.assertEqual(common.wait_for(lambda: next(values), 5, "x", step=0.01), "done")
        with self.assertRaises(common.Failure) as caught:
            common.wait_for(lambda: None, 0.1, "the end", step=0.02)
        self.assertIn("the end", str(caught.exception))

    def test_wait_for_keeps_waiting_after_an_api_error(self):
        calls = []

        def check():
            calls.append(1)
            if len(calls) < 3:
                raise ApiError(503, "runner_unavailable", {})
            return True

        self.assertTrue(common.wait_for(check, 5, "x", step=0.01))

    def test_api_code_returns_the_error_and_fails_when_the_call_works(self):
        def failing():
            raise ApiError(409, "host_busy", {"error": "host_busy"})

        self.assertEqual(common.api_code(failing)[:2], (409, "host_busy"))
        with self.assertRaises(common.Failure):
            common.api_code(lambda: None)

    def test_the_host_states_come_from_the_last_host_result(self):
        events = [
            {"kind": "host_result", "host": "a", "status": "ok"},
            {"kind": "host_result", "host": "b", "status": "unreachable"},
            {"kind": "host_result", "host": "a", "status": "failed"},
            {"kind": "stats"},
        ]
        self.assertEqual(common.host_result_states(events), {"a": "failed", "b": "unreachable"})

    def test_expect_equal_shows_both_values(self):
        with self.assertRaises(common.Failure) as caught:
            common.expect_equal(1, 2, "the count")
        self.assertIn("expected 2, got 1", str(caught.exception))


class CatalogTest(unittest.TestCase):
    """The real registry covers each scenario of 8.12."""

    def names(self):
        return {name for name, _group, _text in scenarios.catalog()}

    def test_each_scenario_of_the_brief_exists(self):
        wanted = {
            "volume.check", "volume.apply", "volume.stop", "volume.busy_host", "volume.cap", "volume.page_lost",
            "volume.reload_reattaches", "volume.adoption", "volume.key_types", "volume.vault", "volume.login_grace",
            "volume.kex_openssh_10_0", "volume.kex_curve_only", "volume.prefix_proxy", "postgres.page_and_runner", "postgres.takeover_in_sign_wait",
            "postgres.pause_before_start", "postgres.input_ttl", "postgres.flood", "postgres.bad_mac_seal_key", "postgres.two_applies",
            "facts.workers_call_setsid", "facts.dev_shm_needed", "facts.connection_variables", "facts.mux_messages", "facts.yaml_line_ends",
            "sandbox.refused_calls", "sandbox.control_without_sandbox", "sandbox.controller_play", "postgres.page_only_instance", "scan.control", "facts.control_path_name",
        }
        self.assertEqual(wanted - self.names(), set())

    def test_names_are_unique_and_documented(self):
        catalog = scenarios.catalog()
        names = [n for n, _g, _t in catalog]
        self.assertEqual(len(names), len(set(names)))
        for name, group, text in catalog:
            self.assertTrue(name.startswith(group + "."), name)
            self.assertTrue(text, "%s has no description" % name)
            self.assertLessEqual(len(text.split()), 60, name)


if __name__ == "__main__":
    unittest.main()
