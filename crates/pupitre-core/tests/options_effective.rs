// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rows of the Ansible options of a pair (5.13, 10.17, 4.12).

use std::collections::BTreeMap;

use pupitre_core::folder::model::{FileClass, FileEntry, RelPath};
use pupitre_core::json::{self, Json};
use pupitre_core::options::{self, Catalog, ForcedInputs, OptionRow, forced_pairs};
use pupitre_core::run::OptionSource;

const INPUTS: ForcedInputs = ForcedInputs { forks: 10 };

fn cfg(text: &str) -> FileEntry {
    FileEntry::new(RelPath::parse("ansible.cfg", 12).unwrap(), text.as_bytes().to_vec(), FileClass::AnsibleCfg)
}

fn catalog() -> &'static Catalog {
    options::catalog("2.19.11").expect("the catalog of 2.19")
}

fn rows(file: Option<&FileEntry>) -> BTreeMap<(String, String), OptionRow> {
    options::effective(catalog(), file, &INPUTS)
        .into_iter()
        .map(|r| ((r.def.section.clone(), r.def.key.clone()), r))
        .collect()
}

fn row<'a>(rows: &'a BTreeMap<(String, String), OptionRow>, section: &str, key: &str) -> &'a OptionRow {
    rows.get(&(section.to_string(), key.to_string())).unwrap_or_else(|| panic!("no row {section}.{key}"))
}

/// The folder file of the fixture folder: a set option, a forced option that the file sets, `forks`,
/// a section that the catalog does not know, a comment and a second set option.
const FIXTURE: &str = "\
# Settings of the folder
[defaults]
forks = 4
host_key_checking = False
gathering = smart ; the facts
retry_files_enabled = True

[ssh_connection]
pipelining = True

[unknown_plugin]
x = 1
";

#[test]
fn p5_13_one_row_for_each_option_of_the_catalog_in_its_order() {
    let rows = options::effective(catalog(), Some(&cfg(FIXTURE)), &INPUTS);
    assert_eq!(rows.len(), catalog().options.len());
    for (row, def) in rows.iter().zip(&catalog().options) {
        assert_eq!(&row.def, def);
    }
}

#[test]
fn p10_17_an_option_that_the_file_sets_has_the_source_file_with_its_line() {
    let rows = rows(Some(&cfg(FIXTURE)));
    let gathering = row(&rows, "defaults", "gathering");
    assert_eq!(gathering.value, "smart");
    assert!(gathering.set && gathering.in_effect && !gathering.forced);
    assert_eq!(gathering.source, OptionSource::File);
    assert_eq!(gathering.file.as_ref().map(|p| p.as_str()), Some("ansible.cfg"));
    assert_eq!(gathering.line, Some(5));
    assert_eq!(gathering.why, None);
    let pipelining = row(&rows, "ssh_connection", "pipelining");
    assert_eq!((pipelining.value.as_str(), pipelining.line), ("True", Some(9)));
}

#[test]
fn p10_17_an_option_that_the_file_does_not_set_has_the_default() {
    let rows = rows(Some(&cfg(FIXTURE)));
    let timeout = row(&rows, "defaults", "timeout");
    assert_eq!(timeout.value, timeout.def.default);
    assert!(!timeout.set && !timeout.in_effect && !timeout.forced);
    assert_eq!(timeout.source, OptionSource::Default);
    assert_eq!((timeout.file.as_ref(), timeout.line, timeout.why.as_ref()), (None, None, None));
}

#[test]
fn p4_12_a_forced_option_wins_over_the_value_of_the_file() {
    let rows = rows(Some(&cfg(FIXTURE)));
    for key in ["host_key_checking", "retry_files_enabled"] {
        let forced = row(&rows, "defaults", key);
        assert_eq!(forced.source, OptionSource::Pupitre, "{key}");
        assert!(forced.forced && forced.set && forced.in_effect, "{key}");
        assert_eq!((forced.file.as_ref(), forced.line), (None, None), "{key}");
        assert!(forced.why.as_deref().is_some_and(|w| !w.is_empty()), "{key}");
    }
    assert_eq!(row(&rows, "defaults", "host_key_checking").value, "True");
    assert_eq!(row(&rows, "defaults", "retry_files_enabled").value, "False");
}

