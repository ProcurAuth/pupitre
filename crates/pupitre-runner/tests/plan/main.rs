// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Rust side of the tests of the helper of the plan (10.3 to 10.9) and of the logic of the plan (10.10 to 10.16).
//!
//! The helper reads the code with the loader of ansible-core, so its tests are Python tests that run
//! in a Docker container (`run.sh`). This file has these jobs:
//!
//! - `dump_the_built_programs` writes the built bytes of the helper and of the callback plugin to
//!   `out/bin`, where `run.sh` mounts them. The tests use the built bytes, not the source files.
//! - `the_two_programs_hold_the_same_step_key` checks the build rule of 10.9 on the built bytes.
//! - `the_python_suites_passed` reads the counts that `run.sh` wrote. It skips with a message when
//!   `run.sh` did not run (no Docker).
//! - The module `sources` compares the targets, the sources of a value, the matrix, the rollout and the
//!   connection with the facts of ansible-core that `sources_test.py` wrote.
//! - `the_outline_of_each_version_is_read_and_written_back` reads the outline that the helper wrote for
//!   the fixture `full` with each version of ansible-core. The strict reader and the check against the
//!   copy accept it, and the writer of the core gives the same bytes. It skips with a message too.

mod sources;

use std::path::{Path, PathBuf};

use pupitre_core::folder::model::{FileClass, FileEntry, FileMap, Layout, RelPath};
use pupitre_core::json::{self, ReadLimits};
use pupitre_core::plan::outline::{OutlineBounds, check_copy, outline_bytes, parse_outline};
use pupitre_runner::plan::{EVENTS_PLUGIN, HELPER};

/// The versions of ansible-core of the matrix of `run.sh`.
const VERSIONS: [&str; 3] = ["core-2.19", "core-2.20", "core-2.21"];
/// The least number of tests that each suite runs. A suite that runs fewer lost tests.
const LEAST: [(&str, u64); 3] = [("helper", 100), ("real", 15), ("sources", 7)];

fn here() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/plan")
}

fn out() -> PathBuf {
    here().join("out")
}

fn rel(text: &str) -> RelPath {
    RelPath::parse(text, 16).unwrap()
}

#[test]
fn dump_the_built_programs() {
    let bin = out().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("pupitre_plan.py"), HELPER).unwrap();
    std::fs::write(bin.join("pupitre_events.py"), EVENTS_PLUGIN).unwrap();
}

/// 10.9: the function of the step key is one text in the two programs. The build put it in place of the
/// marker line, and the two programs hold the same bytes of it.
#[test]
fn the_two_programs_hold_the_same_step_key() {
    let key = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/plan/step_key.py")).unwrap();
    assert_eq!(HELPER.matches(&key).count(), 1);
    assert_eq!(EVENTS_PLUGIN.matches(&key).count(), 1);
    for name in [
        "def pupitre_step_key(task):",
        "def pupitre_note_play(play, number):",
        "def pupitre_set_root(path):",
        "def pupitre_relative_path(path, play=None):",
    ] {
        assert!(key.contains(name), "{name}");
    }
    for program in [HELPER, EVENTS_PLUGIN] {
        assert!(!program.contains("goes here at build time"));
    }
}

fn counts(version: &str, suite: &str) -> Option<pupitre_core::json::Json> {
    let path = out().join(version).join(format!("{suite}.json"));
    let bytes = std::fs::read(path).ok()?;
    Some(json::parse(&bytes, ReadLimits::bytes(1 << 16)).expect("the counts are valid JSON"))
}

/// 8.12, 10.25: each suite ran, with no failure, no error and no skipped test, for each version.
#[test]
fn the_python_suites_passed() {
    let mut found = 0;
    for version in VERSIONS {
        for (suite, least) in LEAST {
            let Some(value) = counts(version, suite) else { continue };
            found += 1;
            let object = value.as_object().unwrap();
            let number = |name: &str| object[name].as_u64().unwrap_or_else(|| panic!("{version} {suite}: {name}"));
            assert_eq!(object["suite"].as_str(), Some(suite), "{version}");
            assert!(
                number("ran") >= least,
                "{version} {suite}: {} tests ran, at least {least} expected",
                number("ran")
            );
            assert_eq!(
                (number("failures"), number("errors"), number("skipped")),
                (0, 0, 0),
                "{version} {suite}: a test failed, broke or was skipped"
            );
            assert!(object["ansible"].as_str().unwrap().starts_with(&version.replace("core-", "")), "{version}");
        }
    }
    if found == 0 {
        eprintln!(
            "SKIPPED: no counts of the Python suites. Run crates/pupitre-runner/tests/plan/run.sh first (it needs Docker)."
        );
    }
}

/// The files of the fixture `full`, as the copy of a pair.
fn fixture_copy() -> FileMap {
    let layout =
        Layout { inventories_dir: rel("inventories"), playbooks_dir: rel("playbooks"), excluded_dirs: Vec::new() };
    let mut map = FileMap::new(layout);
    let root = here().join("fixtures/full");
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let name = path.strip_prefix(&root).unwrap().to_string_lossy().into_owned();
                map.insert(FileEntry::new(rel(&name), std::fs::read(&path).unwrap(), FileClass::Other));
            }
        }
    }
    map
}

/// 10.4, 10.8, 2.4: the outline of a real helper passes the reader of the server for each version.
#[test]
fn the_outline_of_each_version_is_read_and_written_back() {
    let copy = fixture_copy();
    let bounds = OutlineBounds {
        max_bytes: 8_388_608,
        max_files: 2000,
        max_steps: 5000,
        max_uses_per_step: 256,
        max_file_depth: 16,
    };
    let mut found = 0;
    for version in VERSIONS {
        let path = out().join(version).join("full.json");
        let Ok(bytes) = std::fs::read(&path) else { continue };
        found += 1;
        let outline = parse_outline(&bytes, &bounds).unwrap_or_else(|e| panic!("{version}: {e}"));
        check_copy(&outline, &copy).unwrap_or_else(|e| panic!("{version}: {e}"));
        assert_eq!(outline_bytes(&outline), bytes, "{version}: the writer gives other bytes");
        assert!(outline.ansible.starts_with(&version.replace("core-", "")), "{version}: {}", outline.ansible);
        assert!(outline.plays.iter().map(|p| p.steps.len() + p.handlers.len()).sum::<usize>() >= 15, "{version}");
    }
    if found == 0 {
        eprintln!(
            "SKIPPED: no outline from a real ansible-core. Run crates/pupitre-runner/tests/plan/run.sh first (it needs Docker)."
        );
    }
}
