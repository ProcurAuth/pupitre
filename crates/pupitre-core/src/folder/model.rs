// SPDX-License-Identifier: MIT OR Apache-2.0
//! The folder model: the names of 2.1, the classes of 2.3, the file map and the
//! model that `folder::read` builds from it (2.2, 2.7). The types have no I/O.
//!
//! The name types check their rule at parse and never change a text to make it fit (2.1).

use std::collections::BTreeMap;
use std::fmt;

use crate::etag::Etag;
use crate::ids::{IdError, error};
use crate::problem::Problem;
use crate::yaml::Node;

/// The most bytes of a path (2.1).
pub const MAX_PATH_BYTES: usize = 1024;

fn is_alnum(b: u8) -> bool {
    b.is_ascii_alphanumeric()
}

/// Check a name: the first byte, the other bytes and the length of its rule.
fn check(
    what: &'static str,
    rule: &'static str,
    text: &str,
    max_len: usize,
    first: fn(u8) -> bool,
    rest: fn(u8) -> bool,
) -> Result<(), IdError> {
    let b = text.as_bytes();
    if b.is_empty() || b.len() > max_len || !first(b[0]) || !b[1..].iter().all(|c| rest(*c)) {
        return Err(error(what, rule, text));
    }
    Ok(())
}

macro_rules! name_type {
    ($(#[$doc:meta])* $name:ident, $what:expr, $rule_const:ident, $rule:expr) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        /// The rule of the name, as 2.1 writes it.
        pub const $rule_const: &str = $rule;

        impl $name {
            /// The text of the name.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

name_type!(
    /// A volume id: `^[a-z0-9][a-z0-9-]{0,62}$` (2.1).
    VolumeId, "a volume id", VOLUME_ID_RULE, "^[a-z0-9][a-z0-9-]{0,62}$"
);
name_type!(
    /// An inventory name: `^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$` (2.1).
    InventoryName, "an inventory name", INVENTORY_NAME_RULE, "^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$"
);
name_type!(
    /// A host name: `^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$`, and not `all` or `ungrouped` (2.1).
    HostName, "a host name", HOST_NAME_RULE, "^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$ and not all or ungrouped"
);
name_type!(
    /// A group name: `^[A-Za-z0-9_][A-Za-z0-9_-]{0,99}$` (2.1).
    GroupName, "a group name", GROUP_NAME_RULE, "^[A-Za-z0-9_][A-Za-z0-9_-]{0,99}$"
);
name_type!(
    /// A stored-key name: `^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$` (2.1).
    StoredKeyName, "a stored-key name", STORED_KEY_NAME_RULE, "^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$"
);
name_type!(
    /// A path: segments joined by `/` (2.1).
    RelPath, "a path", PATH_RULE,
    "1 to max_file_depth segments of ^[A-Za-z0-9_][A-Za-z0-9_.+@=-]{0,127}$, 1024 bytes at most"
);

impl VolumeId {
    /// Read a volume id.
    pub fn parse(text: &str) -> Result<VolumeId, IdError> {
        check(
            "a volume id",
            VOLUME_ID_RULE,
            text,
            63,
            |c| c.is_ascii_lowercase() || c.is_ascii_digit(),
            |c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-',
        )?;
        Ok(VolumeId(text.to_string()))
    }
}

impl InventoryName {
    /// Read an inventory name.
    pub fn parse(text: &str) -> Result<InventoryName, IdError> {
        check("an inventory name", INVENTORY_NAME_RULE, text, 64, is_alnum, |c| {
            is_alnum(c) || matches!(c, b'.' | b'_' | b'-')
        })?;
        Ok(InventoryName(text.to_string()))
    }
}

impl HostName {
    /// Read a host name. The names `all` and `ungrouped` are refused.
    pub fn parse(text: &str) -> Result<HostName, IdError> {
        check("a host name", HOST_NAME_RULE, text, 100, is_alnum, |c| is_alnum(c) || matches!(c, b'.' | b'_' | b'-'))?;
        if text == "all" || text == "ungrouped" {
            return Err(error("a host name", HOST_NAME_RULE, text));
        }
        Ok(HostName(text.to_string()))
    }
}

impl GroupName {
    /// Read a group name. The names `all` and `ungrouped` are valid group names.
    pub fn parse(text: &str) -> Result<GroupName, IdError> {
        check(
            "a group name",
            GROUP_NAME_RULE,
            text,
            100,
            |c| is_alnum(c) || c == b'_',
            |c| is_alnum(c) || matches!(c, b'_' | b'-'),
        )?;
        Ok(GroupName(text.to_string()))
    }
}

impl StoredKeyName {
    /// Read a stored-key name.
    pub fn parse(text: &str) -> Result<StoredKeyName, IdError> {
        check("a stored-key name", STORED_KEY_NAME_RULE, text, 64, is_alnum, |c| {
            is_alnum(c) || matches!(c, b'.' | b'_' | b'-')
        })?;
        Ok(StoredKeyName(text.to_string()))
    }
}

/// Check one path segment (2.1).
fn check_segment(text: &str, segment: &str) -> Result<(), IdError> {
    check(
        "a path",
        PATH_RULE,
        segment,
        128,
        |c| is_alnum(c) || c == b'_',
        |c| is_alnum(c) || matches!(c, b'_' | b'.' | b'+' | b'@' | b'=' | b'-'),
    )
    .map_err(|_| error("a path", PATH_RULE, text))
}

impl RelPath {
    /// Read a path. `max_depth` is `limits.max_file_depth` (6.14). A path has 1 to `max_depth`
    /// segments and 1024 bytes at most.
    pub fn parse(text: &str, max_depth: usize) -> Result<RelPath, IdError> {
        if text.is_empty() || text.len() > MAX_PATH_BYTES {
            return Err(error("a path", PATH_RULE, text));
        }
        let mut depth = 0usize;
        for segment in text.split('/') {
            check_segment(text, segment)?;
            depth += 1;
        }
        if depth > max_depth {
            return Err(error("a path", PATH_RULE, text));
        }
        Ok(RelPath(text.to_string()))
    }

    /// The segments, in order.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }

    /// The number of segments.
    pub fn depth(&self) -> usize {
        self.segments().count()
    }

    /// The last segment: the name of the file.
    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    /// True when `self` is `folder` or a path below `folder`.
    pub fn is_under(&self, folder: &RelPath) -> bool {
        self.0 == folder.0 || (self.0.starts_with(&folder.0) && self.0.as_bytes().get(folder.0.len()) == Some(&b'/'))
    }
}

/// The class of a file (2.3). The classifier tests the rows of the table of 2.3 in this order and
/// the first row that matches gives the class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileClass {
    /// The file starts with `$ANSIBLE_VAULT` and holds only ASCII bytes (2.6).
    Vault,
    /// `ansible.cfg` at the root.
    AnsibleCfg,
    /// The hosts file of an inventory.
    Inventory,
    /// A file below `group_vars/` of an inventory.
    GroupVars,
    /// A file below `host_vars/` of an inventory.
    HostVars,
    /// A `*.yml` or `*.yaml` file below the playbooks folder.
    Playbook,
    /// A file below `templates/` or `roles/<role>/templates/`.
    Template,
    /// A file below `roles/<role>/`.
    Role,
    /// Each other file.
    Other,
}

impl FileClass {
    /// The name of the class, as 2.3 writes it.
    pub fn name(self) -> &'static str {
        match self {
            FileClass::Vault => "vault",
            FileClass::AnsibleCfg => "ansible_cfg",
            FileClass::Inventory => "inventory",
            FileClass::GroupVars => "group_vars",
            FileClass::HostVars => "host_vars",
            FileClass::Playbook => "playbook",
            FileClass::Template => "template",
            FileClass::Role => "role",
            FileClass::Other => "other",
        }
    }

    /// The class of a name, or `None`.
    pub fn from_name(name: &str) -> Option<FileClass> {
        FileClass::ALL.into_iter().find(|c| c.name() == name)
    }

    /// The closed list of the classes.
    pub const ALL: [FileClass; 9] = [
        FileClass::Vault,
        FileClass::AnsibleCfg,
        FileClass::Inventory,
        FileClass::GroupVars,
        FileClass::HostVars,
        FileClass::Playbook,
        FileClass::Template,
        FileClass::Role,
        FileClass::Other,
    ];

    /// True when a value edit works on a file of this class (2.3).
    pub fn is_editable(self) -> bool {
        matches!(
            self,
            FileClass::Inventory
                | FileClass::GroupVars
                | FileClass::HostVars
                | FileClass::Playbook
                | FileClass::Role
                | FileClass::AnsibleCfg
        )
    }
}

/// The layout keys of the block `storage.volume` that the model needs (2.2, 6.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// `storage.volume.inventories_dir`
    pub inventories_dir: RelPath,
    /// `storage.volume.playbooks_dir`
    pub playbooks_dir: RelPath,
    /// `storage.volume.excluded_dirs`: Pupitre never lists, reads or copies these folders.
    pub excluded_dirs: Vec<RelPath>,
}

/// One current file of the volume (2.8, 2.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// The path of the file.
    pub path: RelPath,
    /// The raw bytes.
    pub bytes: Vec<u8>,
    /// The etag: the SHA-256 of `bytes` (2.8).
    pub etag: Etag,
    /// The class of the file (2.3).
    pub class: FileClass,
}

