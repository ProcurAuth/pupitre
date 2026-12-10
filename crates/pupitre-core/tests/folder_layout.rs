// SPDX-License-Identifier: MIT OR Apache-2.0
//! The layout of an Ansible folder (2.2) and the classes of a file (2.3), on the fixture
//! `tests/fixtures/folder/full`.

mod folder_support;

use folder_support::{layout, limits, load, model, names, texts};
use pupitre_core::folder::model::{FileClass, HostsFormat, RelPath};
use pupitre_core::folder::{self};
use pupitre_core::yaml::Value;

fn class_of(map: &pupitre_core::folder::model::FileMap, path: &str) -> FileClass {
    map.get(&RelPath::parse(path, 16).unwrap()).unwrap().class
}

#[test]
fn p2_3_the_fixture_files_have_their_classes() {
    let map = load("full");
    assert_eq!(class_of(&map, "ansible.cfg"), FileClass::AnsibleCfg);
    assert_eq!(class_of(&map, "inventories/production/hosts.yml"), FileClass::Inventory);
    assert_eq!(class_of(&map, "inventories/staging/hosts.ini"), FileClass::Inventory);
    assert_eq!(class_of(&map, "inventories/production/group_vars/web.yml"), FileClass::GroupVars);
    assert_eq!(class_of(&map, "inventories/production/group_vars/db/main.yml"), FileClass::GroupVars);
    assert_eq!(class_of(&map, "inventories/production/group_vars/db/secrets.yml"), FileClass::Vault);
    assert_eq!(class_of(&map, "inventories/production/host_vars/web-01.example.test.yml"), FileClass::HostVars);
    assert_eq!(class_of(&map, "playbooks/site.yml"), FileClass::Playbook);
    assert_eq!(class_of(&map, "roles/app/tasks/main.yml"), FileClass::Role);
    assert_eq!(class_of(&map, "roles/app/templates/app.conf.j2"), FileClass::Template);
    assert_eq!(class_of(&map, "templates/motd.j2"), FileClass::Template);
    assert_eq!(class_of(&map, "README.md"), FileClass::Other);
    assert_eq!(folder::classify(&RelPath::parse("README.md", 16).unwrap(), b"", &layout()), FileClass::Other);
}

#[test]
fn p2_2_the_inventories_are_the_folders_below_inventories_dir_in_the_order_of_their_names() {
    let model = model(&load("full"));
    assert_eq!(
        names(&model.inventories.iter().map(|i| i.name.clone()).collect::<Vec<_>>()),
        ["production", "spare", "staging"]
    );
    let production = &model.inventories[0];
    assert_eq!(production.hosts_file.as_ref().unwrap().as_str(), "inventories/production/hosts.yml");
    assert_eq!(production.format, Some(HostsFormat::Yaml));
    let staging = &model.inventories[2];
    assert_eq!(staging.hosts_file.as_ref().unwrap().as_str(), "inventories/staging/hosts.ini");
    assert_eq!(staging.format, Some(HostsFormat::Ini));
}

#[test]
fn p2_2_an_inventory_with_no_hosts_file_has_no_host_and_no_group() {
    let model = model(&load("full"));
    let spare = &model.inventories[1];
    assert_eq!(spare.name.as_str(), "spare");
    assert!(spare.hosts_file.is_none() && spare.format.is_none());
    assert!(spare.hosts.is_empty() && spare.groups.is_empty());
    assert_eq!(spare.group_vars.len(), 1);
    assert_eq!(spare.group_vars[0].owner, "all");
}

#[test]
fn p2_2_a_yaml_hosts_file_gives_the_hosts_the_groups_and_the_children() {
    let model = model(&load("full"));
    let production = &model.inventories[0];
    let hosts: Vec<String> = production.hosts.iter().map(|h| h.name.to_string()).collect();
    assert_eq!(hosts, ["web-01.example.test", "web-02.example.test", "db-01.example.test", "db-02.example.test"]);
    let groups: Vec<String> = production.groups.iter().map(|g| g.name.to_string()).collect();
    assert_eq!(groups, ["all", "ungrouped", "web", "db", "db_replica"]);
    let db = production.groups.iter().find(|g| g.name.as_str() == "db").unwrap();
    assert_eq!(names(&db.children), ["db_replica"]);
    assert_eq!(names(&db.hosts), ["db-01.example.test"]);
    assert_eq!(production.groups[0].vars[0].name, "region");
    let web01 = &production.hosts[0];
    assert_eq!(names(&web01.groups), ["web"]);
    assert_eq!(web01.vars[0].name, "ansible_host");
    assert_eq!(web01.vars[0].value.value, Value::Str("192.0.2.11".into()));
    assert_eq!(web01.vars[0].line, 9);
    assert_eq!(web01.line, 8);
}

#[test]
fn p2_2_an_ini_hosts_file_gives_hosts_groups_children_and_typed_values() {
    let model = model(&load("full"));
    let staging = &model.inventories[2];
    let hosts: Vec<String> = staging.hosts.iter().map(|h| h.name.to_string()).collect();
    assert_eq!(hosts, ["solo", "web-s1", "web-s2", "db-s1"]);
    assert_eq!(names(&staging.hosts[0].groups), ["ungrouped"]);
    let web_s1 = &staging.hosts[1];
    assert_eq!(web_s1.line, 5);
    let vars: Vec<(&str, &Value)> = web_s1.vars.iter().map(|v| (v.name.as_str(), &v.value.value)).collect();
    assert_eq!(
        vars,
        [("ansible_port", &Value::Int(2222)), ("note", &Value::Str("two words".into())), ("retries", &Value::Int(3)),]
    );
    let db = staging.groups.iter().find(|g| g.name.as_str() == "db").unwrap();
    assert_eq!(names(&db.children), ["primary"]);
    assert_eq!(db.vars[0].name, "db_port");
    assert_eq!(db.vars[0].value.value, Value::Int(5432));
    assert_eq!(db.line, 8);
}

