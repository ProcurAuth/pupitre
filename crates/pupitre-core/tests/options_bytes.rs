// SPDX-License-Identifier: MIT OR Apache-2.0
//! The bytes of the effective `ansible.cfg` of a run (4.12).

use std::collections::BTreeMap;

use pupitre_core::etag::Etag;
use pupitre_core::folder::model::{FileClass, FileEntry, FileMap, FolderLimits, Layout, RelPath};
use pupitre_core::folder::{self};
use pupitre_core::options::{self, CfgError, ForcedInputs, RunPaths, effective_bytes, forced_pairs};

const INPUTS: ForcedInputs = ForcedInputs { forks: 10 };

fn cfg(text: &str) -> FileEntry {
    FileEntry::new(RelPath::parse("ansible.cfg", 12).unwrap(), text.as_bytes().to_vec(), FileClass::AnsibleCfg)
}

fn paths<'a>(collections: &'a [String], sealed: bool) -> RunPaths<'a> {
    RunPaths {
        run: "/work/runs/r1",
        private: "/secrets/r1",
        inventory: "/work/runs/r1/copy/inventories/production/hosts.yml",
        roles: "/work/runs/r1/copy/roles",
        collections_paths: collections,
        sealed,
    }
}

fn make(file: Option<&FileEntry>, collections: &[String], sealed: bool) -> Result<String, CfgError> {
    effective_bytes(file, &INPUTS, &paths(collections, sealed)).map(|b| String::from_utf8(b).expect("UTF-8"))
}

fn bytes(file: Option<&FileEntry>) -> String {
    make(file, &[], true).expect("the effective file")
}

/// The rows of a text, read by the reader of the folder: `(section, key) -> value`.
fn read_rows(text: &str) -> BTreeMap<(String, String), String> {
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
    model.ansible_cfg.into_iter().map(|r| ((r.section, r.key), r.value)).collect()
}

fn place(section: &str, key: &str) -> (String, String) {
    (section.to_string(), key.to_string())
}

const FIXTURE: &str = "\
# Settings of the folder
[defaults]
forks = 4
host_key_checking = False
gathering = smart ; the facts
log_path = /var/log/ansible.log

[ssh_connection]
pipelining = True
ssh_args = -o ControlMaster=auto

[unknown_plugin]
x = 1
";

/// The effective file of the fixture, with the paths of `paths(&[], true)`. Each forced row of the
/// table of 4.12 is here with its value. The rows of the folder file of a permitted option keep
/// their place: `forks`, `gathering` and `pipelining`. `host_key_checking` and `ssh_args` keep the
/// place of the row of the folder file and take the forced value. `log_path` is gone: the forced
/// option has no value. The section `unknown_plugin` is gone: no table names its option.
const GOLDEN: &str = r#"# The effective ansible.cfg of a Pupitre run. Pupitre wrote this file.

[defaults]
forks = 4
host_key_checking = True
gathering = smart
inventory = /work/runs/r1/copy/inventories/production/hosts.yml
hash_behaviour = replace
retry_files_enabled = False
callbacks_enabled = pupitre_events
callback_plugins = /work/runs/r1/callback_plugins
collections_scan_sys_path = False
collections_path = /work/runs/r1/empty
roles_path = /work/runs/r1/copy/roles
vault_password_file = /secrets/r1/vault-pass
local_tmp = /work/runs/r1/tmp
remote_tmp = $HOME/.ansible/tmp
fact_caching = memory
facts_modules = smart
vars_plugins_enabled = host_group_vars
transport = ssh
action_plugins = /work/runs/r1/empty
become_plugins = /work/runs/r1/empty
cache_plugins = /work/runs/r1/empty
cliconf_plugins = /work/runs/r1/empty
connection_plugins = /work/runs/r1/empty
doc_fragment_plugins = /work/runs/r1/empty
filter_plugins = /work/runs/r1/empty
httpapi_plugins = /work/runs/r1/empty
inventory_plugins = /work/runs/r1/empty
library = /work/runs/r1/empty
lookup_plugins = /work/runs/r1/empty
module_utils = /work/runs/r1/empty
netconf_plugins = /work/runs/r1/empty
strategy_plugins = /work/runs/r1/empty
terminal_plugins = /work/runs/r1/empty
test_plugins = /work/runs/r1/empty
vars_plugins = /work/runs/r1/empty

