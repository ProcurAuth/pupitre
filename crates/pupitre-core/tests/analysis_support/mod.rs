// SPDX-License-Identifier: MIT OR Apache-2.0
//! Helpers of the tests of the analysis (part 9): the configuration of the tests, a file map that is
//! built in memory, and a short form of the problems of a map.
#![allow(dead_code)]

use pupitre_core::analysis::{self, Analysis, AnalysisConfig};
use pupitre_core::folder::model::{FileEntry, FileMap, FolderLimits, Layout, RelPath};
use pupitre_core::folder::{self};

/// The layout of the test volumes.
pub fn layout() -> Layout {
    Layout {
        inventories_dir: RelPath::parse("inventories", 16).unwrap(),
        playbooks_dir: RelPath::parse("playbooks", 16).unwrap(),
        excluded_dirs: vec![RelPath::parse("secrets", 16).unwrap()],
    }
}

/// The default limits of 6.14.
pub fn limits() -> FolderLimits {
    FolderLimits {
        max_volume_files: 20_000,
        max_volume_bytes: 268_435_456,
        max_file_bytes: 262_144,
        max_file_depth: 12,
        max_inventories: 64,
        max_hosts_per_inventory: 1000,
        max_playbooks: 256,
        max_yaml_depth: 32,
    }
}

/// The modules that the tests permit.
pub const MODULES: [&str; 17] = [
    "ansible.builtin.copy",
    "ansible.builtin.template",
    "ansible.builtin.unarchive",
    "ansible.builtin.debug",
    "ansible.builtin.assert",
    "ansible.builtin.command",
    "ansible.builtin.file",
    "ansible.builtin.include_tasks",
    "ansible.builtin.import_tasks",
    "ansible.builtin.include_vars",
    "ansible.builtin.include_role",
    "ansible.builtin.import_role",
    "ansible.builtin.set_fact",
    "ansible.builtin.add_host",
    "ansible.builtin.systemd_service",
    "ansible.builtin.meta",
    "ansible.builtin.stat",
];

/// The configuration of the tests: the modules above, the lookups `file` and `vars`, the role depth 8 and 5 forks.
pub fn config() -> AnalysisConfig {
    AnalysisConfig {
        modules: MODULES.iter().map(|m| (*m).to_string()).collect(),
        lookups: vec!["file".to_string(), "vars".to_string()],
        max_role_depth: 8,
        max_forks: 5,
    }
}

/// A map with text files.
pub fn texts(files: &[(&str, &str)]) -> FileMap {
    let mut map = FileMap::new(layout());
    for (path, text) in files {
        add(&mut map, path, text.as_bytes());
    }
    map
}

/// Add a file to a map. The class is the class that `folder::classify` gives.
pub fn add(map: &mut FileMap, path: &str, bytes: &[u8]) {
    let path = RelPath::parse(path, 16).unwrap_or_else(|e| panic!("{path}: {e}"));
    let class = folder::classify(&path, bytes, &layout());
    map.insert(FileEntry::new(path, bytes.to_vec(), class));
}

/// The analysis of a map with the configuration of the tests.
pub fn run(map: &FileMap) -> Analysis {
    analysis::analyse(map, &config(), &limits())
}

/// The problems as `(path, line, rule)`, in the order of the paths and of the lines.
pub fn found(map: &FileMap) -> Vec<(String, u32, String)> {
    flatten(&run(map))
}

pub fn flatten(analysis: &Analysis) -> Vec<(String, u32, String)> {
    analysis
        .problems
        .iter()
        .flat_map(|(path, list)| list.iter().map(move |p| (path.as_str().to_string(), p.line, p.rule.clone())))
        .collect()
}

/// The problems of a set of text files, as `(path, line, rule)`.
pub fn problems(files: &[(&str, &str)]) -> Vec<(String, u32, String)> {
    found(&texts(files))
}

/// The problems of a set of text files, as the text `path:line:rule`.
pub fn lines(files: &[(&str, &str)]) -> Vec<String> {
    problems(files).into_iter().map(|(p, l, r)| format!("{p}:{l}:{r}")).collect()
}

/// The problems of one playbook text at `playbooks/site.yml`, as `(line, rule)`. The test fails when
/// another file has a problem.
pub fn deploy(text: &str) -> Vec<(u32, String)> {
    only("playbooks/site.yml", &[("playbooks/site.yml", text)])
}

/// The problems of the file `path`, as `(line, rule)`. The test fails when another file has a problem.
pub fn only(path: &str, files: &[(&str, &str)]) -> Vec<(u32, String)> {
    let all = problems(files);
    assert!(all.iter().all(|(p, _, _)| p == path), "{all:?}");
    all.into_iter().map(|(_, l, r)| (l, r)).collect()
}

/// `(line, rule)` pairs from literals.
pub fn lr(items: &[(u32, &str)]) -> Vec<(u32, String)> {
    items.iter().map(|(l, r)| (*l, (*r).to_string())).collect()
}

/// A play with these task lines (each line indented by four spaces).
pub fn play(tasks: &str) -> String {
    format!("- hosts: all\n  gather_facts: false\n  tasks:\n{tasks}")
}

/// The problems of a set of text files that all sit in the playbooks folder, as `path:line:rule`.
/// The test gives each path with no `playbooks/` at the start, and reads the paths of the result
/// in the same form. A path that starts with `roles/` stays as it is.
pub fn pb(files: &[(&str, &str)]) -> Vec<String> {
    let prefixed: Vec<(String, &str)> = files
        .iter()
        .map(|(p, t)| (if p.starts_with("roles/") { (*p).to_string() } else { format!("playbooks/{p}") }, *t))
        .collect();
    let refs: Vec<(&str, &str)> = prefixed.iter().map(|(p, t)| (p.as_str(), *t)).collect();
    problems(&refs)
        .into_iter()
        .map(|(p, l, r)| format!("{}:{l}:{r}", p.strip_prefix("playbooks/").unwrap_or(&p)))
        .collect()
}
