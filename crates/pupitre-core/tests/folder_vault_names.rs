// SPDX-License-Identifier: MIT OR Apache-2.0
//! The vault test (2.3, 2.6), the names of a host and a group (2.1) and the names of the files of `group_vars`
//! and `host_vars` (2.2, 2.7). Each test builds a folder that ansible-core reads in a way that the model must follow.

mod folder_support;

use folder_support::{model, texts};
use pupitre_core::folder::model::{FileClass, FolderModel};

const HOSTS: &str = "all:\n  hosts:\n    web-01: {}\n  children:\n    web:\n      hosts:\n        web-01: {}\n";
const INV: &str = "inventories/production";

fn refused_paths(model: &FolderModel) -> Vec<&str> {
    model.refused.iter().map(|r| r.path.as_str()).collect()
}

fn rules(model: &FolderModel, path: &str) -> Vec<String> {
    model
        .refused
        .iter()
        .find(|r| r.path == path)
        .map(|r| r.problems.iter().map(|p| p.rule.clone()).collect())
        .unwrap_or_default()
}

fn inv(model: &FolderModel) -> &pupitre_core::folder::model::InventoryModel {
    &model.inventories[0]
}

/// 2.3, 2.6: ansible-core tests the prefix `$ANSIBLE_VAULT` with no `;`, so the class follows it.
#[test]
fn p2_6_the_vault_prefix_has_no_semicolon() {
    let map = texts(&[
        ("notes.txt", "$ANSIBLE_VAULT"),
        ("ansible.cfg", "$ANSIBLE_VAULTX;1.1;AES256\n"),
        ("roles/web/tasks/main.yml", "$ANSIBLE_VAULT ;1.1;AES256\n6162\n"),
        ("playbooks/other.txt", "\n$ANSIBLE_VAULT;1.1\n"),
    ]);
    let class = |p: &str| map.iter().find(|e| e.path.as_str() == p).unwrap().class;
    assert_eq!(class("notes.txt"), FileClass::Vault);
    assert_eq!(class("ansible.cfg"), FileClass::Vault);
    assert_eq!(class("roles/web/tasks/main.yml"), FileClass::Vault);
    // The first line decides: the text must start the file.
    assert_eq!(class("playbooks/other.txt"), FileClass::Other);
}

/// 2.7: two names for one group or one host are refused, each of the two.
#[test]
fn p2_7_two_names_for_one_group_or_host_are_refused() {
    let m = model(&texts(&[
        (&format!("{INV}/hosts.yml"), HOSTS),
        (&format!("{INV}/group_vars/web"), "a: 1\n"),
        (&format!("{INV}/group_vars/web.yml"), "a: 2\n"),
        (&format!("{INV}/group_vars/db.yml"), "a: 3\n"),
        (&format!("{INV}/host_vars/web-01.yml"), "b: 1\n"),
        (&format!("{INV}/host_vars/web-01.yaml"), "b: 2\n"),
        (&format!("{INV}/host_vars/web-02.example.test"), "b: 1\n"),
        (&format!("{INV}/host_vars/web-02.example.test.yml"), "b: 2\n"),
    ]));
    let mut got = refused_paths(&m);
    got.sort_unstable();
    assert_eq!(
        got,
        [
            "inventories/production/group_vars/web",
            "inventories/production/group_vars/web.yml",
            "inventories/production/host_vars/web-01.yaml",
            "inventories/production/host_vars/web-01.yml",
            "inventories/production/host_vars/web-02.example.test",
            "inventories/production/host_vars/web-02.example.test.yml",
        ]
    );
    for path in got {
        assert_eq!(rules(&m, path), ["F5"], "{path}");
    }
    // A refused file gives no variable to the model. The other file of the model stays.
    let paths: Vec<&str> = inv(&m).group_vars.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["inventories/production/group_vars/db.yml"]);
    assert!(inv(&m).host_vars.is_empty());
}