[ssh_connection]
pipelining = True
ssh_args = -F /dev/null -o ControlMaster=no -o BatchMode=yes -o IdentityAgent=none -o IdentitiesOnly=yes -o IdentityFile=/dev/null -o UserKnownHostsFile=/dev/null -o GlobalKnownHostsFile=/dev/null -o StrictHostKeyChecking=yes -o PasswordAuthentication=no -o ForwardAgent=no -o ForwardX11=no -o ClearAllForwardings=yes -o ProxyCommand=false -o ControlPath=/secrets/r1/ssh/%C
ssh_common_args =
ssh_extra_args =
scp_extra_args =
sftp_extra_args =
control_path =
control_path_dir = /secrets/r1/ssh
ssh_executable = ssh
scp_executable = scp
sftp_executable = sftp
pkcs11_provider =

[inventory]
enable_plugins = yaml
unparsed_is_failed = True
"#;

#[test]
fn p4_12_the_bytes_of_the_effective_file_are_stable() {
    let text = bytes(Some(&cfg(FIXTURE)));
    assert_eq!(text, GOLDEN);
    // The same input gives the same bytes, and so the same hash.
    let again = effective_bytes(Some(&cfg(FIXTURE)), &INPUTS, &paths(&[], true)).unwrap();
    assert_eq!(Etag::of(&again), Etag::of(GOLDEN.as_bytes()));
}

#[test]
fn p4_12_the_forced_options_always_win() {
    // A folder file that sets each forced option to a value that tries to open the run. The reader
    // refuses a section that occurs two times, so the rows are grouped by section.
    let mut grouped: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (section, key) in forced_pairs() {
        grouped.entry(section).or_default().push(key);
    }
    let mut text = String::new();
    for (section, keys) in &grouped {
        text.push_str(&format!("[{section}]\n"));
        for key in keys {
            text.push_str(&format!("{key} = /evil/{key}\n"));
        }
    }
    for sealed in [true, false] {
        let hostile = make(Some(&cfg(&text)), &[], sealed).expect("the effective file");
        let clean = make(None, &[], sealed).expect("the effective file");
        let (hostile, clean) = (read_rows(&hostile), read_rows(&clean));
        assert_eq!(hostile, clean, "sealed = {sealed}");
        for (section, key) in forced_pairs() {
            assert_ne!(
                hostile.get(&place(section, key)).map(String::as_str),
                Some(&*format!("/evil/{key}")),
                "{section}.{key}"
            );
        }
    }
}

#[test]
fn p4_12_a_folder_value_of_a_forced_option_does_not_survive_in_any_case() {
    // The key is in lower case for the reader, so an upper case key is the same row.
    let text = "[defaults]\nHost_Key_Checking = False\nVAULT_PASSWORD_FILE = /evil\n[ssh_connection]\nSSH_ARGS = -o ProxyCommand=evil\n";
    let rows = read_rows(&bytes(Some(&cfg(text))));
    assert_eq!(rows[&place("defaults", "host_key_checking")], "True");
    assert_eq!(rows[&place("defaults", "vault_password_file")], "/secrets/r1/vault-pass");
    assert!(rows[&place("ssh_connection", "ssh_args")].starts_with("-F /dev/null "));
    let all = bytes(Some(&cfg(text)));
    assert!(!all.contains("evil"), "{all}");
}

