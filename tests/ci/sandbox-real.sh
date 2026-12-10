#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# The real tests of the sandbox (4.20, 7.15, 8.12) in throwaway containers with a real ansible-core.
#
# First the script builds the test binary in a container whose build folders are in RAM (tmpfs). It
# creates no Docker volume. The three binaries are static glibc binaries (the gnu target with
# `-C target-feature=+crt-static`, as the release build of 8.3), so they run in any lab image, whatever its
# C library. It copies the binary of the test, the binary `pupitre` and the examples
# `sandbox_probe` and `listen_probe` into a temporary folder on the host. Then it runs the test binary in one runner
# image for each version of ansible-core, with no seccomp profile of Docker. So the controls of the
# tests reach the kernel, and they prove that the filter of Pupitre, not the profile of Docker,
# refuses each escape. The container is not privileged and has no network.
#
# The images are local. The script never pulls an image, never builds one and never pushes one. An
# image of the name pupitre-plugin-test:<name>-<hash> must exist for each name of SANDBOX_LABS. The
# default names are core-2.19 and core-2.20: the sandbox accepts these versions only (7.8). If Docker
# or an image is not available, the script says SKIPPED and exits with the code 0.
#
# The build has no network. The crates that the volume of the registry lacks (for example `ml-kem`) come from the
# folder EXTRA_CH, a plain folder with a `registry` folder as `cargo` makes it, as `broker-real.sh` uses it. Without
# EXTRA_CH, the script uses an empty temporary folder.
#
# Use: tests/ci/sandbox-real.sh [TEST_FILTER]
# Variables: SANDBOX_LABS (names, separated by spaces), TSIZE (size of the RAM build folder), EXTRA_CH (the extra
# crates, read only).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
# shellcheck source=../../scripts/docker-env.sh
source "$root/scripts/docker-env.sh"

skip() {
    echo "SKIPPED: the real tests of the sandbox did not run: $1" >&2
    exit 0
}

command -v docker >/dev/null 2>&1 || skip "docker is not installed"
docker info >/dev/null 2>&1 || skip "the docker daemon does not answer"
docker image inspect "$image" >/dev/null 2>&1 || skip "the development image $image is not local"
docker volume inspect "$registry_volume" >/dev/null 2>&1 || skip "the volume $registry_volume of the crates does not exist"

labs=()
for name in ${SANDBOX_LABS:-core-2.19 core-2.20}; do
    found="$(docker image ls --format '{{.Repository}}:{{.Tag}}' | grep "^pupitre-plugin-test:${name}-" | head -n 1 || true)"
    [ -n "$found" ] || skip "no local image pupitre-plugin-test:${name}-*"
    labs+=("$found")
done

case "$(uname -m)" in
    x86_64 | amd64) target=x86_64-unknown-linux-gnu ;;
    aarch64 | arm64) target=aarch64-unknown-linux-gnu ;;
    *) echo "sandbox-real: unsupported architecture $(uname -m)" >&2; exit 2 ;;
esac

out="$(mktemp -d)"
extra_made=""
if [ -n "${EXTRA_CH:-}" ]; then
    extra="$EXTRA_CH"
else
    extra="$(mktemp -d)"
    extra_made=1
fi
trap 'rm -rf "$out"; if [ -n "$extra_made" ]; then rm -rf "$extra"; fi' EXIT
mkdir -p "$out/$target/debug/examples" "$out/$target/debug/deps"

# The target folder is /cargo-target, so the path of the binary `pupitre` that the test holds
# (/cargo-target/<target>/debug/pupitre) is the path in the run containers below.
docker run --rm --network none --user "$uid:$gid" \
    --tmpfs "/cargo-target:size=${TSIZE:-12g},mode=1777,exec" --tmpfs /ch:size=1g,mode=1777 \
    --volume "$root:/work:ro" --volume "$registry_volume:/ro-cargo:ro" --volume "$extra:/extra:ro" \
    --volume "$out:/out" --workdir /work \
    --env CARGO_TARGET_DIR=/cargo-target --env CARGO_HOME=/ch --env HOME=/ch --env CARGO_INCREMENTAL=0 \
    --env RUSTFLAGS="-C target-feature=+crt-static" --env TARGET="$target" \
    "$image" sh -c '
        set -e
        cp -r /ro-cargo/. /ch/
        cp -r /extra/. /ch/ 2>/dev/null || true
        cargo test -p pupitre --no-run --locked --target "$TARGET"
        cargo build -p pupitre -p pupitre-runner --examples --locked --target "$TARGET"
        d="/cargo-target/$TARGET/debug"
        cp "$d/pupitre" "/out/$TARGET/debug/pupitre"
        cp "$d/examples/sandbox_probe" "/out/$TARGET/debug/examples/sandbox_probe"
        cp "$d/examples/listen_probe" "/out/$TARGET/debug/examples/listen_probe"
        exe="$(ls -t "$d"/deps/sandbox_real-* | grep -v "\.d$" | head -1)"
        cp "$exe" "/out/$TARGET/debug/deps/sandbox_real"
    '

# 6.15: with `landlock` the start check reads the group of the user in /etc/passwd, and it stops when the file has no line
# for the user. The lab images know no line for the uid of this run, so the script gives a file with the line of the user.
printf 'root:x:0:0:root:/root:/bin/sh\nlab:x:%s:%s::/tmp:/bin/sh\n' "$uid" "$gid" > "$out/passwd"

status=0
for lab in "${labs[@]}"; do
    echo "== sandbox real tests in $lab"
    name="pupitre-sandbox-real-$$"
    docker run --rm --name "$name" --network none --user "$uid:$gid" \
        --security-opt seccomp=unconfined \
        --volume "$out:/cargo-target:ro" --volume "$out/passwd:/etc/passwd:ro" \
        --env PUPITRE_SANDBOX_REAL=strict \
        --entrypoint "/cargo-target/$target/debug/deps/sandbox_real" "$lab" --test-threads=4 --nocapture "$@" || status=1
done
exit "$status"
