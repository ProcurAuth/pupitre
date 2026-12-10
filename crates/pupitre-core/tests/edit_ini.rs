// SPDX-License-Identifier: MIT OR Apache-2.0
//! The value edit of an INI hosts file and the new host of 2.13: the host variable, the group
//! variable, the types, and each refusal.
mod edit_support;

use edit_support::*;
use pupitre_core::edit::{EditError, EditOutcome, EditTarget};
use pupitre_core::etag::Etag;
use pupitre_core::folder::model::FileClass;
use pupitre_core::json::Json;

const INI: &str = "[web]\nweb-01 ansible_port=2222 x=\"a b\" # note\nweb-02\n\n[web:vars]\nk = v\nn=5\n\n[db]\ndb-01\n";

fn host_var(host_name: &str, name: &str) -> EditTarget {
    EditTarget::IniHostVar { host: host(host_name), name: name.to_string() }
}

fn group_var(group_name: &str, name: &str) -> EditTarget {
    EditTarget::IniGroupVar { group: group(group_name), name: name.to_string() }
}

fn edit(before: &str, target: EditTarget, new: Json) -> String {
    written(run(Some(before), FileClass::Inventory, &with_etag(before, request(target, new))))
}

fn refused(before: &str, target: EditTarget, new: Json) -> String {
    unsupported_reason(run(Some(before), FileClass::Inventory, &with_etag(before, request(target, new))))
}

#[test]
fn p2_13_a_host_variable_is_replaced_on_its_host_line() {
    let after = edit(INI, host_var("web-01", "ansible_port"), Json::Int(22));
    assert_eq!(after, INI.replace("ansible_port=2222", "ansible_port=22"));
}

#[test]
fn p2_13_a_host_variable_that_is_absent_goes_to_the_end_of_the_host_line_before_the_comment() {
    assert_eq!(edit(INI, host_var("web-02", "role"), s("app")), INI.replace("web-02\n", "web-02 role=app\n"));
    assert_eq!(
        edit(INI, host_var("web-01", "role"), s("app")),
        INI.replace("x=\"a b\" # note", "x=\"a b\" role=app # note")
    );
}

#[test]
fn p2_13_a_host_variable_text_with_a_space_or_a_hash_is_quoted_so_that_ansible_reads_the_same_type() {
    let after = edit(INI, host_var("web-01", "x"), s("hello world"));
    assert_eq!(after, INI.replace("x=\"a b\"", "x='hello world'"));
    let after = edit(INI, host_var("web-01", "x"), s("a#b"));
    assert_eq!(after, INI.replace("x=\"a b\"", "x='a#b'"));
    // The text 22 is not the integer 22: it keeps Python quotes inside the shell quotes.
    let after = edit(INI, host_var("web-01", "x"), s("22"));
    assert_eq!(after, INI.replace("x=\"a b\"", "x='\"22\"'"));
    let after = edit(INI, host_var("web-01", "x"), s("True"));
    assert_eq!(after, INI.replace("x=\"a b\"", "x='\"True\"'"));
    // A bare word stays bare.
    assert_eq!(edit(INI, host_var("web-01", "x"), s("plain-word")), INI.replace("x=\"a b\"", "x=plain-word"));
}

#[test]
fn p2_13_the_types_of_the_source_are_written_as_python_literals() {
    assert_eq!(edit(INI, host_var("web-02", "flag"), Json::Bool(true)), INI.replace("web-02\n", "web-02 flag=True\n"));
    assert_eq!(
        edit(INI, host_var("web-02", "flag"), Json::Bool(false)),
        INI.replace("web-02\n", "web-02 flag=False\n")
    );
    assert_eq!(edit(INI, host_var("web-02", "n"), Json::Int(-3)), INI.replace("web-02\n", "web-02 n=-3\n"));
    assert_eq!(edit(INI, host_var("web-02", "z"), Json::Null), INI.replace("web-02\n", "web-02 z=None\n"));
    assert_eq!(edit(INI, host_var("web-02", "e"), s("")), INI.replace("web-02\n", "web-02 e=''\n"));
}