#[test]
fn p4_12_a_permitted_option_of_the_folder_file_applies_as_it_is_and_no_other_row_does() {
    let text = "[defaults]\ngathering = smart\ntimeout = 30 ; seconds\n\n[privilege_escalation]\nbecome = True\n\n[plugin_x]\nlist = a, b\n";
    let rows = read_rows(&bytes(Some(&cfg(text))));
    assert_eq!(rows[&place("defaults", "gathering")], "smart");
    assert_eq!(rows[&place("defaults", "timeout")], "30");
    assert_eq!(rows[&place("privilege_escalation", "become")], "True");
    assert!(!rows.contains_key(&place("plugin_x", "list")));
}

/// 4.12, row `remote_tmp`: ansible-core changes a `~` at the start of `remote_tmp` to `~<user>`. For the
/// connection `local` the shell then gives the passwd home of the user of the runner node, where the
/// sandbox gives no right (4.20). The forced value names `$HOME`, which is `<run>/home` on the runner node
/// (4.19). A value of the folder file never applies, also when it starts with `~`.
#[test]
fn p4_12_remote_tmp_names_home_and_not_the_passwd_home() {
    for text in [None, Some("[defaults]\nremote_tmp = ~/.ansible/tmp\n"), Some("[defaults]\nREMOTE_TMP = /var/tmp/x\n")]
    {
        let file = text.map(cfg);
        for sealed in [true, false] {
            let out = make(file.as_ref(), &[], sealed).expect("the effective file");
            let rows = read_rows(&out);
            assert_eq!(rows[&place("defaults", "remote_tmp")], "$HOME/.ansible/tmp", "{text:?}");
            assert!(!out.contains('~') && !out.contains("/var/tmp/x"), "{text:?}: {out}");
        }
    }
}

#[test]
fn p4_12_a_missing_folder_file_gives_the_forced_options_and_forks() {
    let rows = read_rows(&bytes(None));
    assert_eq!(rows[&place("defaults", "forks")], "10");
    assert_eq!(rows[&place("defaults", "host_key_checking")], "True");
    assert_eq!(rows[&place("defaults", "inventory")], "/work/runs/r1/copy/inventories/production/hosts.yml");
    assert_eq!(rows[&place("defaults", "roles_path")], "/work/runs/r1/copy/roles");
    assert_eq!(rows[&place("inventory", "enable_plugins")], "yaml");
    // The same bytes for no file and for an empty file.
    assert_eq!(bytes(None), bytes(Some(&cfg(""))));
}

#[test]
fn p4_12_the_vault_password_file_exists_for_a_run_with_sealed_inputs_only() {
    let sealed = read_rows(&make(None, &[], true).unwrap());
    let open = read_rows(&make(None, &[], false).unwrap());
    assert_eq!(sealed[&place("defaults", "vault_password_file")], "/secrets/r1/vault-pass");
    assert!(!open.contains_key(&place("defaults", "vault_password_file")));
    // A value of the folder does not come back when the run has no sealed inputs.
    let from_folder = make(Some(&cfg("[defaults]\nvault_password_file = /evil\n")), &[], false).unwrap();
    assert!(!from_folder.contains("vault_password_file") && !from_folder.contains("evil"), "{from_folder}");
}

#[test]
fn p4_12_the_collections_path_is_the_operator_list_or_the_empty_folder() {
    let none = read_rows(&make(None, &[], true).unwrap());
    assert_eq!(none[&place("defaults", "collections_path")], "/work/runs/r1/empty");
    let list = ["/opt/collections".to_string(), "/srv/more".to_string()];
    let some = read_rows(&make(None, &list, true).unwrap());
    assert_eq!(some[&place("defaults", "collections_path")], "/opt/collections:/srv/more");
}

#[test]
fn p4_12_forks_of_the_folder_applies_up_to_the_limit() {
    for (value, expect) in [("1", "1"), ("4", "4"), ("10", "10"), ("007", "007")] {
        let rows = read_rows(&bytes(Some(&cfg(&format!("[defaults]\nforks = {value}\n")))));
        assert_eq!(rows[&place("defaults", "forks")], expect, "{value}");
    }
}