#[test]
fn p4_12_each_forced_option_is_forced_with_no_file_and_with_a_file() {
    for file in [None, Some(cfg(FIXTURE))] {
        let rows = rows(file.as_ref());
        for (section, key) in forced_pairs() {
            let forced = row(&rows, section, key);
            assert!(forced.forced && forced.set && forced.in_effect, "{section}.{key}");
            assert_eq!(forced.source, OptionSource::Pupitre, "{section}.{key}");
            assert!(forced.why.is_some(), "{section}.{key}");
        }
        let forced = rows.values().filter(|r| r.forced).count();
        assert_eq!(forced, forced_pairs().count());
    }
}

#[test]
fn p4_12_the_value_of_a_forced_option_names_the_places_of_the_run() {
    let rows = rows(None);
    let value = |s: &str, k: &str| row(&rows, s, k).value.clone();
    assert_eq!(value("defaults", "callback_plugins"), "<run>/callback_plugins");
    assert_eq!(value("defaults", "local_tmp"), "<run>/tmp");
    assert_eq!(value("defaults", "remote_tmp"), "$HOME/.ansible/tmp");
    assert_eq!(value("defaults", "library"), "<run>/empty");
    assert_eq!(value("defaults", "vault_password_file"), "<private>/vault-pass");
    assert_eq!(value("ssh_connection", "control_path_dir"), "<private>/ssh");
    assert_eq!(value("defaults", "private_key_file"), "");
    assert_eq!(value("inventory", "enable_plugins"), "ini or yaml, from the name of the hosts file");
    for key in ["yaml_valid_extensions", "force_valid_group_names", "precedence"] {
        assert_eq!(value("defaults", key), "", "{key}");
    }
    assert_eq!(value("ssh_connection", "host_key_checking"), "");
    assert!(value("ssh_connection", "ssh_args").ends_with("-o ControlPath=<private>/ssh/%C"));
}

#[test]
fn p10_17_forks_from_the_file_is_not_locked() {
    let rows = rows(Some(&cfg(FIXTURE)));
    let forks = row(&rows, "defaults", "forks");
    assert_eq!(forks.value, "4");
    assert_eq!((forks.source, forks.line), (OptionSource::File, Some(3)));
    assert!(forks.set && forks.in_effect && !forks.forced && forks.why.is_none());
}

#[test]
fn p10_17_forks_without_a_file_value_is_the_limit_of_the_runner() {
    for file in [None, Some(cfg("[defaults]\ngathering = smart\n"))] {
        let rows = rows(file.as_ref());
        let forks = row(&rows, "defaults", "forks");
        assert_eq!(forks.value, "10");
        assert_eq!(forks.source, OptionSource::Pupitre);
        assert!(forks.set && forks.in_effect && !forks.forced && forks.why.is_none());
        assert_eq!((forks.file.as_ref(), forks.line), (None, None));
    }
}

#[test]
fn p4_12_forks_above_the_limit_shows_the_value_of_the_file_unchanged() {
    let rows = rows(Some(&cfg("[defaults]\nforks = 50\n")));
    let forks = row(&rows, "defaults", "forks");
    assert_eq!((forks.value.as_str(), forks.source, forks.line), ("50", OptionSource::File, Some(2)));
}

#[test]
fn p5_13_a_key_of_the_file_is_read_in_lower_case_and_a_section_is_exact() {
    let rows = rows(Some(&cfg("[defaults]\nGATHERING = smart\n[Defaults]\ntimeout = 5\n")));
    assert_eq!(row(&rows, "defaults", "gathering").value, "smart");
    assert_eq!(row(&rows, "defaults", "timeout").source, OptionSource::Default);
}

#[test]
fn p2_7_a_refused_file_and_a_vault_file_give_the_options_with_no_value_of_the_file() {
    for text in ["forks = 4\n", "[defaults]\nforks = 4\nforks = 5\n", "$ANSIBLE_VAULT;1.1;AES256\n6162\n"] {
        let rows = rows(Some(&cfg(text)));
        assert!(!rows.values().any(|r| r.source == OptionSource::File), "{text:?}");
        assert_eq!(row(&rows, "defaults", "forks").source, OptionSource::Pupitre);
    }
}

