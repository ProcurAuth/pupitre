#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# The real tests of the delegated cgroup (4.19, 6.13): the tests of `crates/pupitre-runner/tests/cgroup_real.rs`
# that carry `#[ignore]`. They need a cgroup v2 subtree that a user who is not root can write, with the controllers
# `pids` and `memory`. Docker gives it: the script starts one throwaway container with systemd (the host image of the
# acceptance lab), and it runs the test binary as a transient service of a user who is not root.
#
# Use: tests/ci/cgroup-real.sh
#   1. It builds the test binary in the development image, with `cargo test --no-run`.
#   2. It starts one container with systemd and a private cgroup namespace. The name starts with `pupitre-cgroup-real-`.
#   3. It runs the tests `delegated_*` in a service with `Delegate=yes`: this is how an operator runs Pupitre.
#   4. It runs the test `no_delegation_stops_the_start` in a service with no `Delegate=yes`.
#   5. It removes the container, also after an error.
# The script never pushes an image and never connects to a host. It builds the host image from the recipe of the
# acceptance lab when the local cache lacks it: the layers come from the cache of the lab.
# With PUPITRE_CGROUP_RAM=1 (or --ram), cargo builds in a folder of /dev/shm and the script makes no Docker volume.
# The script prints SKIPPED and exits 0 when Docker is absent.
set -euo pipefail

ram="${PUPITRE_CGROUP_RAM:-0}"
[ "${1:-}" = "--ram" ] && ram=1

if ! command -v docker >/dev/null 2>&1 || ! docker info >/dev/null 2>&1; then
    echo "SKIPPED: Docker is not available"
    exit 0
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
# shellcheck source=../../scripts/docker-env.sh
source "$root/scripts/docker-env.sh"
ensure_image

images="$root/tests/acceptance/images"
host_image="pupitre-cgroup-lab:$(cat "$images/Dockerfile.host" "$images/sshd-acceptance.conf" | sha256sum | cut -c1-12)"
if ! docker image inspect "$host_image" >/dev/null 2>&1; then
    docker build --quiet --tag "$host_image" --file "$images/Dockerfile.host" "$images" >/dev/null
fi

work="$(mktemp -d)"
name="pupitre-cgroup-real-$$"
ramdir=""
cleanup() {
    docker rm --force --volumes "$name" >/dev/null 2>&1 || true
    rm -rf "$work"
    if [ -n "$ramdir" ]; then rm -rf "$ramdir"; fi
}
trap cleanup EXIT

if [ "$ram" = "1" ]; then
    ramdir="$(mktemp -d /dev/shm/pupitre-cgroup-real-build.XXXXXX)"
    chmod 1777 "$ramdir"
    mounts=(--volume "$registry_volume:/ro-cargo:ro" --volume "$ramdir:/cargo-target" --tmpfs /ch:size=1g,mode=1777,exec)
    cargo_env=(--env CARGO_HOME=/ch --env CARGO_TARGET_DIR=/cargo-target --env HOME=/ch)
    prefix="cp -r /ro-cargo/. /ch/ && "
else
    ensure_volumes
    mounts=(--volume "$registry_volume:/cargo-home" --volume "$target_volume:/cargo-target")
    cargo_env=(--env CARGO_HOME=/cargo-home --env CARGO_TARGET_DIR=/cargo-target --env HOME=/cargo-home)
    prefix=""
fi

# 1. The test binary. The JSON lines of cargo name its path in the target volume.
docker run --rm --user "$uid:$gid" \
    --volume "$root:/work" "${mounts[@]}" \
    --workdir /work "${cargo_env[@]}" --env CARGO_INCREMENTAL=0 \
    "$image" sh -c "${prefix}"'cargo test -p pupitre-runner --test cgroup_real --no-run --locked --message-format=json' \
    >"$work/build.json"
exe="$(python3 -I - "$work/build.json" <<'PY'
import json, sys
path = None
for line in open(sys.argv[1], encoding="utf-8"):
    try:
        message = json.loads(line)
    except ValueError:
        continue
    if message.get("reason") == "compiler-artifact" and message.get("executable") and message["target"]["name"] == "cgroup_real":
        path = message["executable"]
print(path or "")
PY
)"
if [ -z "$exe" ]; then
    echo "cgroup-real: no test binary in the build output" >&2
    exit 1
fi
if [ "$ram" = "1" ]; then
    cp "${exe/#\/cargo-target/$ramdir}" "$work/cgroup_real"
else
    docker run --rm --user "$uid:$gid" --volume "$target_volume:/t:ro" --volume "$work:/out" \
        "$image" cp "${exe/#\/cargo-target/\/t}" /out/cgroup_real
fi

# 2. The container: systemd as PID 1, a private cgroup namespace and writable cgroups.
docker run --detach --name "$name" --label pupitre-cgroup-real=1 \
    --tmpfs /run --tmpfs /run/lock --tmpfs /tmp:rw,exec,mode=1777 \
    --cgroupns private --security-opt writable-cgroups=true \
    --memory 2g --pids-limit 2048 \
    "$host_image" >/dev/null
for _ in $(seq 1 60); do
    state="$(docker exec "$name" systemctl is-system-running 2>/dev/null || true)"
    case "$state" in running | degraded) break ;; esac
    sleep 1
done
docker cp "$work/cgroup_real" "$name:/opt-cgroup_real"
docker exec --user 0 "$name" sh -c 'mkdir -p /opt/lab && mv /opt-cgroup_real /opt/lab/cgroup_real && chmod 0755 /opt/lab/cgroup_real'

# 3. The service with `Delegate=yes` and a user who is not root (uid 2000 of the image).
echo "== delegated tests: a service with Delegate=yes, user deploy"
docker exec --user 0 "$name" systemd-run --quiet --wait --pipe --collect \
    --uid=deploy --gid=deploy --property=Delegate=yes --setenv=HOME=/tmp \
    /opt/lab/cgroup_real --ignored --test-threads=1 delegated_

# 4. The service with no delegation.
echo "== no delegation: a service with no Delegate=yes, user deploy"
docker exec --user 0 "$name" systemd-run --quiet --wait --pipe --collect \
    --uid=deploy --gid=deploy --setenv=HOME=/tmp \
    /opt/lab/cgroup_real --ignored --test-threads=1 --exact no_delegation_stops_the_start

echo "cgroup-real: ok"