#[test]
fn p2_13_a_list_or_a_map_has_no_form_in_an_ini_file() {
    assert!(refused(INI, host_var("web-01", "x"), Json::Arr(vec![Json::Int(1)])).contains("INI"));
    assert!(refused(INI, group_var("web", "k"), Json::Obj(Default::default())).contains("INI"));
}

#[test]
fn p2_13_a_group_variable_is_replaced_or_added_after_the_last_line_of_its_section() {
    assert_eq!(edit(INI, group_var("web", "k"), s("two words")), INI.replace("k = v", "k = two words"));
    assert_eq!(edit(INI, group_var("web", "n"), Json::Int(6)), INI.replace("n=5", "n=6"));
    assert_eq!(edit(INI, group_var("web", "z"), Json::Int(9)), INI.replace("n=5\n", "n=5\nz=9\n"));
}

#[test]
fn p2_13_a_group_variable_makes_its_section_at_the_end_when_the_section_is_absent() {
    assert_eq!(edit(INI, group_var("db", "z"), Json::Int(9)), format!("{INI}\n[db:vars]\nz=9\n"));
    // A file with no end of line, and a file that ends with a blank line.
    let before = "[db]\ndb-01";
    assert_eq!(edit(before, group_var("db", "z"), Json::Int(9)), "[db]\ndb-01\n\n[db:vars]\nz=9\n");
    let before = "[db]\ndb-01\n\n";
    assert_eq!(edit(before, group_var("db", "z"), Json::Int(9)), "[db]\ndb-01\n\n[db:vars]\nz=9\n");
}

#[test]
fn p2_13_a_variable_of_a_group_that_the_file_does_not_name_is_refused() {
    assert!(refused(INI, group_var("ghost", "k"), Json::Int(1)).contains("group"));
    assert!(refused(INI, host_var("ghost-01", "k"), Json::Int(1)).contains("host"));
}

#[test]
fn p2_13_a_new_host_goes_to_the_end_of_the_section_of_its_group() {
    assert_eq!(
        edit(INI, EditTarget::NewHost { group: group("db"), host: host("db-02") }, Json::Null),
        format!("{INI}db-02\n")
    );
    assert_eq!(
        edit(INI, EditTarget::NewHost { group: group("web"), host: host("web-03") }, Json::Null),
        INI.replace("web-02\n", "web-02\nweb-03\n")
    );
}

#[test]
fn p2_13_a_new_host_makes_the_section_of_a_group_that_is_absent() {
    assert_eq!(
        edit(INI, EditTarget::NewHost { group: group("cache"), host: host("c-01") }, Json::Null),
        format!("{INI}\n[cache]\nc-01\n")
    );
}

#[test]
fn p2_13_a_host_that_the_file_has_gives_already_exists() {
    for name in ["web-01", "db-01"] {
        let target = EditTarget::NewHost { group: group("db"), host: host(name) };
        assert_eq!(
            run(Some(INI), FileClass::Inventory, &request(target, Json::Null)),
            Err(EditError::AlreadyExists),
            "{name}"
        );
    }
    let yaml = "all:\n  hosts:\n    h1:\n";
    let target = EditTarget::NewHost { group: group("web"), host: host("h1") };
    assert_eq!(run(Some(yaml), FileClass::Inventory, &request(target, Json::Null)), Err(EditError::AlreadyExists));
}

