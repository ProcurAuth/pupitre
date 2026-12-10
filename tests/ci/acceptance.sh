#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Run the acceptance tests of 8.12: a real ansible-playbook in a container against throwaway host containers with systemd
# and SSH. The page is a test client. Both profiles run, with two instances on one PostgreSQL.
#
# Use: tests/ci/acceptance.sh [--bin PATH] [--require-server] [--stage STAGE]... [--scenario NAME]... [--remove-images]
#
#   --bin PATH        Use this static binary. Without it, the script builds one with scripts/static.sh.
#   --require-server  Fail, do not skip, when `pupitre serve` of the binary is a stub.
#   --stage STAGE     Run one stage: images, configs, smoke or scenarios. Repeat the option for more. The default is all.
#   --scenario NAME   Run one scenario, a glob such as `volume.*`, or a group: volume, postgres, facts, sandbox.
#   --remove-images   Remove the local images `pupitre-acc-*` at the end.
#
# Steps: the unit tests of the harness, the run of tests/acceptance/run.py, and the cleanup check.
# The cleanup check lists each container, network and volume with the label or the name prefix of the run. It removes
# what it finds and fails. It never touches a resource of another run, and it never prunes.
# Without Docker the script prints SKIPPED and ends with the code 0, after the unit tests.
# The script makes only local images. It never pulls an image and it never pushes one.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

bin=""
runner_args=()
remove_images=0
while [ "$#" -gt 0 ]; do
    case "$1" in
        --bin) bin="${2:?use --bin PATH}"; shift 2 ;;
        --require-server) runner_args+=(--require-server); shift ;;
        --stage) runner_args+=(--stage "${2:?use --stage STAGE}"); shift 2 ;;
        --scenario) runner_args+=(--scenario "${2:?use --scenario NAME}"); shift 2 ;;
        --remove-images) remove_images=1; runner_args+=(--remove-images); shift ;;
        -h | --help) sed -n '3,19p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "unknown option: $1 (use --help)" >&2; exit 2 ;;
    esac
done

echo "== unit tests of the harness"
python3 -I -m unittest discover -s tests/acceptance/unit

if ! command -v docker >/dev/null 2>&1 || ! docker info >/dev/null 2>&1; then
    echo "SKIPPED: Docker is not available, so the acceptance tests did not run"
    exit 0
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/pupitre-acc-ci.XXXXXX")"
trap 'rm -rf "$work"' EXIT

if [ -z "$bin" ]; then
    echo "== build the static binary"
    scripts/static.sh --out "$work/bin"
    bin="$work/bin/pupitre"
fi
[ -x "$bin" ] || { echo "no executable binary: $bin" >&2; exit 2; }

echo "== acceptance tests"
set +e
python3 -I tests/acceptance/run.py --bin "$bin" ${runner_args[@]+"${runner_args[@]}"} 2>&1 | tee "$work/run.log"
status="${PIPESTATUS[0]}"
set -e

echo "== cleanup check"
run_id="$(sed -n 's/^run \([0-9a-f]\{8\}\)$/\1/p' "$work/run.log" | head -n 1)"
left=0
if [ -n "$run_id" ]; then
    prefix="pupitre-acc-$run_id-"
    label="label=pupitre-acc.run=$run_id"
    found="$( {
        docker ps --all --format '{{.Names}}' --filter "$label"
        docker ps --all --format '{{.Names}}' --filter "name=^$prefix"
        docker network ls --format '{{.Name}}' --filter "$label"
        docker network ls --format '{{.Name}}' --filter "name=^$prefix"
        docker volume ls --format '{{.Name}}' --filter "$label"
        docker volume ls --format '{{.Name}}' --filter "name=^$prefix"
    } | sort -u)"
    if [ -n "$found" ]; then
        left=1
        echo "left over by the run $run_id:" >&2
        printf '  %s\n' $found >&2
        python3 -I tests/acceptance/run.py --cleanup "$run_id" >&2 || true
    else
        echo "ok: nothing is left of the run $run_id"
    fi
else
    echo "no run id in the output: the run did not start"
    status=1
fi
if [ "$remove_images" -eq 1 ]; then
    remaining="$(docker image ls --format '{{.Repository}}:{{.Tag}}' | grep '^pupitre-acc-' || true)"
    if [ -n "$remaining" ]; then
        echo "images that --remove-images left:" >&2
        printf '  %s\n' $remaining >&2
        left=1
    fi
fi

if [ "$status" -ne 0 ] || [ "$left" -ne 0 ]; then
    echo "FAILED"
    exit 1
fi
echo "PASSED"
