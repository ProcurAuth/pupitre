// SPDX-License-Identifier: MIT OR Apache-2.0
//! 10.12, 10.13, 10.24, 10.25: the Run variables of the first play, each rule of `read_only`, the types,
//! the description, `vars_prompt`, the `spec` variables and the host mark.

mod sources_support;

use pupitre_core::json::Json;
use pupitre_core::plan::run_vars;
use pupitre_core::plan::testkit::play;
use pupitre_core::plan::types::{RunVar, RunVarKind, VarType};
use sources_support::{HOSTS, HOSTS_PATH, fixture, hosts, set, text};

const PLAYBOOK: &str = "\
---
- name: Deploy
  hosts: web
  vars:
    # The port of the service.
    app_port: 8080
    app_name: demo
    app_debug: true
    app_ratio: 0.5
    app_limits:
      max: 3
    app_list: [a, b]
    app_matrix:
      - [1, 2]
    app_template: \"{{ app_name }}-x\"
    app_secret: !vault |
      $ANSIBLE_VAULT;1.1;AES256
      3630
    ansible_user: root
  vars_prompt:
    - name: release
      prompt: Release to deploy
      default: v1
    - name: pass
      prompt: Password
      private: true
      encrypt: sha512_crypt
    - name: again
      prompt: Again
      confirm: true
  roles:
    - role: app
      app_given: 1
";

const SPECS: &str = "\
---
argument_specs:
  main:
    options:
      app_given:
        type: int
        required: true
      app_needed:
        type: str
        required: true
        description: The name of the thing.
      app_count:
        type: int
        required: true
      app_flag:
        type: bool
        required: true
      app_items:
        type: list
        required: true
      app_tree:
        type: dict
        required: true
      app_weird:
        type: raw
        required: true
      app_optional:
        type: str
        required: false
      app_defaulted:
        type: str
        required: true
        default: x
";

fn vars() -> Vec<RunVar> {
    let f = fixture(
        &[(HOSTS_PATH, HOSTS), ("playbooks/site.yml", PLAYBOOK), ("roles/app/meta/argument_specs.yml", SPECS)],
        vec![play(1, "web", vec![])],
        vec![],
    );
    run_vars(&f.outline, &f.model, &f.files, &f.inventory, &[])
}

fn get<'a>(vars: &'a [RunVar], name: &str) -> &'a RunVar {
    vars.iter().find(|v| v.name == name).unwrap_or_else(|| panic!("no variable {name}"))
}

/// 10.12: the type comes from the YAML value, and the value and the description come from the file.
#[test]
fn p10_12_a_play_variable_has_its_type_value_place_and_description() {
    let v = vars();
    let port = get(&v, "app_port");
    assert_eq!(port.kind, RunVarKind::Play);
    assert_eq!(port.var_type, VarType::Integer);
    assert_eq!(port.value, Some(Json::Int(8080)));
    assert_eq!(port.description.as_deref(), Some("The port of the service."));
    assert_eq!(port.file.as_ref().unwrap().as_str(), "playbooks/site.yml");
    assert_eq!(port.line, Some(6));
    assert!(!port.read_only);
    assert_eq!(get(&v, "app_name").var_type, VarType::Text);
    assert_eq!(get(&v, "app_name").value, Some(text("demo")));
    assert_eq!(get(&v, "app_debug").var_type, VarType::Boolean);
    assert_eq!(get(&v, "app_list").var_type, VarType::List);
    assert!(!get(&v, "app_list").read_only);
}

/// 10.12: a variable is `read_only` for an object, a float, a nested list, a template, a vault value and a
/// name that starts with `ansible_`.
#[test]
fn p10_12_the_read_only_cases_of_a_play_variable() {
    let v = vars();
    for name in ["app_limits", "app_ratio", "app_matrix", "app_template", "app_secret", "ansible_user"] {
        assert!(get(&v, name).read_only, "{name}");
    }
    assert_eq!(get(&v, "app_limits").var_type, VarType::Object);
    assert_eq!(get(&v, "app_ratio").var_type, VarType::Float);
    // 5.10 and 2.6: a vault value is hidden, has no value in the plan, and is read only.
    let secret = get(&v, "app_secret");
    assert!(secret.hidden);
    assert_eq!(secret.value, None);
    // A template shows its text.
    assert_eq!(get(&v, "app_template").value, Some(text("{{ app_name }}-x")));
    assert!(!get(&v, "app_name").read_only);
}

/// 10.12: a `vars_prompt` entry has a default, and `encrypt` or `confirm` makes it `read_only`.
#[test]
fn p10_12_a_prompt_entry_has_a_default_and_encrypt_or_confirm_makes_it_read_only() {
    let v = vars();
    let release = get(&v, "release");
    assert_eq!(release.kind, RunVarKind::Prompt);
    assert_eq!(release.default, Some(text("v1")));
    assert_eq!(release.description.as_deref(), Some("Release to deploy"));
    assert!(!release.read_only);
    assert!(get(&v, "pass").read_only);
    assert!(get(&v, "again").read_only);
}

