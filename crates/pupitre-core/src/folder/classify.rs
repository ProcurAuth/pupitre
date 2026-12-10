// SPDX-License-Identifier: MIT OR Apache-2.0
//! The class of a file (2.3) and the shape of a path in an inventory folder (2.2).

use super::model::{FileClass, InventoryName, Layout, RelPath};

/// The names of a hosts file (2.2).
pub(crate) const HOSTS_FILE_NAMES: [&str; 4] = ["hosts.yml", "hosts.yaml", "hosts", "hosts.ini"];

/// The prefix of a vault file (2.6). ansible-core tests this prefix with no `;`.
pub(crate) const VAULT_PREFIX: &[u8] = b"$ANSIBLE_VAULT";

/// True when ansible-core reads the bytes as a vault file (2.3, 2.6). The whole file holds only ASCII bytes
/// and it starts with [`VAULT_PREFIX`] (`is_encrypted` of ansible-core). Each part of Pupitre that asks
/// the question calls this function.
pub(crate) fn is_vault(bytes: &[u8]) -> bool {
    bytes.starts_with(VAULT_PREFIX) && bytes.is_ascii()
}

/// True when the bytes start with [`VAULT_PREFIX`] and hold a byte above 0x7F. ansible-core reads such a
/// file as plain text, so Pupitre refuses it (`F5`, 2.6).
pub(crate) fn is_vault_lookalike(bytes: &[u8]) -> bool {
    bytes.starts_with(VAULT_PREFIX) && !bytes.is_ascii()
}

/// The extension of a file name, with the dot, as `os.path.splitext` of Python gives it. A name
/// with no dot has the extension `""`.
pub(crate) fn extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(at) => &name[at..],
        None => "",
    }
}

/// The place of a path below the folder of the inventories (2.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InventoryPlace {
    /// The name of the inventory folder, as it is written. It can break the rule of 2.1.
    pub folder: String,
    /// The valid name of the inventory, when the folder follows 2.1.
    pub name: Option<InventoryName>,
    /// The segments of the path below the inventory folder. There is at least one.
    pub rest: Vec<String>,
}

/// Find the place of a path in an inventory folder. A path directly in `inventories_dir` has none.
pub(crate) fn inventory_place(path: &RelPath, layout: &Layout) -> Option<InventoryPlace> {
    let base = layout.inventories_dir.depth();
    let segments: Vec<&str> = path.segments().collect();
    if !path.is_under(&layout.inventories_dir) || segments.len() < base + 2 {
        return None;
    }
    let folder = segments[base].to_string();
    let name = InventoryName::parse(&folder).ok();
    let rest = segments[base + 1..].iter().map(|s| (*s).to_string()).collect();
    Some(InventoryPlace { folder, name, rest })
}

/// True when the path is below `folder` and is not `folder` itself.
fn below(path: &RelPath, folder: &RelPath) -> bool {
    path != folder && path.is_under(folder)
}

/// Give a file its class from its path and its bytes (2.3). The first row of the table that
/// matches gives the class.
pub(crate) fn classify(path: &RelPath, bytes: &[u8], layout: &Layout) -> FileClass {
    if is_vault(bytes) {
        return FileClass::Vault;
    }
    let segments: Vec<&str> = path.segments().collect();
    if segments.len() == 1 && segments[0] == "ansible.cfg" {
        return FileClass::AnsibleCfg;
    }
    if let Some(place) = inventory_place(path, layout)
        && place.name.is_some()
    {
        if place.rest.len() == 1 && HOSTS_FILE_NAMES.contains(&place.rest[0].as_str()) {
            return FileClass::Inventory;
        }
        if place.rest.len() >= 2 && place.rest[0] == "group_vars" {
            return FileClass::GroupVars;
        }
        if place.rest.len() >= 2 && place.rest[0] == "host_vars" {
            return FileClass::HostVars;
        }
    }
    if below(path, &layout.playbooks_dir) && matches!(extension(path.file_name()), ".yml" | ".yaml") {
        return FileClass::Playbook;
    }
    if segments.len() >= 2 && segments[0] == "templates" {
        return FileClass::Template;
    }
    if segments.len() >= 3 && segments[0] == "roles" {
        if segments.len() >= 4 && segments[2] == "templates" {
            return FileClass::Template;
        }
        return FileClass::Role;
    }
    FileClass::Other
}

/// True when the path is in a folder of `excluded_dirs` (2.2).
pub(crate) fn is_excluded(path: &RelPath, layout: &Layout) -> bool {
    layout.excluded_dirs.iter().any(|dir| path.is_under(dir))
}

/// True when the file is directly in the folder `group_vars` or `host_vars` of an inventory (2.2). Its name
/// is then the full name of a group or a host, with or without an extension.
pub(crate) fn is_direct_vars_file(path: &RelPath, layout: &Layout) -> bool {
    inventory_place(path, layout)
        .is_some_and(|place| place.rest.len() == 2 && matches!(place.rest[0].as_str(), "group_vars" | "host_vars"))
}