#[test]
fn p2_13_a_new_host_in_a_yaml_hosts_file_goes_under_the_key_hosts_of_its_group() {
    let yaml = "all:\n  children:\n    web:\n      hosts:\n        web-01:\n          ansible_port: 22\n    db:\n      hosts:\n        db-01:\n";
    let new_host = |g: &str, h: &str| EditTarget::NewHost { group: group(g), host: host(h) };
    assert_eq!(
        edit(yaml, new_host("web", "web-02"), Json::Null),
        "all:\n  children:\n    web:\n      hosts:\n        web-01:\n          ansible_port: 22\n        web-02:\n    db:\n      hosts:\n        db-01:\n"
    );
    // The group is absent: it goes under `all.children`.
    assert_eq!(
        edit(yaml, new_host("cache", "c-01"), Json::Null),
        format!("{yaml}    cache:\n      hosts:\n        c-01:\n")
    );
    // The group has no key `hosts`.
    assert_eq!(
        edit("all:\n  children:\n    web:\n      vars:\n        a: 1\n", new_host("web", "w1"), Json::Null),
        "all:\n  children:\n    web:\n      vars:\n        a: 1\n      hosts:\n        w1:\n"
    );
    // The group is empty, or has an empty key `hosts`, or an empty flow map.
    assert_eq!(
        edit("all:\n  children:\n    web:\n", new_host("web", "w1"), Json::Null),
        "all:\n  children:\n    web:\n      hosts:\n        w1:\n"
    );
    assert_eq!(
        edit("all:\n  children:\n    web:\n      hosts:\n", new_host("web", "w1"), Json::Null),
        "all:\n  children:\n    web:\n      hosts:\n        w1:\n"
    );
    assert_eq!(edit("all:\n  hosts: {}\n", new_host("all", "w1"), Json::Null), "all:\n  hosts:\n    w1:\n");
    // The hosts file that Pupitre makes (2.14) takes a host in `all`.
    assert_eq!(edit("---\nall:\n  hosts: {}\n", new_host("all", "w1"), Json::Null), "---\nall:\n  hosts:\n    w1:\n");
    // A group at the top of the file.
    assert_eq!(
        edit("web:\n  hosts:\n    w1:\n", new_host("web", "w2"), Json::Null),
        "web:\n  hosts:\n    w1:\n    w2:\n"
    );
    // `all` is absent.
    assert_eq!(
        edit("web:\n  hosts:\n    w1:\n", new_host("db", "d1"), Json::Null),
        "web:\n  hosts:\n    w1:\nall:\n  children:\n    db:\n      hosts:\n        d1:\n"
    );
}

#[test]
fn p2_13_a_new_host_in_a_flow_map_of_hosts_or_in_a_file_with_no_group_is_refused() {
    let new_host = |g: &str, h: &str| EditTarget::NewHost { group: group(g), host: host(h) };
    let reason = refused("all:\n  children:\n    web:\n      hosts: {w1: }\n", new_host("web", "w2"), Json::Null);
    assert!(reason.contains("flow") || reason.contains("not a block map"), "{reason}");
    let result = run(None, FileClass::Inventory, &request(new_host("web", "w2"), Json::Null));
    assert!(matches!(result, Err(EditError::Unsupported { .. })), "{result:?}");
}

#[test]
fn p2_13_a_hosts_file_that_the_folder_reader_refuses_gives_no_edit() {
    for text in ["[web]\nweb[01:03]\n", "[web]\nweb-01:22\n", "[ghost:vars]\nk=v\n"] {
        let result =
            run(Some(text), FileClass::Inventory, &with_etag(text, request(host_var("web-01", "k"), Json::Int(1))));
        assert!(matches!(result, Err(EditError::Unsupported { .. })), "{text:?}: {result:?}");
    }
}

#[test]
fn p2_13_the_ini_edit_has_the_compare_and_set_of_the_yaml_edit() {
    // Unchanged: the same type and value.
    let result = run(Some(INI), FileClass::Inventory, &request(host_var("web-01", "ansible_port"), Json::Int(2222)));
    assert_eq!(result, Ok(EditOutcome::Unchanged));
    let result = run(Some(INI), FileClass::Inventory, &request(host_var("web-01", "ansible_port"), s("2222")));
    assert!(matches!(result, Err(EditError::Conflict { .. })), "a text is not an integer");
    // Conflict with the current value and etag.
    let mut req = request(host_var("web-01", "ansible_port"), Json::Int(22));
    req.expected = Some(Json::Int(2200));
    req.etag = Some(Etag::of(b"old"));
    assert_eq!(
        run(Some(INI), FileClass::Inventory, &req),
        Err(EditError::Conflict { current_value: Some(Json::Int(2222)), current_etag: Some(Etag::of(INI.as_bytes())) })
    );
    req.expected = Some(Json::Int(2222));
    assert!(matches!(run(Some(INI), FileClass::Inventory, &req), Ok(EditOutcome::Written { .. })));
    // A group variable.
    let result = run(Some(INI), FileClass::Inventory, &request(group_var("web", "n"), Json::Int(5)));
    assert_eq!(result, Ok(EditOutcome::Unchanged));
}

