#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Test the helper of the plan (10.3 to 10.9) with a real ansible-core, in throwaway Docker containers.
#
# First the script runs the Rust test `plan` in its mode "dump": it writes the built bytes of the helper
# (pupitre_runner::plan::HELPER) and of the callback plugin (pupitre_runner::plan::EVENTS_PLUGIN) to
# tests/plan/out/bin. For each line of the matrix, the script then runs helper_test.py (the helper on
# fixture copies) and real_test.py (the facts of ansible-core that 10.5, 10.9 and 8.12 take) in a
# container with no network. The counts go to tests/plan/out/<name>/*.json. Last the script runs the
# Rust test `plan` again. It reads the counts and the outlines, and it fails when a test failed or did
# not run.
#
# The images are local. The script never pulls an image, never builds one and never pushes one. An
# image of the name pupitre-plugin-test:<name>-<hash> must exist: <name> is core-2.19, core-2.20 or
# core-2.21. If Docker or an image is not available, the script says SKIPPED and exits with the code 0.
#
# The variable CARGO_RUN names the command that runs cargo. The default is scripts/cargo.sh. A caller
# that must not create a Docker volume gives another command, for example a script that builds in
# tmpfs. The command gets the arguments of cargo.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../../../.." && pwd)"
cargo_run="${CARGO_RUN:-$root/scripts/cargo.sh}"

# The names of the matrix: one image for each version of ansible-core.
matrix=(core-2.19 core-2.20 core-2.21)

skip() {
    echo "SKIPPED: the test of the helper of the plan with a real ansible-core did not run: $1" >&2
    exit 0
}

command -v docker >/dev/null 2>&1 || skip "docker is not installed"
docker info >/dev/null 2>&1 || skip "the docker daemon does not answer"

declare -A image
for name in "${matrix[@]}"; do
    found="$(docker image ls --format '{{.Repository}}:{{.Tag}}' | grep "^pupitre-plugin-test:${name}-" | head -n 1 || true)"
    [ -n "$found" ] || skip "no local image pupitre-plugin-test:${name}-*"
    image[$name]="$found"
done

rm -rf "$here/out"
mkdir -p "$here/out/bin"

"$cargo_run" test -p pupitre-runner --locked --test plan -- --exact dump_the_built_programs

for name in "${matrix[@]}"; do
    mkdir -p "$here/out/$name"
    for suite in helper real sources; do
        docker run --rm --network none --user "$(id -u):$(id -g)" --env HOME=/tmp \
            --env PUPITRE_PLAN_BIN=/plan-bin \
            --env PUPITRE_PLAN_CASES=/plan-cases \
            --volume "$root/tests/fixtures/plan:/plan-cases:ro" \
            --volume "$here:/plan-tests:ro" \
            --volume "$here/out/bin:/plan-bin:ro" \
            --volume "$here/out/$name:/results" \
            "${image[$name]}" python3 -I "/plan-tests/${suite}_test.py" "/results/$suite.json"
    done
done

"$cargo_run" test -p pupitre-runner --locked --test plan
echo "helper tests: ok"
