// SPDX-License-Identifier: MIT OR Apache-2.0
//! The text of a file (2.4), the YAML reader (2.5), vault values and vault files (2.6) and the
//! refused files (2.7).
//!
//! A file that a rule of the store refuses, for example a symbolic link, a device, a hard link or
//! a name outside 2.1, never reaches `folder::read`: a `FileMap` holds regular files with a valid
//! `RelPath` only (the scan of the store owns these cases).

mod folder_support;

use folder_support::{add, layout, limits, map, model, texts};
use pupitre_core::folder::model::{FileMap, FolderModel, RefusedFile};
use pupitre_core::folder::{self};
use pupitre_core::yaml::Value;

fn refused_of<'a>(model: &'a FolderModel, path: &str) -> &'a RefusedFile {
    model
        .refused
        .iter()
        .find(|r| r.path == path)
        .unwrap_or_else(|| panic!("{path} is not refused: {:?}", model.refused))
}

/// The rule and the line of the one problem of a refused file.
fn problem(model: &FolderModel, path: &str) -> (String, u32) {
    let file = refused_of(model, path);
    assert_eq!(file.problems.len(), 1, "{:?}", file.problems);
    assert_eq!(file.problems[0].file, path);
    assert!(!file.stale);
    (file.problems[0].rule.clone(), file.problems[0].line)
}

const VARS: &str = "inventories/production/group_vars/web.yml";

#[test]
fn p2_4_each_character_that_the_text_rule_refuses_refuses_the_file() {
    let cases: [(&str, &[u8]); 12] = [
        ("bom", b"\xef\xbb\xbfa: 1\n"),
        ("nul", b"a: \x00\n"),
        ("carriage return", b"a: 1\r\nb: 2\r\n"),
        ("c1 control", "a: \u{0080}\n".as_bytes()),
        ("next line", "a: \u{0085}\n".as_bytes()),
        ("line separator", "a: \u{2028}\n".as_bytes()),
        ("paragraph separator", "a: \u{2029}\n".as_bytes()),
        ("bidirectional control", "a: \u{202E}x\n".as_bytes()),
        ("format character", "a: x\u{200B}y\n".as_bytes()),
        ("control", b"a: \x01\n"),
        ("delete", b"a: \x7f\n"),
        ("non character", "a: \u{FFFE}\n".as_bytes()),
    ];
    for (what, bytes) in cases {
        let model = model(&map(&[(VARS, bytes)]));
        let (rule, line) = problem(&model, VARS);
        assert_eq!((rule.as_str(), line), ("F5", 1), "{what}");
    }
}

#[test]
fn p2_4_a_text_that_is_not_utf_8_refuses_the_file_with_its_line() {
    let model = model(&map(&[(VARS, b"a: 1\nb: \xff\xfe\n")]));
    assert_eq!(problem(&model, VARS), ("F5".to_string(), 2));
}

#[test]
fn p2_4_the_rule_applies_to_each_file_also_a_file_that_is_not_yaml() {
    for path in ["README.md", "templates/a.j2", "roles/app/files/data.bin", "playbooks/notes.txt"] {
        let model = model(&map(&[(path, b"ok\n"), ("other.txt", b"a\x00b\n")]));
        assert_eq!(model.refused.len(), 1, "{path}");
        assert_eq!(model.refused[0].path, "other.txt");
    }
    let model = model(&map(&[("templates/a.j2", b"line\r\n")]));
    assert_eq!(problem(&model, "templates/a.j2"), ("F5".to_string(), 1));
    let model = self::model(&map(&[("ansible.cfg", b"[defaults]\nforks = 5\r\n")]));
    assert_eq!(problem(&model, "ansible.cfg"), ("F5".to_string(), 2));
}

#[test]
fn p2_4_the_final_line_end_is_needed_for_yaml_and_not_for_json_or_the_empty_text() {
    let model = model(&map(&[
        (VARS, b"a: 1"),
        ("inventories/production/group_vars/db.json", b"{\"a\": 1}"),
        ("inventories/production/group_vars/all", b""),
    ]));
    assert_eq!(model.refused.len(), 1);
    assert_eq!(problem(&model, VARS), ("F5".to_string(), 1));
    let db = &model.inventories[0].group_vars;
    assert_eq!(db.len(), 2);
}