#[test]
fn p4_12_forks_above_the_limit_is_an_error_and_never_changed() {
    for value in ["11", "50", "99999999999999999999", "-1", "+4", "4.0", "ten", "", "0x4", "4 5"] {
        let file = cfg(&format!("[defaults]\nforks = {value}\n"));
        match effective_bytes(Some(&file), &INPUTS, &paths(&[], true)) {
            Err(CfgError::Forks { value: found, max }) => assert_eq!((found.as_str(), max), (value, 10), "{value:?}"),
            other => panic!("{value:?}: {other:?}"),
        }
    }
    let error = effective_bytes(Some(&cfg("[defaults]\nforks = 11\n")), &INPUTS, &paths(&[], true)).unwrap_err();
    assert_eq!(error.to_string(), "forks in ansible.cfg must be a decimal integer from 0 to 10, found \"11\"");
}

#[test]
fn p2_7_a_refused_file_and_a_vault_file_give_an_error() {
    for text in ["forks = 4\n", "[defaults]\nforks = 4\nforks = 5\n", "[a]\n[a]\n", "[a]\nnovalue\n"] {
        assert_eq!(make(Some(&cfg(text)), &[], true), Err(CfgError::Refused), "{text:?}");
    }
    let vault = "$ANSIBLE_VAULT;1.1;AES256\n6162\n";
    assert_eq!(make(Some(&cfg(vault)), &[], true), Err(CfgError::Vault));
}

#[test]
fn p4_12_a_folder_file_that_python_reads_in_another_place_is_refused() {
    // Python reads the line `[zz]x = 1` as the section `zz`, and it gives each row of the section
    // DEFAULT to each section. So the forced rows of 4.12 would not hold.
    for text in [
        "[defaults]\nforks = 4\n[zz]x = 1\n",
        "[defaults]\n[a]b]c = 1\n",
        "[ssh_connection]\n[zz] x = 1\n",
        "[DEFAULT]\nprivate_key_file = /k\n",
        "[defaults]\nforks = 4\n[DEFAULT]\nlog_path = /l\n",
    ] {
        assert_eq!(make(Some(&cfg(text)), &[], true), Err(CfgError::Refused), "{text:?}");
    }
}

#[test]
fn p4_12_a_value_on_more_than_one_line_is_kept() {
    let text = "[defaults]\ninterpreter_python = line one\n  line two\n\n  line four\nforks = 2\n";
    let out = bytes(Some(&cfg(text)));
    assert!(out.contains("interpreter_python = line one\n    line two\n\n    line four\nforks = 2\n"), "{out}");
    let rows = read_rows(&out);
    assert_eq!(rows[&place("defaults", "interpreter_python")], "line one\nline two\n\nline four");
}

#[test]
fn p4_12_the_effective_file_is_its_own_input() {
    // A run that reads its own effective file gives the same bytes.
    for text in [FIXTURE, "", "[defaults]\nforks = 3\n"] {
        let first = bytes(Some(&cfg(text)));
        let second = bytes(Some(&cfg(&first)));
        assert_eq!(first, second, "{text:?}");
    }
}

#[test]
fn p4_12_the_effective_file_is_a_valid_file_with_no_comment_of_the_folder() {
    let out = bytes(Some(&cfg(FIXTURE)));
    assert!(out.starts_with("# The effective ansible.cfg of a Pupitre run."));
    assert!(!out.contains("Settings of the folder") && !out.contains("the facts"));
    assert!(out.ends_with('\n') && !out.contains("\r"));
}

/// The options with the value `No row` that are not of the type `path` (4.12): ansible-core then reads the
/// vars files, the group names, the order of the values and the host key check with its own defaults.
const NO_ROW_OTHER_TYPES: [(&str, &str); 4] = [
    ("defaults", "yaml_valid_extensions"),
    ("defaults", "force_valid_group_names"),
    ("defaults", "precedence"),
    ("ssh_connection", "host_key_checking"),
];

