// SPDX-License-Identifier: MIT OR Apache-2.0
//! The forced options of 4.12: the table, the value of each option and its reason.
//!
//! The rows are in the order of the table of 4.12. An option of the table that gives more than one
//! name has one row for each name. The value "Empty" of the table has two forms: the empty text
//! (`EMPTY`) and no row at all (`Val::Unset`). The type of the option decides: ansible-core reads
//! an empty `path` value as the folder of the file, so a `path` option gets no row. A row that
//! ansible-core reads and that Pupitre does not model has no row too: `yaml_valid_extensions`,
//! `force_valid_group_names`, `precedence` and the key `host_key_checking` of `[ssh_connection]`. An
//! option that ansible-core reads from two ini keys has a row of this table for each key (4.12).
//! `forks` is not in this list: its rule is in `rows.rs` and `bytes.rs`, because the folder file can
//! set it up to `runner.forks`. The options that the folder file may set are in `permitted.rs`. An
//! option that is in neither table has no row in the effective file (4.12).

use super::bytes::RunPaths;

/// The value of a forced option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Val {
    /// The same text in each run.
    Fixed(&'static str),
    /// A path below the run folder: `<run>/<suffix>`.
    Run(&'static str),
    /// A path below the private folder: `<private>/<suffix>`.
    Private(&'static str),
    /// The inventory file of the copy.
    Inventory,
    /// The one inventory plugin that reads the hosts file of the copy: `ini` for `hosts` and
    /// `hosts.ini`, `yaml` for `hosts.yml` and `hosts.yaml` (4.12). The name of the file decides,
    /// because the plugin `yaml` of ansible-core also reads a file with no extension.
    InventoryPlugin,
    /// The roles folder of the copy.
    Roles,
    /// `runner.collections_paths` joined with `:`, else `<run>/empty`.
    Collections,
    /// `<private>/vault-pass`, or no value when the run has no sealed inputs.
    VaultPass,
    /// No value. The effective file does not have the key, and the row of the folder file is gone.
    /// An empty value of a `path` option does not mean "no value" to ansible-core: it resolves
    /// to the folder of the file, so `vault_password_file` would name the folder of the copy as
    /// a program. The other options of this kind get their default from ansible-core.
    Unset,
}

/// One forced option.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Forced {
    pub(crate) section: &'static str,
    pub(crate) key: &'static str,
    pub(crate) val: Val,
    pub(crate) why: &'static str,
}

const fn f(section: &'static str, key: &'static str, val: Val, why: &'static str) -> Forced {
    Forced { section, key, val, why }
}

/// The empty text, for an option that is not of the type `path`.
const EMPTY: Val = Val::Fixed("");
const NO_PLUGIN_CODE: &str = "No plugin code from a default folder or from the run.";
const NO_PASSWORD_FILE: &str = "No password file.";
const SAME_READER: &str =
    "ansible-core reads the vars files, the group names and the order of the values as Pupitre reads them.";
const NO_SSH_ARGUMENT: &str = "No other argument for ssh.";
const ONE_CLIENT: &str = "One client for each program.";

/// The value of `remote_tmp` (4.12): the default of ansible-core with `$HOME` in place of `~`.
/// ansible-core changes a `~` at the start of this option to `~<user>`. For the connection `local`,
/// the user is the user of the runner node, so the shell gives the home folder of its passwd entry,
/// where the sandbox gives no right. The shell expands `$HOME` from the environment. On the runner
/// node it is `<run>/home` (4.19). On a host it is the home folder of the SSH user, as with the
/// default. ansible-core reads this option for each connection, so a path below `<run>` does not
/// work: a host has no such folder.
const REMOTE_TMP: &str = "$HOME/.ansible/tmp";

/// The table of 4.12, in its order.
pub(crate) const FORCED: &[Forced] = &[
    f("defaults", "inventory", Val::Inventory, "One inventory source."),
    f("defaults", "host_key_checking", Val::Fixed("True"), "The broker pins the host keys."),
    f("defaults", "hash_behaviour", Val::Fixed("replace"), "The page shows one winner for each value."),
    f("defaults", "retry_files_enabled", Val::Fixed("False"), "No file outside the folders of the run."),
    f("defaults", "callbacks_enabled", Val::Fixed("pupitre_events"), "The events of the callback plugin."),
    f("defaults", "callback_plugins", Val::Run("callback_plugins"), "Only the plugin of Pupitre loads."),
    f("defaults", "collections_scan_sys_path", Val::Fixed("False"), "No collection from a system folder."),
    f("defaults", "collections_path", Val::Collections, "Only the collections that the operator names."),
    f("defaults", "roles_path", Val::Roles, "Only the roles of the copy."),
    f("defaults", "private_key_file", Val::Unset, "The server holds no private key."),
    f("defaults", "vault_password_file", Val::VaultPass, "The vault password of the run."),
    f("defaults", "local_tmp", Val::Run("tmp"), "The sandbox gives a right on this folder."),
    f(
        "defaults",
        "remote_tmp",
        Val::Fixed(REMOTE_TMP),
        "The shell expands HOME, so a controller play uses <run>/home.",
    ),
    f("defaults", "log_path", Val::Unset, "No log file."),
    f("defaults", "fact_caching", Val::Fixed("memory"), "No cache file."),
    f(
        "defaults",
        "facts_modules",
        Val::Fixed("smart"),
        "The facts come from the module setup, so the list of modules applies.",
    ),
    f("defaults", "vars_plugins_enabled", Val::Fixed("host_group_vars"), "No other vars plugin."),
    f("defaults", "yaml_valid_extensions", Val::Unset, SAME_READER),
    f("defaults", "force_valid_group_names", Val::Unset, SAME_READER),
    f("defaults", "precedence", Val::Unset, SAME_READER),
    f("defaults", "transport", Val::Fixed("ssh"), "Each connection goes to the broker."),
    f("defaults", "connection_password_file", Val::Unset, NO_PASSWORD_FILE),
    f("defaults", "become_password_file", Val::Unset, NO_PASSWORD_FILE),
    f("defaults", "action_plugins", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "become_plugins", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "cache_plugins", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "cliconf_plugins", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "connection_plugins", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "doc_fragment_plugins", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "filter_plugins", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "httpapi_plugins", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "inventory_plugins", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "library", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "lookup_plugins", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "module_utils", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "netconf_plugins", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "strategy_plugins", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "terminal_plugins", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "test_plugins", Val::Run("empty"), NO_PLUGIN_CODE),
    f("defaults", "vars_plugins", Val::Run("empty"), NO_PLUGIN_CODE),
    f("ssh_connection", "ssh_args", Val::Fixed(SSH_ARGS_TEMPLATE), "The broker path and no agent."),
    f("ssh_connection", "ssh_common_args", EMPTY, NO_SSH_ARGUMENT),
    f("ssh_connection", "ssh_extra_args", EMPTY, NO_SSH_ARGUMENT),
    f("ssh_connection", "scp_extra_args", EMPTY, NO_SSH_ARGUMENT),
    f("ssh_connection", "sftp_extra_args", EMPTY, NO_SSH_ARGUMENT),
    f("ssh_connection", "control_path", EMPTY, "The socket name is in ssh_args."),
    f("ssh_connection", "control_path_dir", Val::Private("ssh"), "The folder of the sockets."),
    f("ssh_connection", "ssh_executable", Val::Fixed("ssh"), ONE_CLIENT),
    f("ssh_connection", "scp_executable", Val::Fixed("scp"), ONE_CLIENT),
    f("ssh_connection", "sftp_executable", Val::Fixed("sftp"), ONE_CLIENT),
    f("ssh_connection", "pkcs11_provider", EMPTY, "No smart card key."),
    f("ssh_connection", "host_key_checking", Val::Unset, "The row of defaults applies."),
    f("inventory", "enable_plugins", Val::InventoryPlugin, "One reader for each hosts file, the reader of Pupitre."),
    f(
        "inventory",
        "unparsed_is_failed",
        Val::Fixed("True"),
        "A hosts file that ansible-core cannot read fails the run.",
    ),
];

/// The value of `ssh_args` (4.12), on one line. The text `<private>` stands for the private
/// folder: [`value`] replaces it. It is in `ControlPath` only.
const SSH_ARGS_TEMPLATE: &str = "-F /dev/null -o ControlMaster=no -o BatchMode=yes -o IdentityAgent=none \
-o IdentitiesOnly=yes -o IdentityFile=/dev/null -o UserKnownHostsFile=/dev/null -o GlobalKnownHostsFile=/dev/null \
-o StrictHostKeyChecking=yes -o PasswordAuthentication=no -o ForwardAgent=no -o ForwardX11=no \
-o ClearAllForwardings=yes -o ProxyCommand=false -o ControlPath=<private>/ssh/%C";

/// The forced option of a section and a key, or `None`.
pub(crate) fn find(section: &str, key: &str) -> Option<&'static Forced> {
    FORCED.iter().find(|row| row.section == section && row.key == key)
}

