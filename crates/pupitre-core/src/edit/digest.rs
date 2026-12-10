// SPDX-License-Identifier: MIT OR Apache-2.0
//! The folder reader as the check of an INI or `ansible.cfg` edit (2.13, "Verification").
//!
//! The edit reads the file with the folder reader of 2.2 before and after the splice. The two
//! readings must differ in the target and nowhere else. A digest drops the line numbers, which
//! a splice shifts, and keeps the rest.

use std::collections::{BTreeMap, BTreeSet};

use crate::folder::model::{FileClass, FileEntry, FileMap, FolderLimits, FolderModel, Layout, RelPath};
use crate::folder::{self, FolderError};
use crate::yaml::Value;

use super::EditError;
use super::values::unsupported;

/// The kind of file that the edit reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FileKind {
    /// A hosts file in INI form.
    IniHosts,
    /// A hosts file in YAML form.
    YamlHosts,
    /// `ansible.cfg`.
    Cfg,
}

impl FileKind {
    fn path(self) -> &'static str {
        match self {
            FileKind::IniHosts => "inventories/e/hosts",
            FileKind::YamlHosts => "inventories/e/hosts.yml",
            FileKind::Cfg => "ansible.cfg",
        }
    }

    fn class(self) -> FileClass {
        match self {
            FileKind::Cfg => FileClass::AnsibleCfg,
            _ => FileClass::Inventory,
        }
    }
}

/// Read one file with the folder reader. The limits of the volume do not apply: the store
/// checks them. The folder reader refuses a text that breaks 2.4 or 2.5.
pub(super) fn read_model(kind: FileKind, bytes: &[u8], limits: &FolderLimits) -> Result<FolderModel, EditError> {
    let layout = Layout {
        inventories_dir: RelPath::parse("inventories", 16).map_err(|e| unsupported(e.to_string()))?,
        playbooks_dir: RelPath::parse("playbooks", 16).map_err(|e| unsupported(e.to_string()))?,
        excluded_dirs: Vec::new(),
    };
    let mut files = FileMap::new(layout);
    let path = RelPath::parse(kind.path(), 16).map_err(|e| unsupported(e.to_string()))?;
    files.insert(FileEntry::new(path, bytes.to_vec(), kind.class()));
    let open = FolderLimits {
        max_volume_files: u32::MAX,
        max_volume_bytes: u64::MAX,
        max_file_bytes: u64::MAX,
        max_file_depth: 16,
        max_inventories: u32::MAX,
        max_hosts_per_inventory: u32::MAX,
        max_playbooks: u32::MAX,
        max_yaml_depth: limits.max_yaml_depth,
    };
    let model = folder::read(&files, &open).map_err(|e: FolderError| unsupported(e.to_string()))?;
    if let Some(refused) = model.refused.first() {
        let why = refused.problems.first().map_or_else(|| "the file is refused".to_string(), |p| p.title.clone());
        return Err(unsupported(format!("the file is a refused file: {why}")));
    }
    Ok(model)
}

/// The digest of a host.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct HostDigest {
    pub groups: BTreeSet<String>,
    pub vars: BTreeMap<String, Value>,
}

/// The digest of a group.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct GroupDigest {
    pub hosts: BTreeSet<String>,
    pub children: BTreeSet<String>,
    pub vars: BTreeMap<String, Value>,
}

/// The digest of an inventory.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Digest {
    pub hosts: BTreeMap<String, HostDigest>,
    pub groups: BTreeMap<String, GroupDigest>,
}

fn is_builtin(name: &str) -> bool {
    matches!(name, "all" | "ungrouped")
}

impl Digest {
    /// The digest of the one inventory of a model.
    pub(super) fn of(model: &FolderModel) -> Digest {
        let mut digest = Digest::default();
        let Some(inventory) = model.inventories.first() else { return digest };
        for host in &inventory.hosts {
            let entry = digest.hosts.entry(host.name.as_str().to_string()).or_default();
            entry.groups = host.groups.iter().map(|g| g.as_str().to_string()).collect();
            entry.vars = host.vars.iter().map(|v| (v.name.clone(), v.value.value.clone())).collect();
        }
        for group in &inventory.groups {
            let name = group.name.as_str().to_string();
            let entry = digest.groups.entry(name.clone()).or_default();
            if !is_builtin(&name) {
                entry.hosts = group.hosts.iter().map(|h| h.as_str().to_string()).collect();
                entry.children = group.children.iter().map(|g| g.as_str().to_string()).collect();
            }
            entry.vars = group.vars.iter().map(|v| (v.name.clone(), v.value.value.clone())).collect();
        }
        digest
    }

    /// The digest after a new host in a group. `None` when the host exists.
    pub(super) fn with_host(&self, group: &str, host: &str) -> Option<Digest> {
        if self.hosts.contains_key(host) {
            return None;
        }
        let mut next = self.clone();
        let group_name = if is_builtin(group) { "ungrouped" } else { group };
        let mut entry = HostDigest::default();
        entry.groups.insert(group_name.to_string());
        next.hosts.insert(host.to_string(), entry);
        let target = next.groups.entry(group_name.to_string()).or_default();
        if !is_builtin(group_name) {
            target.hosts.insert(host.to_string());
        }
        next.groups.entry("all".to_string()).or_default();
        Some(next)
    }

    /// The digest after a host variable.
    pub(super) fn with_host_var(&self, host: &str, name: &str, value: Value) -> Option<Digest> {
        let mut next = self.clone();
        next.hosts.get_mut(host)?.vars.insert(name.to_string(), value);
        Some(next)
    }

    /// The digest after a group variable.
    pub(super) fn with_group_var(&self, group: &str, name: &str, value: Value) -> Option<Digest> {
        let mut next = self.clone();
        next.groups.get_mut(group)?.vars.insert(name.to_string(), value);
        Some(next)
    }
}
