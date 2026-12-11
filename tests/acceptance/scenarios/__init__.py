# SPDX-License-Identifier: MIT OR Apache-2.0
"""The scenarios of the acceptance tests (8.12). Each module registers its scenarios with `@scenario`."""
from .common import REGISTRY, Context, Failure, Skip, scenario  # noqa: F401
from . import volume, postgres, seed, facts, sandbox, control  # noqa: F401  (the import registers the scenarios)


def catalog() -> list:
    """The list of (name, group, description) in the order of the runs."""
    return [(s.name, s.group, s.description) for s in REGISTRY]


def run_all(ctx, report, selected=None) -> list:
    """Run the scenarios and return the table of (name, status, seconds)."""
    return ctx.run(report, selected)
