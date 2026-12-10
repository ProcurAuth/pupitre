// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rows of the `ansible.cfg` of the folder.
//!
//! The module reads the file with `folder::read`, so the options use the same reader as the model
//! of the folder (2.2, 2.7). It builds a map of one file. The limits are the largest values: the
//! caller read the file under the limits of 2.30 before, and this module adds no limit.

use crate::folder::classify::is_vault;
use crate::folder::model::{CfgRow, FileClass, FileEntry, FileMap, FolderLimits, Layout, RelPath};
use crate::folder::{self};

/// The reason why the rows of a file are not available.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unreadable {
    /// The file breaks a rule of 2.7: the rows are not known.
    Refused,
    /// The file is a vault file: Ansible cannot read its options (2.6).
    Vault,
}

/// The largest limits: this module adds no limit to the limits of the reader of the folder.
const NO_LIMIT: FolderLimits = FolderLimits {
    max_volume_files: u32::MAX,
    max_volume_bytes: u64::MAX,
    max_file_bytes: u64::MAX,
    max_file_depth: u32::MAX,
    max_inventories: u32::MAX,
    max_hosts_per_inventory: u32::MAX,
    max_playbooks: u32::MAX,
    max_yaml_depth: u32::MAX,
};

/// The rows of the file, in the order of the file. A missing file has no row.
pub(crate) fn rows(file: Option<&FileEntry>) -> Result<Vec<CfgRow>, Unreadable> {
    let Some(file) = file else {
        return Ok(Vec::new());
    };
    if is_vault(&file.bytes) {
        return Err(Unreadable::Vault);
    }
    // The path of the file is the fixed name of 2.2. The reader finds the class from the path.
    let (Ok(path), Ok(inventories), Ok(playbooks)) =
        (RelPath::parse("ansible.cfg", 1), RelPath::parse("inventories", 1), RelPath::parse("playbooks", 1))
    else {
        return Err(Unreadable::Refused);
    };
    let layout = Layout { inventories_dir: inventories, playbooks_dir: playbooks, excluded_dirs: Vec::new() };
    let mut map = FileMap::new(layout);
    map.insert(FileEntry::new(path, file.bytes.clone(), FileClass::AnsibleCfg));
    match folder::read(&map, &NO_LIMIT) {
        Ok(model) if model.refused.is_empty() => Ok(model.ansible_cfg),
        _ => Err(Unreadable::Refused),
    }
}
