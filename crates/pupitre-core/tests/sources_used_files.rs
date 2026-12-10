// SPDX-License-Identifier: MIT OR Apache-2.0
//! 10.11, 10.18, 10.25: the used files of a pair for the selected hosts, the marks `dynamic` and `refused`,
//! the list in byte order with its limit, and the need for a vault password.

mod sources_support;

use pupitre_core::plan::testkit::{play, step};
use pupitre_core::plan::types::{SetSource, StepFlag};
use pupitre_core::plan::used_files::{OverLimit, UsedFiles, used_files};
use sources_support::{Fixture, fixture, hosts, set};

const HOSTS: &str = "\
all:
  children:
    web:
      hosts:
        web-01: {}
        web-02: {}
    db:
      hosts:
        db-01: {}
";

const BASE: [(&str, &str); 9] = [
    ("inventories/production/hosts.yml", HOSTS),
    ("inventories/production/group_vars/all.yml", "a: 1\n"),
    ("inventories/production/group_vars/web.yml", "w: 1\n"),
    ("inventories/production/group_vars/db.yml", "d: 1\n"),
    ("inventories/production/host_vars/web-01.yml", "h1: 1\n"),
    ("inventories/production/host_vars/db-01.yml", "h3: 1\n"),
    ("playbooks/site.yml", "---\n- hosts: all\n  tasks: []\n"),
    ("roles/app/tasks/main.yml", "---\n- ansible.builtin.debug:\n    msg: x\n"),
    ("ansible.cfg", "[defaults]\nforks = 5\n"),
];

fn build(extra: &[(&str, &str)], dynamic: bool) -> Fixture {
    let mut texts: Vec<(&str, &str)> = BASE.to_vec();
    texts.extend_from_slice(extra);
    let mut role_step = step("task", "ansible.builtin.debug", "roles/app/tasks/main.yml", 2);
    role_step.role = Some("app".to_string());
    if dynamic {
        role_step.flags = vec![StepFlag::Dynamic];
    }
    fixture(&texts, vec![play(1, "all", vec![role_step])], vec![])
}

fn paths(used: &UsedFiles) -> Vec<&str> {
    used.files.iter().map(|f| f.path.as_str()).collect()
}

/// 10.11: the used files are the playbook, the roles, the hosts file, the vars files of the groups and the hosts
/// that are selected, and `ansible.cfg`, in byte order. The files of the hosts that are not selected are not used.
#[test]
fn p10_11_the_used_files_follow_the_selected_hosts_in_byte_order() {
    let f = build(&[], false);
    let used = used_files(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["web-01"]), 100).unwrap();
    assert_eq!(
        paths(&used),
        [
            "ansible.cfg",
            "inventories/production/group_vars/all.yml",
            "inventories/production/group_vars/web.yml",
            "inventories/production/host_vars/web-01.yml",
            "inventories/production/hosts.yml",
            "playbooks/site.yml",
            "roles/app/tasks/main.yml",
        ]
    );
    assert!(!used.vault_needed);
    assert!(used.refused.is_empty());
    // The same files and the same hosts give the same list.
    let again = used_files(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["web-01"]), 100).unwrap();
    assert_eq!(used, again);
    // Two hosts of two groups.
    let two = used_files(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["web-01", "db-01"]), 100).unwrap();
    for wanted in ["inventories/production/group_vars/db.yml", "inventories/production/host_vars/db-01.yml"] {
        assert!(paths(&two).contains(&wanted), "{wanted}");
    }
}

/// 10.11: a file of a step that is `dynamic` is marked `dynamic`.
#[test]
fn p10_11_a_file_of_a_dynamic_step_is_marked_dynamic() {
    let f = build(&[], true);
    let used = used_files(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["web-01"]), 100).unwrap();
    let role = used.files.iter().find(|u| u.path.as_str() == "roles/app/tasks/main.yml").unwrap();
    assert!(role.dynamic);
    assert!(used.files.iter().filter(|u| u.path.as_str() != "roles/app/tasks/main.yml").all(|u| !u.dynamic));
}

/// 10.11, 10.23: a list above `runner.plan.max_files` is an error with the bound and the count.
#[test]
fn p10_11_a_list_above_the_bound_is_refused() {
    let f = build(&[], false);
    let err = used_files(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["web-01"]), 3).unwrap_err();
    assert_eq!(err, OverLimit { max: 3, found: 7 });
    assert!(used_files(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["web-01"]), 7).is_ok());
}

