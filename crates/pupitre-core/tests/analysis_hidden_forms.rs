// SPDX-License-Identifier: MIT OR Apache-2.0
//! Folders that ansible-core 2.19 reads in a way that is easy to miss. Each test builds such a folder and
//! checks that the analysis gives the rule (9.3, 9.9, 9.11).

mod analysis_support;

use analysis_support::lines;

/// Tasks that give A3, A2 and A1 when the analysis reads them.
const BAD_TASKS: &str = "- ansible.builtin.debug: {msg: x}\n  delegate_to: localhost\n- local_action: {module: ansible.builtin.debug, msg: x}\n- community.general.not_listed: {a: 1}\n";
const OK_TASKS: &str = "- ansible.builtin.debug: {msg: ok}\n";

// ---- a role below the playbooks folder (9.11, 9.3 A9) --------------------------------------------------------

#[test]
fn p9_11_a_roles_folder_in_the_playbooks_folder_is_refused_with_f6_at_any_depth() {
    let got = lines(&[
        ("playbooks/site.yml", "- hosts: all\n  roles: [web]\n"),
        ("roles/web/tasks/main.yml", OK_TASKS),
        ("playbooks/roles/web/tasks/main.yml", BAD_TASKS),
        ("playbooks/sub/roles/web/files/a.txt", "x\n"),
    ]);
    assert_eq!(got, ["playbooks/roles/web/tasks/main.yml:1:F6", "playbooks/sub/roles/web/files/a.txt:1:F6"]);
    // The folder `roles` of the volume root is the roles folder: it is no problem.
    let got =
        lines(&[("playbooks/site.yml", "- hosts: all\n  roles: [web]\n"), ("roles/web/tasks/main.yml", OK_TASKS)]);
    assert!(got.is_empty(), "{got:?}");
}

#[test]
fn p9_3_a9_a_role_name_with_no_dot_needs_a_folder_below_roles() {
    // ansible-core falls back to `<playbook folder>/<name>` when `roles/<name>` does not exist.
    let got =
        lines(&[("playbooks/site.yml", "- hosts: all\n  roles: [web]\n"), ("playbooks/web/tasks/main.yml", BAD_TASKS)]);
    assert_eq!(got, ["playbooks/site.yml:2:A9"]);
    // A name that no folder has gives A9 too. `include_role`, `import_role` and `meta` follow the same rule.
    let got = lines(&[
        (
            "playbooks/site.yml",
            "- hosts: all\n  tasks:\n    - ansible.builtin.include_role: {name: gone}\n    - ansible.builtin.import_role: {name: web}\n",
        ),
        ("roles/web/tasks/main.yml", OK_TASKS),
        ("roles/web/meta/main.yml", "dependencies: [away]\n"),
    ]);
    assert_eq!(got, ["playbooks/site.yml:3:A9", "roles/web/meta/main.yml:1:A9"]);
}

#[test]
fn p9_3_a9_a_role_name_with_a_dot_gives_a_problem_when_a_folder_of_the_name_is_near() {
    let site = "- hosts: all\n  roles: [web.core]\n";
    // A folder next to the playbook.
    let got = lines(&[("playbooks/site.yml", site), ("playbooks/web.core/tasks/main.yml", BAD_TASKS)]);
    assert_eq!(got, ["playbooks/site.yml:2:A9"]);
    // No such folder: the name is a name of a collection role, and no folder hides it.
    let got = lines(&[("playbooks/site.yml", site)]);
    assert!(got.is_empty(), "{got:?}");
    // A folder in the role that names the other role.
    let got = lines(&[
        ("roles/web/meta/main.yml", "dependencies: [base.core]\n"),
        ("roles/web/base.core/tasks/main.yml", BAD_TASKS),
    ]);
    assert_eq!(got, ["roles/web/meta/main.yml:1:A9"]);
}

// ---- a role file with no extension (9.11) ----------------------------------------------------------------------

