#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Job `store-pg` (2.31, 8.12): the PostgreSQL tests of the store, of the runner and of the server on
# PostgreSQL 15 and 18.
# Use: tests/ci/store-pg.sh [--versions "15 18"] [--tests "pg_suite pg_lease ..."] [--ram]
#        [--package <crate> [--features <list>]] [-- <test args>]
#   The default run has three suites. The files `crates/pupitre-store/tests/pg_*.rs` run in the crate
#   `pupitre-store` with the feature `conformance`. The files `executor_pg`, `seal_store` and `relay_node`
#   run in the crate `pupitre-runner`. The files `server_seal_pg`, `server_start_pg`, `server_start_pg_inspection`,
#   `volume_cmds_pg`, `server_seed_pg` and `server_signer_pg` run in the crate `pupitre`.
#   With --tests and no --package, the script runs only these files in the crate `pupitre-store`.
#   With --package, the script runs only the files of --tests in that crate. Then --tests is mandatory,
#   and the tests are the files of `crates/<crate>/tests` that name a test with
#   `#[ignore = "needs PostgreSQL ..."]`.
#   The default features are `conformance` for `pupitre-store` and `pupitre-store/conformance` for
#   another crate. --features needs --package. It replaces the default features of that crate.
#   For each version, the script does these steps.
#   1. It starts one throwaway PostgreSQL container with TLS. The server listens on 127.0.0.1
#      inside the container only. The container has no network and publishes no port.
#      The data folder of the server is on tmpfs, so no disk grows and no Docker volume is made.
#   2. It makes the accounts of the tests: an administrator and the owner of the tables (the account
#      of the store, with no superuser right).
#   3. It runs the tests of each suite with `--ignored`, in the development image. Each suite makes
#      the feature `pupitre-store/conformance` available. The test container shares the network of
#      the server container.
#   4. It removes the container.
#   The tests make one database for each test. The passwords are random and live in memory
#   and in one private temporary folder that the script removes.
#   The script touches only containers that it made. Their names start with `pupitre-test-pg`.
#   The images are pinned by digest. The script never pulls an image, unless PUPITRE_PG_PULL=1.
#   With --ram, cargo builds in a folder of /dev/shm (RAM) and the script makes no Docker volume.
#   Without --ram, the build uses the target volume of this checkout (scripts/docker-env.sh).
#   The script prints SKIPPED and exits 0 when Docker is absent.
#   With --ram, PUPITRE_PG_EXTRA_CRATES can name a folder with more crates in the form of a cargo home.
#   The script mounts it read-only and copies it over the cargo home of the run. This is for crates that the
#   registry volume does not hold (for example ml-kem).
#   Variables: PUPITRE_PG_VERSIONS (default "15 18"), PUPITRE_PG_RAM=1 (as --ram), PUPITRE_PG_EXTRA_CRATES.
#   PUPITRE_CARGO_EXTRA is the old name of PUPITRE_PG_EXTRA_CRATES and has the same meaning.
#   If both are set, they MUST name the same folder.
set -euo pipefail

if ! command -v docker >/dev/null 2>&1 || ! docker info >/dev/null 2>&1; then
    echo "SKIPPED: Docker is not available"
    exit 0
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
# shellcheck source=../../scripts/docker-env.sh
source "$root/scripts/docker-env.sh"

# The digests of the multi-architecture indexes of the official images.
readonly IMAGE_PG_15="postgres:15-trixie@sha256:8cf673eb99f8b9042c9078ee4ca0e775428c77097e9d999bfc9ba4b4347f5733"
readonly IMAGE_PG_18="postgres:18.4-trixie@sha256:a02db8cac496f15b094798a38254f14d6e00741f709360e5e00bb6668ea31636"

versions="${PUPITRE_PG_VERSIONS:-15 18}"
ram="${PUPITRE_PG_RAM:-0}"
tests=""
package=""
features=""
features_set=0
extra=()
while [ $# -gt 0 ]; do
    case "$1" in
        --versions) versions="$2"; shift 2 ;;
        --tests) tests="$2"; shift 2 ;;
        --package) package="$2"; shift 2 ;;
        --ram) ram=1; shift ;;
        --features) features="$2"; features_set=1; shift 2 ;;
        --) shift; extra=("$@"); break ;;
        -h | --help) grep '^#' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "error: unknown option: $1" >&2; exit 2 ;;
    esac
done

# The extra crates: PUPITRE_PG_EXTRA_CRATES, or its old name PUPITRE_CARGO_EXTRA. Both name one folder.
extra_crates="${PUPITRE_PG_EXTRA_CRATES:-${PUPITRE_CARGO_EXTRA:-}}"
if [ -n "${PUPITRE_PG_EXTRA_CRATES:-}" ] && [ -n "${PUPITRE_CARGO_EXTRA:-}" ] &&
    [ "$PUPITRE_PG_EXTRA_CRATES" != "$PUPITRE_CARGO_EXTRA" ]; then
    echo "error: PUPITRE_PG_EXTRA_CRATES and PUPITRE_CARGO_EXTRA name two different folders" >&2
    exit 2