#[test]
fn p2_13_an_ini_value_of_another_type_gives_a_refusal() {
    let before = "[web]\nweb-01 ratio=1.5\n";
    let result =
        run(Some(before), FileClass::Inventory, &with_etag(before, request(host_var("web-01", "ratio"), Json::Int(2))));
    assert!(matches!(result, Err(EditError::Unsupported { .. })), "{result:?}");
}

#[test]
fn p2_13_an_ini_target_works_on_the_class_inventory_only() {
    for class in
        [FileClass::HostVars, FileClass::GroupVars, FileClass::Playbook, FileClass::AnsibleCfg, FileClass::Vault]
    {
        let result = run(Some(INI), class, &with_etag(INI, request(host_var("web-01", "k"), Json::Int(1))));
        assert!(matches!(result, Err(EditError::Unsupported { .. })), "{class:?}");
    }
}

#[test]
fn p2_13_the_last_definition_of_a_host_variable_is_the_one_that_changes() {
    let before = "[a]\nh1 x=1\n[b]\nh1 x=2 y=3\n";
    assert_eq!(edit(before, host_var("h1", "x"), Json::Int(7)), "[a]\nh1 x=1\n[b]\nh1 x=7 y=3\n");
    // A new variable goes to the last line of the host.
    assert_eq!(edit(before, host_var("h1", "z"), Json::Int(7)), "[a]\nh1 x=1\n[b]\nh1 x=2 y=3 z=7\n");
}

#[test]
fn p2_13_a_text_that_python_reads_as_another_type_takes_the_quoted_form() {
    // `ast.literal_eval` reads `1_0.5` as 10.5 and `0x_1f` as 31. The bare form and the form with
    // one quote read back as the number, so the edit takes the form with two quotes.
    assert_eq!(edit(INI, group_var("web", "z"), s("1_0.5")), INI.replace("n=5\n", "n=5\nz=\"1_0.5\"\n"));
    assert_eq!(edit(INI, group_var("web", "z"), s("[1, 2]")), INI.replace("n=5\n", "n=5\nz=\"[1, 2]\"\n"));
    assert_eq!(edit(INI, host_var("web-02", "z"), s("0x_1f")), INI.replace("web-02\n", "web-02 z='\"0x_1f\"'\n"));
    assert_eq!(edit(INI, host_var("web-02", "z"), s("[1, 2]")), INI.replace("web-02\n", "web-02 z='\"[1, 2]\"'\n"));
}

#[test]
fn p2_13_a_text_with_no_quoted_form_that_python_reads_as_a_text_gives_a_refusal() {
    // `u'admin'` and `{'k': 'v'}` hold quotes, so no form of the INI file reads back as the text.
    for text in ["u'admin'", "{'k': 'v'}"] {
        let result = run(Some(INI), FileClass::Inventory, &with_etag(INI, request(group_var("web", "z"), s(text))));
        assert!(matches!(result, Err(EditError::Unsupported { .. })), "{text:?}: {result:?}");
        let result = run(Some(INI), FileClass::Inventory, &with_etag(INI, request(host_var("web-02", "z"), s(text))));
        assert!(matches!(result, Err(EditError::Unsupported { .. })), "{text:?}: {result:?}");
    }
}

