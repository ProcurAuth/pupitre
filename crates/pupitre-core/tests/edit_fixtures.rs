// SPDX-License-Identifier: MIT OR Apache-2.0
//! The round trip of 8.12 (row Value edit) on the files of `tests/fixtures/edit/`: each value of
//! each file changes, and only the line of that value changes. Then the value changes back.
mod edit_support;

use std::path::Path;

use edit_support::*;
use pupitre_core::edit::{EditTarget, PathStep};
use pupitre_core::folder::model::{FileClass, FileEntry, FileMap, RelPath};
use pupitre_core::folder::{self, FolderModel};
use pupitre_core::json::Json;
use pupitre_core::yaml::{self, Node, Value};

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/edit").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The scalars of a tree with their paths.
fn scalars(node: &Node, path: &mut Vec<PathStep>, out: &mut Vec<(Vec<PathStep>, Node)>) {
    match &node.value {
        Value::Map(pairs) => {
            for (key, value) in pairs {
                path.push(PathStep::Key(key.as_str().expect("a text key").to_string()));
                scalars(value, path, out);
                path.pop();
            }
        }
        Value::Seq(items) => {
            for (i, item) in items.iter().enumerate() {
                path.push(PathStep::Index(u32::try_from(i).unwrap()));
                scalars(item, path, out);
                path.pop();
            }
        }
        Value::Float(_) | Value::Timestamp(_) | Value::Vault(_) => {}
        _ => out.push((path.clone(), node.clone())),
    }
}

fn changed_value(node: &Node) -> Option<Json> {
    Some(match &node.value {
        Value::Int(i) => Json::Int(i64::try_from(*i).unwrap() + 1),
        Value::Bool(b) => Json::Bool(!b),
        Value::Null => Json::Int(1),
        Value::Str(s) if s.contains("{{") => return None,
        Value::Str(s) => Json::Str(format!("{s} v2")),
        _ => return None,
    })
}

fn original_value(node: &Node) -> Json {
    match &node.value {
        Value::Int(i) => Json::Int(i64::try_from(*i).unwrap()),
        Value::Bool(b) => Json::Bool(*b),
        Value::Null => Json::Null,
        Value::Str(s) => Json::Str(s.clone()),
        _ => unreachable!(),
    }
}

fn round_trip_yaml(name: &str, class: FileClass) -> usize {
    let text = fixture(name);
    let tree = yaml::read(&text, 32).unwrap_or_else(|e| panic!("{name}: {e}"));
    let mut leaves = Vec::new();
    scalars(&tree, &mut Vec::new(), &mut leaves);
    let before_lines: Vec<&str> = text.lines().collect();
    let mut count = 0;
    for (path, node) in leaves {
        let Some(new) = changed_value(&node) else { continue };
        let req = with_etag(&text, request(EditTarget::YamlPath(path.clone()), new.clone()));
        let after = written(run(Some(&text), class, &req));
        // Only the line of the value changes.
        let after_lines: Vec<&str> = after.lines().collect();
        assert_eq!(before_lines.len(), after_lines.len(), "{name} {path:?}");
        let differing: Vec<usize> = (0..before_lines.len()).filter(|i| before_lines[*i] != after_lines[*i]).collect();
        assert_eq!(differing, vec![usize::try_from(node.line).unwrap() - 1], "{name} {path:?}");
        // The tree has the new value and nothing else changed.
        let after_tree = yaml::read(&after, 32).unwrap();
        assert_eq!(dump(&after_tree), dump_with(&tree, &path, &json_dump(&new)), "{name} {path:?}");
        // The value changes back: the tree is the first tree.
        let back = with_etag(&after, request(EditTarget::YamlPath(path.clone()), original_value(&node)));
        let restored = written(run(Some(&after), class, &back));
        let restored_tree = yaml::read(&restored, 32).unwrap();
        assert_eq!(dump(&restored_tree), dump(&tree), "{name} {path:?} back");
        count += 1;
    }
    count
}

#[test]
fn p2_13_each_value_of_the_yaml_fixtures_changes_in_its_own_line_and_changes_back() {
    let mut count = 0;
    count += round_trip_yaml("inventories/production/group_vars/all.yml", FileClass::GroupVars);
    count += round_trip_yaml("inventories/production/host_vars/web-01.yml", FileClass::HostVars);
    count += round_trip_yaml("inventories/staging/hosts.yml", FileClass::Inventory);
    count += round_trip_yaml("playbooks/site.yml", FileClass::Playbook);
    assert!(count >= 30, "{count} values");
}

fn model_of(path: &str, text: &str) -> FolderModel {
    let mut map = FileMap::new(layout());
    let rel = RelPath::parse(path, 12).unwrap();
    let class = folder::classify(&rel, text.as_bytes(), &layout());
    map.insert(FileEntry::new(rel, text.as_bytes().to_vec(), class));
    let model = folder::read(&map, &limits()).unwrap();
    assert!(model.refused.is_empty(), "{:?}", model.refused);
    model
}

