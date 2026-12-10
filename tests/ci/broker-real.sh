#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# The Real tests of the SSH broker (4.22, 4.24, 8.12 rows "Broker and signer" and "Post-quantum key exchange").
#
# The lab is one throwaway container with no network (`--network none`). It holds the OpenSSH server and client of one
# Alpine release. The tests (`crates/pupitre/tests/broker_real.rs`) start their own `sshd` processes on 127.0.0.1: one
# with the default key exchange methods of the installed OpenSSH, and others with one classical method. They also start
# the binary `pupitre` with the command `ssh-broker`, play the runner node and the signer, and use `ssh`, `scp` and
# `sftp` as the processes of the child. A proxy of the test removes the name of the post-quantum method from the lists
# of the key exchange (the downgrade test). The script makes no Docker volume, publishes no image and removes its
# container and its files at the end, also after an error.
#
# The test binary and the binary `pupitre` are static glibc binaries (the gnu target with `-C target-feature=+crt-static`,
# as the release build of 8.3), so that they run in the Alpine image. They are built in
# RAM: the target folder of the build is a `tmpfs`, so no volume and no disk file grows. The build needs the registry
# volume of `scripts/docker-env.sh` (read only).
# The relay of the signer is the run store (2.25). The tests run on the profile `volume` (SQLite in memory) by default. With
# `BROKER_PROFILE=postgres` the script starts one throwaway PostgreSQL container (the server of `tests/ci/store-pg.sh`:
# TLS, tmpfs data folder, no network, no published port), and the lab joins its network. The version is `BROKER_PG_VERSION`
# (15 or 18, default 18). The script removes the container at the end.
# Use: tests/ci/broker-real.sh [TEST_FILTER]...
# Variables:
#   BROKER_PROFILE    `volume` (default) or `postgres`: the run store that holds the relay.
#   BROKER_PG_VERSION the PostgreSQL version for the profile `postgres`: 15 or 18 (default 18).
#   BROKER_LAB_IMAGE  the name of a local lab image. Else the script builds `pupitre-broker-lab` from `Dockerfile.lab`,
#                     which needs the network one time.
#   TSIZE             the size of the build `tmpfs` (default 12g).
#   EXTRA_CH          a folder of extra crates for the registry, for a build that adds a crate (optional).
#   LAB_SANDBOX       `landlock` (default) or `none`: the sandbox mode of the broker.
# Without Docker, the script prints SKIPPED and ends with 0.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

if ! command -v docker >/dev/null 2>&1 || ! docker info >/dev/null 2>&1; then
    echo "SKIPPED: broker-real needs Docker"
    exit 0
fi

# shellcheck source=../../scripts/docker-env.sh
source "$root/scripts/docker-env.sh"
ensure_image
here="$root/tests/ci/broker-real"

case "$(uname -m)" in
    x86_64 | amd64) target=x86_64-unknown-linux-gnu ;;
    aarch64 | arm64) target=aarch64-unknown-linux-gnu ;;
    *) echo "broker-real: unsupported architecture $(uname -m)" >&2; exit 2 ;;
esac