impl FileEntry {
    /// Make an entry. The etag is the SHA-256 of the bytes.
    pub fn new(path: RelPath, bytes: Vec<u8>, class: FileClass) -> FileEntry {
        let etag = Etag::of(&bytes);
        FileEntry { path, bytes, etag, class }
    }
}

/// The current files of one volume, in the byte order of their paths, with the layout keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMap {
    layout: Layout,
    files: BTreeMap<RelPath, FileEntry>,
}

impl FileMap {
    /// An empty map.
    pub fn new(layout: Layout) -> FileMap {
        FileMap { layout, files: BTreeMap::new() }
    }

    /// The layout keys.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Add a file. A file with the same path is replaced and given back.
    pub fn insert(&mut self, entry: FileEntry) -> Option<FileEntry> {
        self.files.insert(entry.path.clone(), entry)
    }

    /// The file of a path.
    pub fn get(&self, path: &RelPath) -> Option<&FileEntry> {
        self.files.get(path)
    }

    /// The files, in the byte order of their paths.
    pub fn iter(&self) -> impl Iterator<Item = &FileEntry> {
        self.files.values()
    }

    /// The files by value, in the byte order of their paths. The map is consumed, so the bytes are not copied.
    pub fn into_entries(self) -> impl Iterator<Item = FileEntry> {
        self.files.into_values()
    }

