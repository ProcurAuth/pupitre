#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Run the tests of the page in the page image: Node 22, Chromium and the OpenSSH client. The host needs only Docker.
# Use: scripts/page.sh image                      build the image (one time for each version of tests/page/Dockerfile)
#      scripts/page.sh check                      the Node unit tests: the fake API, tests/page/unit and tests/page/keybox
#      scripts/page.sh beh <sections|all> [--base <url>]
#                                                  the behaviour checks of the page, on the fake API or on a real binary
#      scripts/page.sh shots [--base <url>]       screenshots of the page in private/page-shots/
# <sections> is a comma list of section names or of groups (tests/page/beh/sections.json).
# With --base, the container uses the network of the host, so that it can reach a binary at 127.0.0.1.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# The tag is the start of the SHA-256 of the Dockerfile. A changed recipe gives a new image.
image="pupitre-page:$(sha256sum "$root/tests/page/Dockerfile" | cut -c1-12)"

# Build the image one time for each version of the Dockerfile. The image is local. No script pushes an image.
ensure_image() {
    if ! docker image inspect "$image" >/dev/null 2>&1; then
        docker build --quiet --tag "$image" --file "$root/tests/page/Dockerfile" "$root/tests/page" >/dev/null
    fi
}

# Run one command in the image, as the host user. The repository is mounted and Chromium has a writable HOME.
run_in_image() {
    local network=()
    if [ "${PAGE_HOST_NETWORK:-0}" = "1" ]; then network=(--network host); fi
    docker run --rm "${network[@]}" \
        --user "$(id -u):$(id -g)" --env HOME=/tmp \
        --volume "$root:/work" --workdir /work \
        "$image" "$@"
}

usage() {
    echo "use: scripts/page.sh image | check | beh <sections|all> [--base <url>] | shots [--base <url>]" >&2
    exit 2
}

# Set PAGE_HOST_NETWORK when the arguments have --base.
uses_base() {
    for arg in "$@"; do
        if [ "$arg" = "--base" ]; then PAGE_HOST_NETWORK=1; fi
    done
}

command="${1:-}"
[ -n "$command" ] || usage
shift
case "$command" in
    image)
        ensure_image
        echo "$image"
        ;;
    check)
        ensure_image
        # Node 22 takes globs, not folders. A folder that does not exist yet is not an error.
        run_in_image sh -c '
            set -e
            node --test tests/page/fake/
            for dir in tests/page/unit tests/page/keybox; do
                if [ -d "$dir" ]; then node --test "$dir/**/*.test.mjs"; else echo "check: no $dir yet"; fi
            done'
        ;;
    beh)
        [ "$#" -ge 1 ] || usage
        sections="$1"
        shift
        uses_base "$@"
        ensure_image
        PAGE_HOST_NETWORK="${PAGE_HOST_NETWORK:-0}" run_in_image node tests/page/run_beh.mjs --sections "$sections" "$@"
        ;;
    shots)
        uses_base "$@"
        ensure_image
        PAGE_HOST_NETWORK="${PAGE_HOST_NETWORK:-0}" run_in_image node tests/page/shots.mjs "$@"
        ;;
    *)
        usage
        ;;
esac