#[test]
fn p2_2_group_vars_and_host_vars_name_their_group_or_host() {
    let model = model(&load("full"));
    let production = &model.inventories[0];
    let owners: Vec<(&str, &str)> = production.group_vars.iter().map(|f| (f.path.as_str(), f.owner.as_str())).collect();
    assert_eq!(
        owners,
        [
            ("inventories/production/group_vars/all.yml", "all"),
            ("inventories/production/group_vars/db/main.yml", "db"),
            ("inventories/production/group_vars/db/secrets.yml", "db"),
            ("inventories/production/group_vars/web.txt", "web.txt"),
            ("inventories/production/group_vars/web.yml", "web"),
        ]
    );
    // The file `web.txt` is directly in `group_vars`: its name is the full name of a group, as `db.prod` is
    // (2.2). The loader of Ansible tries the full name first.
    assert_eq!(production.host_vars.len(), 1);
    assert_eq!(production.host_vars[0].owner, "web-01.example.test");
    assert_eq!(production.host_vars[0].vars[0].name, "http_port");
    assert_eq!(production.host_vars[0].vars[0].value.value, Value::Int(9090));
    let web = production.group_vars.iter().find(|f| f.owner == "web").unwrap();
    assert_eq!(web.vars.iter().map(|v| (v.name.as_str(), v.line)).collect::<Vec<_>>(), [("http_port", 2), ("motd", 3)]);
}

#[test]
fn p2_2_a_playbook_is_a_yaml_list_below_playbooks_dir() {
    let model = model(&load("full"));
    let playbooks: Vec<(&str, u32)> = model.playbooks.iter().map(|p| (p.path.as_str(), p.plays)).collect();
    // `playbooks/vars/notes.yml` is a mapping: it is a file of the class `playbook` and no playbook.
    assert_eq!(playbooks, [("playbooks/site.yml", 2), ("playbooks/sub/deploy.yaml", 1)]);
}

#[test]
fn p2_2_a_role_is_a_folder_below_roles() {
    let model = model(&load("full"));
    assert_eq!(model.roles.len(), 1);
    assert_eq!(model.roles[0].name, "app");
    let files: Vec<&str> = model.roles[0].files.iter().map(RelPath::as_str).collect();
    assert_eq!(files, ["roles/app/defaults/main.yml", "roles/app/tasks/main.yml", "roles/app/templates/app.conf.j2"]);
}

#[test]
fn p2_2_the_rows_of_ansible_cfg_have_a_section_a_key_a_value_and_a_line() {
    let model = model(&load("full"));
    let rows: Vec<(&str, &str, &str, u32)> =
        model.ansible_cfg.iter().map(|r| (r.section.as_str(), r.key.as_str(), r.value.as_str(), r.line)).collect();
    assert_eq!(
        rows,
        [
            ("defaults", "forks", "5", 3),
            ("defaults", "remote_user", "deploy", 4),
            ("defaults", "host_key_checking", "True", 5),
            ("ssh_connection", "pipelining", "True", 8),
        ]
    );
}

#[test]
fn p2_2_a_path_of_excluded_dirs_is_never_read_and_never_refused() {
    let map = load("full");
    assert!(map.get(&RelPath::parse("secrets/never-read.yml", 16).unwrap()).is_some());
    let model = model(&map);
    assert!(model.refused.is_empty(), "{:?}", model.refused);
}

#[test]
fn p2_2_the_fixture_has_no_refused_file() {
    assert!(model(&load("full")).refused.is_empty());
}

#[test]
fn p2_2_an_empty_volume_has_an_empty_model() {
    let model = folder::read(&texts(&[]), &limits()).unwrap();
    let empty = pupitre_core::folder::FolderModel { max_yaml_depth: 32, ..Default::default() };
    assert_eq!(model, empty);
}

#[test]
fn p2_2_the_files_that_part_two_does_not_name_are_in_no_list() {
    let map = texts(&[("README.md", "text\n"), ("misc/data.bin", "x\n"), ("templates/a.j2", "{{ x }}\n")]);
    let model = model(&map);
    assert!(model.inventories.is_empty() && model.playbooks.is_empty() && model.roles.is_empty());
    assert!(model.ansible_cfg.is_empty() && model.refused.is_empty());
}

#[test]
fn p2_2_the_model_is_the_same_for_the_same_files() {
    assert_eq!(model(&load("full")), model(&load("full")));
}

#[test]
fn p2_2_the_reader_gives_the_class_again_and_ignores_a_wrong_class_of_an_entry() {
    use pupitre_core::folder::model::{FileEntry, FileMap};
    let mut map = FileMap::new(layout());
    let path = RelPath::parse("playbooks/site.yml", 16).unwrap();
    map.insert(FileEntry::new(path, b"---\n- hosts: all\n".to_vec(), FileClass::Other));
    assert_eq!(model(&map).playbooks.len(), 1);
}
