# SPDX-License-Identifier: MIT OR Apache-2.0
"""Helpers of the unit tests: the path of the harness, and a fake `docker` program."""
import os
import stat
import sys
import tempfile

ACCEPTANCE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REPO = os.path.dirname(os.path.dirname(ACCEPTANCE))
if ACCEPTANCE not in sys.path:
    sys.path.insert(0, ACCEPTANCE)


def fake_docker(folder: str, script: str) -> None:
    """Write a `docker` program in `folder`. `script` is the body of a POSIX shell script."""
    path = os.path.join(folder, "docker")
    with open(path, "w", encoding="utf-8") as handle:
        handle.write("#!/bin/sh\n" + script + "\n")
    os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)


def temp_dir() -> tempfile.TemporaryDirectory:
    return tempfile.TemporaryDirectory(prefix="pupitre-acc-unit-")