/// True when 4.12 forces the option. A host variable cannot override a forced option of the SSH path
/// or of the sandbox: 9.5 refuses the variables that would. `ansible_remote_tmp` is not in 9.5: a
/// value out of `<run>/home` makes a task of a controller play fail in the sandbox (4.20).
pub fn is_forced(section: &str, key: &str) -> bool {
    find(section, key).is_some()
}

/// The forced options: the pairs of a section and a key, in the order of 4.12. `forks` is not in
/// the list (4.12).
pub fn forced_pairs() -> impl Iterator<Item = (&'static str, &'static str)> {
    FORCED.iter().map(|row| (row.section, row.key))
}

/// The inventory plugin for a hosts file (4.12): `yaml` for a file named `hosts.yml` or `hosts.yaml`,
/// else `ini`. The folder holds no other hosts file name (2.2), so the else case is `hosts` and
/// `hosts.ini`. A name that 2.2 does not know gets the INI reader, the plugin that no extension rule
/// can widen.
fn inventory_plugin(inventory: &str) -> &'static str {
    match inventory.rsplit('/').next() {
        Some("hosts.yml" | "hosts.yaml") => "yaml",
        _ => "ini",
    }
}

/// The value of a forced option for a run: the real paths. `None` means that the effective file
/// has no row for the key.
pub(crate) fn value(row: &Forced, paths: &RunPaths<'_>) -> Option<String> {
    Some(match row.val {
        Val::Fixed(text) => text.replace("<private>", paths.private),
        Val::Run(suffix) => format!("{}/{suffix}", paths.run),
        Val::Private(suffix) => format!("{}/{suffix}", paths.private),
        Val::Inventory => paths.inventory.to_string(),
        Val::InventoryPlugin => inventory_plugin(paths.inventory).to_string(),
        Val::Roles => paths.roles.to_string(),
        Val::Collections if paths.collections_paths.is_empty() => format!("{}/empty", paths.run),
        Val::Collections => paths.collections_paths.join(":"),
        Val::VaultPass if paths.sealed => format!("{}/vault-pass", paths.private),
        Val::VaultPass | Val::Unset => return None,
    })
}

/// The value of a forced option for the page: the places of the run stay as names in angle
/// brackets, because the answer of 5.13 is not about one run.
pub(crate) fn display(row: &Forced) -> String {
    match row.val {
        Val::Fixed(text) => text.to_string(),
        Val::Run(suffix) => format!("<run>/{suffix}"),
        Val::Private(suffix) => format!("<private>/{suffix}"),
        Val::Inventory => "<run>/copy/<inventory file>".to_string(),
        Val::InventoryPlugin => "ini or yaml, from the name of the hosts file".to_string(),
        Val::Roles => "<run>/copy/roles".to_string(),
        Val::Collections => "<runner.collections_paths>".to_string(),
        Val::VaultPass => "<private>/vault-pass".to_string(),
        Val::Unset => String::new(),
    }
}