/// 2.7: a name with one file, or one folder of many files, or a file and a folder of two groups, is no problem.
#[test]
fn p2_7_one_name_with_many_files_is_no_problem() {
    let m = model(&texts(&[
        (&format!("{INV}/hosts.yml"), HOSTS),
        (&format!("{INV}/group_vars/web/a.yml"), "a: 1\n"),
        (&format!("{INV}/group_vars/web/b.yml"), "b: 1\n"),
        (&format!("{INV}/group_vars/web/c/d.yaml"), "d: 1\n"),
        (&format!("{INV}/group_vars/db.yml"), "a: 3\n"),
        (&format!("{INV}/host_vars/web-01"), "b: 1\n"),
        (&format!("{INV}/host_vars/web-02.example.test"), "b: 1\n"),
    ]));
    assert!(m.refused.is_empty(), "{:?}", m.refused);
    assert_eq!(inv(&m).group_vars.len(), 4);
    assert_eq!(inv(&m).host_vars.len(), 2);
    // A group of the same name in two inventories is no conflict.
    let m = model(&texts(&[
        ("inventories/a/hosts.yml", HOSTS),
        ("inventories/b/hosts.yml", HOSTS),
        ("inventories/a/group_vars/web.yml", "a: 1\n"),
        ("inventories/b/group_vars/web", "a: 1\n"),
    ]));
    assert!(m.refused.is_empty(), "{:?}", m.refused);
    // A group file and a host file of the same name are two different owners.
    let m = model(&texts(&[
        (&format!("{INV}/hosts.yml"), HOSTS),
        (&format!("{INV}/group_vars/web.yml"), "a: 1\n"),
        (&format!("{INV}/host_vars/web"), "a: 1\n"),
    ]));
    assert!(m.refused.is_empty(), "{:?}", m.refused);
}

/// 2.7: a folder of `group_vars` or `host_vars` whose name ends in `.yml`, `.yaml` or `.json` is refused, with
/// each file in it. ansible-core reads the folder for the name without the extension.
#[test]
fn p2_7_a_vars_folder_with_a_yaml_extension_is_refused() {
    let m = model(&texts(&[
        (&format!("{INV}/hosts.yml"), HOSTS),
        (&format!("{INV}/group_vars/web.yml/x.yml"), "ansible_host: 192.0.2.99\n"),
        (&format!("{INV}/group_vars/db.json/a/b.yaml"), "a: 1\n"),
        (&format!("{INV}/host_vars/web-01.yaml/x"), "a: 1\n"),
        (&format!("{INV}/host_vars/web.test/x.yml"), "a: 1\n"),
    ]));
    let mut got = refused_paths(&m);
    got.sort_unstable();
    assert_eq!(
        got,
        [
            "inventories/production/group_vars/db.json/a/b.yaml",
            "inventories/production/group_vars/web.yml/x.yml",
            "inventories/production/host_vars/web-01.yaml/x",
        ]
    );
    for path in got {
        assert_eq!(rules(&m, path), ["F5"], "{path}");
    }
    // The folder `web.test` is the full name of a host: no problem.
    assert_eq!(inv(&m).host_vars.len(), 1);
}