/// 10.11, 4.4: a refused file of a group or a host of the selected hosts is a used file, marked `refused`,
/// with its rule id. A refused file of another host is not used.
#[test]
fn p10_11_a_refused_file_of_a_selected_host_is_a_used_refused_file() {
    let mut texts: Vec<(&str, &str)> = BASE.to_vec();
    texts.retain(|(p, _)| *p != "inventories/production/group_vars/web.yml");
    texts.push(("inventories/production/group_vars/web.yml", "a: &x 1\n"));
    texts.push(("inventories/production/host_vars/db-01.yml", "b: &y 1\n"));
    let g = fixture(&texts, vec![play(1, "all", vec![])], vec![]);
    let used = used_files(&g.outline, &g.model, &g.files, &g.inventory, &hosts(&["web-01"]), 100).unwrap();
    let web = used.files.iter().find(|u| u.path.as_str() == "inventories/production/group_vars/web.yml").unwrap();
    assert!(web.refused);
    assert!(used.refused.iter().any(|r| r.path == "inventories/production/group_vars/web.yml" && r.rules == ["F5"]));
    assert!(used.problems_count >= 1);
    // The refused host_vars file of db-01 is refused in the folder, but not a used file of web-01.
    assert!(used.files.iter().all(|u| u.path.as_str() != "inventories/production/host_vars/db-01.yml"));
    let with_db = used_files(&g.outline, &g.model, &g.files, &g.inventory, &hosts(&["db-01"]), 100).unwrap();
    assert!(with_db.files.iter().any(|u| u.path.as_str() == "inventories/production/host_vars/db-01.yml" && u.refused));
}

/// 2.2, 10.11: a file directly in `host_vars` has the full name of its host, also when the name has a dot. The
/// plan and the folder reader use one rule, so this refused file is a used refused file.
#[test]
fn p10_11_a_refused_file_with_the_full_name_of_a_dotted_host_is_a_used_refused_file() {
    let mut texts: Vec<(&str, &str)> = BASE.to_vec();
    texts.retain(|(p, _)| *p != "inventories/production/hosts.yml");
    texts.push((
        "inventories/production/hosts.yml",
        "all:\n  hosts:\n    web-01.example.test: {}\n    db-01.example.test: {}\n",
    ));
    texts.push(("inventories/production/host_vars/web-01.example.test", "a: &x 1\n"));
    let g = fixture(&texts, vec![play(1, "all", vec![])], vec![]);
    let path = "inventories/production/host_vars/web-01.example.test";
    let used = used_files(&g.outline, &g.model, &g.files, &g.inventory, &hosts(&["web-01.example.test"]), 100).unwrap();
    assert!(used.files.iter().any(|u| u.path.as_str() == path && u.refused));
    assert!(used.refused.iter().any(|r| r.path == path && r.rules == ["F5"]));
    let other = used_files(&g.outline, &g.model, &g.files, &g.inventory, &hosts(&["db-01.example.test"]), 100).unwrap();
    assert!(other.files.iter().all(|u| u.path.as_str() != path));
}

/// 10.18: a pair needs a vault password when a used file is a vault file or holds a `!vault` value.
#[test]
fn p10_18_a_vault_file_or_a_vault_value_needs_a_password() {
    let vault_text = "$ANSIBLE_VAULT;1.1;AES256\n3630\n";
    // A vault file of the host_vars of a selected host.
    let f = build(&[("inventories/production/host_vars/web-02.yml", vault_text)], false);
    let used = used_files(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["web-02"]), 100).unwrap();
    assert!(used.vault_needed);
    // The same file is not used when another host is selected.
    let other = used_files(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["web-01"]), 100).unwrap();
    assert!(!other.vault_needed);
    // A `!vault` value in a used vars file.
    let g = build(
        &[("inventories/production/group_vars/web.yml", "secret: !vault |\n  $ANSIBLE_VAULT;1.1;AES256\n  3630\n")],
        false,
    );
    let used = used_files(&g.outline, &g.model, &g.files, &g.inventory, &hosts(&["web-01"]), 100).unwrap();
    assert!(used.vault_needed);
    // A vault value in a role file of the outline.
    let mut h = build(&[("roles/app/defaults/main.yml", "pw: !vault |\n  $ANSIBLE_VAULT;1.1;AES256\n  3630\n")], false);
    h.outline.sets = vec![set(1, SetSource::RoleDefault, "roles/app/defaults/main.yml", &[("pw", 1, "")])];
    h.outline
        .files
        .insert(pupitre_core::plan::testkit::rel("roles/app/defaults/main.yml"), pupitre_core::etag::sha256_hex(b"x"));
    let used = used_files(&h.outline, &h.model, &h.files, &h.inventory, &hosts(&["web-01"]), 100).unwrap();
    assert!(used.vault_needed);
}