/// 10.12: a required argument of the roles of the play that has no value is a `spec` variable. The type
/// comes from `argument_specs.type`, and another type gives `text` and `read_only`.
#[test]
fn p10_12_the_required_arguments_without_a_value_are_spec_variables() {
    let v = vars();
    let names: Vec<&str> = v.iter().filter(|x| x.kind == RunVarKind::Spec).map(|x| x.name.as_str()).collect();
    assert_eq!(names, ["app_needed", "app_count", "app_flag", "app_items", "app_tree", "app_weird"]);
    let needed = get(&v, "app_needed");
    assert!(needed.required);
    assert_eq!(needed.role.as_deref(), Some("app"));
    assert_eq!(needed.description.as_deref(), Some("The name of the thing."));
    assert_eq!(needed.line, None);
    assert_eq!(get(&v, "app_count").var_type, VarType::Integer);
    assert_eq!(get(&v, "app_flag").var_type, VarType::Boolean);
    assert_eq!(get(&v, "app_items").var_type, VarType::List);
    assert_eq!(get(&v, "app_tree").var_type, VarType::Object);
    assert!(get(&v, "app_tree").read_only);
    assert_eq!(get(&v, "app_weird").var_type, VarType::Text);
    assert!(get(&v, "app_weird").read_only);
    // The parameter of the role entry, the optional argument and the argument with a default are no Run variable.
    for absent in ["app_given", "app_optional", "app_defaulted"] {
        assert!(v.iter().all(|x| x.name != absent), "{absent}");
    }
}

/// 10.13: a Run variable that a host layer of a selected host also defines gets the mark `-e`.
#[test]
fn p10_13_a_host_layer_of_a_selected_host_gives_the_host_mark() {
    let hosts_file = "\
all:
  children:
    web:
      hosts:
        web-01: {}
        web-02:
          app_port: 9090
";
    let f = fixture(
        &[
            (HOSTS_PATH, hosts_file),
            ("inventories/production/host_vars/web-01.yml", "app_name: other\n"),
            ("playbooks/site.yml", PLAYBOOK),
        ],
        vec![play(1, "web", vec![])],
        vec![],
    );
    let v = run_vars(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["web-01", "web-02"]));
    let port = get(&v, "app_port").host_mark.as_ref().unwrap();
    assert_eq!(port.host.as_str(), "web-02");
    assert_eq!(port.file.as_str(), "inventories/production/hosts.yml");
    let name = get(&v, "app_name").host_mark.as_ref().unwrap();
    assert_eq!(name.host.as_str(), "web-01");
    assert_eq!(name.file.as_str(), "inventories/production/host_vars/web-01.yml");
    assert!(get(&v, "app_debug").host_mark.is_none());
    // With no selected host there is no mark.
    let none = run_vars(&f.outline, &f.model, &f.files, &f.inventory, &[]);
    assert!(none.iter().all(|x| x.host_mark.is_none()));
}

/// 10.12: the variables come from the first play only.
#[test]
fn p10_12_only_the_first_play_gives_variables() {
    let text_two =
        "---\n- hosts: web\n  vars:\n    first: 1\n  tasks: []\n- hosts: db\n  vars:\n    second: 2\n  tasks: []\n";
    let f = fixture(
        &[(HOSTS_PATH, HOSTS), ("playbooks/site.yml", text_two)],
        vec![play(1, "web", vec![]), play(2, "db", vec![])],
        vec![set(1, pupitre_core::plan::types::SetSource::PlayVars, "playbooks/site.yml", &[("first", 4, "1")])],
    );
    let v = run_vars(&f.outline, &f.model, &f.files, &f.inventory, &[]);
    assert_eq!(v.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["first"]);
}

fn spec_names_with(files: &[(&str, &str)]) -> Vec<String> {
    let mut texts = vec![(HOSTS_PATH, HOSTS), ("playbooks/site.yml", PLAYBOOK)];
    texts.extend_from_slice(files);
    let f = fixture(&texts, vec![play(1, "web", vec![])], vec![]);
    run_vars(&f.outline, &f.model, &f.files, &f.inventory, &[])
        .into_iter()
        .filter(|x| x.kind == RunVarKind::Spec)
        .map(|x| x.name)
        .collect()
}

/// 10.12: a role with no `meta/argument_specs.yml` gives its `argument_specs` from the key of
/// `meta/main.yml`, and also from `meta/main.yaml`.
#[test]
fn p10_12_the_argument_specs_come_from_meta_main_when_there_is_no_specs_file() {
    let main = "---\ngalaxy_info:\n  author: x\nargument_specs:\n  main:\n    options:\n      from_main:\n        type: str\n        required: true\n";
    assert_eq!(spec_names_with(&[("roles/app/meta/main.yml", main)]), ["from_main"]);
    assert_eq!(spec_names_with(&[("roles/app/meta/main.yaml", main)]), ["from_main"]);
    // A `main.yml` with no key gives no variable.
    assert!(spec_names_with(&[("roles/app/meta/main.yml", "---\ndependencies: []\n")]).is_empty());
}

/// 10.12: `meta/argument_specs.yml` wins over the key of `meta/main.yml`: the role holds one source.
#[test]
fn p10_12_the_specs_file_wins_over_meta_main() {
    let main =
        "---\nargument_specs:\n  main:\n    options:\n      from_main:\n        type: str\n        required: true\n";
    let specs =
        "---\nargument_specs:\n  main:\n    options:\n      from_specs:\n        type: str\n        required: true\n";
    assert_eq!(
        spec_names_with(&[("roles/app/meta/main.yml", main), ("roles/app/meta/argument_specs.yaml", specs)]),
        ["from_specs"]
    );
}
