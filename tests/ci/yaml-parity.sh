#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Job `yaml-parity` (9.15, 8.9): the strict YAML reader of Pupitre and the parser of ansible-core read the
# same tree. The texts are the fixtures of tests/ci/yaml-parity/fixtures and many mutations of them.
# Use: tests/ci/yaml-parity.sh [--mutations N] [--seed S] [--versions "2.19 2.20 2.21"]
#
# Steps:
#   1. For each version, build a local image with ansible-core at an exact version (the recipe of
#      tests/ci/yaml-parity/Dockerfile). The images are local and never pushed.
#   2. Write the mutated texts, with a fixed seed, in tests/ci/yaml-parity/out/mut.
#   3. For each version, run tests/ci/yaml-parity/ansible_tree.py in a container with no network.
#      It writes the tree of each text, as ansible-core reads it.
#   4. Run the test `yaml::parity::parity_with_ansible_core` of pupitre-core with `scripts/cargo.sh`, or with the program that CARGO_RUN names.
#      It writes the tree of its own reader for each text and compares the two.
# The script says SKIPPED and exits with 0 when Docker or an image is not available. A difference
# between the two trees makes the script exit with 1.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
here="$root/tests/ci/yaml-parity"
recipe="$here"

mutations=3000
seed=20261124
versions="2.19 2.20 2.21"
while [ $# -gt 0 ]; do
    case "$1" in
        --mutations) mutations="$2"; shift 2 ;;
        --seed) seed="$2"; shift 2 ;;
        --versions) versions="$2"; shift 2 ;;
        -h | --help) grep '^#' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "error: unknown option: $1" >&2; exit 2 ;;
    esac
done

# name | base image with its digest | ansible-core version. The versions are the versions that Pupitre supports (7.8).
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

run_python() {
    local tag="$1"
    shift
    docker run --rm --network none --user "$(id -u):$(id -g)" --env HOME=/tmp \
        --volume "$here/ansible_tree.py:/parity/ansible_tree.py:ro" \
        --volume "$here/fixtures:/parity/fixtures:ro" \
        --volume "$here/out:/out" \
        "$tag" python3 -I /parity/ansible_tree.py "$@" 2>/dev/null
}

rm -rf "$here/out"
mkdir -p "$here/out"

first=""
for v in $versions; do
    tag="$(image "$v")"
    [ -n "$first" ] || first="$tag"
    if [ "$tag" = "$first" ] && [ ! -d "$here/out/mut" ]; then
        run_python "$tag" gen /parity/fixtures /out "$mutations" "$seed"
    fi
    run_python "$tag" tree /parity/fixtures /out "core-$v"
    echo "ansible-core $v: trees written" >&2
done

"${CARGO_RUN:-$root/scripts/cargo.sh}" test -p pupitre-core --locked --lib yaml::parity -- --ignored --nocapture
echo "yaml-parity: ok"
