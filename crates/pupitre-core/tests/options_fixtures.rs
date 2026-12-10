// SPDX-License-Identifier: MIT OR Apache-2.0
//! The fixture files `ansible.cfg` of the repository and the example folder (4.12): each row is forced or
//! permitted, so no row gives the rule `A17`. A row of a forced option stays accepted and Pupitre replaces it.

use std::fs;
use std::path::{Path, PathBuf};

use pupitre_core::folder::model::{FileClass, FileEntry, FileMap, FolderLimits, Layout, RelPath};
use pupitre_core::folder::{self};
use pupitre_core::options::{ForcedInputs, RunPaths, a17_refusals, effective_bytes, is_forced, is_permitted};

/// Each file named `ansible.cfg` below a folder, with no link followed.
fn find(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            find(&path, found);
        } else if kind.is_file() && path.file_name().is_some_and(|n| n == "ansible.cfg") {
            found.push(path);
        }
    }
}

fn fixtures() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = Vec::new();
    for dir in ["tests/fixtures", "tests/acceptance", "examples"] {
        find(&root.join(dir), &mut found);
    }
    found.sort();
    found
}

fn entry(bytes: Vec<u8>) -> FileEntry {
    FileEntry::new(RelPath::parse("ansible.cfg", 12).unwrap(), bytes, FileClass::AnsibleCfg)
}

fn rows(file: &FileEntry) -> Vec<pupitre_core::folder::model::CfgRow> {
    let layout = Layout {
        inventories_dir: RelPath::parse("inventories", 12).unwrap(),
        playbooks_dir: RelPath::parse("playbooks", 12).unwrap(),
        excluded_dirs: Vec::new(),
    };
    let limits = FolderLimits {
        max_volume_files: 100,
        max_volume_bytes: 1 << 24,
        max_file_bytes: 1 << 20,
        max_file_depth: 12,
        max_inventories: 10,
        max_hosts_per_inventory: 10,
        max_playbooks: 10,
        max_yaml_depth: 32,
    };
    let mut map = FileMap::new(layout);
    map.insert(file.clone());
    let model = folder::read(&map, &limits).expect("the folder");
    assert!(model.refused.is_empty(), "refused: {:?}", model.refused);
    model.ansible_cfg
}

#[test]
fn p4_12_each_row_of_each_fixture_ansible_cfg_is_forced_or_permitted() {
    let files = fixtures();
    assert!(files.len() >= 5, "only {} fixture files: {files:?}", files.len());
    for path in files {
        let bytes = fs::read(&path).unwrap();
        let rows = rows(&entry(bytes));
        assert!(!rows.is_empty(), "{}", path.display());
        for row in &rows {
            assert!(
                is_forced(&row.section, &row.key) || is_permitted(&row.section, &row.key),
                "{}: [{}] {} is neither forced nor permitted",
                path.display(),
                row.section,
                row.key
            );
        }
        assert_eq!(a17_refusals(&rows, 100), Vec::new(), "{}", path.display());
    }
}

#[test]
fn p4_12_a_fixture_with_forced_rows_still_gives_an_effective_file() {
    let paths = RunPaths {
        run: "/work/runs/r1",
        private: "/secrets/r1",
        inventory: "/work/runs/r1/copy/inventories/production/hosts.yml",
        roles: "/work/runs/r1/copy/roles",
        collections_paths: &[],
        sealed: true,
    };
    for path in fixtures() {
        let file = entry(fs::read(&path).unwrap());
        assert!(effective_bytes(Some(&file), &ForcedInputs { forks: 100 }, &paths).is_ok(), "{}", path.display());
    }
}