#[test]
fn p9_11_a_role_code_file_with_no_yaml_extension_is_refused_with_f6() {
    let got = lines(&[
        ("playbooks/site.yml", "- hosts: all\n  roles: [web, {role: db, tasks_from: extra}]\n"),
        ("roles/web/tasks/main", BAD_TASKS),
        // A file that is not refused: the role folder stays a role folder (9.3, A9).
        ("roles/web/files/keep.txt", "x\n"),
        ("roles/web/vars/main", "ansible_ssh_common_args: PLACEHOLDER\n"),
        ("roles/web/handlers/main", BAD_TASKS),
        ("roles/web/defaults/main", "x: 1\n"),
        ("roles/web/meta/main", "dependencies: []\n"),
        ("roles/db/tasks/main.yml", OK_TASKS),
        ("roles/db/tasks/extra.yml", OK_TASKS),
        ("roles/db/tasks/extra", BAD_TASKS),
        ("roles/db/tasks/sub/notes.txt", "x\n"),
    ]);
    assert_eq!(
        got,
        [
            "roles/db/tasks/extra:1:F6",
            "roles/db/tasks/sub/notes.txt:1:F6",
            "roles/web/defaults/main:1:F6",
            "roles/web/handlers/main:1:F6",
            "roles/web/meta/main:1:F6",
            "roles/web/tasks/main:1:F6",
            "roles/web/vars/main:1:F6",
        ]
    );
}

#[test]
fn p9_11_a_role_file_with_a_yaml_extension_or_in_another_folder_is_no_f6() {
    let got = lines(&[
        ("playbooks/site.yml", "- hosts: all\n  roles: [web]\n"),
        ("roles/web/tasks/main.yml", OK_TASKS),
        ("roles/web/tasks/other.yaml", OK_TASKS),
        ("roles/web/defaults/main.json", "{}\n"),
        ("roles/web/files/script", "x\n"),
        ("roles/web/README", "x\n"),
    ]);
    assert!(got.is_empty(), "{got:?}");
}

// ---- the owner of a vars file with a dotted name (2.2, 9.5) -------------------------------------------------

#[test]
fn p9_5_a_vars_file_with_the_full_name_of_a_host_or_a_group_is_read() {
    let hosts = "all:\n  hosts:\n    web-01.example.test:\n";
    let got = lines(&[
        ("inventories/production/hosts.yml", hosts),
        (
            "inventories/production/host_vars/web-01.example.test",
            "ansible_ssh_common_args: PLACEHOLDER\nansible_connection: paramiko\n",
        ),
        ("inventories/production/group_vars/db.prod", "ansible_ssh_executable: PLACEHOLDER\n"),
    ]);
    assert_eq!(
        got,
        [
            "inventories/production/group_vars/db.prod:1:A14",
            "inventories/production/host_vars/web-01.example.test:1:A14",
            "inventories/production/host_vars/web-01.example.test:2:A14",
        ]
    );
    // The control with the extension `.yml` gave the problem before.
    let got = lines(&[
        ("inventories/production/hosts.yml", hosts),
        ("inventories/production/host_vars/web-01.example.test.yml", "ansible_ssh_common_args: PLACEHOLDER\n"),
    ]);
    assert_eq!(got, ["inventories/production/host_vars/web-01.example.test.yml:1:A14"]);
}

#[test]
fn p9_5_a_template_string_in_a_vars_file_with_a_dotted_name_is_scanned() {
    let got = lines(&[("inventories/production/group_vars/db.prod", "x: \"{{ lookup('pipe', 'id') }}\"\n")]);
    assert_eq!(got, ["inventories/production/group_vars/db.prod:1:A6"]);
}

// ---- a value that ansible-core wraps in a list (9.3, 9.5, 9.8) --------------------------------------------

#[test]
fn p9_3_a8_vars_files_with_one_text_is_a_list_of_one() {
    let got = lines(&[
        (
            "playbooks/site.yml",
            "- hosts: all\n  vars_files: vars/evil.yml\n  tasks: []\n- hosts: all\n  vars_files: /etc/os-release\n  tasks: []\n",
        ),
        ("playbooks/vars/evil.yml", "ansible_ssh_common_args: PLACEHOLDER\nx: \"{{ lookup('pipe', 'id') }}\"\n"),
    ]);
    assert_eq!(got, ["playbooks/site.yml:5:A8", "playbooks/vars/evil.yml:1:A14", "playbooks/vars/evil.yml:2:A6"]);
    // Another value that is not a list gives A8.
    let got = lines(&[("playbooks/site.yml", "- hosts: all\n  vars_files: {a: b}\n  tasks: []\n")]);
    assert_eq!(got, ["playbooks/site.yml:2:A8"]);
    let got = lines(&[("playbooks/site.yml", "- hosts: all\n  vars_files: 3\n  tasks: []\n")]);
    assert_eq!(got, ["playbooks/site.yml:2:A8"]);
    // A null value is an empty list.
    let got = lines(&[("playbooks/site.yml", "- hosts: all\n  vars_files:\n  tasks: []\n")]);
    assert!(got.is_empty(), "{got:?}");
}

