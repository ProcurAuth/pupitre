#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Job `cfg-parity` (2.2, 2.13, 4.12): the reader of `ansible.cfg` and the reader of INI values give what
# Python and ansible-core give. It runs the test `cfg_python_parity` of pupitre-core, with the test that
# needs ansible-core.
# Use: tests/ci/cfg-parity.sh [--versions "2.19 2.20 2.21"] [--allow-skip]
#
# Steps:
#   1. For each version, use the local image of the YAML parity job (see yaml-parity.sh) with ansible-core at
#      an exact version. The images are local and never pushed.
#   2. Copy the Python packages of the image to the folder tests/ci/cfg-parity/site. The test of the
#      `ConfigManager` of ansible-core reads them. The script removes the folder at its end.
#   3. Run the test with `scripts/cargo.sh`, or with the program that CARGO_RUN names (for example a script that
#      builds in memory). The Rust side writes the corpus and the answers of the readers.
#      The script cfg_facts.py compares them with `configparser`, `ast.literal_eval` and `ConfigManager`.
# When Docker or an image is not available, the script prints FAILED and exits with 1. With the argument
# --allow-skip, it prints SKIPPED and exits with 0 instead. A difference makes the script exit with 1.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
here="$root/tests/ci/cfg-parity"
recipe="$root/tests/ci/yaml-parity"

versions="2.19 2.20 2.21"
allow_skip=0
while [ $# -gt 0 ]; do
    case "$1" in
        --versions) versions="$2"; shift 2 ;;
        --allow-skip) allow_skip=1; shift ;;
        -h | --help) grep '^#' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "error: unknown option: $1" >&2; exit 2 ;;
    esac
done

# The base image with its digest and the versions of ansible-core: the same as yaml-parity.sh (7.8).
base="python:3.12-slim-bookworm@sha256:935c3c5b12357a7e10caa9c1e6ca5692344d97cf229832ef584be2cec9fc03df"
declare -A core=(["2.19"]="2.19.11" ["2.20"]="2.20.11" ["2.21"]="2.21.6")

skip() {
    if [ "$allow_skip" = 1 ]; then
        echo "SKIPPED: the parity test with ansible-core did not run: $1" >&2
        exit 0
    fi
    echo "FAILED: the parity test with ansible-core did not run: $1 (give --allow-skip to accept this)" >&2
    exit 1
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

trap 'rm -rf "$here/site"' EXIT

for v in $versions; do
    tag="$(image "$v")"
    rm -rf "$here/site"
    mkdir -p "$here/site"
    docker run --rm --network none --user "$(id -u):$(id -g)" --volume "$here/site:/out" "$tag" \
        sh -c 'cp -r "$(python3 -c "import ansible, os; print(os.path.dirname(os.path.dirname(ansible.__file__)))")"/. /out/'
    echo "ansible-core $v: packages copied" >&2
    "${CARGO_RUN:-$root/scripts/cargo.sh}" test -p pupitre-core --locked --test cfg_python_parity -- --include-ignored --nocapture
done
echo "cfg-parity: ok"
