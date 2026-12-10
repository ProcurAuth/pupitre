#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Job `plugin-dirs-parity` (2.2, 9.11): the folder names that rule F6 refuses as plugin folders are the
# plugin loader folders of ansible-core. It reads `crates/pupitre-core/src/analysis/plugin_dirs.rs` and compares
# it with `get_all_plugin_loaders()` and `add_all_plugin_dirs()` of ansible-core 2.19, 2.20 and 2.21. It also runs a
# local task and checks that its current folder is the folder of the playbook (the fact behind F6 for a `.py` file).
# Use: tests/ci/plugin-dirs-parity.sh [--versions "2.19 2.20 2.21"] [--allow-skip]
#
# The script uses the local images of the YAML parity job (see yaml-parity.sh), with the repository mounted
# read only and no network. It builds no Rust code. When Docker or an image is not available, the script prints
# FAILED and exits with 1. With the argument --allow-skip, it prints SKIPPED and exits with 0 instead.
# A difference makes the script exit with 1.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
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
        echo "SKIPPED: the plugin folder parity test did not run: $1" >&2
        exit 0
    fi
    echo "FAILED: the plugin folder parity test did not run: $1 (give --allow-skip to accept this)" >&2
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

for v in $versions; do
    tag="$(image "$v")"
    docker run --rm --network none --user "$(id -u):$(id -g)" --volume "$root:/work:ro" --workdir /tmp --tmpfs /tmp:size=16m,mode=1777 --env HOME=/tmp \
        --env PYTHONDONTWRITEBYTECODE=1 "$tag" \
        python3 -I -W ignore /work/tests/ci/plugin-dirs-parity/check.py /work/crates/pupitre-core/src/analysis/plugin_dirs.rs
done
echo "plugin-dirs-parity: ok"
