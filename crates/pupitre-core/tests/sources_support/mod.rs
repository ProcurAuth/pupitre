// SPDX-License-Identifier: MIT OR Apache-2.0
//! Helpers of the tests of the plan logic (part 10): a folder that is built in memory from texts, its
//! model, and an outline that the test makes with the testkit. No helper and no ansible-core run here.
#![allow(dead_code)]

use pupitre_core::folder::model::{FileEntry, FileMap, FolderLimits, HostName, InventoryName, Layout, RelPath};
use pupitre_core::folder::{self, FolderModel};
use pupitre_core::json::Json;
use pupitre_core::plan::testkit;
use pupitre_core::plan::types::{Outline, Play, SetSource, SetValue, ValueKind, VarSet};

/// The layout of the test volumes.
pub fn layout() -> Layout {
    Layout {
        inventories_dir: RelPath::parse("inventories", 16).unwrap(),
        playbooks_dir: RelPath::parse("playbooks", 16).unwrap(),
        excluded_dirs: Vec::new(),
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

pub fn host(name: &str) -> HostName {
    HostName::parse(name).unwrap()
}

pub fn hosts(names: &[&str]) -> Vec<HostName> {
    names.iter().map(|n| host(n)).collect()
}

pub fn inventory() -> InventoryName {
    InventoryName::parse("production").unwrap()
}

/// A folder of texts, its model and an outline.
pub struct Fixture {
    pub files: FileMap,
    pub model: FolderModel,
    pub outline: Outline,
    pub inventory: InventoryName,
}

/// The file map of texts. The class is the class that `folder::classify` gives.
pub fn map(texts: &[(&str, &str)]) -> FileMap {
    let mut map = FileMap::new(layout());
    for (path, text) in texts {
        let path = RelPath::parse(path, 16).unwrap_or_else(|e| panic!("{path}: {e}"));
        let class = folder::classify(&path, text.as_bytes(), &layout());
        map.insert(FileEntry::new(path, text.as_bytes().to_vec(), class));
    }
    map
}

/// The model of a map, with the default limits.
pub fn model(map: &FileMap) -> FolderModel {
    folder::read(map, &limits()).expect("the folder is inside the limits")
}

/// A fixture with the plays and the sets that the test gives. The inventory is `production`.
pub fn fixture(texts: &[(&str, &str)], plays: Vec<Play>, sets: Vec<VarSet>) -> Fixture {
    let files = map(texts);
    let model = model(&files);
    let outline = testkit::outline(plays, sets);
    Fixture { files, model, outline, inventory: inventory() }
}

/// A set of variables of a file with the lines and the texts of the values.
pub fn set(id: u32, source: SetSource, file: &str, variables: &[(&str, u32, &str)]) -> VarSet {
    testkit::set(id, source, file, variables.iter().map(|(n, l, t)| (*n, *l, text_value(t))).collect())
}

fn text_value(text: &str) -> SetValue {
    SetValue { kind: ValueKind::Text, text: Some(text.to_string()), uses: Vec::new(), paths: Vec::new() }
}

pub fn text(value: &str) -> Json {
    Json::Str(value.to_string())
}

/// The standard hosts file of the tests: two groups, three hosts and a group `canary`.
pub const HOSTS: &str = "\
all:
  children:
    web:
      hosts:
        web-01: {}
        web-02: {}
    db:
      hosts:
        db-01: {}
    canary:
      hosts:
        web-02: {}
";

/// The path of the hosts file of the tests.
pub const HOSTS_PATH: &str = "inventories/production/hosts.yml";
