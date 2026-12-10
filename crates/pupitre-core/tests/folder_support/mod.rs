// SPDX-License-Identifier: MIT OR Apache-2.0
//! Helpers of the tests of the folder model: the layout and the limits of the tests, a file map
//! that is built in memory or read from a fixture folder, and a seeded generator.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use pupitre_core::folder::model::{FileEntry, FileMap, FolderLimits, Layout, RelPath};
use pupitre_core::folder::{self, FolderModel};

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

/// Add a file to a map. The class is the class that `folder::classify` gives.
pub fn add(map: &mut FileMap, path: &str, bytes: &[u8]) {
    let path = RelPath::parse(path, 16).unwrap_or_else(|e| panic!("{path}: {e}"));
    let class = folder::classify(&path, bytes, &layout());
    map.insert(FileEntry::new(path, bytes.to_vec(), class));
}

/// A map with the files that the caller gives.
pub fn map(files: &[(&str, &[u8])]) -> FileMap {
    let mut map = FileMap::new(layout());
    for (path, bytes) in files {
        add(&mut map, path, bytes);
    }
    map
}

/// A map with text files.
pub fn texts(files: &[(&str, &str)]) -> FileMap {
    let mut map = FileMap::new(layout());
    for (path, text) in files {
        add(&mut map, path, text.as_bytes());
    }
    map
}

/// The model of a map, read with the default limits.
pub fn model(map: &FileMap) -> FolderModel {
    folder::read(map, &limits()).expect("the folder is inside the limits")
}

/// The folder of the fixtures of the folder model.
pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/folder")
}

fn walk(base: &Path, dir: &Path, map: &mut FileMap) {
    let mut entries: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            walk(base, &path, map);
        } else {
            let rel = path.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            add(map, &rel, &fs::read(&path).unwrap());
        }
    }
}

/// Read a fixture folder into a map. A name that starts with `.` is ignored (2.2).
pub fn load(name: &str) -> FileMap {
    let base = fixtures().join(name);
    let mut map = FileMap::new(layout());
    walk(&base, &base, &mut map);
    map
}

/// A seeded generator (xorshift64*). The same seed gives the same values.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.max(1))
    }

    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A value from 0 to `n - 1`.
    pub fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n as u64)).unwrap()
    }
}

pub fn names<T: std::fmt::Display>(items: &[T]) -> Vec<String> {
    items.iter().map(ToString::to_string).collect()
}
