#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Make the catalog of the Ansible options for each supported ansible-core version (10.17).
# Use: tools/options/gen.sh [--check] [--versions "2.19 2.20 2.21"]
#
# Steps:
#   1. For each version, use the local image with ansible-core at an exact version. The recipe and the
#      versions are the ones of tests/ci/yaml-parity.sh, so the jobs share the images. The images are
#      local and never pushed.
#   2. Run tools/options/gen.py in a container with no network. It runs `ansible-config list` and writes
#      the options that have an ini entry.
#   3. Without --check, write crates/pupitre-core/data/options/<version>.json. With --check, compare the
#      new text with the committed file and exit with 1 on a difference.
# The script says SKIPPED and exits with 0 when Docker or an image is not available.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
here="$root/tools/options"
data="$root/crates/pupitre-core/data/options"
recipe="$root/tests/ci/yaml-parity"

versions="2.19 2.20 2.21"
check=0
while [ $# -gt 0 ]; do
    case "$1" in
        --check) check=1; shift ;;
        --versions) versions="$2"; shift 2 ;;
        -h | --help) grep '^#' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "error: unknown option: $1" >&2; exit 2 ;;
    esac
done

# The base image with its digest and the versions of ansible-core: the same as yaml-parity.sh (7.8).
base="python:3.12-slim-bookworm@sha256:935c3c5b12357a7e10caa9c1e6ca5692344d97cf229832ef584be2cec9fc03df"
declare -A core=(["2.19"]="2.19.11" ["2.20"]="2.20.11" ["2.21"]="2.21.6")

skip() {
    echo "SKIPPED: the catalog of the Ansible options did not run: $1" >&2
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

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
failed=0

for v in $versions; do
    tag="$(image "$v")"
    docker run --rm --network none --user "$(id -u):$(id -g)" --env HOME=/tmp \
        --volume "$here/gen.py:/gen/gen.py:ro" \
        "$tag" python3 -I /gen/gen.py >"$tmp/$v.json"
    [ -s "$tmp/$v.json" ] || { echo "error: no catalog for ansible-core $v" >&2; exit 1; }
    if [ "$check" = 1 ]; then
        if cmp -s "$tmp/$v.json" "$data/$v.json"; then
            echo "ansible-core $v: no difference" >&2
        else
            echo "ansible-core $v: the committed catalog differs from a new run" >&2
            diff -u "$data/$v.json" "$tmp/$v.json" | head -40 >&2 || true
            failed=1
        fi
    else
        mkdir -p "$data"
        mv "$tmp/$v.json" "$data/$v.json"
        echo "ansible-core $v: wrote $data/$v.json" >&2
    fi
done

[ "$failed" = 0 ] || exit 1
echo "options catalog: ok"