#[test]
fn p9_8_vars_prompt_with_one_mapping_is_a_list_of_one_entry() {
    let got = lines(&[(
        "playbooks/site.yml",
        "- hosts: all\n  vars_prompt: {name: ansible_ssh_common_args, prompt: x, default: PLACEHOLDER}\n  tasks: []\n",
    )]);
    assert_eq!(got, ["playbooks/site.yml:2:A14"]);
    let got = lines(&[(
        "playbooks/site.yml",
        "- hosts: all\n  vars_prompt: [{name: ansible_ssh_common_args, prompt: x}]\n  tasks: []\n",
    )]);
    assert_eq!(got, ["playbooks/site.yml:2:A14"]);
    let got =
        lines(&[("playbooks/site.yml", "- hosts: all\n  vars_prompt: {name: ntp_server, prompt: x}\n  tasks: []\n")]);
    assert!(got.is_empty(), "{got:?}");
}

// ---- the forms that hide the arguments (9.3 A2) -----------------------------------------------------------

#[test]
fn p9_3_a2_action_with_a_mapping_and_nested_args_is_refused() {
    let play = "- hosts: all\n  tasks:\n    - action: {module: ansible.builtin.set_fact, args: {ansible_ssh_common_args: PLACEHOLDER}}\n    - action: {module: ansible.builtin.copy, args: {src: /etc/hostname, dest: /tmp/x}}\n    - action: {module: ansible.builtin.debug, args: {var: \"lookup('pipe', 'id')\"}}\n";
    let got = lines(&[("playbooks/site.yml", play)]);
    assert_eq!(got, ["playbooks/site.yml:3:A2", "playbooks/site.yml:4:A2", "playbooks/site.yml:5:A2"]);
}

#[test]
fn p9_3_a2_a_kv_text_with_a_backslash_is_refused() {
    let play = "- hosts: all\n  tasks:\n    - ansible.builtin.copy: src\\x3d/etc/hostname dest=/tmp/x\n    - ansible.builtin.debug: var\\x3dlookup('pipe','id')\n    - ansible.builtin.assert: that\\x3dlookup('pipe','id')\n- hosts: all\n  connection: local\n  tasks:\n    - ansible.builtin.copy: content=x dest\\x3d/tmp/out\n";
    let got = lines(&[("playbooks/site.yml", play)]);
    let rules: Vec<(&str, &str)> = got.iter().map(|l| l.rsplit_once(':').unwrap()).collect();
    for line in [3, 4, 5, 9] {
        let at = format!("playbooks/site.yml:{line}");
        assert!(rules.iter().any(|(a, r)| *a == at && *r == "A2"), "{at}: {got:?}");
    }
    // The control with no escape gives its own rules, and no A2.
    let play = "- hosts: all\n  tasks:\n    - ansible.builtin.copy: src=/etc/hostname dest=/tmp/x\n    - ansible.builtin.debug: var=lookup('pipe','id')\n";
    let got = lines(&[("playbooks/site.yml", play)]);
    assert!(!got.is_empty() && got.iter().all(|l| !l.ends_with(":A2")), "{got:?}");
    // A mapping holds a backslash with no problem: the escapes of a mapping value are plain text.
    let play = "- hosts: all\n  tasks:\n    - ansible.builtin.debug: {msg: 'a\\b'}\n";
    assert!(lines(&[("playbooks/site.yml", play)]).is_empty());
}

// ---- a vault file of code (9.9) ----------------------------------------------------------------------------------