/// 10.11: a path with a template becomes a glob. Each file that the glob matches is a used file, marked
/// `dynamic`. A path with no template matches nothing more.
#[test]
fn p10_11_a_templated_include_path_is_a_glob_of_dynamic_files() {
    let mut texts: Vec<(&str, &str)> = BASE.to_vec();
    texts.extend_from_slice(&[
        ("playbooks/tasks/setup-a.yml", "---\n- ansible.builtin.debug:\n    msg: a\n"),
        ("playbooks/tasks/setup-b.yml", "---\n- ansible.builtin.debug:\n    msg: b\n"),
        ("playbooks/tasks/other.yml", "---\n- ansible.builtin.debug:\n    msg: c\n"),
        ("roles/web/tasks/main.yml", "---\n- ansible.builtin.debug:\n    msg: w\n"),
        ("roles/db/tasks/main.yml", "---\n- ansible.builtin.debug:\n    msg: d\n"),
    ]);
    let steps = vec![
        pupitre_core::plan::testkit::step_including(
            "by name",
            "playbooks/site.yml",
            5,
            "include_tasks",
            "tasks/setup-{{ kind }}.yml",
        ),
        pupitre_core::plan::testkit::step_including(
            "a role",
            "playbooks/site.yml",
            9,
            "include_role",
            "{{ role_name }}",
        ),
        pupitre_core::plan::testkit::step_including(
            "fixed",
            "playbooks/site.yml",
            12,
            "include_tasks",
            "tasks/other.yml",
        ),
    ];
    let f = fixture(&texts, vec![play(1, "all", steps)], vec![]);
    let used = used_files(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["web-01"]), 100).unwrap();
    let dynamic: Vec<&str> = used.files.iter().filter(|u| u.dynamic).map(|u| u.path.as_str()).collect();
    assert_eq!(
        dynamic,
        [
            "playbooks/tasks/setup-a.yml",
            "playbooks/tasks/setup-b.yml",
            "roles/app/tasks/main.yml",
            "roles/db/tasks/main.yml",
            "roles/web/tasks/main.yml",
        ]
    );
    assert!(used.files.iter().all(|u| u.path.as_str() != "playbooks/tasks/other.yml"));
}

fn include_fixture(kind: &str, target: &str, role: Option<&str>, extra: &[(&str, &str)]) -> Fixture {
    let mut texts: Vec<(&str, &str)> = BASE.to_vec();
    texts.extend_from_slice(extra);
    let mut included = pupitre_core::plan::testkit::step_including("inc", "playbooks/site.yml", 5, kind, target);
    included.role = role.map(str::to_string);
    fixture(&texts, vec![play(1, "all", vec![included])], vec![])
}

fn dynamic_of(f: &Fixture) -> Vec<String> {
    let used = used_files(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["web-01"]), 100).unwrap();
    used.files.iter().filter(|u| u.dynamic).map(|u| u.path.as_str().to_string()).collect()
}

const TASK: &str = "---\n- ansible.builtin.debug:\n    msg: x\n";

/// 10.11, "The folders of a glob": the folders of an include of tasks are the folder of the file of the step,
/// the folder of the playbook and the folders `tasks` and `vars` of the role. In each one the globs are `<glob>`
/// and `tasks/<glob>`.
#[test]
fn p10_11_the_glob_of_an_include_of_tasks_is_tried_in_four_folders_with_and_without_tasks() {
    let f = include_fixture(
        "include_tasks",
        "setup-{{ kind }}.yml",
        Some("app"),
        &[
            // The folder of the step (and of the playbook): `<glob>` and `tasks/<glob>`.
            ("playbooks/setup-a.yml", TASK),
            ("playbooks/tasks/setup-b.yml", TASK),
            // The folder `tasks` of the role: `<glob>` and `tasks/<glob>`.
            ("roles/app/tasks/setup-c.yml", TASK),
            ("roles/app/tasks/tasks/setup-d.yml", TASK),
            // The folder `vars` of the role.
            ("roles/app/vars/setup-e.yml", TASK),
            ("roles/app/vars/tasks/setup-f.yml", TASK),
            // Folders that the set does not hold.
            ("roles/other/tasks/setup-g.yml", TASK),
            ("playbooks/deep/setup-h.yml", TASK),
        ],
    );
    assert_eq!(
        dynamic_of(&f),
        [
            "playbooks/setup-a.yml",
            "playbooks/tasks/setup-b.yml",
            "roles/app/tasks/setup-c.yml",
            "roles/app/tasks/tasks/setup-d.yml",
            "roles/app/vars/setup-e.yml",
            "roles/app/vars/tasks/setup-f.yml",
        ]
    );
}