work="$(mktemp -d)"
chmod 755 "$work"
name="pupitre-broker-real-$$"
pg_name="pupitre-test-pg-broker-$$"
cleanup() {
    docker rm --force --volumes "$name" "$name-build" "$pg_name" >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap cleanup EXIT

# 1. The two static binaries, built in RAM.
static_image="pupitre-static:$(cat "$root/scripts/Dockerfile.dev" "$root/scripts/Dockerfile.static" | sha256sum | cut -c1-12)"
if ! docker image inspect "$static_image" >/dev/null 2>&1; then
    sed -E "s|^FROM pupitre-dev:[^[:space:]]+|FROM $image|" "$root/scripts/Dockerfile.static" \
        | docker build --quiet --tag "$static_image" --file - "$root/scripts" >/dev/null
fi
mkdir -p "$work/bin" "$work/extra"
extra="${EXTRA_CH:-$work/extra}"
mkdir -p "$extra"
net="none"
build_script='
set -e
cp -r /ro-cargo/. /ch/
cp -r /extra/. /ch/ 2>/dev/null || true
cargo build -p pupitre --bin pupitre --locked --target "$TARGET"
cargo test -p pupitre --test broker_real --no-run --locked --target "$TARGET" --message-format=json > /t/build.json
exe=$(grep -o "\"executable\":\"[^\"]*broker_real-[^\"]*\"" /t/build.json | head -1 | cut -d\" -f4)
[ -n "$exe" ] || { echo "broker-real: no test binary in the build output" >&2; exit 1; }
cp "$exe" /out/broker_real
cp "/t/$TARGET/debug/pupitre" /out/pupitre
'
docker run --rm --name "$name-build" --network "$net" --user "$uid:$gid" \
    --tmpfs "/t:size=${TSIZE:-12g},mode=1777,exec" --tmpfs /ch:size=1g,mode=1777 \
    --volume "$root:/work:ro" --volume "$registry_volume:/ro-cargo:ro" --volume "$extra:/extra:ro" \
    --volume "$work/bin:/out" --workdir /work \
    --env CARGO_TARGET_DIR=/t --env CARGO_HOME=/ch --env HOME=/ch --env CARGO_INCREMENTAL=0 --env TARGET="$target" \
    --env RUSTFLAGS="-C target-feature=+crt-static" \
    "$static_image" sh -c "$build_script"

# 2. The lab image.
lab_image="${BROKER_LAB_IMAGE:-pupitre-broker-lab:$(sha256sum "$here/Dockerfile.lab" | cut -c1-12)}"
if ! docker image inspect "$lab_image" >/dev/null 2>&1; then
    docker build --quiet --tag "$lab_image" --file "$here/Dockerfile.lab" "$here" >/dev/null
fi

# 2b. The profile `postgres`: the server, with the accounts of the tests (the same as `tests/ci/store-pg.sh`).
profile="${BROKER_PROFILE:-volume}"
net_args=(--network none)
pg_env=()
case "$profile" in
    volume) ;;
    postgres)
        pg_version="${BROKER_PG_VERSION:-18}"
        case "$pg_version" in
            15) pg_image="postgres:15-trixie@sha256:8cf673eb99f8b9042c9078ee4ca0e775428c77097e9d999bfc9ba4b4347f5733" ;;
            18) pg_image="postgres:18.4-trixie@sha256:a02db8cac496f15b094798a38254f14d6e00741f709360e5e00bb6668ea31636" ;;
            *) echo "broker-real: BROKER_PG_VERSION must be 15 or 18" >&2; exit 2 ;;
        esac
        docker image inspect "$pg_image" >/dev/null 2>&1 || { echo "broker-real: the image $pg_image is not in the local cache" >&2; exit 1; }
        pw() { head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n'; }
        admin_pw="$(pw)"; owner_pw="$(pw)"
        mkdir -p "$work/tls"
        openssl req -x509 -newkey rsa:2048 -nodes -keyout "$work/tls/ca.key" -out "$work/tls/ca.pem" -days 2 \
            -subj "/CN=pupitre-test-ca" >/dev/null 2>&1
        openssl req -x509 -newkey rsa:2048 -nodes -keyout "$work/tls/wrong-ca.key" -out "$work/tls/wrong-ca.pem" -days 2 \
            -subj "/CN=pupitre-test-wrong-ca" >/dev/null 2>&1
        openssl req -newkey rsa:2048 -nodes -keyout "$work/tls/server.key" -out "$work/tls/server.csr" \
            -subj "/CN=localhost" >/dev/null 2>&1
        printf 'subjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n' \
            >"$work/tls/server.ext"
        openssl x509 -req -in "$work/tls/server.csr" -CA "$work/tls/ca.pem" -CAkey "$work/tls/ca.key" -CAcreateserial \
            -out "$work/tls/server.crt" -days 2 -extfile "$work/tls/server.ext" >/dev/null 2>&1
        cat >"$work/tls/10-hba.sh" <<'HBA'
#!/bin/sh
cat >"$PGDATA/pg_hba.conf" <<'RULES'
local all all trust
host all all 127.0.0.1/32 scram-sha-256
host all all ::1/128 scram-sha-256
RULES
HBA
        chmod 755 "$work/tls/10-hba.sh"
        chmod 644 "$work"/tls/*.pem "$work"/tls/server.crt "$work"/tls/server.key
        docker run --detach --name "$pg_name" --network none \
            --tmpfs /var/lib/postgresql:size=3g,mode=755 --tmpfs /var/lib/postgresql/data:size=3g,mode=755 \
            --env POSTGRES_PASSWORD="$admin_pw" --env PGDATA=/var/lib/postgresql/data \
            --volume "$work/tls:/tls:ro" --volume "$work/tls/10-hba.sh:/docker-entrypoint-initdb.d/10-hba.sh:ro" \
            --entrypoint bash "$pg_image" -c '
            mkdir -p /var/tls && cp /tls/server.crt /tls/server.key /var/tls/ &&
            chown postgres:postgres /var/tls/* && chmod 600 /var/tls/server.key &&
            exec docker-entrypoint.sh postgres -c listen_addresses=127.0.0.1 -c ssl=on \
                -c ssl_cert_file=/var/tls/server.crt -c ssl_key_file=/var/tls/server.key \
                -c fsync=off -c full_page_writes=off -c max_connections=300' >/dev/null
        i=0
        until docker exec "$pg_name" pg_isready --host 127.0.0.1 --username postgres >/dev/null 2>&1; do
            i=$((i + 1)); [ "$i" -lt 90 ] || { echo "broker-real: PostgreSQL does not start" >&2; docker logs "$pg_name" >&2; exit 1; }
            sleep 1
        done
        sleep 2
        until docker exec "$pg_name" pg_isready --host 127.0.0.1 --username postgres >/dev/null 2>&1; do sleep 1; done
        docker exec "$pg_name" psql --username postgres -v ON_ERROR_STOP=1 \
            -c "CREATE ROLE pupitre_owner LOGIN PASSWORD '$owner_pw'" >/dev/null
        net_args=(--network "container:$pg_name" --volume "$work/tls:/tls:ro")
        pg_env=(--env PUPITRE_TEST_PG_HOST=127.0.0.1 --env PUPITRE_TEST_PG_PORT=5432
            --env PUPITRE_TEST_PG_ADMIN_USER=postgres --env PUPITRE_TEST_PG_ADMIN_PASSWORD="$admin_pw"
            --env PUPITRE_TEST_PG_OWNER_USER=pupitre_owner --env PUPITRE_TEST_PG_OWNER_PASSWORD="$owner_pw"
            --env PUPITRE_TEST_PG_CA_FILE=/tls/ca.pem --env PUPITRE_TEST_PG_WRONG_CA_FILE=/tls/wrong-ca.pem
            --env PUPITRE_TEST_PG_SERVER_NAME=localhost --env PUPITRE_TEST_PG_VERSION="$pg_version")
        ;;
    *) echo "broker-real: BROKER_PROFILE must be volume or postgres" >&2; exit 2 ;;
esac

# 3. The tests. The container has no network and no volume. The seccomp profile of Docker blocks the calls that the
#    sandbox of the broker uses to test itself, so the lab runs without it (as tests/ci/sandbox-real.sh does).
#    `/tmp` is a tmpfs, so the keys and the logs of the lab stay in RAM. The account `deploy` has no password and is
#    not locked: `sshd` refuses a locked account. The container makes it before the tests, so any lab image works.
#    The container also adds the name `UPPER-HOST.LAB` for `127.0.0.1` to `/etc/hosts`, for the test of the upper-case
#    `ansible_host` (4.12).
docker run --rm --name "$name" "${net_args[@]}" "${pg_env[@]}" --env PUPITRE_BROKER_PROFILE="$profile" \
    --security-opt seccomp=unconfined \
    --tmpfs /tmp:size=512m,mode=1777,exec \
    --volume "$work/bin:/lab:ro" \
    --env PUPITRE_BROKER_LAB="${LAB_SANDBOX:-landlock}" --env PUPITRE_BROKER_BIN=/lab/pupitre \
    --entrypoint sh "$lab_image" -c '
set -e
grep -q " UPPER-HOST.LAB" /etc/hosts || echo "127.0.0.1 UPPER-HOST.LAB" >> /etc/hosts
id deploy >/dev/null 2>&1 || { adduser -D -s /bin/sh deploy && sed -i "s/^deploy:!:/deploy:*:/" /etc/shadow; }
exec /lab/broker_real --test-threads=1 --nocapture "$@"
' sh "$@"