    /// The number of files.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// True when the map holds no file.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The sum of the bytes of all files.
    pub fn total_bytes(&self) -> u64 {
        self.files.values().map(|f| f.bytes.len() as u64).sum()
    }
}

/// The limits that bound the folder (2.30, 6.14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FolderLimits {
    /// `limits.max_volume_files`
    pub max_volume_files: u32,
    /// `limits.max_volume_bytes`
    pub max_volume_bytes: u64,
    /// `limits.max_file_bytes`
    pub max_file_bytes: u64,
    /// `limits.max_file_depth`
    pub max_file_depth: u32,
    /// `limits.max_inventories`
    pub max_inventories: u32,
    /// `limits.max_hosts_per_inventory`
    pub max_hosts_per_inventory: u32,
    /// `limits.max_playbooks`
    pub max_playbooks: u32,
    /// `limits.max_yaml_depth`
    pub max_yaml_depth: u32,
}

/// The error of `folder::read`: a limit of 2.30 that the folder passes. The model keeps no file
/// then (2.30).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderError {
    /// A count or a size is above its limit.
    OverLimit {
        /// The key, for example `limits.max_volume_files`.
        limit: &'static str,
        /// The value of the limit.
        max: u64,
        /// The value that the folder has.
        found: u64,
    },
}

impl fmt::Display for FolderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FolderError::OverLimit { limit, max, found } => {
                write!(f, "{limit}: expected at most {max}, found {found}")
            }
        }
    }
}

impl std::error::Error for FolderError {}

/// One variable that a file defines: its name, the line and the YAML node of its value (2.5).
#[derive(Debug, Clone, PartialEq)]
pub struct VarModel {
    /// The name of the variable.
    pub name: String,
    /// The line of the name, from 1.
    pub line: u32,
    /// The value, with its place in the text.
    pub value: Node,
}

