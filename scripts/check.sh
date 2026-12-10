#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# The local gate of the CI job `rust` and of the job `docs` (8.8). Cargo runs in Docker; python3 runs on the host.
# Use: scripts/check.sh            format, lint, tests and the ASD-STE100 check of the documents
#      scripts/check.sh --rust     the hash of the vendored Argon2id file, format, lint and tests only
#      scripts/check.sh --docs     the ASD-STE100 check of the documents only
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
mode="${1:-all}"

# 8.9: the SHA-256 of the vendored Argon2id file of the page equals the SHA-256 of its provenance record.
# It needs no Docker and no network. The nightly job `vendored` builds the file again and compares it too.
check_vendored_hash() {
    (cd "$root" && python3 -I - <<'PY'
import hashlib, json, sys
record = json.load(open("web/js/vendor/argon2id.provenance.json"))
have = hashlib.sha256(open("web/js/vendor/argon2id.js", "rb").read()).hexdigest()
if have != record["sha256"]:
    sys.exit("vendored argon2id.js: SHA-256 " + have + " differs from the record " + record["sha256"])
print("vendored argon2id.js: SHA-256 matches the record")
PY
    )
}

run_rust() {
    check_vendored_hash
    "$root/scripts/cargo.sh" fmt --all -- --check
    "$root/scripts/cargo.sh" clippy --workspace --all-targets --all-features --locked -- -D warnings
    "$root/scripts/cargo.sh" test --workspace --locked
}

run_docs() {
    # Each Markdown file of the repository, except the code of conduct, the third-party notices and the copies in vendor/.
    mapfile -t files < <(git -C "$root" ls-files --cached --others --exclude-standard '*.md' \
        | grep -vE '^(CODE_OF_CONDUCT|THIRD-PARTY-NOTICES)\.md$|^vendor/')
    (cd "$root" && python3 -I tools/ste_lint.py "${files[@]}")
    (cd "$root" && python3 -I scripts/check-docs.py)
    (cd "$root" && python3 -I -m unittest discover -s tests/docs)
    (cd "$root" && python3 -I tests/page/check_page.py)
    (cd "$root" && python3 -I tests/page/gen_assets.py --check)
}

case "$mode" in
    all) run_rust; run_docs ;;
    --rust) run_rust ;;
    --docs) run_docs ;;
    *) echo "use: scripts/check.sh [--rust | --docs]" >&2; exit 2 ;;
esac
echo "check: ok"
