// SPDX-License-Identifier: MIT OR Apache-2.0
//! 5.12, 10.13, 2.6, 10.25: the matrix of the host variables. One row for each name that the plan reads,
//! one cell for each host that defines it, the winner of each cell, the mark `overrides`, the hidden
//! vault value and the sections.

mod sources_support;

use pupitre_core::json::Json;
use pupitre_core::plan::matrix;
use pupitre_core::plan::testkit::{play, step_with_uses, use_of};
use pupitre_core::plan::types::{Layer, Matrix, MatrixRow, SectionKind, SetSource};
use sources_support::{Fixture, fixture, hosts, set, text};

const HOSTS: &str = "\
all:
  children:
    web:
      hosts:
        web-01:
          app_port: 9001
        web-02: {}
      vars:
        app_name: from-group
    db:
      hosts:
        db-01: {}
";

fn build() -> Fixture {
    let reading = step_with_uses(
        "show",
        "playbooks/site.yml",
        6,
        ["app_port", "app_name", "app_token", "app_mode", "unread_name"].iter().map(|n| use_of(n)).collect(),
    );
    let mut role_set = set(
        1,
        SetSource::RoleDefault,
        "roles/app/defaults/main.yml",
        &[("app_port", 1, "80"), ("app_name", 2, "role-name")],
    );
    role_set.role = Some("app".to_string());
    fixture(
        &[
            ("inventories/production/hosts.yml", HOSTS),
            ("inventories/production/group_vars/all.yml", "# The mode of the service.\napp_mode: fast\n"),
            (
                "inventories/production/host_vars/db-01.yml",
                "app_name: db-name\napp_token: !vault |\n  $ANSIBLE_VAULT;1.1;AES256\n  3630\nunread_name: x\n",
            ),
            ("playbooks/site.yml", "---\n- hosts: all\n  tasks:\n    - ansible.builtin.debug:\n        msg: x\n"),
            ("roles/app/defaults/main.yml", "app_port: 80\napp_name: role-name\n"),
        ],
        vec![play(1, "all", vec![reading])],
        vec![role_set],
    )
}

fn matrix_of(f: &Fixture, selected: &[&str]) -> Matrix {
    matrix(&f.outline, &f.model, &f.files, &f.inventory, &hosts(selected))
}

fn row<'a>(m: &'a Matrix, name: &str) -> &'a MatrixRow {
    m.sections.iter().flat_map(|s| &s.rows).find(|r| r.name == name).unwrap_or_else(|| panic!("no row {name}"))
}

/// 5.12: the matrix keeps the selected hosts in the order of the request.
#[test]
fn p5_12_the_hosts_are_in_the_order_of_the_request() {
    let f = build();
    let m = matrix_of(&f, &["db-01", "web-01", "web-02"]);
    assert_eq!(m.hosts.iter().map(|h| h.as_str()).collect::<Vec<_>>(), ["db-01", "web-01", "web-02"]);
}

/// 10.13: a cell holds the winner of the host layers and the role defaults, with its file and its line.
#[test]
fn p10_13_a_cell_holds_the_winner_with_its_file_and_line() {
    let f = build();
    let m = matrix_of(&f, &["web-01", "web-02", "db-01"]);
    let port = row(&m, "app_port");
    let cell = &port.cells[&"web-01".parse_host()];
    assert_eq!(cell.value, Some(Json::Int(9001)));
    assert_eq!(cell.layer, Layer::InventoryHostVars);
    assert_eq!(cell.file.as_str(), "inventories/production/hosts.yml");
    // The hosts that no host layer defines get the role default.
    let web2 = &port.cells[&"web-02".parse_host()];
    assert_eq!(web2.value, Some(Json::Int(80)));
    assert_eq!(web2.layer, Layer::RoleDefaults);
    let name = row(&m, "app_name");
    assert_eq!(name.cells[&"web-01".parse_host()].value, Some(text("from-group")));
    assert_eq!(name.cells[&"web-01".parse_host()].layer, Layer::InventoryGroupVars);
    assert_eq!(name.cells[&"db-01".parse_host()].value, Some(text("db-name")));
    assert_eq!(name.cells[&"db-01".parse_host()].layer, Layer::HostVars);
}

trait ParseHost {
    fn parse_host(&self) -> pupitre_core::folder::model::HostName;
}

impl ParseHost for str {
    fn parse_host(&self) -> pupitre_core::folder::model::HostName {
        pupitre_core::folder::model::HostName::parse(self).unwrap()
    }
}

/// 5.12, 10.13: `overrides` is true when a host layer wins over a role default, and only then.
#[test]
fn p5_12_overrides_marks_a_host_layer_over_a_role_default() {
    let f = build();
    let m = matrix_of(&f, &["web-01", "web-02", "db-01"]);
    let port = row(&m, "app_port");
    assert!(port.cells[&"web-01".parse_host()].overrides);
    assert!(!port.cells[&"web-02".parse_host()].overrides);
    // A group layer wins over the role default, but it is no host layer.
    assert!(!row(&m, "app_name").cells[&"web-01".parse_host()].overrides);
    assert!(row(&m, "app_name").cells[&"db-01".parse_host()].overrides);
}

/// 2.6, 10.24: a vault value is hidden: the row is hidden and the cell has no value.
#[test]
fn p2_6_a_vault_value_is_hidden_in_the_matrix() {
    let f = build();
    let m = matrix_of(&f, &["db-01"]);
    let token = row(&m, "app_token");
    assert!(token.hidden);
    assert_eq!(token.cells[&"db-01".parse_host()].value, None);
    // The text of the vault value is in no part of the matrix.
    assert!(!format!("{m:?}").contains("ANSIBLE_VAULT"));
    assert!(!format!("{m:?}").contains("3630"));
}

