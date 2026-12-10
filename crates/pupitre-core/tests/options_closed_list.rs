// SPDX-License-Identifier: MIT OR Apache-2.0
//! The closed list of the folder `ansible.cfg` options (4.12): the effective file holds the forced
//! rows and the rows of the permitted options. It holds no other row.

use pupitre_core::folder::model::CfgRow;
use pupitre_core::folder::model::{FileClass, FileEntry, FileMap, FolderLimits, Layout, RelPath};
use pupitre_core::folder::{self};
use pupitre_core::options::{ForcedInputs, Refusal, RefusalReason, RunPaths, a17_refusals, effective_bytes};

const INPUTS: ForcedInputs = ForcedInputs { forks: 10 };

fn cfg(text: &str) -> FileEntry {
    FileEntry::new(RelPath::parse("ansible.cfg", 12).unwrap(), text.as_bytes().to_vec(), FileClass::AnsibleCfg)
}

fn effective(text: &str) -> String {
    let paths = RunPaths {
        run: "/work/runs/r1",
        private: "/secrets/r1",
        inventory: "/work/runs/r1/copy/inventories/production/hosts.yml",
        roles: "/work/runs/r1/copy/roles",
        collections_paths: &[],
        sealed: true,
    };
    let bytes = effective_bytes(Some(&cfg(text)), &INPUTS, &paths).expect("the effective file");
    String::from_utf8(bytes).expect("UTF-8")
}

/// The rows of a text, as the reader of the folder gives them.
fn cfg_rows(text: &str) -> Vec<CfgRow> {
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
    map.insert(cfg(text));
    let model = folder::read(&map, &limits).expect("the folder");
    assert!(model.refused.is_empty(), "the output is a refused file: {:?}", model.refused);
    model.ansible_cfg
}

/// The rows `(section, key, value)` of a text, in the order of the file.
fn rows(text: &str) -> Vec<(String, String, String)> {
    cfg_rows(text).into_iter().map(|r| (r.section, r.key, r.value)).collect()
}

fn value(effective: &str, section: &str, key: &str) -> Option<String> {
    let found: Vec<_> = rows(effective).into_iter().filter(|(s, k, _)| s == section && k == key).collect();
    assert!(found.len() <= 1, "two rows for [{section}] {key}");
    found.into_iter().next().map(|(_, _, v)| v)
}

/// The five options that ran code or read a file of the folder when a row of the folder file set them,
/// with the value that the probe used.
const PROBES: [(&str, &str, &str); 5] = [
    ("defaults", "playbook_vars_root", "bottom"),
    ("defaults", "cowpath", "/usr/bin/perl"),
    ("defaults", "ansible_managed", "{{{{ lookup('pipe', 'id') }}}}"),
    ("defaults", "vault_identity_list", "x@notes.txt"),
    ("defaults", "stdout_callback", "tree"),
];

#[test]
fn p4_12_an_option_that_is_neither_forced_nor_permitted_is_not_in_the_effective_file() {
    for (section, key, probe) in PROBES {
        let out = effective(&format!("[{section}]\nforks = 3\n{key} = {probe}\n"));
        assert_eq!(value(&out, section, key), None, "[{section}] {key} reached the effective file:\n{out}");
        assert_eq!(value(&out, "defaults", "forks").as_deref(), Some("3"), "the permitted row stays");
    }
}

#[test]
fn p4_12_a_section_and_a_key_that_no_table_names_are_not_in_the_effective_file() {
    let out = effective("[defaults]\nx_unknown = 1\n[callback_tree]\ndirectory = /tmp/out\n[unknown_plugin]\nx = 1\n");
    assert_eq!(value(&out, "defaults", "x_unknown"), None);
    assert_eq!(value(&out, "callback_tree", "directory"), None);
    assert_eq!(value(&out, "unknown_plugin", "x"), None);
    assert!(!out.contains("callback_tree") && !out.contains("unknown_plugin"), "{out}");
}

