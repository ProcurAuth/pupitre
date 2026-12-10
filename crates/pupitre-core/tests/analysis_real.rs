// SPDX-License-Identifier: MIT OR Apache-2.0
//! The facts of a real ansible-core against the rule A8 (9.3, the search path).
//!
//! `tests/fixtures/analysis/real/run.sh` runs `real_test.py` in a local image of each ansible-core version of
//! the matrix (2.19, 2.20 and 2.21). It writes the facts to `out/<version>/probes.json`: for each probe item and
//! each name, the file that the version read. The facts are in the repository, so this test always runs.
//! The analysis agrees with each version:
//!
//! - It gives A8 to a name that the versions read from two files, and to a name that no version finds.
//! - It gives no A8 to a name of one file: each version reads that file or finds no file.

mod analysis_support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use analysis_support::{config, limits, texts};
use pupitre_core::Json;
use pupitre_core::analysis::analyse;
use pupitre_core::json::{ReadLimits, parse};

const VERSIONS: [&str; 3] = ["core-2.19", "core-2.20", "core-2.21"];

fn out() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/analysis/real/out")
}

fn member<'a>(value: &'a Json, name: &str) -> &'a Json {
    value.as_object().and_then(|o| o.get(name)).unwrap_or_else(|| panic!("no member {name}"))
}

fn text(value: &Json) -> String {
    value.as_str().unwrap_or_else(|| panic!("not a text: {value:?}")).to_string()
}

#[test]
fn p9_3_a8_the_analysis_agrees_with_each_file_that_a_real_ansible_core_reads() {
    // probe -> its files; (probe, file, line) -> the files that the versions read.
    let mut items: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut names: BTreeMap<(String, String, i64), BTreeSet<String>> = BTreeMap::new();
    for version in VERSIONS {
        let path = out().join(version).join("probes.json");
        let bytes = fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let doc = parse(&bytes, ReadLimits::bytes(1 << 20)).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let probes = member(&doc, "probes").as_array().expect("probes");
        assert!(!probes.is_empty(), "{version}: no probe");
        for probe in probes {
            let name = text(member(probe, "name"));
            let files: BTreeMap<String, String> =
                member(probe, "files").as_object().expect("files").iter().map(|(k, v)| (k.clone(), text(v))).collect();
            assert_eq!(items.entry(name.clone()).or_insert_with(|| files.clone()), &files, "{version} {name}");
            for entry in member(probe, "names").as_array().expect("names") {
                let key = (name.clone(), text(member(entry, "file")), member(entry, "line").as_int().expect("line"));
                let read = text(member(entry, "read"));
                let slot = names.entry(key).or_default();
                if !read.is_empty() {
                    assert!(files.contains_key(&read), "{version} {name}: {read} is not a file of the probe");
                    slot.insert(read);
                }
            }
        }
    }
    assert!(names.values().any(|reads| reads.len() > 1), "no name that two versions read from two files");
    assert!(names.values().any(|reads| reads.len() == 1) && names.values().any(BTreeSet::is_empty));
    for ((probe, file, line), reads) in &names {
        let owned: Vec<(String, &str)> =
            items[probe].iter().map(|(p, t)| (format!("playbooks/{p}"), t.as_str())).collect();
        let refs: Vec<(&str, &str)> = owned.iter().map(|(p, t)| (p.as_str(), *t)).collect();
        let analysis = analyse(&texts(&refs), &config(), &limits());
        let full = format!("playbooks/{file}");
        let refused = analysis
            .problems
            .values()
            .flatten()
            .any(|p| p.rule == "A8" && p.file == full && i64::from(p.line) == *line);
        assert_eq!(refused, reads.len() != 1, "{probe} {file}:{line}: the versions read {reads:?}, A8: {refused}");
    }
}
