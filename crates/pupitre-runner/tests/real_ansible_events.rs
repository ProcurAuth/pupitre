// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Rust side of the tests of the callback plugin with a real ansible-core (4.25, 4.27, 8.12).
//!
//! The plugin runs in a real `ansible-playbook`, so its tests are Python tests that run in a Docker
//! container (`ansible/run.sh`). This file has these jobs:
//!
//! - `dump_the_built_plugin` writes the built bytes of the plugin to `ansible/out/bin`, where `run.sh`
//!   mounts them. The tests use the built bytes, not the source file.
//! - `the_python_suite_passed` reads the counts that `run.sh` wrote.
//! - The other tests read the files of events that the real runs wrote. Each line passes the strict
//!   reader of the runner node, and the reader of the events (4.27) gives the module check of 4.25.
//!
//! Without the files of `run.sh` (no Docker), the tests print a message and end with no check.

use std::path::{Path, PathBuf};

use pupitre_core::json::{self, ReadLimits};
use pupitre_core::time::UtcMillis;
use pupitre_runner::events::{CallbackEvent, EventReader, Refusal, read_line, stats_line_bound};
use pupitre_runner::plan::EVENTS_PLUGIN;
use pupitre_runner::scrub::Scrubber;

/// The versions of ansible-core of the matrix of `run.sh`.
const VERSIONS: [&str; 3] = ["core-2.19", "core-2.20", "core-2.21"];
/// The files of events that each version writes, and the number of lines of each. The three versions of
/// ansible-core give the same number: a change shows that a version sends another set of events.
const CASES: [(&str, usize); 12] = [
    ("order", 6),
    ("check", 6),
    ("actions", 11),
    ("meta", 12),
    ("argument_check", 7),
    ("argument_check_forged", 5),
    ("results", 11),
    ("diff", 5),
    ("no_log", 5),
    ("omitted", 7),
    ("unicode", 5),
    ("unreachable", 5),
];
/// The least number of tests that the suite runs.
const LEAST_TESTS: u64 = 12;
const NOW: UtcMillis = UtcMillis(1_800_000_000_000);

fn out() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ansible/out")
}

#[test]
fn dump_the_built_plugin() {
    let bin = out().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("pupitre_events.py"), EVENTS_PLUGIN).unwrap();
}

/// 8.12: the suite ran for each version, with no failure, no error and no skipped test.
#[test]
fn the_python_suite_passed() {
    let mut found = 0;
    for version in VERSIONS {
        let Ok(bytes) = std::fs::read(out().join(version).join("plugin.json")) else { continue };
        found += 1;
        let value = json::parse(&bytes, ReadLimits::bytes(1 << 16)).expect("the counts are valid JSON");
        let object = value.as_object().unwrap();
        let number = |name: &str| object[name].as_u64().unwrap_or_else(|| panic!("{version}: {name}"));
        assert_eq!(object["suite"].as_str(), Some("plugin"), "{version}");
        assert!(number("ran") >= LEAST_TESTS, "{version}: {} tests ran", number("ran"));
        assert_eq!((number("failures"), number("errors"), number("skipped")), (0, 0, 0), "{version}");
        assert!(object["ansible"].as_str().unwrap().starts_with(&version.replace("core-", "")), "{version}");
    }
    if found == 0 {
        eprintln!(
            "SKIPPED: no counts of the plugin suite. Run crates/pupitre-runner/tests/ansible/run.sh first (it needs Docker)."
        );
    }
}

fn lines_of(version: &str, case: &str) -> Option<Vec<Vec<u8>>> {
    let bytes = std::fs::read(out().join(version).join(format!("{case}.jsonl"))).ok()?;
    assert!(bytes.ends_with(b"\n"), "{version} {case}: the file ends with a line end");
    Some(bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()).map(<[u8]>::to_vec).collect())
}

fn modules() -> Vec<String> {
    ["debug", "copy", "command", "ping", "fail", "meta", "include_tasks", "validate_argument_spec"]
        .iter()
        .map(|m| format!("ansible.builtin.{m}"))
        .collect()
}