#[test]
fn p4_12_the_option_facts_modules_is_forced_to_smart() {
    let out = effective("[defaults]\nfacts_modules = ansible.builtin.command\n");
    assert_eq!(value(&out, "defaults", "facts_modules").as_deref(), Some("smart"), "{out}");
    let out = effective("[defaults]\nforks = 2\n");
    assert_eq!(value(&out, "defaults", "facts_modules").as_deref(), Some("smart"), "{out}");
}

#[test]
fn p4_12_a_hosts_file_that_ansible_core_cannot_read_fails_the_run() {
    let out = effective("[inventory]\nunparsed_is_failed = False\n");
    assert_eq!(value(&out, "inventory", "unparsed_is_failed").as_deref(), Some("True"), "{out}");
    let out = effective("[defaults]\nforks = 2\n");
    assert_eq!(value(&out, "inventory", "unparsed_is_failed").as_deref(), Some("True"), "{out}");
}

#[test]
fn p4_12_the_permitted_options_keep_their_rows_and_their_values() {
    let text = "[defaults]\nforks = 4\nremote_user = deploy\nremote_port = 2200\ntimeout = 30\n\
                pipelining = True\ngathering = explicit\nany_errors_fatal = True\n\
                interpreter_python = /usr/bin/python3\nnocolor = True\nnocows = True\n\
                deprecation_warnings = False\nsystem_warnings = False\n\
                [ssh_connection]\ntimeout = 20\npipelining = True\n\
                [connection]\npipelining = True\n\
                [privilege_escalation]\nbecome = True\nbecome_method = sudo\nbecome_user = root\nbecome_flags = -H\n\
                [diff]\nalways = True\ncontext = 5\n\
                [colors]\nchanged = red\nok = green\n";
    let out = effective(text);
    for (section, key, want) in rows(text) {
        assert_eq!(value(&out, &section, &key), Some(want), "[{section}] {key}:\n{out}");
    }
}

#[test]
fn p9_3_a17_each_option_of_the_review_is_refused_at_its_line() {
    for (section, key, probe) in PROBES {
        let text = format!("[{section}]\nforks = 3\n{key} = {probe}\n");
        let refused = a17_refusals(&cfg_rows(&text), 10);
        let want = Refusal {
            line: 3,
            section: section.to_string(),
            key: key.to_string(),
            reason: RefusalReason::NotPermitted,
        };
        assert_eq!(refused, vec![want], "[{section}] {key}");
    }
}

#[test]
fn p9_3_a17_a_row_of_a_forced_option_is_accepted_and_replaced() {
    // `facts_modules` and `unparsed_is_failed` are forced (4.12): no refusal, and the effective file has the forced value.
    let text = "[defaults]\nfacts_modules = ansible.builtin.command\nhost_key_checking = False\n[inventory]\nunparsed_is_failed = False\n";
    assert_eq!(a17_refusals(&cfg_rows(text), 10), Vec::new());
    let out = effective(text);
    assert_eq!(value(&out, "defaults", "facts_modules").as_deref(), Some("smart"));
    assert_eq!(value(&out, "defaults", "host_key_checking").as_deref(), Some("True"));
    assert_eq!(value(&out, "inventory", "unparsed_is_failed").as_deref(), Some("True"));
}

#[test]
fn p9_3_a17_a_row_that_a17_refuses_is_not_in_the_effective_file() {
    // The effective file does not depend on the analysis: each refused row is absent from it (4.12).
    let text = "[defaults]\ncowpath = /x\nforks = 4\nremote_user = deploy\n[unknown]\nk = v\n[colors]\nok = green\n";
    let refused = a17_refusals(&cfg_rows(text), 10);
    assert_eq!(refused.len(), 2);
    let out = effective(text);
    for row in &refused {
        assert_eq!(value(&out, &row.section, &row.key), None, "[{}] {}", row.section, row.key);
    }
    assert_eq!(value(&out, "colors", "ok").as_deref(), Some("green"));
}
