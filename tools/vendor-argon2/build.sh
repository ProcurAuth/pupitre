#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Build the vendored Argon2id file of the page (8.9) in Docker, from the pinned npm packages of package-lock.json.
# Use: tools/vendor-argon2/build.sh --check   build in a temporary folder and compare with the repository: SHA-256 of the file and the record
#      tools/vendor-argon2/build.sh --write   build, write web/js/vendor/argon2id.js and update the SHA-256 of the record
# The nightly job `vendored` runs the option --check. The build needs the network for `npm ci`.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
tool="$root/tools/vendor-argon2"
out="$root/web/js/vendor/argon2id.js"
record="$root/web/js/vendor/argon2id.provenance.json"
# The version of the Node image is fixed here. esbuild is a native binary, so the Node version does not change the output.
image="${VENDOR_NODE_IMAGE:-node:22.23.5-trixie-slim}"
mode="${1:-}"
case "$mode" in --check | --write) ;; *) echo "use: build.sh --check | --write" >&2; exit 2 ;; esac

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cp "$tool/package.json" "$tool/package-lock.json" "$tool/entry.js" "$work/"

# The banner names the sources of the file. The text is part of the hash.
banner="$(cat "$tool/banner.txt")"

docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp -v "$work":/w -w /w "$image" sh -c '
  set -eu
  npm ci --ignore-scripts --no-audit --no-fund --loglevel=error
  ./node_modules/.bin/esbuild entry.js --bundle --format=esm --target=es2022 --platform=browser --tree-shaking=true \
    --charset=ascii --legal-comments=none --banner:js="$1" --outfile=argon2id.js
  node -e "const p=require(\"./node_modules/@noble/hashes/package.json\"); const e=require(\"./node_modules/esbuild/package.json\"); console.log(p.version+\" \"+e.version)" > versions.txt
' sh "$banner"

built="$(sha256sum "$work/argon2id.js" | cut -d' ' -f1)"
read -r noble_version esbuild_version < "$work/versions.txt"
recorded="$(python3 -I -c 'import json,sys; r=json.load(open(sys.argv[1])); print(r["sha256"], r["package_version"], r["esbuild_version"])' "$record")"
read -r want_sha want_noble want_esbuild <<< "$recorded"

if [ "$noble_version" != "$want_noble" ] || [ "$esbuild_version" != "$want_esbuild" ]; then
    echo "vendor-argon2: the installed versions ($noble_version, $esbuild_version) differ from the record ($want_noble, $want_esbuild)" >&2
    exit 1
fi

if [ "$mode" = "--write" ]; then
    cp "$work/argon2id.js" "$out"
    python3 -I - "$record" "$built" <<'PY'
import json, sys
path, digest = sys.argv[1], sys.argv[2]
rec = json.load(open(path))
rec["sha256"] = digest
open(path, "w").write(json.dumps(rec, indent=2) + "\n")
PY
    echo "vendor-argon2: wrote $out ($built)"
    exit 0
fi

have="$(sha256sum "$out" | cut -d' ' -f1)"
if [ "$built" != "$want_sha" ] || [ "$have" != "$want_sha" ]; then
    echo "vendor-argon2: hash mismatch. built=$built file=$have record=$want_sha" >&2
    exit 1
fi
echo "vendor-argon2: ok ($built)"