/// 2.3, 2.6: ansible-core reads a file as a vault file only when the whole file is ASCII and starts with
/// `$ANSIBLE_VAULT`. A file that starts with it and holds a byte above 0x7F is plain text for ansible-core, so
/// Pupitre refuses it (F5), at each path.
#[test]
fn p2_6_a_vault_file_holds_only_ascii_bytes_and_another_file_with_the_prefix_is_refused() {
    let ascii = "$ANSIBLE_VAULT;1.1;AES256\n6162\n";
    let non_ascii = [
        "$ANSIBLE_VAULT_NOTE\nansible_ssh_args: x\n# caf\u{e9}\n",
        "$ANSIBLE_VAULT;1.1;AES256\nansible_connection: paramiko\n# caf\u{e9}\n",
        "$ANSIBLE_VAULT\u{e9}",
    ];
    let paths = [
        format!("{INV}/group_vars/web.yml"),
        format!("{INV}/host_vars/web-01.yml"),
        "roles/web/vars/main.yml".to_string(),
        "roles/web/defaults/main.yml".to_string(),
        "playbooks/extra_vars.yml".to_string(),
        "notes.txt".to_string(),
    ];
    for path in &paths {
        let m = model(&texts(&[(&format!("{INV}/hosts.yml"), HOSTS), (path, ascii)]));
        assert!(m.refused.is_empty(), "{path}: {:?}", m.refused);
        let map = texts(&[(path, ascii)]);
        assert_eq!(map.iter().next().unwrap().class, FileClass::Vault, "{path}");
        for text in non_ascii {
            let map = texts(&[(&format!("{INV}/hosts.yml"), HOSTS), (path, text)]);
            let class = map.iter().find(|e| e.path.as_str() == path).unwrap().class;
            assert_ne!(class, FileClass::Vault, "{path} {text:?}");
            let m = model(&map);
            assert_eq!(rules(&m, path), ["F5"], "{path} {text:?}");
        }
    }
}

/// 2.2: ansible-core enters a folder below `group_vars/<g>/` or `host_vars/<h>/` only when its name has no
/// extension. A file in a folder with an extension has no owner.
#[test]
fn p2_2_a_folder_with_an_extension_below_the_owner_folder_gives_its_files_no_owner() {
    let m = model(&texts(&[
        (&format!("{INV}/hosts.yml"), HOSTS),
        (&format!("{INV}/group_vars/web/plain.yml"), "a: 1\n"),
        (&format!("{INV}/group_vars/web/sub.d/x.yml"), "a: 2\n"),
        (&format!("{INV}/group_vars/web/c/sub.test/d/x"), "a: 3\n"),
        (&format!("{INV}/host_vars/web-01/sub.d/x.yml"), "b: 1\n"),
        (&format!("{INV}/host_vars/web-01/ok/y.yml"), "b: 2\n"),
    ]));
    assert!(m.refused.is_empty(), "{:?}", m.refused);
    let group: Vec<&str> = inv(&m).group_vars.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(group, ["inventories/production/group_vars/web/plain.yml"]);
    let host: Vec<&str> = inv(&m).host_vars.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(host, ["inventories/production/host_vars/web-01/ok/y.yml"]);
}

/// 2.1: a host name or a group name that ends in `.yml`, `.yaml` or `.json` is refused in both formats of a hosts
/// file. ansible-core then reads another vars file for it.
#[test]
fn p2_1_a_host_or_group_name_that_ends_in_a_vars_extension_is_refused() {
    for (file, text) in [
        ("hosts.yml", "all:\n  hosts:\n    web.yml: {}\n"),
        ("hosts.yml", "all:\n  hosts:\n    db.yaml: {}\n"),
        ("hosts.yml", "all:\n  hosts:\n    db.json: {}\n"),
        ("hosts.yml", "all:\n  children:\n    app.yml:\n      hosts:\n        web-01: {}\n"),
        ("hosts", "web.yml\n"),
        ("hosts", "db.yaml ansible_host=192.0.2.9\n"),
        ("hosts", "[app.json]\nweb-01\n"),
        ("hosts", "[app]\nweb-01\n[all:children]\napp\n[x:children]\napp.yml\n"),
    ] {
        let path = format!("{INV}/{file}");
        let m = model(&texts(&[(&path, text)]));
        assert_eq!(rules(&m, &path), ["F5"], "{file} {text:?}");
    }
    // The control: a name with another extension, or with a dot inside, is valid.
    for (file, text) in [
        ("hosts.yml", "all:\n  hosts:\n    web.test: {}\n    db.yml.example: {}\n"),
        ("hosts", "web.example.test\n[app_v2]\nweb-01\n"),
    ] {
        let path = format!("{INV}/{file}");
        let m = model(&texts(&[(&path, text)]));
        assert!(m.refused.is_empty(), "{file} {text:?}: {:?}", m.refused);
    }
}
