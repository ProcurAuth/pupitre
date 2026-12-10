// SPDX-License-Identifier: MIT OR Apache-2.0
//! Rule `F6` and the plugin folders of ansible-core (9.11, 2.2). ansible-core adds the plugin folders of a
//! playbook folder and of a role folder to its search paths, so `F6` refuses each such folder name.
//! The test `tests/ci/plugin-dirs-parity.sh` binds the table to the loaders of each supported version.

mod analysis_support;

use analysis_support::lines;
use pupitre_core::analysis::{EXTRA_CODE_DIRS, PLUGIN_LOADER_DIRS, is_code_folder_name};

/// The subfolder of each plugin loader of ansible-core 2.19, 2.20 and 2.21: the union of the three versions.
const LOADER_UNION: [&str; 19] = [
    "action_plugins",
    "become_plugins",
    "cache_plugins",
    "callback_plugins",
    "cliconf_plugins",
    "connection_plugins",
    "doc_fragments",
    "filter_plugins",
    "httpapi_plugins",
    "inventory_plugins",
    "library",
    "lookup_plugins",
    "module_utils",
    "netconf_plugins",
    "shell_plugins",
    "strategy_plugins",
    "terminal_plugins",
    "test_plugins",
    "vars_plugins",
];

#[test]
fn p9_11_the_table_holds_the_union_of_the_loader_folders() {
    assert_eq!(PLUGIN_LOADER_DIRS, LOADER_UNION);
    assert_eq!(EXTRA_CODE_DIRS, ["collections"]);
    for name in LOADER_UNION.iter().chain(EXTRA_CODE_DIRS.iter()) {
        assert!(is_code_folder_name(name), "{name}");
    }
}

#[test]
fn p9_11_each_loader_folder_next_to_a_playbook_refuses_its_files() {
    for name in LOADER_UNION.iter().chain(EXTRA_CODE_DIRS.iter()) {
        let path = format!("playbooks/{name}/x.py");
        assert_eq!(lines(&[(path.as_str(), "x = 1\n")]), [format!("{path}:1:F6")], "{path}");
        let deep = format!("playbooks/sub/{name}/y/x.py");
        assert_eq!(lines(&[(deep.as_str(), "x = 1\n")]), [format!("{deep}:1:F6")], "{deep}");
    }
}

#[test]
fn p9_11_each_loader_folder_in_a_role_refuses_its_files() {
    for name in LOADER_UNION.iter().chain(EXTRA_CODE_DIRS.iter()) {
        let path = format!("roles/web/{name}/x.py");
        assert_eq!(lines(&[(path.as_str(), "x = 1\n")]), [format!("{path}:1:F6")], "{path}");
    }
}

#[test]
fn p9_11_a_doc_fragments_folder_with_the_staging_name_is_refused() {
    // The forced vars plugin extends `vars_plugin_staging`: this file would run on each Check and Apply.
    for path in ["playbooks/doc_fragments/vars_plugin_staging.py", "roles/web/doc_fragments/vars_plugin_staging.py"] {
        assert_eq!(
            lines(&[(path, "class ModuleDocFragment:\n    DOCUMENTATION = ''\n")]),
            [format!("{path}:1:F6")],
            "{path}"
        );
    }
}

#[test]
fn p9_11_a_doc_fragments_file_and_a_similar_folder_name_are_not_refused() {
    for path in [
        "roles/web/doc_fragments",
        "roles/web/files/doc_fragments.txt",
        "roles/web/doc_fragment/x.txt",
        "roles/web/docs/x.txt",
        "playbooks/fragments/x.txt",
    ] {
        assert!(lines(&[(path, "x\n")]).is_empty(), "{path}");
    }
}
