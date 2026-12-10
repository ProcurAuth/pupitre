# SPDX-License-Identifier: MIT OR Apache-2.0
"""The report: the counts, the summary and the exit rule."""
import io
import unittest

import support  # noqa: F401  (sets the path)
from harness.report import FAIL, OK, SKIP, Report


class ReportTest(unittest.TestCase):
    def test_counts_and_failed(self):
        out = io.StringIO()
        report = Report(out)
        report.ok("a", "fine")
        report.skip("b", "why")
        self.assertFalse(report.failed)
        report.fail("c", "first line\nsecond line")
        self.assertTrue(report.failed)
        self.assertEqual((report.count(OK), report.count(SKIP), report.count(FAIL)), (1, 1, 1))
        self.assertIn("1 ok, 1 failed, 1 skipped", report.summary())
        text = out.getvalue()
        self.assertIn("ok    a - fine", text)
        self.assertIn("FAIL  c - first line", text)
        self.assertIn("      second line", text)

    def test_callback_form(self):
        report = Report(io.StringIO())
        report.callback("x", True)
        report.callback("y", False, "no")
        self.assertEqual([s for _n, s, _d in report.results], [OK, FAIL])


if __name__ == "__main__":
    unittest.main()