fi
if [ "$features_set" = "1" ] && [ -z "$package" ]; then
    echo "error: --features needs --package" >&2
    exit 2
fi

# The suites: one line for each, "<crate>|<tests>". The tests are the names of the files in `tests/`.
suites=()
if [ -z "$package" ] && [ -z "$tests" ]; then
    for f in "$root"/crates/pupitre-store/tests/pg_*.rs; do
        [ -e "$f" ] || continue
        tests="$tests $(basename "$f" .rs)"
    done
    [ -n "$tests" ] || { echo "error: no test file pg_*.rs" >&2; exit 1; }
    suites+=("pupitre-store|$tests" "pupitre-runner|executor_pg seal_store relay_node"
        "pupitre|server_seal_pg server_start_pg server_start_pg_inspection volume_cmds_pg server_seed_pg server_signer_pg")
elif [ -n "$package" ]; then
    [ -n "$tests" ] || { echo "error: --package $package needs --tests" >&2; exit 2; }
    suites+=("$package|$tests")
else
    suites+=("pupitre-store|$tests")
fi

image_of() {
    case "$1" in
        15) printf '%s\n' "$IMAGE_PG_15" ;;
        18) printf '%s\n' "$IMAGE_PG_18" ;;
        *) echo "error: no pinned image for PostgreSQL $1" >&2; return 1 ;;
    esac
}

run_id="$$"
work="$(mktemp -d "${TMPDIR:-/tmp}/pupitre-store-pg.XXXXXX")"
chmod 755 "$work"
ramdir=""
containers=()

cleanup() {
    for c in "${containers[@]:-}"; do
        [ -n "$c" ] && docker rm --force "$c" >/dev/null 2>&1 || true
    done
    rm -rf "$work"
    [ -n "$ramdir" ] && rm -rf "$ramdir"
}
trap cleanup EXIT INT TERM

random_password() {
    head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n'
}