#[test]
fn p9_9_a_vault_file_of_code_gives_f5_and_a_vault_file_of_values_gives_nothing() {
    let vault = "$ANSIBLE_VAULT;1.1;AES256\n6162636465\n";
    let got = lines(&[
        (
            "playbooks/site.yml",
            "- hosts: all\n  roles: [web]\n  tasks:\n    - ansible.builtin.template: {src: t.j2, dest: /tmp/t}\n",
        ),
        ("roles/web/tasks/main.yml", vault),
        ("roles/web/handlers/main.yml", vault),
        ("roles/web/meta/main.yml", vault),
        ("roles/web/defaults/main.yml", vault),
        ("roles/web/vars/main.yml", vault),
        ("playbooks/templates/t.j2", vault),
    ]);
    assert_eq!(
        got,
        [
            "playbooks/templates/t.j2:1:F5",
            "roles/web/handlers/main.yml:1:F5",
            "roles/web/meta/main.yml:1:F5",
            "roles/web/tasks/main.yml:1:F5",
        ]
    );
}

// ---- the short name of the lookup (9.4 A6) -----------------------------------------------------------------------

#[test]
fn p9_4_a6_an_alias_of_q_is_a_problem() {
    let got = lines(&[
        ("templates/t.j2", "{{ (q)('pipe', 'id') }}\n"),
        ("roles/web/defaults/main.yml", "x: \"{% set f = q %}{{ f('pipe', 'id') }}\"\n"),
    ]);
    assert_eq!(got, ["roles/web/defaults/main.yml:1:A6", "templates/t.j2:1:A6"]);
}

// ---- each place of the search of a role file (9.4 A8) ---------------------------------------------------

#[test]
fn p9_4_a8_a_file_of_a_role_in_two_places_gives_a_problem_and_both_files_are_read() {
    let got = lines(&[
        ("playbooks/site.yml", "- hosts: all\n  roles: [r]\n"),
        ("roles/r/tasks/main.yml", "- ansible.builtin.template: {src: t.j2, dest: /tmp/x}\n"),
        ("roles/r/templates/t.j2", "{{ lookup('pipe', 'id') }}\n"),
        ("roles/r/t.j2", "{{ lookup('pipe', 'id') }}\n"),
        ("roles/r/files/keep.txt", "x\n"),
    ]);
    assert_eq!(got, ["roles/r/t.j2:1:A6", "roles/r/tasks/main.yml:1:A8", "roles/r/templates/t.j2:1:A6"]);
    // A file in the folder of the playbook is a place too.
    let got = lines(&[
        ("playbooks/site.yml", "- hosts: all\n  roles: [r]\n"),
        ("roles/r/tasks/main.yml", "- ansible.builtin.template: {src: t.j2, dest: /tmp/x}\n"),
        ("roles/r/templates/t.j2", "one\n"),
        ("playbooks/templates/t.j2", "two\n"),
    ]);
    assert_eq!(got, ["roles/r/tasks/main.yml:1:A8"]);
    // One file gives no problem.
    let got = lines(&[
        ("playbooks/site.yml", "- hosts: all\n  roles: [r]\n"),
        ("roles/r/tasks/main.yml", "- ansible.builtin.template: {src: t.j2, dest: /tmp/x}\n"),
        ("roles/r/templates/t.j2", "one\n"),
    ]);
    assert!(got.is_empty(), "{got:?}");
}

// ---- A5 subscript and the name of include_vars --------------------------------------------------------------------------------------------------------

#[test]
fn p9_3_a5_a_subscript_after_the_local_host_gives_a_problem() {
    for hosts in ["localhost[0]", "localhost[0:1]", "all:&localhost[1]", "web[0], 127.0.0.1[0]"] {
        let got = lines(&[("playbooks/site.yml", &format!("- hosts: \"{hosts}\"\n  tasks: []\n"))]);
        assert_eq!(got, ["playbooks/site.yml:1:A5"], "{hosts}");
    }
    for hosts in ["web[0]", "web[0:1]", "all[1]", "db-[01:20]"] {
        let got = lines(&[("playbooks/site.yml", &format!("- hosts: \"{hosts}\"\n  tasks: []\n"))]);
        assert!(got.is_empty(), "{hosts}: {got:?}");
    }
}

#[test]
fn p9_3_a14_the_name_of_include_vars_in_the_kv_form_is_checked() {
    let got = lines(&[
        (
            "playbooks/site.yml",
            "- hosts: all\n  tasks:\n    - ansible.builtin.include_vars: file=v.yml name=ansible_ssh_common_args\n    - ansible.builtin.include_vars: file=v.yml name=ntp\n",
        ),
        ("playbooks/vars/v.yml", "a: 1\n"),
    ]);
    assert_eq!(got, ["playbooks/site.yml:3:A14"]);
}