/// One host of a hosts file (2.2).
#[derive(Debug, Clone, PartialEq)]
pub struct HostModel {
    /// The host name (`inventory_hostname`).
    pub name: HostName,
    /// The line of the host in the hosts file, from 1.
    pub line: u32,
    /// The groups of the host, in the order of the hosts file.
    pub groups: Vec<GroupName>,
    /// The variables that the hosts file gives to the host.
    pub vars: Vec<VarModel>,
}

/// One group of a hosts file (2.2, 10.10).
#[derive(Debug, Clone, PartialEq)]
pub struct GroupModel {
    /// The group name.
    pub name: GroupName,
    /// The line of the group in the hosts file, from 1. `0` for `all` and `ungrouped` when the
    /// file does not name them.
    pub line: u32,
    /// The hosts of the group.
    pub hosts: Vec<HostName>,
    /// The child groups.
    pub children: Vec<GroupName>,
    /// The variables that the hosts file gives to the group.
    pub vars: Vec<VarModel>,
}

/// A file of `group_vars` or `host_vars` (2.2).
#[derive(Debug, Clone, PartialEq)]
pub struct VarsFileModel {
    /// The path of the file.
    pub path: RelPath,
    /// The etag of the file.
    pub etag: Etag,
    /// The group or the host that the file names: the name of the file or of its folder.
    pub owner: String,
    /// The variables of the file, in the order of the text.
    pub vars: Vec<VarModel>,
}

/// The format of a hosts file (2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostsFormat {
    /// `hosts.yml` or `hosts.yaml`.
    Yaml,
    /// `hosts` or `hosts.ini`.
    Ini,
}

/// One inventory of the volume (2.2).
#[derive(Debug, Clone, PartialEq)]
pub struct InventoryModel {
    /// The inventory name: the name of its folder.
    pub name: InventoryName,
    /// The hosts file. `None` for an inventory with no hosts file: it has no host and no group.
    pub hosts_file: Option<RelPath>,
    /// The format of the hosts file.
    pub format: Option<HostsFormat>,
    /// The hosts, in the order of the hosts file.
    pub hosts: Vec<HostModel>,
    /// The groups, in the order of the hosts file.
    pub groups: Vec<GroupModel>,
    /// The files of `group_vars`, in the byte order of their paths.
    pub group_vars: Vec<VarsFileModel>,
    /// The files of `host_vars`, in the byte order of their paths.
    pub host_vars: Vec<VarsFileModel>,
}

/// One playbook file (2.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybookModel {
    /// The path of the playbook.
    pub path: RelPath,
    /// The etag of the file.
    pub etag: Etag,
    /// The number of plays.
    pub plays: u32,
}

/// One role folder (2.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleModel {
    /// The name of the role: the name of its folder.
    pub name: String,
    /// The files of the role, in the byte order of their paths.
    pub files: Vec<RelPath>,
}

/// One line `key = value` of `ansible.cfg` (2.13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CfgRow {
    /// The section.
    pub section: String,
    /// The key.
    pub key: String,
    /// The value, as the text after `=` with no spacing.
    pub value: String,
    /// The line of the row, from 1.
    pub line: u32,
}

/// A refused file with its problems (2.7, 9.12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedFile {
    /// The path of the file. A name outside 2.1 stays a text, so it can be listed.
    pub path: String,
    /// The problems, in the order of their lines.
    pub problems: Vec<Problem>,
    /// True when the file keeps its last good content in the model and a stale mark (2.7).
    pub stale: bool,
}