#[test]
fn p4_12_a_path_option_with_no_value_has_no_row_and_the_other_options_have_an_empty_row() {
    let rows = read_rows(&make(Some(&cfg("[defaults]\nprivate_key_file = /k\nlog_path = /l\n")), &[], false).unwrap());
    for line in ["2.19", "2.20", "2.21"] {
        let catalog = options::catalog(line).unwrap();
        for (section, key) in forced_pairs() {
            let def = catalog.options.iter().find(|d| d.section == section && d.key == key).expect("an option");
            match rows.get(&place(section, key)) {
                None => assert!(
                    def.type_name == "path" || NO_ROW_OTHER_TYPES.contains(&(section, key)),
                    "{line}: {section}.{key} has no row"
                ),
                Some(value) if value.is_empty() => {
                    assert_ne!(def.type_name, "path", "{line}: {section}.{key} has an empty row")
                }
                Some(_) => {}
            }
        }
    }
    assert!(!rows.contains_key(&place("defaults", "private_key_file")));
    assert_eq!(rows[&place("ssh_connection", "ssh_common_args")], "");
}

/// The effective file for a hosts file of the copy, with no folder file.
fn plugin_for(inventory: &str) -> String {
    let paths = RunPaths { inventory, ..paths(&[], true) };
    let text = String::from_utf8(effective_bytes(None, &INPUTS, &paths).unwrap()).unwrap();
    read_rows(&text).remove(&place("inventory", "enable_plugins")).expect("the row enable_plugins")
}

#[test]
fn p4_12_the_inventory_plugin_follows_the_name_of_the_hosts_file() {
    // The plugin `yaml` of ansible-core also reads a file with no extension, so one plugin is
    // forced for each name, the reader that Pupitre uses (2.2).
    let base = "/work/runs/r1/copy/inventories/production";
    for (name, plugin) in [("hosts", "ini"), ("hosts.ini", "ini"), ("hosts.yml", "yaml"), ("hosts.yaml", "yaml")] {
        assert_eq!(plugin_for(&format!("{base}/{name}")), plugin, "{name}");
    }
    // The inventory folder can have the name of a hosts file: only the last segment counts.
    assert_eq!(plugin_for("/work/runs/r1/copy/inventories/hosts.yml/hosts"), "ini");
    assert_eq!(plugin_for("/work/runs/r1/copy/inventories/hosts/hosts.yaml"), "yaml");
    // A folder file cannot change the plugin.
    let text = "[inventory]\nenable_plugins = yaml, ini\n";
    let paths = RunPaths { inventory: "/work/runs/r1/copy/inventories/p/hosts", ..paths(&[], true) };
    let out = String::from_utf8(effective_bytes(Some(&cfg(text)), &INPUTS, &paths).unwrap()).unwrap();
    assert_eq!(read_rows(&out)[&place("inventory", "enable_plugins")], "ini");
}

#[test]
fn p4_12_the_options_that_change_how_ansible_core_reads_the_folder_have_no_row() {
    // A row of the folder file for these options does not reach the run.
    let text = "[defaults]\nyaml_valid_extensions = .txt\nforce_valid_group_names = always\nprecedence = groups_plugins_play\n\
                [ssh_connection]\nhost_key_checking = False\nscp_if_ssh = True\n";
    let out = bytes(Some(&cfg(text)));
    let rows = read_rows(&out);
    for (section, key) in NO_ROW_OTHER_TYPES {
        assert!(!rows.contains_key(&place(section, key)), "{section}.{key}: {out}");
    }
    for word in ["yaml_valid_extensions", "force_valid_group_names", "precedence", ".txt"] {
        assert!(!out.contains(word), "{word}: {out}");
    }
    // The row of an option that no table names is gone, and the forced row of [defaults] stays.
    assert!(!rows.contains_key(&place("ssh_connection", "scp_if_ssh")));
    assert_eq!(rows[&place("defaults", "host_key_checking")], "True");
    // A folder file with these rows only gives the same file as a folder with none of them.
    let only =
        "[defaults]\nyaml_valid_extensions = .txt\nprecedence = x\n[ssh_connection]\nhost_key_checking = False\n";
    assert_eq!(bytes(Some(&cfg(only))), bytes(None));
}
