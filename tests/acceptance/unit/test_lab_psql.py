# SPDX-License-Identifier: MIT OR Apache-2.0
"""The statement runner of the laboratory: the tables are in the schema `pupitre` (2.31)."""
import unittest

import support  # noqa: F401  (sets the path)
from harness.lab import Lab


class Result:
    out = " 42\n"


class FakeDocker:
    def __init__(self) -> None:
        self.calls = []

    def exec(self, container, argv, **kwargs):
        self.calls.append((container, argv))
        return Result()


class PsqlTest(unittest.TestCase):
    def test_psql_puts_the_schema_pupitre_in_the_search_path(self):
        lab = Lab.__new__(Lab)
        lab.docker = FakeDocker()
        lab.postgres_container = "pg-1"
        self.assertEqual(lab.psql("SELECT 1"), "42")
        container, argv = lab.docker.calls[0]
        self.assertEqual(container, "pg-1")
        self.assertEqual(argv[:3], ["env", "PGOPTIONS=-c search_path=pg_catalog,pupitre", "psql"])
        self.assertEqual(argv[-2:], ["-c", "SELECT 1"])


if __name__ == "__main__":
    unittest.main()