/// 5.12: a name that the plan does not read is no row. A host that does not define a name has no cell.
#[test]
fn p5_12_only_the_names_that_the_plan_reads_are_rows_and_only_defining_hosts_have_cells() {
    let f = build();
    let m = matrix_of(&f, &["web-01", "web-02", "db-01"]);
    // `unread_name` is read by a use, but only db-01 defines it.
    assert_eq!(row(&m, "unread_name").cells.len(), 1);
    let none = matrix_of(&f, &["web-02"]);
    assert!(none.sections.iter().flat_map(|s| &s.rows).all(|r| r.name != "app_token"));
}

/// 5.12: a row is in the section of its weakest layer. The kinds are `role`, `group` and `host`.
#[test]
fn p5_12_the_sections_are_the_role_the_group_and_the_host() {
    let f = build();
    let m = matrix_of(&f, &["web-01", "web-02", "db-01"]);
    let section_of = |name: &str| m.sections.iter().find(|s| s.rows.iter().any(|r| r.name == name)).unwrap();
    assert_eq!(section_of("app_port").kind, SectionKind::Role);
    assert_eq!(section_of("app_port").label, "app defaults");
    assert_eq!(section_of("app_mode").kind, SectionKind::Group);
    assert_eq!(section_of("app_mode").label, "group_vars/all");
    assert_eq!(section_of("app_token").kind, SectionKind::Host);
    assert_eq!(section_of("app_token").label, "host_vars");
    // The description is the comment above the line.
    assert_eq!(row(&m, "app_mode").description.as_deref(), Some("The mode of the service."));
}

/// 5.12, 10.13: `play_wins` is true when `play_vars`, `play_vars_files` or `role_vars` also defines the name.
#[test]
fn p5_12_play_wins_marks_a_name_that_a_play_wide_layer_also_defines() {
    let mut f = build();
    f.outline.sets.push(set(2, SetSource::PlayVars, "playbooks/site.yml", &[("app_port", 3, "8080")]));
    let mut role_vars = set(3, SetSource::RoleVars, "roles/app/vars/main.yml", &[("app_name", 1, "forced")]);
    role_vars.role = Some("app".to_string());
    f.outline.sets.push(role_vars);
    f.outline.sets.push(set(4, SetSource::VarsFile, "vars/extra.yml", &[("unread_name", 1, "y")]));
    let m = matrix_of(&f, &["web-01", "web-02", "db-01"]);
    // The cell still shows the winner of the host layers, with the mark.
    let port = row(&m, "app_port");
    assert_eq!(port.cells[&"web-01".parse_host()].value, Some(Json::Int(9001)));
    assert!(port.cells[&"web-01".parse_host()].play_wins);
    assert!(port.cells[&"web-02".parse_host()].play_wins);
    assert!(row(&m, "app_name").cells[&"db-01".parse_host()].play_wins);
    assert!(row(&m, "unread_name").cells[&"db-01".parse_host()].play_wins);
    // A name that no play-wide layer defines has no mark.
    assert!(!row(&m, "app_mode").cells[&"web-01".parse_host()].play_wins);
    assert!(!row(&m, "app_token").cells[&"db-01".parse_host()].play_wins);
}

/// 10.13: a block or task layer, an include layer and a parameter depend on the step, so they never set `play_wins`.
#[test]
fn p10_13_a_step_layer_never_sets_play_wins() {
    let mut f = build();
    f.outline.sets.push(set(2, SetSource::TaskVars, "playbooks/site.yml", &[("app_port", 6, "1")]));
    f.outline.sets.push(set(3, SetSource::IncludeVars, "vars/x.yml", &[("app_name", 1, "1")]));
    f.outline.sets.push(set(4, SetSource::RoleParam, "playbooks/site.yml", &[("app_mode", 3, "1")]));
    let m = matrix_of(&f, &["web-01", "db-01"]);
    assert!(!row(&m, "app_port").cells[&"web-01".parse_host()].play_wins);
    assert!(!row(&m, "app_name").cells[&"db-01".parse_host()].play_wins);
}

/// 5.3, 2.10, 10.13: a float is a JSON text with the scalar of the file, the type stays `float`, and no
/// number with a fraction is in the matrix.
#[test]
fn p5_3_a_float_in_the_matrix_is_a_text_with_the_type_float() {
    let reading = step_with_uses("show", "playbooks/site.yml", 6, vec![use_of("ratio"), use_of("count")]);
    let f = fixture(
        &[
            ("inventories/production/hosts.yml", HOSTS),
            ("inventories/production/host_vars/db-01.yml", "ratio: 0.5\ncount: 3\n"),
            ("playbooks/site.yml", "---\n- hosts: all\n  tasks: []\n"),
        ],
        vec![play(1, "all", vec![reading])],
        vec![],
    );
    let m = matrix_of(&f, &["db-01"]);
    let ratio = row(&m, "ratio");
    assert_eq!(ratio.var_type, pupitre_core::plan::types::VarType::Float);
    assert_eq!(ratio.cells[&"db-01".parse_host()].value, Some(Json::Str("0.5".to_string())));
    assert_eq!(row(&m, "count").cells[&"db-01".parse_host()].value, Some(Json::Int(3)));
}