/// The model of a folder. It is the result of `folder::read`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FolderModel {
    /// The inventories, in the byte order of their names.
    pub inventories: Vec<InventoryModel>,
    /// The playbooks, in the byte order of their paths.
    pub playbooks: Vec<PlaybookModel>,
    /// The roles, in the byte order of their names.
    pub roles: Vec<RoleModel>,
    /// The rows of `ansible.cfg`, in the order of the file.
    pub ansible_cfg: Vec<CfgRow>,
    /// The refused files, in the byte order of their paths.
    pub refused: Vec<RefusedFile>,
    /// `limits.max_yaml_depth` (6.14): the depth that `folder::read` used for the YAML files. The
    /// plan reads the same files with the same bound (7.10). A model that is not the result of
    /// `folder::read` has the value 0, so it reads no YAML file.
    pub max_yaml_depth: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p2_1_each_name_follows_its_rule() {
        assert!(VolumeId::parse("ops").is_ok());
        assert!(VolumeId::parse("Ops").is_err());
        assert!(VolumeId::parse("-ops").is_err());
        assert!(VolumeId::parse(&"a".repeat(63)).is_ok());
        assert!(VolumeId::parse(&"a".repeat(64)).is_err());
        assert!(InventoryName::parse("production").is_ok());
        assert!(InventoryName::parse("prod.eu_1-a").is_ok());
        assert!(InventoryName::parse(".hidden").is_err());
        assert!(InventoryName::parse("").is_err());
        assert!(InventoryName::parse(&"a".repeat(65)).is_err());
        assert!(HostName::parse("web-01.example.test").is_ok());
        assert!(HostName::parse("all").is_err());
        assert!(HostName::parse("ungrouped").is_err());
        assert!(HostName::parse("_web").is_err());
        assert!(HostName::parse(&"a".repeat(100)).is_ok());
        assert!(HostName::parse(&"a".repeat(101)).is_err());
        assert!(GroupName::parse("web_servers").is_ok());
        assert!(GroupName::parse("_web").is_ok());
        assert!(GroupName::parse("all").is_ok());
        assert!(GroupName::parse("web.servers").is_err());
        assert!(StoredKeyName::parse("deploy-key").is_ok());
        assert!(StoredKeyName::parse("-key").is_err());
        assert!(StoredKeyName::parse(&"k".repeat(65)).is_err());
    }

    #[test]
    fn p2_1_a_path_has_segments_with_a_depth_and_a_size_bound() {
        assert!(RelPath::parse("inventories/production/hosts.yml", 12).is_ok());
        assert!(RelPath::parse("a_b/c.d+e@f=g-h", 12).is_ok());
        for bad in ["", "/a", "a/", "a//b", ".hidden", "a/.b", "a/../b", "a/./b", "a b", "a/é"] {
            assert!(RelPath::parse(bad, 12).is_err(), "{bad:?}");
        }
        assert!(RelPath::parse("a/b/c", 3).is_ok());
        assert!(RelPath::parse("a/b/c/d", 3).is_err());
        assert!(RelPath::parse(&"a".repeat(129), 12).is_err());
        let long = vec!["a".repeat(100); 11].join("/");
        assert!(long.len() > MAX_PATH_BYTES);
        assert!(RelPath::parse(&long, 16).is_err());
        let p = RelPath::parse("roles/app/tasks/main.yml", 12).unwrap();
        assert_eq!(p.depth(), 4);
        assert_eq!(p.file_name(), "main.yml");
        assert!(p.is_under(&RelPath::parse("roles/app", 12).unwrap()));
        assert!(!p.is_under(&RelPath::parse("roles/ap", 12).unwrap()));
    }

    #[test]
    fn p2_3_the_class_names_round_trip() {
        for class in FileClass::ALL {
            assert_eq!(FileClass::from_name(class.name()), Some(class));
        }
        assert_eq!(FileClass::from_name("hosts"), None);
        assert!(FileClass::Playbook.is_editable());
        assert!(!FileClass::Vault.is_editable());
        assert!(!FileClass::Template.is_editable());
    }

    #[test]
    fn p2_8_a_file_entry_has_the_etag_of_its_bytes() {
        let path = RelPath::parse("ansible.cfg", 12).unwrap();
        let entry = FileEntry::new(path.clone(), b"[defaults]\n".to_vec(), FileClass::AnsibleCfg);
        assert_eq!(entry.etag, Etag::of(b"[defaults]\n"));
        let layout = Layout {
            inventories_dir: RelPath::parse("inventories", 12).unwrap(),
            playbooks_dir: RelPath::parse("playbooks", 12).unwrap(),
            excluded_dirs: vec![],
        };
        let mut map = FileMap::new(layout);
        assert!(map.is_empty());
        assert!(map.insert(entry).is_none());
        assert_eq!(map.len(), 1);
        assert_eq!(map.total_bytes(), 11);
        assert!(map.get(&path).is_some());
    }
}