/// True when the file is a YAML file that the reader of 2.5 reads (2.3). A file directly in `group_vars`
/// or `host_vars` is YAML with each name (2.3). A file in a folder below them needs the extension `.yml`,
/// `.yaml` or `.json`, or none.
pub(crate) fn is_yaml_file(path: &RelPath, class: FileClass, layout: &Layout) -> bool {
    let name = path.file_name();
    match class {
        FileClass::Inventory => matches!(extension(name), ".yml" | ".yaml"),
        FileClass::GroupVars | FileClass::HostVars => {
            is_direct_vars_file(path, layout) || matches!(extension(name), "" | ".yml" | ".yaml" | ".json")
        }
        FileClass::Playbook => matches!(extension(name), ".yml" | ".yaml"),
        FileClass::Role => matches!(extension(name), ".yml" | ".yaml" | ".json"),
        FileClass::Vault | FileClass::AnsibleCfg | FileClass::Template | FileClass::Other => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> Layout {
        Layout {
            inventories_dir: RelPath::parse("inventories", 12).unwrap(),
            playbooks_dir: RelPath::parse("playbooks", 12).unwrap(),
            excluded_dirs: vec![RelPath::parse("secrets", 12).unwrap()],
        }
    }

    fn class(path: &str, bytes: &[u8]) -> FileClass {
        classify(&RelPath::parse(path, 12).unwrap(), bytes, &layout())
    }

    #[test]
    fn p2_3_the_rows_of_the_table_give_each_class() {
        assert_eq!(class("ansible.cfg", b"[defaults]\n"), FileClass::AnsibleCfg);
        assert_eq!(class("inventories/production/hosts.yml", b"all:\n"), FileClass::Inventory);
        assert_eq!(class("inventories/production/hosts", b""), FileClass::Inventory);
        assert_eq!(class("inventories/production/group_vars/web.yml", b""), FileClass::GroupVars);
        assert_eq!(class("inventories/production/group_vars/web/main.yml", b""), FileClass::GroupVars);
        assert_eq!(class("inventories/production/host_vars/web-01.yml", b""), FileClass::HostVars);
        assert_eq!(class("playbooks/site.yml", b"[]\n"), FileClass::Playbook);
        assert_eq!(class("playbooks/sub/dir/site.yaml", b"[]\n"), FileClass::Playbook);
        assert_eq!(class("templates/app.conf.j2", b""), FileClass::Template);
        assert_eq!(class("roles/app/templates/app.conf.j2", b""), FileClass::Template);
        assert_eq!(class("roles/app/tasks/main.yml", b""), FileClass::Role);
        assert_eq!(class("roles/app/files/logo.bin", b""), FileClass::Role);
        assert_eq!(class("README.md", b""), FileClass::Other);
        assert_eq!(class("playbooks/notes.txt", b""), FileClass::Other);
    }

    #[test]
    fn p2_3_the_vault_row_comes_first_and_the_content_decides() {
        assert_eq!(
            class("inventories/production/group_vars/web.yml", b"$ANSIBLE_VAULT;1.1;AES256\n61\n"),
            FileClass::Vault
        );
        assert_eq!(class("ansible.cfg", b"$ANSIBLE_VAULT;1.1;AES256\n"), FileClass::Vault);
        assert_eq!(class("notes.txt", b"$ANSIBLE_VAULT;"), FileClass::Vault);
        // ansible-core tests the prefix with no `;`.
        assert_eq!(class("notes.txt", b"$ANSIBLE_VAULTX;1.1;AES256\n"), FileClass::Vault);
        // The first line decides: the text must start the file.
        assert_eq!(class("notes.txt", b"\n$ANSIBLE_VAULT;1.1\n"), FileClass::Other);
        assert_eq!(class("notes.txt", b"$ANSIBLE_VAULT"), FileClass::Vault);
        assert_eq!(class("notes.txt", b"$ANSIBLE_VAUL"), FileClass::Other);
    }

    #[test]
    fn p2_3_a_path_that_misses_the_shape_of_its_row_falls_to_the_next_row() {
        // A file in the folder of the inventories, not in an inventory folder.
        assert_eq!(class("inventories/hosts.yml", b""), FileClass::Other);
        // A hosts file name deeper than the inventory folder is not a hosts file.
        assert_eq!(class("inventories/production/sub/hosts.yml", b""), FileClass::Other);
        // A file directly in group_vars is not a vars file of a group: the path needs a file below.
        assert_eq!(class("inventories/production/group_vars", b""), FileClass::Other);
        // An inventory folder that breaks 2.1 is not an inventory.
        assert_eq!(class("inventories/_bad/hosts.yml", b""), FileClass::Other);
        // `templates` and `roles` need a file below the folder.
        assert_eq!(class("templates", b""), FileClass::Other);
        assert_eq!(class("roles/app", b""), FileClass::Other);
        assert_eq!(class("roles/app/templates", b""), FileClass::Role);
        // The playbook row comes before the role row.
        assert_eq!(class("playbooks/roles/x/tasks.yml", b""), FileClass::Playbook);
    }

    #[test]
    fn p2_2_the_extension_follows_python() {
        assert_eq!(extension("hosts"), "");
        assert_eq!(extension("web-01.example.test"), ".test");
        assert_eq!(extension("a.yml"), ".yml");
        assert_eq!(extension("a.b.yaml"), ".yaml");
    }

    #[test]
    fn p2_2_an_excluded_folder_hides_its_files() {
        let l = layout();
        assert!(is_excluded(&RelPath::parse("secrets/a.yml", 12).unwrap(), &l));
        assert!(!is_excluded(&RelPath::parse("secrets2/a.yml", 12).unwrap(), &l));
    }
}
