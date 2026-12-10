#!/bin/sh
# SPDX-License-Identifier: MIT OR Apache-2.0
# Check the copy of the SQLite binding against its lock (8.9).
# Use: tools/check-vendor-lock.sh [--sqlite | --sqlite-update [DIR]]      (default: --sqlite)
#   --sqlite: the local copy of the crate libsqlite3-sys, which holds the SQLite source (the amalgamation). The lock
#             vendor/libsqlite3-sys.lock.json holds the SHA-256 of each file of vendor/libsqlite3-sys/. A file that is
#             not in the lock, a file that the lock lists and the copy lacks, and a file with a changed hash are errors.
#             Each changed Rust file holds a `// hune:` comment, and the manifest Cargo.toml holds a `# hune:` comment.
#             The marker names the origin of the edit: the copy comes from Hune. The reverse of
#             vendor/libsqlite3-sys.patch, applied to the copy, gives the upstream hashes of the lock. The root
#             Cargo.toml patches the crate to the copy. The file Cargo.lock has the crate with no source. No file of
#             the copy is ignored by git: a file that git ignores would be missing in a clone.
#   --sqlite-update [DIR]: write vendor/libsqlite3-sys.patch and the file list of the lock again. DIR is the original
#             crate source (default: the cargo registry source of libsqlite3-sys, read only, when the registry holds
#             it). It is not part of the default check. Run it after an edit of the copy, then read the patch.
# A file that does not exist is an error with a clear message. Exit code: 0, 1 (check failed), 2 (bad call).
set -eu
cd "$(dirname "$0")/.."
mode=${1:---sqlite}
case $mode in
--sqlite | --sqlite-update) ;;
*) echo "use: tools/check-vendor-lock.sh [--sqlite | --sqlite-update [DIR]]" >&2; exit 2 ;;
esac

status=0

# One run for each local copy of a crate. The profile of the crate tells the names, the files that the copy adds, the
# files other than Rust files that Hune edits, and the manifests that patch the crate to the copy.
crate_runs=sqlite
for crate_run in $crate_runs; do
    python3 -I - "$mode" "${2:-}" "$crate_run" <<'PY' || status=1
import difflib, glob, hashlib, json, os, re, subprocess, sys

MODE = sys.argv[1]
ORIGINAL_ARG = sys.argv[2]
PROFILE = sys.argv[3]
PROFILES = {
    "sqlite": {
        "crate": "libsqlite3-sys",
        "dir": "vendor/libsqlite3-sys",
        "added": set(),
        "edited": {"Cargo.toml": b"# hune:"},
        "apache_license": False,
        "patch_lines": [("Cargo.toml", 'libsqlite3-sys = { path = "vendor/libsqlite3-sys" }')],
        "locks": ["Cargo.lock"],
        "update_mode": "--sqlite-update",
    },
}
P = PROFILES[PROFILE]
CRATE = P["crate"]
LOCK = "vendor/%s.lock.json" % CRATE
PATCH = "vendor/%s.patch" % CRATE
DIR = P["dir"]
ADDED_ALLOWED = P["added"]
MODE = "--update" if MODE == P["update_mode"] else "--check"
errors = []


def sha(data):
    return hashlib.sha256(data).hexdigest()


def tree(root):
    out = {}
    for base, dirs, names in os.walk(root):
        dirs.sort()
        for n in sorted(names):
            full = os.path.join(base, n)
            rel = os.path.relpath(full, root).replace(os.sep, "/")
            if rel == ".cargo-ok":
                continue
            with open(full, "rb") as f:
                out[rel] = f.read()
    return out


def make_patch(old, new):
    # The patch holds the edits of the original files. A file that the copy adds is in ADDED_ALLOWED.
    parts = []
    for path in sorted(old):
        a = old.get(path)
        b = new.get(path)
        if a == b:
            continue
        for side in (a, b):
            if side is not None and not side.endswith(b"\n"):
                raise SystemExit("error: %s does not end with a line end" % path)
        la = a.decode().splitlines(keepends=True) if a is not None else []
        lb = b.decode().splitlines(keepends=True) if b is not None else []
        names = ("a/" + path if a is not None else "/dev/null", "b/" + path if b is not None else "/dev/null")
        parts.extend(difflib.unified_diff(la, lb, names[0], names[1], n=3))
    return "".join(parts)


