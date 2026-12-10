// SPDX-License-Identifier: MIT OR Apache-2.0
//! The parity of the hosts-file readers with `ansible-inventory --list` of ansible-core (2.2).
//!
//! The script `tests/ci/inventory-parity.sh` runs ansible-core in Docker and writes the facts of
//! each fixture of `tests/ci/inventory-parity/fixtures` (see `inventory_tree.py` there). The test
//! reads the same fixtures with `folder::read` and compares the hosts, the groups, the children and
//! the groups of each host. The test is `ignore`d: it needs the output of the script, so `cargo
//! test` alone does not run it.
//!
//! The name of a fixture gives its claim:
//!
//! - `same-*`: ansible-core and the reader accept it, and the facts are equal;
//! - `err-*`: ansible-core refuses it, and so does the reader;
//! - `strict-*`: the reader refuses it (2.7), whatever ansible-core does.
//!
//! The extension of a fixture gives the name of the hosts file (2.2): `ini` is `hosts.ini`, `yml` is
//! `hosts.yml`, `yaml` is `hosts.yaml`, and `plain` is `hosts`, a name with no extension. The script
//! runs ansible-core with the one plugin that the name gives, as 4.12 forces it, and the test checks that
//! the effective `ansible.cfg` of Pupitre forces the same plugin for the same name.

mod folder_support;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use folder_support::{limits, names, texts};
use pupitre_core::folder::{self};
use pupitre_core::options::{ForcedInputs, RunPaths, effective_bytes};

fn base() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/ci/inventory-parity")
}

/// The name of the hosts file for the extension of a fixture.
fn hosts_name(ext: &str) -> &'static str {
    match ext {
        "ini" => "hosts.ini",
        "yml" => "hosts.yml",
        "yaml" => "hosts.yaml",
        _ => "hosts",
    }
}

/// The plugin of the row `enable_plugins` in the effective `ansible.cfg` for a hosts file name.
fn forced_plugin(name: &str) -> String {
    let inventory = format!("/work/runs/r1/copy/inventories/p/{name}");
    let paths = RunPaths {
        run: "/work/runs/r1",
        private: "/secrets/r1",
        inventory: &inventory,
        roles: "/work/runs/r1/copy/roles",
        collections_paths: &[],
        sealed: false,
    };
    let bytes = effective_bytes(None, &ForcedInputs { forks: 5 }, &paths).expect("the effective file");
    let text = String::from_utf8(bytes).unwrap();
    let line = text.lines().find_map(|l| l.strip_prefix("enable_plugins = ")).expect("the row enable_plugins");
    line.to_string()
}

/// The facts of ansible-core: `None` when it refuses the file.
type Theirs = Option<(BTreeMap<String, Vec<String>>, BTreeMap<String, Vec<String>>)>;

fn split(list: &str) -> Vec<String> {
    list.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect()
}

fn parse_theirs(text: &str) -> Theirs {
    let mut lines = text.lines();
    match lines.next() {
        Some("OK") => {}
        Some("ERR") => return None,
        other => panic!("unknown first line {other:?}"),
    }
    let (mut hosts, mut groups) = (BTreeMap::new(), BTreeMap::new());
    for line in lines {
        let parts: Vec<&str> = line.split('\t').collect();
        assert_eq!(parts.len(), 3, "{line:?}");
        let target = if parts[0] == "host" { &mut hosts } else { &mut groups };
        target.insert(parts[1].to_string(), split(parts[2]));
    }
    Some((hosts, groups))
}

#[test]
#[ignore = "needs the output of tests/ci/inventory-parity.sh"]
fn parity_with_ansible_core() {
    let base = base();
    let out = base.join("out");
    let mut versions: Vec<PathBuf> = fs::read_dir(&out)
        .unwrap_or_else(|_| panic!("run tests/ci/inventory-parity.sh: no folder {}", out.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    assert!(!versions.is_empty(), "no result of ansible-core in {}", out.display());
    let mut failures: Vec<String> = Vec::new();
    for version in &versions {
        let label = version.file_name().unwrap().to_string_lossy().into_owned();
        let (mut same, mut err, mut strict) = (0, 0, 0);
        let mut entries: Vec<_> = fs::read_dir(base.join("fixtures")).unwrap().flatten().map(|e| e.path()).collect();
        entries.sort();
        for fixture in entries {
            let file = fixture.file_name().unwrap().to_string_lossy().into_owned();
            let Some(ext) = file.rsplit('.').next().filter(|e| matches!(*e, "ini" | "yml" | "yaml" | "plain")) else {
                continue;
            };
            let text = fs::read_to_string(&fixture).unwrap();
            let theirs = parse_theirs(&fs::read_to_string(version.join(format!("{file}.txt"))).unwrap());
            let name = hosts_name(ext);
            let path = format!("inventories/p/{name}");
            let used = fs::read_to_string(version.join(format!("{file}.plugin"))).unwrap();
            if used.trim() != forced_plugin(name) {
                failures.push(format!(
                    "{label}/{file}: ansible-core used `{}`, Pupitre forces `{}`",
                    used.trim(),
                    forced_plugin(name)
                ));
            }
            let model = folder::read(&texts(&[(&path, &text)]), &limits()).unwrap();
            let ours = model.refused.is_empty();
            let id = format!("{label}/{file}");
            if file.starts_with("same-") {
                let (Some((hosts, groups)), true) = (theirs, ours) else {
                    failures.push(format!("{id}: ansible or the reader refuses a `same` file: {:?}", model.refused));
                    continue;
                };
                let inventory = &model.inventories[0];
                let our_hosts: BTreeMap<String, Vec<String>> = inventory
                    .hosts
                    .iter()
                    .map(|h| {
                        let mut g = names(&h.groups);
                        g.sort();
                        (h.name.to_string(), g)
                    })
                    .collect();
                let our_groups: BTreeMap<String, Vec<String>> = inventory
                    .groups
                    .iter()
                    .map(|g| {
                        let mut c = names(&g.children);
                        c.sort();
                        (g.name.to_string(), c)
                    })
                    .collect();
                if our_hosts != hosts {
                    failures.push(format!("{id}: hosts differ\n  ours:    {our_hosts:?}\n  ansible: {hosts:?}"));
                } else if our_groups != groups {
                    failures.push(format!("{id}: groups differ\n  ours:    {our_groups:?}\n  ansible: {groups:?}"));
                } else {
                    same += 1;
                }
            } else if file.starts_with("err-") {
                match (theirs, ours) {
                    (None, false) => err += 1,
                    (theirs, ours) => failures.push(format!(
                        "{id}: ansible refuses: {}, the reader refuses: {}",
                        theirs.is_none(),
                        !ours
                    )),
                }
            } else if file.starts_with("strict-") {
                if ours {
                    failures.push(format!("{id}: the reader accepts a `strict` file"));
                } else {
                    strict += 1;
                }
            } else {
                failures.push(format!("{id}: the name has no claim"));
            }
        }
        println!("{label}: same {same}, err {err}, strict {strict}");
        assert!(same > 0, "no result for `same` in {label}");
    }
    assert!(failures.is_empty(), "{} difference(s):\n{}", failures.len(), failures.join("\n"));
}
