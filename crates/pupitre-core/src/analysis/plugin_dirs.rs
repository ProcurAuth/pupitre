// SPDX-License-Identifier: MIT OR Apache-2.0
//! The folder names that rule `F6` refuses because ansible-core loads code from them (9.11, 2.2).
//!
//! ansible-core calls `add_all_plugin_dirs` on the folder of a playbook and on the folder of each role. For each
//! plugin loader, it adds the subfolder of the loader to the search path of the loader. It does this whatever the
//! forced plugin paths of 4.12 say. A file in such a subfolder runs on the runner node.
//!
//! The test `tests/ci/plugin-dirs-parity.sh` reads this file. It compares [`PLUGIN_LOADER_DIRS`] with the
//! subfolders of `get_all_plugin_loaders()` in ansible-core 2.19, 2.20 and 2.21. A difference fails the test.
//! The checker reads each quoted name between the marker comments `BEGIN` and `END`.

/// The subfolder of each plugin loader of ansible-core 2.19, 2.20 and 2.21, sorted.
/// Each version has the same set. The loader of PowerShell module utilities uses `module_utils` too.
// BEGIN plugin-loader-dirs
pub const PLUGIN_LOADER_DIRS: [&str; 19] = [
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
// END plugin-loader-dirs

/// The folders that ansible-core reads and that are not a plugin loader subfolder. A folder `collections`
/// next to a playbook is a collections path (`_collection_finder.py`).
// BEGIN extra-code-dirs
pub const EXTRA_CODE_DIRS: [&str; 1] = ["collections"];
// END extra-code-dirs

/// True when a folder with this name holds code that ansible-core loads. The suffix `_plugins` stays refused
/// for a loader that a later version of ansible-core adds.
pub fn is_code_folder_name(name: &str) -> bool {
    PLUGIN_LOADER_DIRS.contains(&name) || EXTRA_CODE_DIRS.contains(&name) || name.ends_with("_plugins")
}
