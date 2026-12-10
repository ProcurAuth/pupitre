// SPDX-License-Identifier: MIT OR Apache-2.0
//! 10.14, 10.25 (Write targets): each row of the table of 10.14 with a fixture, and the result of the edit.

mod sources_support;

use pupitre_core::edit::{EditOutcome, EditRequest, EditTarget, PathStep, edit_value_at};
use pupitre_core::folder::model::{FileClass, HostName};
use pupitre_core::json::Json;
use pupitre_core::plan::run_vars::run_vars;
use pupitre_core::plan::testkit::play;
use pupitre_core::plan::types::{RunVar, SetSource, WriteTarget};
use pupitre_core::plan::write_target::{Spot, TargetError, write_target};
use sources_support::{Fixture, fixture, host, limits, set, text};

const HOSTS: &str = "\
all:
  children:
    web:
      hosts:
        web-01:
          app_port: 9001
        web-02: {}
        web-03: {}
";

const PLAYBOOK: &str = "\
---
- name: Deploy
  hosts: web
  vars:
    app_name: demo
    app_template: \"{{ x }}\"
  vars_prompt:
    - name: release
      prompt: Release
      default: v1
    - name: tag
      prompt: Tag
  roles:
    - role: app
";

const SPECS: &str =
    "---\nargument_specs:\n  main:\n    options:\n      app_needed:\n        type: str\n        required: true\n";

fn build() -> Fixture {
    fixture(
        &[
            ("inventories/production/hosts.yml", HOSTS),
            ("inventories/production/host_vars/web-02.yml", "app_mode: fast\n"),
            ("inventories/production/host_vars/web-03/a.yml", "other: 1\n"),
            ("inventories/production/host_vars/web-03/b.yml", "app_color: red\n"),
            ("inventories/production/group_vars/web.yml", "app_group: g\n"),
            ("playbooks/site.yml", PLAYBOOK),
            ("roles/app/meta/argument_specs.yml", SPECS),
            ("roles/app/defaults/main.yml", "app_port: 80\n"),
            ("ansible.cfg", "[defaults]\nforks = 5\n"),
        ],
        vec![play(1, "web", vec![])],
        vec![set(1, SetSource::RoleDefault, "roles/app/defaults/main.yml", &[("app_port", 1, "80")])],
    )
}

fn var<'a>(vars: &'a [RunVar], name: &str) -> &'a RunVar {
    vars.iter().find(|v| v.name == name).unwrap()
}

fn target(f: &Fixture, spot: Spot<'_>) -> Result<WriteTarget, TargetError> {
    write_target(&f.outline, &f.model, &f.files, &f.inventory, spot)
}

fn steps(keys: &[&str]) -> Vec<PathStep> {
    keys.iter().map(|k| k.parse::<u32>().map_or_else(|_| PathStep::Key((*k).to_string()), PathStep::Index)).collect()
}

/// Apply the write target to the file of the fixture and give the new text.
fn apply(f: &Fixture, wt: &WriteTarget, new: Json) -> String {
    let current = f.files.get(&wt.file);
    let class = current.map_or(FileClass::HostVars, |e| e.class);
    let etag = current.map(|e| pupitre_core::etag::Etag::of(&e.bytes));
    let request = EditRequest { target: wt.target.clone(), new, expected: None, etag };
    match edit_value_at(&wt.file, current.map(|e| e.bytes.as_slice()), None, class, &request, &limits()) {
        Ok(EditOutcome::Written { bytes, .. }) => String::from_utf8(bytes).unwrap(),
        other => panic!("{wt:?}: {other:?}"),
    }
}

/// 10.14: a `play` variable is written on its line, a `prompt` variable at the `default:` of its entry
/// (added when the entry has none), and a `spec` variable in the `vars:` of the first play.
#[test]
fn p10_14_the_run_tab_rows() {
    let f = build();
    let vars = run_vars(&f.outline, &f.model, &f.files, &f.inventory, &[]);
    let name = target(&f, Spot::RunVar(var(&vars, "app_name"))).unwrap();
    assert_eq!(name.file.as_str(), "playbooks/site.yml");
    assert_eq!(name.target, EditTarget::YamlPath(steps(&["0", "vars", "app_name"])));
    let text_after = apply(&f, &name, text("changed"));
    assert!(text_after.contains("    app_name: changed\n"), "{text_after}");
    assert!(text_after.contains("app_template"));

    let release = target(&f, Spot::RunVar(var(&vars, "release"))).unwrap();
    assert_eq!(release.target, EditTarget::YamlPath(steps(&["0", "vars_prompt", "0", "default"])));
    assert!(apply(&f, &release, text("v2")).contains("default: v2"));
    // An entry with no `default:` gets one.
    let tag = target(&f, Spot::RunVar(var(&vars, "tag"))).unwrap();
    assert_eq!(tag.target, EditTarget::YamlPath(steps(&["0", "vars_prompt", "1", "default"])));
    let after = apply(&f, &tag, text("t1"));
    assert!(after.contains("default: t1"), "{after}");

    let needed = target(&f, Spot::RunVar(var(&vars, "app_needed"))).unwrap();
    assert_eq!(needed.target, EditTarget::YamlPath(steps(&["0", "vars", "app_needed"])));
    assert!(apply(&f, &needed, text("x")).contains("app_needed: x"));
}

/// 10.14, 10.12: a read only Run variable has no write target.
#[test]
fn p10_14_a_read_only_variable_has_no_target() {
    let f = build();
    let vars = run_vars(&f.outline, &f.model, &f.files, &f.inventory, &[]);
    assert!(var(&vars, "app_template").read_only);
    assert!(matches!(target(&f, Spot::RunVar(var(&vars, "app_template"))), Err(TargetError::Unsupported(_))));
}

