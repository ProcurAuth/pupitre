#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Find the code that reads the environment of the process (6.25).

Only the crate `hclconf` reads the environment, once, in `CapturedEnvironment`. No other
non-test code reads a variable. The scan reads each Rust file of `crates/` that is not test code.
Test code is a file `tests.rs`, a file `tests_*.rs`, a file in a folder `tests/` or `examples/`,
and the part of a file that follows a line `#[cfg(test)]` at the start of the line.

Two files read one named variable each (`ALLOWED_VARIABLES`): the build script of the runner reads
`OUT_DIR`, and the test helper of the store reads `PUPITRE_TEST_PG_*`.

Use: scan.py <repository root>      scan the repository
     scan.py --self-test <folder>   check the scanner with the files of the folder
"""

import re
import sys
from pathlib import Path

# The files that may read the environment, and the kinds of read that each one may do. The engine
# reads the variables for the `_env` attributes. `sandbox-exec` passes the first environment of the
# runner to the program of the sandbox. It never uses a value for its own configuration.
ALLOWED = {
    "crates/hclconf/src/env.rs": None,
    "crates/pupitre/src/cli/sandbox_exec.rs": {"/proc environ"},
}

READERS = [
    (re.compile(r"\benv\s*::\s*(var|var_os|vars|vars_os)\b"), "std::env reader"),
    (re.compile(r"\b(use\s+std\s*::\s*env\s*::\s*\{[^}]*\b(var|var_os|vars|vars_os)\b)"), "std::env import of a reader"),
    (re.compile(r"\buse\s+std\s*::\s*env\s*::\s*(var|var_os|vars|vars_os)\b"), "std::env import of a reader"),
    (re.compile(r"\b(getenv|secure_getenv)\b"), "getenv"),
    (re.compile(r"\boption_env\s*!"), "option_env"),
    (re.compile(r"\benviron\b"), "environ"),
    (re.compile(r"\bvar_os\s*\("), "var_os"),
]
# The reads of one named variable that a file may do besides its kinds above. The value is a list of
# patterns for the text that follows `env::var`. A build script reads `OUT_DIR`, which cargo gives to it. The
# test helper of the store (feature `conformance`, never in the program) reads the variables
# `PUPITRE_TEST_PG_*` that `tests/ci/store-pg.sh` sets. An integration test is its own crate, so the helper
# cannot be under `#[cfg(test)]`. Any other variable in these two files is a finding.
ALLOWED_VARIABLES = {
    "crates/pupitre-runner/build.rs": [re.compile(r'\s*\(\s*"OUT_DIR"\s*\)')],
    "crates/pupitre-store/src/postgres/testing.rs": [re.compile(r'\s*\(\s*format!\s*\(\s*"PUPITRE_TEST_PG_\{name\}"\s*\)')],
}
RAW_READERS = [(re.compile(r"/proc/(self|\d+|thread-self)/environ"), "/proc environ")]


def strip(source: str):
    """Give two views of the source: the code without comments and strings, and the code
    without comments."""
    blank, keep = [], []
    i, n = 0, len(source)
    while i < n:
        c = source[i]
        two = source[i : i + 2]
        if two == "//":
            while i < n and source[i] != "\n":
                i += 1
        elif two == "/*":
            depth = 1
            i += 2
            while i < n and depth:
                if source[i : i + 2] == "/*":
                    depth += 1
                    i += 2
                elif source[i : i + 2] == "*/":
                    depth -= 1
                    i += 2
                else:
                    if source[i] == "\n":
                        blank.append("\n")
                        keep.append("\n")
                    i += 1
        elif c == '"' or (c == "r" and re.match(r'r#*"', source[i:])):
            if c == "r":
                hashes = len(re.match(r"r(#*)", source[i:]).group(1))
                end = '"' + "#" * hashes
                j = source.find(end, i + 2 + hashes)
                j = n if j < 0 else j + len(end)
            else:
                j = i + 1
                while j < n and source[j] != '"':
                    j += 2 if source[j] == "\\" else 1
                j += 1
            text = source[i:j]
            keep.append(text)
            blank.append("".join("\n" if ch == "\n" else " " for ch in text))
            i = j
        else:
            blank.append(c)
            keep.append(c)
            i += 1
    return "".join(blank), "".join(keep)


def is_test_file(relative: str) -> bool:
    parts = relative.split("/")
    name = parts[-1]
    return (
        name == "tests.rs"
        or name.startswith("tests_")
        or "tests" in parts[:-1]
        or "examples" in parts[:-1]
        or "benches" in parts[:-1]
    )


def production_part(source: str) -> str:
    """The source up to the first line `#[cfg(test)]` at the start of the line."""
    m = re.search(r"^#\[cfg\(test\)\]", source, re.MULTILINE)
    return source if m is None else source[: m.start()]


def scan_text(source: str, allowed_variables=()):
    """The findings of one file: a list of (line, what). `allowed_variables` is a list of patterns
    for the text after a `std::env` reader. A read that matches one is not a finding."""
    blank, keep = strip(production_part(source))
    found = []
    for pattern, what in READERS:
        for m in pattern.finditer(blank):
            if what == "std::env reader" and any(a.match(keep, m.end()) for a in allowed_variables):
                continue
            found.append((blank.count("\n", 0, m.start()) + 1, what))
    for pattern, what in RAW_READERS:
        for m in pattern.finditer(keep):
            found.append((keep.count("\n", 0, m.start()) + 1, what))
    return sorted(set(found))


def scan_repository(root: Path):
    findings = []
    for path in sorted((root / "crates").rglob("*.rs")):
        relative = path.relative_to(root).as_posix()
        if "/target/" in relative or is_test_file(relative):
            continue
        if relative in ALLOWED and ALLOWED[relative] is None:
            continue
        for line, what in scan_text(path.read_text(encoding="utf-8"), ALLOWED_VARIABLES.get(relative, ())):
            if what in (ALLOWED.get(relative) or ()):
                continue
            findings.append(f"{relative}:{line}: {what}")
    return findings


def self_test(folder: Path) -> int:
    """Each file `bad_*.rs` must give a finding, and each file `good_*.rs` must give none."""
    failures = 0
    files = sorted(folder.glob("*.rs"))
    if not any(f.name.startswith("bad_") for f in files) or not any(f.name.startswith("good_") for f in files):
        print("self-test: the folder needs bad_*.rs and good_*.rs files", file=sys.stderr)
        return 1
    for path in files:
        found = scan_text(path.read_text(encoding="utf-8"))
        if path.name.startswith("bad_") and not found:
            print(f"self-test: {path.name}: the scanner found nothing", file=sys.stderr)
            failures += 1
        if path.name.startswith("good_") and found:
            print(f"self-test: {path.name}: the scanner found {found}", file=sys.stderr)
            failures += 1
    # The named allowance covers one variable only.
    build = ALLOWED_VARIABLES["crates/pupitre-runner/build.rs"]
    if scan_text('fn f() { let _ = env::var("OUT_DIR"); }', build):
        print("self-test: the allowance of OUT_DIR does not work", file=sys.stderr)
        failures += 1
    if not scan_text('fn f() { let _ = env::var("HOME"); }', build):
        print("self-test: the allowance of OUT_DIR covers another variable", file=sys.stderr)
        failures += 1
    if not scan_text('fn f() { let _ = env::var("OUT_DIR"); }'):
        print("self-test: OUT_DIR is allowed in a file with no allowance", file=sys.stderr)
        failures += 1
    print(f"self-test: {len(files)} files, {failures} failures")
    return 1 if failures else 0


def main(argv):
    if len(argv) == 3 and argv[1] == "--self-test":
        return self_test(Path(argv[2]))
    if len(argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    findings = scan_repository(Path(argv[1]))
    for item in findings:
        print(item)
    if findings:
        print(f"env-readers: {len(findings)} reads of the environment outside the engine", file=sys.stderr)
        return 1
    print("env-readers: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