/// 10.11: the folder of the file of the step is a folder of the set when the step is in a role file.
#[test]
fn p10_11_the_folder_of_the_file_of_the_step_is_in_the_set() {
    let mut texts: Vec<(&str, &str)> = BASE.to_vec();
    texts.extend_from_slice(&[("roles/app/tasks/part-a.yml", TASK), ("roles/app/tasks/tasks/part-b.yml", TASK)]);
    let mut included = pupitre_core::plan::testkit::step_including(
        "inc",
        "roles/app/tasks/main.yml",
        2,
        "include_tasks",
        "part-{{ n }}.yml",
    );
    included.role = Some("app".to_string());
    let f = fixture(&texts, vec![play(1, "all", vec![included])], vec![]);
    assert_eq!(dynamic_of(&f), ["roles/app/tasks/part-a.yml", "roles/app/tasks/tasks/part-b.yml"]);
}

/// 10.11: for `include_role` with a template in the name, the glob is `roles/<glob>/` with each file below it. A
/// `*` crosses `/`, so a file at any depth below the role is a used file.
#[test]
fn p10_11_an_include_role_with_a_template_takes_each_file_below_the_role_at_any_depth() {
    let f = include_fixture(
        "include_role",
        "{{ role_name }}",
        None,
        &[
            ("roles/web/tasks/main.yml", TASK),
            ("roles/web/templates/sub/dir/x.conf.j2", "x\n"),
            ("roles/web/defaults/main.yml", "a: 1\n"),
            ("playbooks/not-a-role.yml", TASK),
        ],
    );
    let dynamic = dynamic_of(&f);
    for wanted in ["roles/web/tasks/main.yml", "roles/web/templates/sub/dir/x.conf.j2", "roles/web/defaults/main.yml"] {
        assert!(dynamic.iter().any(|d| d == wanted), "{wanted}: {dynamic:?}");
    }
    assert!(!dynamic.iter().any(|d| d.starts_with("playbooks/")));
    // A prefix with the template: only the roles that match.
    let g = include_fixture(
        "include_role",
        "w{{ x }}",
        None,
        &[("roles/web/tasks/main.yml", TASK), ("roles/db/tasks/main.yml", TASK)],
    );
    assert!(dynamic_of(&g).iter().all(|d| d.starts_with("roles/web/")), "{:?}", dynamic_of(&g));
    assert!(!dynamic_of(&g).is_empty());
}

/// 2.7, 10.11: two names for one group are two refused files. Each is a used refused file of a host of the
/// group. The owner of a file in a folder `web.yml` is the group `web`.
#[test]
fn p10_11_the_refused_names_of_a_group_are_used_refused_files() {
    let f = build(
        &[
            ("inventories/production/group_vars/web", "w: 2\n"),
            ("inventories/production/group_vars/db.yaml/x.yml", "d: 2\n"),
        ],
        false,
    );
    let used = used_files(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["web-01"]), 100).unwrap();
    for path in ["inventories/production/group_vars/web", "inventories/production/group_vars/web.yml"] {
        assert!(used.files.iter().any(|u| u.path.as_str() == path && u.refused), "{path}: {:?}", paths(&used));
        assert!(used.refused.iter().any(|r| r.path == path && r.rules == ["F5"]), "{path}");
    }
    // The folder `db.yaml` is the group `db`: a host of `web` does not use it.
    assert!(used.files.iter().all(|u| !u.path.as_str().starts_with("inventories/production/group_vars/db.yaml/")));
    let with_db = used_files(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["db-01"]), 100).unwrap();
    let db = "inventories/production/group_vars/db.yaml/x.yml";
    assert!(with_db.files.iter().any(|u| u.path.as_str() == db && u.refused), "{:?}", paths(&with_db));
}

/// 2.2, 10.11: ansible-core enters a folder below `group_vars/<g>/` only when its name has no extension, so a file in
/// `sub.d` has no owner and no host uses it. A file in a folder with no extension is used.
#[test]
fn p10_11_a_file_in_a_folder_with_an_extension_below_the_owner_folder_is_not_used() {
    let f = build(
        &[
            ("inventories/production/group_vars/web/plain.yml", "w: 1\n"),
            ("inventories/production/group_vars/web/sub.d/x.yml", "w: 2\n"),
            ("inventories/production/host_vars/web-01/deep/y.yml", "h: 1\n"),
            ("inventories/production/host_vars/web-01/deep.d/z.yml", "h: 2\n"),
        ],
        false,
    );
    let used = used_files(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["web-01"]), 100).unwrap();
    let have = |path: &str| used.files.iter().any(|u| u.path.as_str() == format!("inventories/production/{path}"));
    assert!(have("group_vars/web/plain.yml"), "{:?}", paths(&used));
    assert!(have("host_vars/web-01/deep/y.yml"), "{:?}", paths(&used));
    assert!(!have("group_vars/web/sub.d/x.yml"), "{:?}", paths(&used));
    assert!(!have("host_vars/web-01/deep.d/z.yml"), "{:?}", paths(&used));
}