#[test]
fn p2_5_each_construct_that_the_reader_refuses_refuses_the_file_with_its_line() {
    let cases: [(&str, &str, u32); 14] = [
        ("anchor", "a: &x 1\n", 1),
        ("alias", "a: &x 1\nb: *x\n", 1),
        ("merge key", "a: 1\n<<: {b: 2}\n", 2),
        ("directive", "%YAML 1.1\n---\na: 1\n", 1),
        ("two documents", "a: 1\n---\nb: 2\n", 2),
        ("document end", "a: 1\n...\n", 2),
        ("python tag", "a: !!python/object/apply:os.system [id]\n", 1),
        ("custom tag", "a: !custom x\n", 1),
        ("tag on a map", "a: !unsafe {b: 1}\n", 1),
        ("complex key", "? [a]\n: b\n", 1),
        ("duplicate key", "a: 1\na: 2\n", 2),
        ("tab in the indent", "a:\n\t- b\n", 2),
        ("date key", "2001-12-14: x\n", 1),
        ("syntax", "a: [1, 2\n", 2),
    ];
    for (what, text, line) in cases {
        let model = model(&texts(&[(VARS, text)]));
        let (rule, found) = problem(&model, VARS);
        assert_eq!(rule, "F5", "{what}");
        assert_eq!(found, line, "{what}: {:?}", model.refused);
    }
}

#[test]
fn p2_5_a_text_that_is_valid_json_is_read_as_json_first() {
    let map = texts(&[("inventories/production/group_vars/web.yml", "{\"a\": 1e3, \"b\": [1, 2]}")]);
    let model = model(&map);
    let vars = &model.inventories[0].group_vars[0].vars;
    assert_eq!(vars[0].value.value, Value::Float(1000.0));
    // A name of the form `__ansible_*` in a JSON text is refused, and so is a repeated name.
    for text in ["{\"__ansible_vault\": \"x\"}", "{\"a\": 1, \"a\": 2}", "{\"a\": NaN}"] {
        let model = model_of(text);
        assert_eq!(problem(&model, "inventories/production/group_vars/web.json").0, "F5", "{text}");
    }
}

fn model_of(json: &str) -> FolderModel {
    model(&texts(&[("inventories/production/group_vars/web.json", json)]))
}

#[test]
fn p2_5_the_depth_of_a_yaml_file_has_a_limit() {
    let deep = |levels: usize| format!("{}1{}\n", "[".repeat(levels), "]".repeat(levels));
    let at_limit = model(&texts(&[(VARS, &format!("a: {}", deep(31)))]));
    assert!(at_limit.refused.is_empty(), "{:?}", at_limit.refused);
    let over = model(&texts(&[(VARS, &format!("a: {}", deep(32)))]));
    assert_eq!(problem(&over, VARS).0, "F5");
    assert!(refused_of(&over, VARS).problems[0].title.contains("depth"), "{:?}", over.refused);
}

#[test]
fn p2_5_a_file_that_the_reader_cannot_read_is_not_in_the_model_of_values() {
    let model = model(&texts(&[(VARS, "a: [\n"), ("inventories/production/group_vars/db.yml", "b: 1\n")]));
    assert_eq!(model.inventories[0].group_vars.len(), 1);
    assert_eq!(model.inventories[0].group_vars[0].owner, "db");
}

#[test]
fn p2_5_the_yaml_files_are_the_files_of_part_2_3_only() {
    // A template and an `other` file are not parsed: broken YAML in them is no problem.
    let model = model(&texts(&[
        ("templates/broken.yml", "a: [\n"),
        ("README.yml", "a: [\n"),
        ("roles/app/templates/b.yml", "a: [\n"),
        ("roles/app/files/c.txt", "a: [\n"),
    ]));
    assert!(model.refused.is_empty(), "{:?}", model.refused);
    // A role file with the extension `.yml`, `.yaml` or `.json` is parsed.
    for name in ["x.yml", "x.yaml", "x.json"] {
        let path = format!("roles/app/vars/{name}");
        let model = model_of_one(&path, "a: [\n");
        assert_eq!(problem(&model, &path).0, "F5", "{path}");
    }
    // A file directly in a vars folder is the full name of a group or a host: it is parsed with each name (2.3).
    for path in [
        "inventories/production/group_vars/web.txt",
        "inventories/production/host_vars/web-01.example.test",
        "inventories/production/group_vars/db.prod",
    ] {
        let model = model_of_one(path, "a: [\n");
        assert_eq!(problem(&model, path).0, "F5", "{path}");
    }
    // A file in a folder below the vars folder with another extension is not parsed.
    let model = model_of_one("inventories/production/group_vars/web/notes.txt", "a: [\n");
    assert!(model.refused.is_empty());
}

fn model_of_one(path: &str, text: &str) -> FolderModel {
    model(&texts(&[(path, text)]))
}

