#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# The job env-readers (6.25): no code of Pupitre reads the environment of the process, except the
# crate hclconf, which reads it one time in CapturedEnvironment. The scan reads the Rust files; it needs
# python3 only. It first checks itself with the files of tests/ci/env-readers/fixtures.
# Use: tests/ci/env-readers.sh
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
scan="$root/tests/ci/env-readers/scan.py"

python3 -I "$scan" --self-test "$root/tests/ci/env-readers/fixtures"
python3 -I "$scan" "$root"