#[test]
fn p5_13_the_members_of_the_answer_for_the_fixture_folder() {
    let rows = options::effective(catalog(), Some(&cfg(FIXTURE)), &INPUTS);
    let wire = |section: &str, key: &str| -> String {
        let r = rows.iter().find(|r| r.def.section == section && r.def.key == key).expect("a row");
        let choices = match &r.def.choices {
            None => Json::Null,
            Some(list) => Json::Arr(list.iter().map(|c| Json::str(c.as_str())).collect()),
        };
        let place = |v: Option<String>| v.map_or(Json::Null, Json::Str);
        let object = Json::object([
            ("section", Json::str(r.def.section.as_str())),
            ("key", Json::str(r.def.key.as_str())),
            ("type", Json::str(r.def.type_name.as_str())),
            ("choices", choices),
            ("default", Json::str(r.def.default.as_str())),
            ("meaning", Json::str(r.def.meaning.as_str())),
            ("value", Json::str(r.value.as_str())),
            ("set", Json::Bool(r.set)),
            ("source", Json::str(r.source.name())),
            ("file", place(r.file.as_ref().map(|p| p.as_str().to_string()))),
            ("line", r.line.map_or(Json::Null, |n| Json::Int(i64::from(n)))),
            ("forced", Json::Bool(r.forced)),
            ("why", place(r.why.clone())),
            ("permitted", Json::Bool(r.permitted)),
            ("in_effect", Json::Bool(r.in_effect)),
        ]);
        String::from_utf8(json::to_compact(&object)).expect("UTF-8")
    };
    let forks = wire("defaults", "forks");
    assert_eq!(
        forks,
        r#"{"choices":null,"default":"5","file":"ansible.cfg","forced":false,"in_effect":true,"key":"forks","line":3,"meaning":"Maximum number of forks Ansible will use to execute tasks on target hosts.","permitted":true,"section":"defaults","set":true,"source":"file","type":"integer","value":"4","why":null}"#
    );
    let host_key = wire("defaults", "host_key_checking");
    assert_eq!(
        host_key,
        r#"{"choices":null,"default":"True","file":null,"forced":true,"in_effect":true,"key":"host_key_checking","line":null,"meaning":"Set this to \"False\" if you want to avoid host key checking by the underlying connection plugin Ansible uses to connect to the host. Please read the documentation of the specific connection plugin used for details.","permitted":false,"section":"defaults","set":true,"source":"pupitre","type":"boolean","value":"True","why":"The broker pins the host keys."}"#
    );
}

#[test]
fn p10_17_the_member_permitted_is_true_for_a_permitted_option_that_is_not_forced() {
    let rows = rows(Some(&cfg(FIXTURE)));
    for row in rows.values() {
        let in_table = options::is_permitted(&row.def.section, &row.def.key);
        assert_eq!(row.permitted, in_table, "{}.{}", row.def.section, row.def.key);
        assert!(!(row.permitted && row.forced), "{}.{}", row.def.section, row.def.key);
    }
    assert!(row(&rows, "defaults", "forks").permitted);
    assert!(row(&rows, "defaults", "gathering").permitted);
    assert!(row(&rows, "colors", "ok").permitted);
    assert!(!row(&rows, "defaults", "host_key_checking").permitted);
    assert!(!row(&rows, "defaults", "cowpath").permitted);
    assert!(rows.values().filter(|r| r.permitted).count() >= options::permitted_rows().count() - 1);
}

#[test]
fn p10_17_a_row_of_an_option_that_is_neither_forced_nor_permitted_has_no_effect() {
    let text = "[defaults]\ncowpath = /usr/bin/perl\nplaybook_vars_root = bottom\nstdout_callback = tree\n\
                [ssh_connection]\ntransfer_method = sftp\n";
    let rows = rows(Some(&cfg(text)));
    for (section, key) in [
        ("defaults", "cowpath"),
        ("defaults", "playbook_vars_root"),
        ("defaults", "stdout_callback"),
        ("ssh_connection", "transfer_method"),
    ] {
        let row = row(&rows, section, key);
        assert_eq!(row.value, row.def.default, "{section}.{key}");
        assert!(!row.set && !row.in_effect && !row.permitted && !row.forced, "{section}.{key}");
        assert_eq!((row.source, row.file.as_ref(), row.line), (OptionSource::Default, None, None), "{section}.{key}");
    }
}