/// 4.25, 2.10: each line of a real run passes the strict reader and is written back as the same value.
#[test]
fn each_line_of_a_real_run_passes_the_strict_reader() {
    let mut found = 0;
    for version in VERSIONS {
        for (case, count) in CASES {
            let Some(lines) = lines_of(version, case) else { continue };
            found += 1;
            assert_eq!(lines.len(), count, "{version} {case}: the number of lines");
            for line in &lines {
                let event = read_line(line, 65_536).unwrap_or_else(|| {
                    panic!("{version} {case}: a line that the reader refuses: {}", String::from_utf8_lossy(line))
                });
                let again = json::to_compact(&event.to_json());
                assert_eq!(
                    json::parse(&again, ReadLimits::bytes(1 << 20)).unwrap(),
                    json::parse(line, ReadLimits::bytes(1 << 20)).unwrap(),
                    "{version} {case}"
                );
            }
            // The first line is `playbook_start` and the last is `stats`: the run ended by itself.
            assert!(
                matches!(read_line(&lines[0], 65_536), Some(CallbackEvent::PlaybookStart { .. })),
                "{version} {case}"
            );
            assert!(
                matches!(read_line(lines.last().unwrap(), 65_536), Some(CallbackEvent::Stats { .. })),
                "{version} {case}"
            );
        }
    }
    if found == 0 {
        eprintln!(
            "SKIPPED: no file of events from a real ansible-core. Run crates/pupitre-runner/tests/ansible/run.sh first."
        );
    }
}

fn poll_all(version: &str, case: &str, list: &[String]) -> Option<(Vec<String>, EventReader)> {
    let path = out().join(version).join(format!("{case}.jsonl"));
    path.exists().then(|| {
        let mut reader = EventReader::new(&path, 65_536, stats_line_bound(1000), 100_000);
        let polled = reader.poll(NOW, list, &Scrubber::default(), true).unwrap();
        let lines = polled.lines.into_iter().map(|l| String::from_utf8(l).unwrap()).collect();
        (lines, reader)
    })
}

/// 4.25: the module check with the list of the lab passes for the real runs, and the argument check
/// needs no entry in the list for its module. A forged task with the same module has no mark, so
/// it needs the entry.
#[test]
fn the_module_check_follows_the_real_events() {
    let mut found = 0;
    let all = modules();
    let without: Vec<String> = all.iter().filter(|m| !m.ends_with("validate_argument_spec")).cloned().collect();
    for version in VERSIONS {
        let cases = ["order", "actions", "meta", "results", "diff", "omitted"];
        for case in cases {
            let Some((lines, reader)) = poll_all(version, case, &all) else { continue };
            found += 1;
            assert!(reader.refusal().is_none(), "{version} {case}: {:?}", reader.refusal());
            assert!(!lines.iter().any(|l| l.contains("\"kind\":\"invalid\"")), "{version} {case}");
        }
        // The check of the argument specification passes with no entry for its module.
        if let Some((_, reader)) = poll_all(version, "argument_check", &without) {
            found += 1;
            assert!(reader.refusal().is_none(), "{version}: {:?}", reader.refusal());
            assert!(reader.stats().is_some());
        }
        // The same module in a task of the code has no mark, so the runner node refuses it.
        if let Some((_, reader)) = poll_all(version, "argument_check_forged", &without) {
            found += 1;
            assert_eq!(
                reader.refusal(),
                Some(&Refusal::Module("ansible.builtin.validate_argument_spec".to_string())),
                "{version}"
            );
        }
        // A list with no `copy` refuses the first task of `actions` that uses it.
        let no_copy: Vec<String> = all.iter().filter(|m| !m.ends_with(".copy")).cloned().collect();
        if let Some((_, reader)) = poll_all(version, "actions", &no_copy) {
            found += 1;
            assert_eq!(reader.refusal(), Some(&Refusal::Module("ansible.builtin.copy".to_string())), "{version}");
        }
    }
    if found == 0 {
        eprintln!(
            "SKIPPED: no file of events from a real ansible-core. Run crates/pupitre-runner/tests/ansible/run.sh first."
        );
    }
}

/// 4.26, 4.27: a stored line of a real run has the secret of a text replaced. The test takes the text
/// of a real failure as the secret.
#[test]
fn a_stored_line_of_a_real_run_is_scrubbed() {
    let mut found = 0;
    let all = modules();
    for version in VERSIONS {
        let path = out().join(version).join("results.jsonl");
        if !path.exists() {
            continue;
        }
        found += 1;
        let mut reader = EventReader::new(&path, 65_536, stats_line_bound(1000), 100_000);
        let scrub = Scrubber::new([b"the real failure".as_slice()]);
        let polled = reader.poll(NOW, &all, &scrub, true).unwrap();
        let text: String = polled.lines.iter().map(|l| String::from_utf8_lossy(l).into_owned()).collect();
        assert!(!text.contains("the real failure"), "{version}");
        assert!(text.contains("[secret]"), "{version}");
        assert!(text.contains("expected failure"), "{version}: other messages stay");
    }
    if found == 0 {
        eprintln!(
            "SKIPPED: no file of events from a real ansible-core. Run crates/pupitre-runner/tests/ansible/run.sh first."
        );
    }
}