def parse_patch(text):
    files = {}
    cur = None
    lines = text.split("\n")
    if lines and lines[-1] == "":
        lines.pop()
    i = 0
    while i < len(lines):
        line = lines[i]
        if line.startswith("--- "):
            old = line[4:]
            new = lines[i + 1][4:]
            path = new[2:] if new != "/dev/null" else old[2:]
            cur = {"old_none": old == "/dev/null", "new_none": new == "/dev/null", "hunks": []}
            files[path] = cur
            i += 2
        elif line.startswith("@@ "):
            m = re.match(r"@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@", line)
            if not m or cur is None:
                raise ValueError("bad hunk header: %r" % line[:60])
            h = {"new_start": int(m.group(3)), "new_count": 1 if m.group(4) is None else int(m.group(4)), "lines": []}
            i += 1
            while i < len(lines) and lines[i][:1] in (" ", "+", "-") and not lines[i].startswith(("--- ", "+++ ")):
                h["lines"].append(lines[i])
                i += 1
            cur["hunks"].append(h)
        else:
            raise ValueError("unexpected line: %r" % line[:60])
    return files


def reverse_apply(path, spec, new_text):
    """Return the original text of a file from its current text and its hunks."""
    cur = new_text.splitlines(keepends=True)
    out = []
    pos = 0
    for h in spec["hunks"]:
        start = h["new_start"] - 1 if h["new_count"] else h["new_start"]
        if start < pos or start > len(cur):
            raise ValueError("%s: a hunk is out of order or out of range" % path)
        out.extend(cur[pos:start])
        pos = start
        for l in h["lines"]:
            body = l[1:] + "\n"
            if l[0] in (" ", "+"):
                if pos >= len(cur) or cur[pos] != body:
                    raise ValueError("%s: the patch does not match the copy at line %d" % (path, pos + 1))
                pos += 1
            if l[0] in (" ", "-"):
                out.append(body)
    out.extend(cur[pos:])
    return "".join(out)


def registry_dir():
    if ORIGINAL_ARG:
        return ORIGINAL_ARG
    home = os.environ.get("CARGO_HOME") or os.path.expanduser("~/.cargo")
    version = json.load(open(LOCK))["version"]
    found = sorted(glob.glob(os.path.join(home, "registry", "src", "*", "%s-%s" % (CRATE, version))))
    if not found:
        raise SystemExit("error: the source of %s %s is not in the cargo registry; give its directory" % (CRATE, version))
    return found[0]


if not os.path.isfile(LOCK):
    print("%s lock: %s does not exist" % (CRATE, LOCK))
    sys.exit(1)
if not os.path.isdir(DIR):
    print("%s lock: directory %s does not exist" % (CRATE, DIR))
    sys.exit(1)
with open(LOCK) as f:
    lock = json.load(f)
current = tree(DIR)

if MODE == "--update":
    original = tree(registry_dir())
    bad = [e["path"] for e in lock["files"] if e.get("upstream_sha256") and e["path"] in original and sha(original[e["path"]]) != e["upstream_sha256"]]
    if bad:
        print("%s lock: the original source differs from the upstream hashes of the lock: %s" % (CRATE, ", ".join(bad)))
        sys.exit(1)
    with open(PATCH, "w") as f:
        f.write(make_patch(original, current))
    lock["files"] = [
        {"path": p, "sha256": sha(current[p]), "upstream_sha256": sha(original[p]) if p in original else None}
        for p in sorted(current)
    ]
    with open(LOCK, "w") as f:
        f.write('{\n "crate": %s,\n "version": %s,\n "registry_checksum": %s,\n "patch": %s,\n "files": [\n'
                % tuple(json.dumps(lock[k]) for k in ("crate", "version", "registry_checksum", "patch")))
        f.write(",\n".join("  " + json.dumps(e) for e in lock["files"]))
        f.write("\n ]\n}\n")
    print("wrote %s (%d files) and %s" % (LOCK, len(lock["files"]), PATCH))
    sys.exit(0)

# 1 The files of the copy and the files of the lock are the same set, with the same hashes.
entries = {e["path"]: e for e in lock["files"]}
for p in sorted(current):
    if p not in entries:
        errors.append("%s is not in the lock" % p)