#[test]
fn p2_6_a_file_that_starts_with_the_vault_header_is_a_vault_file_with_any_path() {
    let vault = "$ANSIBLE_VAULT;1.1;AES256\n3139\n";
    let map = texts(&[
        ("inventories/production/group_vars/web.yml", vault),
        ("roles/app/tasks/main.yml", vault),
        ("notes.txt", vault),
        ("ansible.cfg", vault),
        ("templates/a.j2", vault),
    ]);
    for entry in map.iter() {
        assert_eq!(entry.class, pupitre_core::folder::model::FileClass::Vault, "{}", entry.path);
    }
    let model = model(&map);
    // A vault file is opaque: no parse, no refusal, and no row of `ansible.cfg`.
    assert!(model.refused.is_empty(), "{:?}", model.refused);
    assert!(model.ansible_cfg.is_empty());
    // The vault file of a group is a vars file with no variable that the model knows.
    let web = &model.inventories[0].group_vars[0];
    assert_eq!(web.owner, "web");
    assert!(web.vars.is_empty());
}

#[test]
fn p2_6_a_vault_file_may_hold_any_text_that_passes_2_4() {
    // The bytes after the header are cipher text. Pupitre never reads inside them.
    let model = model(&texts(&[("secret.txt", "$ANSIBLE_VAULT;1.1;AES256\nthis: [is not YAML\n")]));
    assert!(model.refused.is_empty());
    // The text rules still apply to a vault file.
    let model = self::model(&texts(&[("secret.txt", "$ANSIBLE_VAULT;1.1;AES256\r\n")]));
    assert_eq!(problem(&model, "secret.txt").0, "F5");
}

#[test]
fn p2_6_a_vault_value_is_opaque_and_the_tag_applies_to_a_string_scalar() {
    let text = "token: !vault |\n  $ANSIBLE_VAULT;1.1;AES256\n  3139\nplain: x\n";
    let model = model(&texts(&[(VARS, text)]));
    assert!(model.refused.is_empty());
    let vars = &model.inventories[0].group_vars[0].vars;
    assert_eq!(vars[0].name, "token");
    assert!(matches!(vars[0].value.value, Value::Vault(_)));
    assert_eq!(vars[1].value.value, Value::Str("x".into()));
    for bad in ["a: !vault 5\n", "a: !vault [x]\n", "a: !vault {b: c}\n", "a: !vault\n"] {
        let model = self::model(&texts(&[(VARS, bad)]));
        assert_eq!(problem(&model, VARS).0, "F5", "{bad}");
    }
}

#[test]
fn p2_6_a_vault_value_in_a_hosts_file_is_a_value_of_the_host() {
    let text = "all:\n  hosts:\n    web-01:\n      ansible_password: !vault |\n        $ANSIBLE_VAULT;1.1;AES256\n        3139\n";
    let model = model(&texts(&[("inventories/production/hosts.yml", text)]));
    assert!(model.refused.is_empty(), "{:?}", model.refused);
    assert!(matches!(model.inventories[0].hosts[0].vars[0].value.value, Value::Vault(_)));
}

#[test]
fn p2_6_a_vault_file_cannot_be_a_hosts_file() {
    let vault = "$ANSIBLE_VAULT;1.1;AES256\n3139\n";
    let model = model(&texts(&[("inventories/production/hosts.yml", vault)]));
    assert_eq!(problem(&model, "inventories/production/hosts.yml").0, "F5");
    assert!(model.inventories[0].hosts.is_empty());
}

#[test]
fn p2_6_the_model_never_holds_a_vault_text_in_a_problem() {
    let text = "token: !vault |\n  $ANSIBLE_VAULT;1.1;AES256\n  SECRET-CIPHER\nbad: [\n";
    let model = model(&texts(&[(VARS, text)]));
    let file = refused_of(&model, VARS);
    for problem in &file.problems {
        assert!(!problem.title.contains("SECRET") && !problem.change.contains("SECRET"), "{problem:?}");
    }
}

#[test]
fn p2_7_a_file_above_max_file_bytes_is_refused_with_the_rule_f3() {
    let mut limits = limits();
    limits.max_file_bytes = 1024;
    let big = vec![b'a'; 1025];
    let mut files = FileMap::new(layout());
    add(&mut files, "README.md", &big);
    add(&mut files, "templates/ok.j2", &vec![b'a'; 1024]);
    let model = folder::read(&files, &limits).unwrap();
    assert_eq!(model.refused.len(), 1);
    assert_eq!(problem(&model, "README.md"), ("F3".to_string(), 1));
    assert!(model.refused[0].problems[0].title.contains("1025"));
}

