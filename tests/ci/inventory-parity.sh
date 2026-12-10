#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Job `inventory-parity` (2.2): the folder model and `ansible-inventory --list` of ansible-core read the
# same hosts, groups, children and groups of each host. The hosts files are the files of
# tests/ci/inventory-parity/fixtures.
# Use: tests/ci/inventory-parity.sh [--versions "2.19 2.20 2.21"]
#
# Steps:
#   1. For each version, use the local image with ansible-core at an exact version. The recipe is the
#      recipe of tests/ci/yaml-parity/Dockerfile, so the two jobs share the images. The images are
#      local and never pushed.
#   2. For each version, run tests/ci/inventory-parity/inventory_tree.py in a container with no
#      network. It runs `ansible-inventory --list` on each fixture and writes the facts.
#   3. Run the test `folder_inventory_parity` of pupitre-core with `scripts/cargo.sh`. It reads the
#      fixtures with `folder::read` and compares the facts.
# The names of the fixtures give the claim: `same-*` is read by both with the same facts, `err-*` is
# refused by both, and `strict-*` is refused by the reader (2.7), whatever ansible-core does.
# The extension of a fixture gives the name of the hosts file: `ini` is `hosts.ini`, `yml` is `hosts.yml`, `yaml` is
# `hosts.yaml` and `plain` is `hosts`. ansible-core runs with the one plugin that the name gives (4.12).
# The variable CARGO_RUN names another program for the cargo step, for example a script that builds in memory.
# The script says SKIPPED and exits with 0 when Docker or an image is not available. A difference
# makes the script exit with 1.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
here="$root/tests/ci/inventory-parity"
recipe="$root/tests/ci/yaml-parity"

versions="2.19 2.20 2.21"
while [ $# -gt 0 ]; do
    case "$1" in
        --versions) versions="$2"; shift 2 ;;
        -h | --help) grep '^#' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "error: unknown option: $1" >&2; exit 2 ;;
    esac
done

# The base image with its digest and the versions of ansible-core: the same as yaml-parity.sh (7.8).
base="python:3.12-slim-bookworm@sha256:935c3c5b12357a7e10caa9c1e6ca5692344d97cf229832ef584be2cec9fc03df"
declare -A core=(["2.19"]="2.19.11" ["2.20"]="2.20.11" ["2.21"]="2.21.6")

skip() {
    echo "SKIPPED: the parity test with ansible-core did not run: $1" >&2
    exit 0
}

command -v docker >/dev/null 2>&1 || skip "docker is not installed"
docker info >/dev/null 2>&1 || skip "the docker daemon does not answer"

image() {
    local line="$1" version tag
    version="${core[$line]:-}"
    [ -n "$version" ] || { echo "error: unknown version $line (known: ${!core[*]})" >&2; exit 2; }
    tag="pupitre-plugin-test:core-$line-$(sha256sum "$recipe/Dockerfile" | cut -c1-8)"
    if ! docker image inspect "$tag" >/dev/null 2>&1; then
        echo "build $tag (ansible-core $version)" >&2
        docker build --quiet --tag "$tag" --build-arg "BASE=$base" --build-arg "ANSIBLE_CORE=$version" \
            --file "$recipe/Dockerfile" "$recipe" >/dev/null 2>&1 \
            || skip "cannot build $tag: the base image or the network is not available"
    fi
    echo "$tag"
}

rm -rf "$here/out"
mkdir -p "$here/out"

for v in $versions; do
    tag="$(image "$v")"
    docker run --rm --network none --user "$(id -u):$(id -g)" --env HOME=/tmp \
        --volume "$here/inventory_tree.py:/parity/inventory_tree.py:ro" \
        --volume "$here/fixtures:/parity/fixtures:ro" \
        --volume "$here/out:/out" \
        "$tag" python3 -I /parity/inventory_tree.py tree /parity/fixtures /out "core-$v" 2>/dev/null
    echo "ansible-core $v: facts written" >&2
done

"${CARGO_RUN:-$root/scripts/cargo.sh}" test -p pupitre-core --locked --test folder_inventory_parity -- --ignored --nocapture
echo "inventory-parity: ok"