for p, e in sorted(entries.items()):
    if p not in current:
        errors.append("%s is in the lock but the file does not exist" % p)
        continue
    digest = sha(current[p])
    if digest != e["sha256"]:
        errors.append("%s: sha256 is %s, the lock says %s" % (p, digest, e["sha256"]))
    up = e.get("upstream_sha256")
    if up is None and p not in ADDED_ALLOWED:
        errors.append("%s is a new file that is not in the list of the added files" % p)
    if up is not None and up != e["sha256"]:
        if p in P["edited"]:
            if P["edited"][p] not in current[p]:
                errors.append("%s differs from upstream but holds no '%s' comment" % (p, P["edited"][p].decode()))
        elif not p.endswith(".rs"):
            errors.append("%s differs from upstream and is not a Rust file" % p)
        elif b"// hune:" not in current[p]:
            errors.append("%s differs from upstream but holds no '// hune:' comment" % p)

# 2 The reverse of the patch, applied to the copy, gives the upstream files of the lock.
spec = {}
if not os.path.isfile(PATCH):
    errors.append("%s does not exist" % PATCH)
else:
    try:
        with open(PATCH) as f:
            spec = parse_patch(f.read())
    except ValueError as ex:
        errors.append("%s: %s" % (PATCH, ex))
changed = {p for p, e in entries.items() if e.get("upstream_sha256") not in (None, e["sha256"])}
for p in sorted(set(spec) ^ changed):
    errors.append("%s: the patch and the lock disagree on whether the file differs from upstream" % p)
for p in sorted(set(spec) & set(entries) & set(current)):
    up = entries[p].get("upstream_sha256")
    try:
        old = reverse_apply(p, spec[p], current[p].decode())
    except ValueError as ex:
        errors.append("patch: %s" % ex)
        continue
    if sha(old.encode()) != up:
        errors.append("%s: the reverse of the patch gives sha256 %s, the lock says upstream %s" % (p, sha(old.encode()), up))

if P["apache_license"] and os.path.isfile("LICENSE-APACHE") and "LICENSE" in current:
    # LICENSE-APACHE has the notice of the project on line 190. The standard text has the template line.
    repo_lines = open("LICENSE-APACHE", "rb").read().split(b"\n")
    repo_lines[189] = b"   Copyright [yyyy] [name of copyright owner]"
    if sha(current["LICENSE"]) != sha(b"\n".join(repo_lines)):
        errors.append("LICENSE of the copy is not the standard Apache-2.0 text of LICENSE-APACHE")

# 3 The wiring: the patch section of the two manifests and the two Cargo.lock files.
for path, want in P["patch_lines"]:
    text = open(path).read() if os.path.isfile(path) else ""
    m = re.search(r"^\[patch\.crates-io\]\n((?:[^\[\n][^\n]*\n|\n)*)", text, re.M)
    if not m or want not in m.group(1):
        errors.append("%s has no [patch.crates-io] line '%s'" % (path, want))
for path in P["locks"]:
    text = open(path).read() if os.path.isfile(path) else ""
    m = re.search(r'\[\[package\]\]\nname = "%s"\nversion = "([^"]+)"\n((?:source|checksum)[^\n]*\n)?' % re.escape(CRATE), text)
    if not m:
        errors.append("%s has no package %s" % (path, CRATE))
    elif m.group(1) != lock["version"] or m.group(2):
        errors.append("%s: the package %s is not the local copy of version %s (it has version %s, or a source)" % (path, CRATE, lock["version"], m.group(1)))
if 'version = "%s"' % lock["version"] not in current.get("Cargo.toml", b"").decode():
    errors.append("%s/Cargo.toml has not the version %s of the lock" % (DIR, lock["version"]))

# 4 No file of the copy is ignored by git: a clone would not have it, and the lock lists it.
try:
    ignored = subprocess.run(["git", "check-ignore"] + [DIR + "/" + p for p in sorted(current)], capture_output=True, text=True)
    if ignored.returncode == 0:
        for line in ignored.stdout.split("\n"):
            if line:
                errors.append("%s is ignored by git: add it with `git add -f`" % line)
except FileNotFoundError:
    pass

for e in errors:
    print("%s lock: %s" % (CRATE, e))
sys.exit(1 if errors else 0)
PY
done
exit "$status"