# One CA and one server certificate for `localhost`, and a second CA that signed nothing.
make_certs() {
    openssl req -x509 -newkey rsa:2048 -nodes -keyout "$work/ca.key" -out "$work/ca.pem" -days 2 \
        -subj "/CN=pupitre-test-ca" >/dev/null 2>&1
    openssl req -x509 -newkey rsa:2048 -nodes -keyout "$work/wrong-ca.key" -out "$work/wrong-ca.pem" -days 2 \
        -subj "/CN=pupitre-test-wrong-ca" >/dev/null 2>&1
    openssl req -newkey rsa:2048 -nodes -keyout "$work/server.key" -out "$work/server.csr" \
        -subj "/CN=localhost" >/dev/null 2>&1
    printf 'subjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n' \
        >"$work/server.ext"
    openssl x509 -req -in "$work/server.csr" -CA "$work/ca.pem" -CAkey "$work/ca.key" -CAcreateserial \
        -out "$work/server.crt" -days 2 -extfile "$work/server.ext" >/dev/null 2>&1
    chmod 644 "$work"/*
}

ensure_pg_image() {
    local ref="$1"
    if ! docker image inspect "$ref" >/dev/null 2>&1; then
        if [ "${PUPITRE_PG_PULL:-0}" != "1" ]; then
            echo "error: the image $ref is not in the local cache; set PUPITRE_PG_PULL=1 to pull it" >&2
            exit 1
        fi
        echo "pulling $ref"
        docker pull --quiet "$ref" >/dev/null
    fi
}

admin_pw="$(random_password)"
owner_pw="$(random_password)"

# A script for the first start of the server: the image trusts 127.0.0.1 by default. The tests
# check the passwords, so the script makes the loopback ask for a password.
cat >"$work/10-hba.sh" <<'HBA'
#!/bin/sh
cat >"$PGDATA/pg_hba.conf" <<'RULES'
local all all trust
host all all 127.0.0.1/32 scram-sha-256
host all all ::1/128 scram-sha-256
RULES
HBA
chmod 755 "$work/10-hba.sh"

make_certs
ensure_image
if [ "$ram" = "1" ]; then
    # The build folder is shared by all runs of this script, so the code is built one time.
    ramdir="$(mktemp -d /dev/shm/pupitre-store-pg-build.XXXXXX)"
    chmod 1777 "$ramdir"
else
    ensure_volumes
fi

# Run one cargo test command in the development image, in the network of the server container.
run_in_container() {
    local mounts=() cargo_env=()
    if [ "$ram" = "1" ]; then
        mounts=(--volume "$registry_volume:/ro-cargo:ro" --volume "$ramdir:/cargo-target"
            --tmpfs /ch:size=1g,mode=1777,exec)
        [ -n "$extra_crates" ] && mounts+=(--volume "$extra_crates:/extra:ro")
        cargo_env=(--env CARGO_HOME=/ch --env CARGO_TARGET_DIR=/cargo-target --env HOME=/ch)
    else
        mounts=(--volume "$registry_volume:/cargo-home" --volume "$target_volume:/cargo-target")
        cargo_env=(--env CARGO_HOME=/cargo-home --env CARGO_TARGET_DIR=/cargo-target --env HOME=/cargo-home)
    fi
    local prefix=""
    [ "$ram" = "1" ] && prefix="cp -r /ro-cargo/. /ch/ && "
    [ "$ram" = "1" ] && [ -n "$extra_crates" ] && prefix="${prefix}cp -r /extra/. /ch/ && "
    docker run --rm --network "container:$name" \
        --user "$uid:$gid" \
        --volume "$root:/work" \
        --volume "$work:/tls:ro" \
        "${mounts[@]}" \
        --workdir /work \
        "${cargo_env[@]}" \
        --env CARGO_INCREMENTAL=0 --env CARGO_TERM_COLOR=never \
        --env PUPITRE_TEST_PG_HOST=127.0.0.1 --env PUPITRE_TEST_PG_PORT=5432 \
        --env PUPITRE_TEST_PG_ADMIN_USER=postgres --env PUPITRE_TEST_PG_ADMIN_PASSWORD="$admin_pw" \
        --env PUPITRE_TEST_PG_OWNER_USER=pupitre_owner --env PUPITRE_TEST_PG_OWNER_PASSWORD="$owner_pw" \
        --env PUPITRE_TEST_PG_CA_FILE=/tls/ca.pem --env PUPITRE_TEST_PG_WRONG_CA_FILE=/tls/wrong-ca.pem \
        --env PUPITRE_TEST_PG_SERVER_NAME=localhost --env PUPITRE_TEST_PG_VERSION="$v" \
        "$image" sh -c "${prefix}"'cargo test --locked --offline --no-fail-fast "$@"' sh "$@"
}

status=0
for v in $versions; do
    ref="$(image_of "$v")"
    ensure_pg_image "$ref"
    echo "== PostgreSQL $v"
    name="pupitre-test-pg$v-$run_id"
    containers+=("$name")
    # The server listens on 127.0.0.1 inside its own network namespace. The test container joins it.
    # Two tmpfs cover the data folder of each version, so the declared volume of the image makes no
    # anonymous Docker volume.
    docker run --detach --name "$name" --network none \
        --tmpfs /var/lib/postgresql:size=3g,mode=755 --tmpfs /var/lib/postgresql/data:size=3g,mode=755 \
        --env POSTGRES_PASSWORD="$admin_pw" --env PGDATA=/var/lib/postgresql/data \
        --volume "$work:/tls:ro" --volume "$work/10-hba.sh:/docker-entrypoint-initdb.d/10-hba.sh:ro" \
        --entrypoint bash "$ref" -c '
        mkdir -p /var/tls && cp /tls/server.crt /tls/server.key /var/tls/ &&
        chown postgres:postgres /var/tls/* && chmod 600 /var/tls/server.key &&
        exec docker-entrypoint.sh postgres -c listen_addresses=127.0.0.1 -c ssl=on \
            -c ssl_cert_file=/var/tls/server.crt -c ssl_key_file=/var/tls/server.key \
            -c fsync=off -c full_page_writes=off -c max_connections=300' >/dev/null
    i=0
    until docker exec "$name" pg_isready --host 127.0.0.1 --username postgres >/dev/null 2>&1; do
        i=$((i + 1))
        if [ "$i" -ge 90 ]; then
            echo "error: $name does not start" >&2
            docker logs "$name" >&2
            exit 1
        fi
        sleep 1
    done
    # The first server of the image stops after its init: wait for the final one.
    sleep 2
    until docker exec "$name" pg_isready --host 127.0.0.1 --username postgres >/dev/null 2>&1; do sleep 1; done
    docker exec "$name" psql --username postgres -v ON_ERROR_STOP=1 \
        -c "CREATE ROLE pupitre_owner LOGIN PASSWORD '$owner_pw'" >/dev/null
    for suite in "${suites[@]}"; do
        crate="${suite%%|*}"
        names="${suite#*|}"
        args=()
        for t in $names; do args+=(--test "$t"); done
        # `pupitre-store` has the feature itself. Another crate asks its dependency for the feature.
        if [ "$features_set" = "1" ]; then
            feature="$features"
        elif [ "$crate" = "pupitre-store" ]; then
            feature="conformance"
        else
            feature="pupitre-store/conformance"
        fi
        feature_args=()
        [ -n "$feature" ] && feature_args=(--features "$feature")
        echo "-- $crate: $names"
        set +e
        run_in_container -p "$crate" "${feature_args[@]}" "${args[@]}" \
            -- --ignored --test-threads=8 "${extra[@]}"
        rc=$?
        set -e
        [ "$rc" -eq 0 ] || status=1
    done
    docker rm --force "$name" >/dev/null 2>&1 || true
done
exit "$status"