#[test]
fn p2_13_each_variable_of_the_ini_fixture_changes_in_its_own_line() {
    let text = fixture("inventories/production/hosts.ini");
    let model = model_of("inventories/production/hosts.ini", &text);
    let inventory = &model.inventories[0];
    let before_lines: Vec<&str> = text.lines().collect();
    let mut count = 0;
    let mut targets: Vec<(EditTarget, Node)> = Vec::new();
    for h in &inventory.hosts {
        for v in &h.vars {
            targets.push((EditTarget::IniHostVar { host: h.name.clone(), name: v.name.clone() }, v.value.clone()));
        }
    }
    for g in &inventory.groups {
        for v in &g.vars {
            targets.push((EditTarget::IniGroupVar { group: g.name.clone(), name: v.name.clone() }, v.value.clone()));
        }
    }
    for (target, node) in targets {
        let Some(new) = changed_value(&node) else { continue };
        let req = with_etag(&text, request(target.clone(), new.clone()));
        let after = written(run(Some(&text), FileClass::Inventory, &req));
        let after_lines: Vec<&str> = after.lines().collect();
        assert_eq!(before_lines.len(), after_lines.len(), "{target:?}");
        let differing: Vec<usize> = (0..before_lines.len()).filter(|i| before_lines[*i] != after_lines[*i]).collect();
        assert_eq!(differing, vec![usize::try_from(node.line).unwrap() - 1], "{target:?}");
        // The folder reader gives the new value.
        let again = model_of("inventories/production/hosts.ini", &after);
        let inv = &again.inventories[0];
        let var = match &target {
            EditTarget::IniHostVar { host, name } => inv
                .hosts
                .iter()
                .find(|h| h.name == *host)
                .unwrap()
                .vars
                .iter()
                .find(|v| v.name == *name)
                .unwrap()
                .value
                .clone(),
            EditTarget::IniGroupVar { group, name } => inv
                .groups
                .iter()
                .find(|g| g.name == *group)
                .unwrap()
                .vars
                .iter()
                .find(|v| v.name == *name)
                .unwrap()
                .value
                .clone(),
            _ => unreachable!(),
        };
        assert_eq!(json_dump_of(&var), json_dump(&new), "{target:?}");
        // The value changes back.
        let back = with_etag(&after, request(target.clone(), original_value(&node)));
        let restored = written(run(Some(&after), FileClass::Inventory, &back));
        assert_eq!(restored.lines().count(), before_lines.len(), "{target:?} back");
        count += 1;
    }
    assert!(count >= 10, "{count} variables");
}

fn json_dump_of(node: &Node) -> String {
    dump(node)
}

#[test]
fn p2_13_each_row_of_the_cfg_fixture_changes_in_its_own_line_and_keeps_its_comment() {
    let text = fixture("ansible.cfg");
    let model = model_of("ansible.cfg", &text);
    let before_lines: Vec<&str> = text.lines().collect();
    assert!(model.ansible_cfg.len() >= 8);
    for row in &model.ansible_cfg {
        let new = Json::Str(format!("{}x", row.value));
        let target = EditTarget::CfgKey { section: row.section.clone(), key: row.key.clone() };
        let after = written(run(Some(&text), FileClass::AnsibleCfg, &with_etag(&text, request(target.clone(), new))));
        let after_lines: Vec<&str> = after.lines().collect();
        assert_eq!(before_lines.len(), after_lines.len(), "{row:?}");
        let differing: Vec<usize> = (0..before_lines.len()).filter(|i| before_lines[*i] != after_lines[*i]).collect();
        assert_eq!(differing, vec![usize::try_from(row.line).unwrap() - 1], "{row:?}");
        if before_lines[usize::try_from(row.line).unwrap() - 1].ends_with("; parallel hosts") {
            assert!(
                after_lines[usize::try_from(row.line).unwrap() - 1].ends_with("x            ; parallel hosts"),
                "{after}"
            );
        }
        // The value changes back.
        let back = EditTarget::CfgKey { section: row.section.clone(), key: row.key.clone() };
        let restored = written(run(
            Some(&after),
            FileClass::AnsibleCfg,
            &with_etag(&after, request(back, Json::Str(row.value.clone()))),
        ));
        assert_eq!(restored, text, "{row:?}");
    }
}

#[test]
fn p2_13_a_new_host_in_each_hosts_fixture_reads_back() {
    for (path, class_group) in [("inventories/production/hosts.ini", "web"), ("inventories/staging/hosts.yml", "db")] {
        let text = fixture(path);
        let target = EditTarget::NewHost { group: group(class_group), host: host("new-01") };
        let after = written(run(Some(&text), FileClass::Inventory, &request(target, Json::Null)));
        let model = model_of(path, &after);
        let found = model.inventories[0].hosts.iter().find(|h| h.name.as_str() == "new-01").expect("the host exists");
        assert_eq!(found.groups.iter().map(|g| g.as_str()).collect::<Vec<_>>(), [class_group]);
        assert_eq!(after.lines().count(), text.lines().count() + 1);
    }
}
