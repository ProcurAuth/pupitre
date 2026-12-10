#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Run real_test.py in a local image of each ansible-core version and keep the facts in out/<version>/.
# The images come from tests/ci/yaml-parity/Dockerfile. Set IMAGE_TAG to the tag suffix of the local images.
# The script uses no network and pushes nothing. Use: IMAGE_TAG=78018cde ./run.sh
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
tag="${IMAGE_TAG:?set IMAGE_TAG}"
for version in core-2.19 core-2.20 core-2.21; do
    out="$here/out/$version"
    mkdir -p "$out"
    docker run --rm --network none --read-only --tmpfs /tmp -e HOME=/tmp -e ANSIBLE_HOME=/tmp/ansible --user "$(id -u):$(id -g)" \
        -v "$here/real_test.py:/real/real_test.py:ro" -v "$out:/out" \
        "pupitre-plugin-test:$version-$tag" python3 -I /real/real_test.py /out/result.json
done