/// 10.14: a cell of the Hosts tab writes to the host layer that defines the value: the hosts file, a file
/// `host_vars/<host>.yml`, or a file of the folder `host_vars/<host>/`.
#[test]
fn p10_14_a_hosts_cell_writes_to_the_host_layer_that_defines_the_value() {
    let f = build();
    let inline = target(&f, Spot::HostCell { host: &host("web-01"), name: "app_port" }).unwrap();
    assert_eq!(inline.file.as_str(), "inventories/production/hosts.yml");
    assert_eq!(inline.target, EditTarget::YamlPath(steps(&["all", "children", "web", "hosts", "web-01", "app_port"])));
    assert!(apply(&f, &inline, Json::Int(9002)).contains("app_port: 9002"));

    let file = target(&f, Spot::HostCell { host: &host("web-02"), name: "app_mode" }).unwrap();
    assert_eq!(file.file.as_str(), "inventories/production/host_vars/web-02.yml");
    assert_eq!(file.target, EditTarget::YamlPath(steps(&["app_mode"])));
    assert_eq!(apply(&f, &file, text("slow")), "app_mode: slow\n");

    let folder = target(&f, Spot::HostCell { host: &host("web-03"), name: "app_color" }).unwrap();
    assert_eq!(folder.file.as_str(), "inventories/production/host_vars/web-03/b.yml");
    assert_eq!(apply(&f, &folder, text("blue")), "app_color: blue\n");
}

/// 10.14: when no host layer defines the value, the write adds a line to `host_vars/<host>.yml`. A host that
/// has a folder `host_vars/<host>/` and no file that defines the name has no target.
#[test]
fn p10_14_a_new_value_goes_to_the_host_vars_file() {
    let f = build();
    let wt = target(&f, Spot::HostCell { host: &host("web-02"), name: "app_port" }).unwrap();
    assert_eq!(wt.file.as_str(), "inventories/production/host_vars/web-02.yml");
    assert_eq!(wt.target, EditTarget::YamlPath(steps(&["app_port"])));
    assert_eq!(apply(&f, &wt, Json::Int(81)), "app_mode: fast\napp_port: 81\n");
    // A host with no file at all gets a new file.
    let new = target(&f, Spot::HostCell { host: &host("web-01"), name: "app_new" }).unwrap();
    assert_eq!(new.file.as_str(), "inventories/production/host_vars/web-01.yml");
    assert_eq!(apply(&f, &new, text("v")), "app_new: v\n");
    // The folder of web-03 shadows a file `web-03.yml`.
    assert!(matches!(
        target(&f, Spot::HostCell { host: &host("web-03"), name: "app_new" }),
        Err(TargetError::Unsupported(_))
    ));
}

/// 10.14: the Details tab writes to the file where the variable wins for the host of the view.
#[test]
fn p10_14_the_details_variable_goes_to_the_file_where_it_wins() {
    let f = build();
    let sets = [1u32];
    let h: HostName = host("web-01");
    let wins_in_hosts_file = target(&f, Spot::DetailsVariable { host: &h, name: "app_port", sets: &sets }).unwrap();
    assert_eq!(wins_in_hosts_file.file.as_str(), "inventories/production/hosts.yml");
    // For web-02 the role default wins: the file is the file of the role.
    let w2 = host("web-02");
    let role = target(&f, Spot::DetailsVariable { host: &w2, name: "app_port", sets: &sets }).unwrap();
    assert_eq!(role.file.as_str(), "roles/app/defaults/main.yml");
    assert_eq!(role.target, EditTarget::YamlPath(steps(&["app_port"])));
    // The group file wins for `app_group`.
    let group = target(&f, Spot::DetailsVariable { host: &w2, name: "app_group", sets: &sets }).unwrap();
    assert_eq!(group.file.as_str(), "inventories/production/group_vars/web.yml");
    assert!(matches!(
        target(&f, Spot::DetailsVariable { host: &w2, name: "no_such_name", sets: &sets }),
        Err(TargetError::Unsupported(_))
    ));
}

/// 10.14: an option of the Ansible options block is written to `ansible.cfg`.
#[test]
fn p10_14_an_option_goes_to_ansible_cfg() {
    let f = build();
    let wt = target(&f, Spot::Option { section: "defaults", key: "forks" }).unwrap();
    assert_eq!(wt.file.as_str(), "ansible.cfg");
    assert_eq!(wt.target, EditTarget::CfgKey { section: "defaults".to_string(), key: "forks".to_string() });
    assert!(apply(&f, &wt, text("9")).contains("forks = 9"));
}

/// 10.14, 2.13: with an INI hosts file the cell of a host writes an INI host variable, and a group variable
/// writes an INI group variable.
#[test]
fn p10_14_an_ini_hosts_file_gives_the_ini_forms() {
    let ini = "[web]\nweb-01 app_port=9001\nweb-02\n\n[web:vars]\napp_name=demo\n";
    let f = fixture(
        &[("inventories/production/hosts", ini), ("playbooks/site.yml", "---\n- hosts: web\n  tasks: []\n")],
        vec![play(1, "web", vec![])],
        vec![],
    );
    let h = host("web-01");
    let wt = target(&f, Spot::HostCell { host: &h, name: "app_port" }).unwrap();
    assert_eq!(wt.file.as_str(), "inventories/production/hosts");
    assert_eq!(wt.target, EditTarget::IniHostVar { host: h.clone(), name: "app_port".to_string() });
    assert!(apply(&f, &wt, Json::Int(9002)).contains("web-01 app_port=9002"));
    let group = target(&f, Spot::DetailsVariable { host: &h, name: "app_name", sets: &[] }).unwrap();
    assert!(matches!(group.target, EditTarget::IniGroupVar { .. }), "{group:?}");
}