#[test]
fn p2_13_a_yaml_key_path_gives_no_edit_on_an_ini_hosts_file() {
    // The name of the file gives the format. A file named `hosts` or `hosts.ini` is INI.
    let target = EditTarget::YamlPath(path(&["all", "hosts", "web-09"]));
    for name in ["inventories/p/hosts", "inventories/p/hosts.ini"] {
        // The last text is an INI file that YAML reads as a mapping: the host has the variable `note`.
        // An empty file and a file with a comment only have no format in their text: the name decides.
        for before in [INI, "web-01\nweb-02\n", "[web]\nweb-01\n", "web-01 note=\"a: b\"\n"] {
            let request = with_etag(before, request(target.clone(), Json::Null));
            let result = run_named(name, Some(before), FileClass::Inventory, &request);
            assert!(matches!(result, Err(EditError::Unsupported { .. })), "{name} {before:?}: {result:?}");
        }
        // A key path of one key starts a file with no node: only the name keeps it away from `hosts`.
        let one = EditTarget::YamlPath(path(&["all"]));
        for before in ["", "# hosts\n", "\n"] {
            let request = with_etag(before, request(one.clone(), Json::Null));
            let result = run_named(name, Some(before), FileClass::Inventory, &request);
            assert!(matches!(result, Err(EditError::Unsupported { .. })), "{name} {before:?}: {result:?}");
        }
    }
    // A YAML hosts file keeps the key path, also an empty file and a file with a comment only.
    let before = "all:\n  hosts:\n    web-01:\n";
    let result = run(Some(before), FileClass::Inventory, &with_etag(before, request(target.clone(), Json::Null)));
    assert!(matches!(result, Ok(EditOutcome::Written { .. })), "{result:?}");
    let target = EditTarget::YamlPath(path(&["all"]));
    for name in ["inventories/p/hosts.yml", "inventories/p/hosts.yaml"] {
        for before in ["", "# hosts\n"] {
            let request = with_etag(before, request(target.clone(), Json::Null));
            let result = run_named(name, Some(before), FileClass::Inventory, &request);
            assert!(matches!(result, Ok(EditOutcome::Written { .. })), "{name} {before:?}: {result:?}");
        }
    }
}

/// 2.2, 2.13: the name of the hosts file gives its format, and not its text. `hosts` and
/// `hosts.ini` take the INI edits only. `hosts.yml` and `hosts.yaml` take the YAML edits only.
#[test]
fn p2_13_the_name_of_a_hosts_file_gives_the_edits_that_it_takes() {
    let yaml_target = EditTarget::YamlPath(path(&["all", "hosts", "web-09"]));
    let ini_target = host_var("web-01", "ansible_port");
    let new_host = EditTarget::NewHost { group: group("web"), host: host("web-09") };
    let call = |name: &str, before: &str, target: &EditTarget| {
        run_named(name, Some(before), FileClass::Inventory, &with_etag(before, request(target.clone(), Json::Null)))
    };
    // A file with a comment only, named `hosts`, is an INI file.
    for name in ["inventories/p/hosts", "inventories/p/hosts.ini"] {
        let one = EditTarget::YamlPath(path(&["all"]));
        for before in ["# hosts of production\n", "", "\n", INI] {
            for target in [&yaml_target, &one] {
                let result = call(name, before, target);
                assert!(matches!(result, Err(EditError::Unsupported { .. })), "{name} {before:?}: {result:?}");
            }
        }
        // A new host in an empty INI file is a line of the INI form.
        let after = written(call(name, "# hosts of production\n", &new_host));
        assert!(after.contains("[web]\nweb-09\n"), "{name}: {after:?}");
    }
    // A YAML file keeps its key path, whatever its text. An INI target is refused on its name.
    let yaml = "all:\n  hosts:\n    web-01:\n";
    for name in ["inventories/p/hosts.yml", "inventories/p/hosts.yaml"] {
        assert!(matches!(call(name, yaml, &yaml_target), Ok(EditOutcome::Written { .. })), "{name}");
        for before in [yaml, "# hosts\n"] {
            let result = call(name, before, &ini_target);
            assert!(matches!(result, Err(EditError::Unsupported { .. })), "{name} {before:?}: {result:?}");
        }
        // A comment-only file takes the key path of one key, and a new host in YAML form.
        let one = EditTarget::YamlPath(path(&["all"]));
        assert!(matches!(call(name, "# hosts\n", &one), Ok(EditOutcome::Written { .. })), "{name}");
        let after = written(call(name, "# hosts\nall:\n  hosts: {}\n", &new_host));
        assert!(after.contains("web-09:"), "{name}: {after:?}");
    }
    // The name of the inventory folder is not the name of the file.
    let result = call("inventories/hosts.yml/hosts", "# hosts\n", &yaml_target);
    assert!(matches!(result, Err(EditError::Unsupported { .. })), "{result:?}");
}