#[test]
fn p2_7_a_file_deeper_than_max_file_depth_is_refused_with_the_rule_f4() {
    let mut limits = limits();
    limits.max_file_depth = 3;
    let mut files = FileMap::new(layout());
    add(&mut files, "a/b/c.txt", b"ok\n");
    add(&mut files, "a/b/c/d.txt", b"deep\n");
    let model = folder::read(&files, &limits).unwrap();
    assert_eq!(model.refused.len(), 1);
    assert_eq!(problem(&model, "a/b/c/d.txt"), ("F4".to_string(), 1));
}

#[test]
fn p2_7_an_inventory_folder_with_a_name_outside_2_1_refuses_its_files_with_the_rule_f4() {
    let model = model(&texts(&[
        ("inventories/_hidden/hosts.yml", "all:\n  hosts: {}\n"),
        ("inventories/a+b/group_vars/x.yml", "a: 1\n"),
        ("inventories/good/hosts.yml", "all:\n  hosts: {}\n"),
    ]));
    assert_eq!(model.inventories.len(), 1);
    assert_eq!(model.inventories[0].name.as_str(), "good");
    assert_eq!(model.refused.len(), 2);
    assert_eq!(problem(&model, "inventories/_hidden/hosts.yml").0, "F4");
    assert_eq!(problem(&model, "inventories/a+b/group_vars/x.yml").0, "F4");
}

#[test]
fn p2_7_an_inventory_with_more_than_one_hosts_file_refuses_each_of_them() {
    let hosts = "all:\n  hosts:\n    web-01:\n";
    let model = model(&texts(&[
        ("inventories/production/hosts.yml", hosts),
        ("inventories/production/hosts.ini", "web-01\n"),
        ("inventories/production/hosts", "web-02\n"),
        ("inventories/staging/hosts.yaml", hosts),
    ]));
    let production = &model.inventories[0];
    assert_eq!(production.name.as_str(), "production");
    assert!(production.hosts_file.is_none() && production.format.is_none());
    assert!(production.hosts.is_empty() && production.groups.is_empty());
    let paths: Vec<&str> = model.refused.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(
        paths,
        ["inventories/production/hosts", "inventories/production/hosts.ini", "inventories/production/hosts.yml"]
    );
    for file in &model.refused {
        assert_eq!(file.problems[0].rule, "F5");
    }
    // The other inventory is not blocked.
    assert_eq!(model.inventories[1].hosts.len(), 1);
}

#[test]
fn p2_7_a_refused_hosts_file_keeps_its_place_in_the_inventory() {
    let model = model(&texts(&[("inventories/production/hosts.yml", "all: [\n")]));
    let production = &model.inventories[0];
    assert_eq!(production.hosts_file.as_ref().unwrap().as_str(), "inventories/production/hosts.yml");
    assert!(production.hosts.is_empty());
    assert_eq!(problem(&model, "inventories/production/hosts.yml").0, "F5");
}

#[test]
fn p2_7_the_refused_files_are_in_the_byte_order_of_their_paths_with_the_problems_by_line() {
    let model = model(&texts(&[("z.txt", "a\u{0}\n"), ("a.txt", "b\u{0}\n"), ("m.txt", "ok\n")]));
    let paths: Vec<&str> = model.refused.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(paths, ["a.txt", "z.txt"]);
}

#[test]
fn p2_7_a_refused_playbook_is_in_no_list_and_a_refused_file_has_no_stale_mark() {
    let model = model(&texts(&[("playbooks/a.yml", "- [\n"), ("playbooks/b.yml", "- hosts: all\n")]));
    assert_eq!(model.playbooks.len(), 1);
    assert_eq!(model.playbooks[0].path.as_str(), "playbooks/b.yml");
    assert!(!model.refused[0].stale);
}

#[test]
fn p2_7_a_problem_names_a_fixed_text_and_never_a_value_of_the_file() {
    let secret = "SECRET-VALUE-1234";
    for (path, text) in [
        (VARS, format!("a: {secret}: [\n")),
        ("inventories/production/hosts.ini", format!("[web]\n{secret}[1:2]\n")),
        ("ansible.cfg", format!("{secret}\n")),
        ("inventories/production/hosts.yml", format!("all:\n  extra_{secret}: 1\n")),
    ] {
        let model = model(&texts(&[(path, &text)]));
        let file = refused_of(&model, path);
        for problem in &file.problems {
            let all = format!("{} {} {}", problem.title, problem.change, problem.rule);
            assert!(!all.contains(secret), "{path}: {all}");
        }
    }
}
