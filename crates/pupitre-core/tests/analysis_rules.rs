// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rules of 9.3 on plays, blocks, tasks and handlers: A1, A2, A3, A5, A10, A14 and A16 with
//! each form that the rule refuses, and the forms that stay valid (9.4, 9.5, 9.10, 9.16).

mod analysis_support;

use analysis_support::{deploy, lines, lr, only, play};

// ---- A1 ----------------------------------------------------------------------------------------

#[test]
fn p9_3_a1_a_module_outside_the_list() {
    let text = "\
- hosts: all
  tasks:
    - ansible.builtin.shell: id
    - copy: {content: x, dest: /a}
    - community.general.ufw: {}
    - ansible.legacy.copy: {content: x, dest: /b}
    - shell: id
    - \"{{ m }}\": {}
    - ansible.builtin.copy: {content: x, dest: /a}
";
    assert_eq!(deploy(text), lr(&[(3, "A1"), (5, "A1"), (7, "A1"), (8, "A1")]));
}

#[test]
fn p9_3_a1_a_short_name_gets_its_full_name_and_a_two_part_name_does_not() {
    let text = "\
- hosts: all
  tasks:
    - file: {path: /a, state: touch}
    - systemd_service: {name: a}
    - legacy.copy: {}
";
    assert_eq!(deploy(text), lr(&[(5, "A1")]));
}

#[test]
fn p9_3_a1_a_key_that_is_a_keyword_is_not_a_module() {
    let text = "\
- hosts: all
  tasks:
    - name: a
      ansible.builtin.command: id
      when: x is defined
      changed_when: false
      register: out
      no_log: true
      tags: [a]
      check_mode: false
      become: true
      throttle: 1
      timeout: 5
      notify: h
      environment: {A: b}
      loop: [1, 2]
      loop_control: {label: x}
      with_file: [a]
";
    assert_eq!(deploy(text), lr(&[]));
}

#[test]
fn p9_3_a1_the_rule_reads_each_place_of_the_code() {
    // A block with its parts, a handler, a pre task, a post task and a task file all use the list.
    let text = "\
- hosts: all
  pre_tasks:
    - ansible.builtin.shell: a
  post_tasks:
    - ansible.builtin.shell: b
  tasks:
    - block:
        - ansible.builtin.shell: c
      rescue:
        - ansible.builtin.shell: d
      always:
        - ansible.builtin.shell: e
  handlers:
    - name: h
      ansible.builtin.shell: f
";
    assert_eq!(deploy(text), lr(&[(3, "A1"), (5, "A1"), (8, "A1"), (10, "A1"), (12, "A1"), (15, "A1")]));
    let files = [
        ("playbooks/site.yml", "- hosts: all\n  tasks:\n    - ansible.builtin.include_tasks: more.yml\n"),
        ("playbooks/more.yml", "- ansible.builtin.shell: id\n"),
    ];
    assert_eq!(lines(&files), ["playbooks/more.yml:1:A1"]);
    let role = [("roles/web/tasks/main.yml", "- ansible.builtin.shell: id\n")];
    assert_eq!(lines(&role), ["roles/web/tasks/main.yml:1:A1"]);
}

#[test]
fn p9_6_the_lists_come_from_the_configuration_only() {
    // The same files give another result with another list: the folder never gives the lists.
    use analysis_support::{config, limits, texts};
    let files = texts(&[("playbooks/site.yml", "- hosts: all\n  tasks:\n    - ansible.builtin.shell: id\n")]);
    let mut cfg = config();
    assert_eq!(pupitre_core::analysis::analyse(&files, &cfg, &limits()).problems.len(), 1);
    cfg.modules.push("ansible.builtin.shell".to_string());
    assert!(pupitre_core::analysis::analyse(&files, &cfg, &limits()).problems.is_empty());
    // A file named like a rules file of the folder has no effect.
    let files = texts(&[
        ("playbooks/site.yml", "- hosts: all\n  tasks:\n    - ansible.builtin.shell: id\n"),
        ("configs/rules.yml", "allowed_modules: [ansible.builtin.shell]\n"),
        ("rules.yml", "modules: [ansible.builtin.shell]\n"),
    ]);
    assert_eq!(pupitre_core::analysis::analyse(&files, &config(), &limits()).problems.len(), 1);
}

// ---- A2 ----------------------------------------------------------------------------------------

#[test]
fn p9_3_a2_local_action_and_the_form_action_in_each_form() {
    let text = "\
- hosts: all
  tasks:
    - local_action: ansible.builtin.copy content=x dest=/a
    - action: ansible.builtin.copy content=x dest=/a
    - action: {module: ansible.builtin.copy, content: x, dest: /a}
";
    // The mapping form is refused too: ansible-core merges its own `args` (9.3, A2). The analysis reads no
    // module name from it, so a module outside the list gives no A1.
    assert_eq!(deploy(text), lr(&[(3, "A2"), (4, "A2"), (5, "A2")]));
    let text = "\
- hosts: all
  tasks:
    - action: {module: ansible.builtin.shell, cmd: id}
    - action: {cmd: id}
";
    assert_eq!(deploy(text), lr(&[(3, "A2"), (4, "A2")]));
}

#[test]
fn p9_3_a2_args_must_be_a_mapping_or_null() {
    let text = play(
        "    - ansible.builtin.copy:\n        dest: /tmp/a\n      args: \"{{ extra }}\"\n    - ansible.builtin.debug:\n      args: [msg]\n    - ansible.builtin.debug:\n      args:\n    - ansible.builtin.copy:\n        dest: /tmp/a\n      args:\n        content: x\n",
    );
    assert_eq!(deploy(&text), lr(&[(6, "A2"), (8, "A2")]));
}

// ---- A3 ----------------------------------------------------------------------------------------

const DELEGATION: &str = "\
- hosts: all
  tasks:
    - ansible.builtin.copy: {content: x, dest: /a}
      delegate_to: other
    - ansible.builtin.copy: {content: x, dest: /a}
      connection: local
    - ansible.builtin.copy: {content: x, dest: /a}
      delegate_facts: true
    - block:
        - ansible.builtin.copy: {content: x, dest: /a}
          delegate_to: x
      rescue:
        - ansible.builtin.copy: {content: x, dest: /a}
          connection: ssh
      always:
        - ansible.builtin.copy: {content: x, dest: /a}
          delegate_facts: true
  handlers:
    - name: h
      ansible.builtin.copy: {content: x, dest: /a}
      delegate_to: y
";

#[test]
fn p9_3_a3_delegation_and_connection_on_a_task_a_block_and_a_handler() {
    assert_eq!(
        deploy(DELEGATION),
        lr(&[(4, "A3"), (6, "A3"), (8, "A3"), (11, "A3"), (14, "A3"), (17, "A3"), (21, "A3")])
    );
    // The keywords of a block itself.
    let text = "- hosts: all\n  tasks:\n    - block: []\n      delegate_to: x\n      connection: ssh\n";
    assert_eq!(deploy(text), lr(&[(4, "A3"), (5, "A3")]));
}

#[test]
fn p9_3_a3_a_play_connection_is_local_or_ssh() {
    assert_eq!(deploy("- hosts: all\n  connection: local\n  tasks: []\n"), lr(&[]));
    assert_eq!(deploy("- hosts: all\n  connection: ssh\n  tasks: []\n"), lr(&[]));
    assert_eq!(deploy("- hosts: all\n  connection: winrm\n  tasks: []\n"), lr(&[(2, "A3")]));
    assert_eq!(deploy("- hosts: all\n  connection: \"{{ c }}\"\n  tasks: []\n"), lr(&[(2, "A3")]));
    assert_eq!(deploy("- hosts: all\n  connection: 3\n  tasks: []\n"), lr(&[(2, "A3")]));
}

#[test]
fn p9_3_a3_a_role_entry_and_the_apply_of_an_include() {
    let text = "- hosts: all\n  roles:\n    - {role: web, delegate_to: x}\n    - {role: web, connection: ssh}\n";
    let files = [("playbooks/site.yml", text), ("roles/web/tasks/main.yml", "- ansible.builtin.meta: noop\n")];
    assert_eq!(lines(&files), ["playbooks/site.yml:3:A3", "playbooks/site.yml:4:A3"]);
    let files = [
        (
            "playbooks/site.yml",
            "- hosts: all\n  tasks:\n    - ansible.builtin.include_tasks:\n        file: t.yml\n        apply:\n          delegate_to: x\n",
        ),
        ("playbooks/t.yml", "- ansible.builtin.meta: noop\n"),
    ];
    assert_eq!(lines(&files), ["playbooks/site.yml:6:A3"]);
    let files = [
        (
            "playbooks/site.yml",
            "- hosts: all\n  tasks:\n    - ansible.builtin.include_role:\n        name: web\n        apply: {connection: ssh}\n",
        ),
        ("roles/web/tasks/main.yml", "- ansible.builtin.meta: noop\n"),
    ];
    assert_eq!(lines(&files), ["playbooks/site.yml:5:A3"]);
    let role = [("roles/web/tasks/main.yml", "- ansible.builtin.copy: {content: x, dest: /a}\n  delegate_to: z\n")];
    assert_eq!(lines(&role), ["roles/web/tasks/main.yml:2:A3"]);
}

// ---- A5 ----------------------------------------------------------------------------------------

#[test]
fn p9_3_a5_hosts_names_no_local_host() {
    let hosts = |h: &str| deploy(&format!("- hosts: {h}\n  tasks: []\n"));
    assert_eq!(hosts("all"), lr(&[]));
    assert_eq!(hosts("web"), lr(&[]));
    assert_eq!(hosts("\"a:&b\""), lr(&[]));
    assert_eq!(hosts("[a, b]"), lr(&[]));
    // A template is permitted: the server resolves it (10.10).
    assert_eq!(hosts("\"{{ target_group }}\""), lr(&[]));
    assert_eq!(hosts("\"web:{{ extra }}\""), lr(&[]));
    for bad in [
        "localhost",
        "127.0.0.1",
        "\"::1\"",
        "LOCALHOST",
        "\"all:!x:localhost\"",
        "\"a,localhost\"",
        "\"{{ x }},localhost\"",
        "[a, localhost]",
        "[]",
        "3",
        "{a: b}",
    ] {
        assert_eq!(hosts(bad), lr(&[(1, "A5")]), "{bad}");
    }
    assert_eq!(deploy("- name: x\n  tasks: []\n"), lr(&[(1, "A5")]));
    // The fix of the table: a controller play names inventory hosts too.
    assert_eq!(deploy("- hosts: web\n  connection: local\n  tasks: []\n"), lr(&[]));
}

// ---- A10 ---------------------------------------------------------------------------------------

#[test]
fn p9_3_a10_the_refused_play_keywords_at_each_level() {
    let text = "\
- import_playbook: other.yml
- hosts: all
  collections: [a.b]
  module_defaults: {}
  tasks:
    - ansible.builtin.debug: {msg: x}
      collections: [a.b]
    - ansible.builtin.debug: {msg: x}
      module_defaults: {}
    - block:
        - ansible.builtin.debug: {msg: x}
      collections: [a.b]
    - ansible.builtin.import_playbook: other.yml
";
    assert_eq!(
        deploy(text),
        lr(&[(1, "A10"), (3, "A10"), (4, "A10"), (7, "A10"), (9, "A10"), (12, "A10"), (13, "A10")])
    );
    let text = "- ansible.builtin.import_playbook: other.yml\n";
    assert_eq!(deploy(text), lr(&[(1, "A10")]));
    // Also in meta/main.yml of a role.
    let files = [("roles/web/meta/main.yml", "collections: [a.b]\nmodule_defaults: {}\ndependencies: []\n")];
    assert_eq!(lines(&files), ["roles/web/meta/main.yml:1:A10", "roles/web/meta/main.yml:2:A10"]);
}

#[test]
fn p9_8_vars_prompt_is_permitted() {
    let text = "- hosts: all\n  vars_prompt:\n    - name: version\n      prompt: Which version\n      private: false\n  tasks: []\n";
    assert_eq!(deploy(text), lr(&[]));
    // A prompt that names a protected variable is a problem of A14.
    let text = "- hosts: all\n  vars_prompt:\n    - name: ansible_ssh_args\n      prompt: x\n    - name: pupitre_check\n      prompt: y\n  tasks: []\n";
    assert_eq!(deploy(text), lr(&[(3, "A14"), (5, "A14")]));
}

// ---- A14 ---------------------------------------------------------------------------------------

#[test]
fn p9_3_a14_a_task_sets_a_name_that_starts_with_ansible_at_run_time() {
    let text = "\
- hosts: all
  tasks:
    - ansible.builtin.set_fact: {ansible_user: root, ok: 1}
    - ansible.builtin.set_fact: ansible_host=a ok=1
    - ansible.builtin.stat: {path: /a}
      register: ansible_x
    - ansible.builtin.stat: {path: /a}
      register: \"{{ name }}\"
    - ansible.builtin.debug: {msg: x}
      loop: [1]
      loop_control: {loop_var: ansible_item, index_var: \"{{ i }}\"}
    - ansible.builtin.include_vars: {file: v.yml, name: ansible_v}
    - ansible.builtin.debug: {msg: x}
      vars: {ansible_user: root, fine: 1}
    - ansible.builtin.set_fact: {\"{{ n }}\": 1}
    - ansible.builtin.set_fact: free text words
    - ansible.builtin.set_fact: {ok: 1}
";
    let files = [("playbooks/site.yml", text), ("playbooks/v.yml", "a: 1\n")];
    assert_eq!(
        only("playbooks/site.yml", &files),
        lr(&[
            (3, "A14"),
            (4, "A14"),
            (6, "A14"),
            (8, "A14"),
            (11, "A14"),
            (12, "A14"),
            (14, "A14"),
            (15, "A14"),
            (16, "A14")
        ])
    );
}

#[test]
fn p9_4_add_host_is_refused_a14() {
    let text =
        play("    - ansible.builtin.add_host: {name: h, groups: g}\n    - ansible.builtin.add_host: name=h groups=g\n");
    assert_eq!(deploy(&text), lr(&[(4, "A14"), (5, "A14")]));
}

#[test]
fn p9_5_each_refused_connection_variable_is_refused_in_each_place() {
    use pupitre_core::analysis::REFUSED_VARIABLES;
    let names: Vec<&str> = REFUSED_VARIABLES.iter().map(|r| r.name).filter(|name| !name.contains(' ')).collect();
    assert_eq!(names.len(), 26);
    assert!(names.contains(&"ansible_facts_modules"));
    for name in names {
        let inventory = format!("all:\n  vars:\n    {name}: x\n  hosts:\n    web-01:\n      {name}: y\n");
        assert_eq!(
            lines(&[("inventories/production/hosts.yml", &inventory)]),
            ["inventories/production/hosts.yml:3:A14", "inventories/production/hosts.yml:6:A14"],
            "{name}"
        );
        let vars = format!("{name}: x\n");
        assert_eq!(
            lines(&[("inventories/production/group_vars/all.yml", &vars)]),
            ["inventories/production/group_vars/all.yml:1:A14"],
            "{name}"
        );
        assert_eq!(
            lines(&[("inventories/production/host_vars/web-01.yml", &vars)]),
            ["inventories/production/host_vars/web-01.yml:1:A14"],
            "{name}"
        );
        assert_eq!(lines(&[("roles/web/defaults/main.yml", &vars)]), ["roles/web/defaults/main.yml:1:A14"], "{name}");
        assert_eq!(lines(&[("roles/web/vars/main.yml", &vars)]), ["roles/web/vars/main.yml:1:A14"], "{name}");
        let play_vars = format!("- hosts: all\n  vars:\n    {name}: x\n  tasks: []\n");
        assert_eq!(deploy(&play_vars), lr(&[(3, "A14")]), "{name}");
        let task_vars = format!(
            "- hosts: all\n  tasks:\n    - ansible.builtin.debug: {{msg: x}}\n      vars:\n        {name}: x\n"
        );
        assert_eq!(deploy(&task_vars), lr(&[(5, "A14")]), "{name}");
        let block_vars = format!("- hosts: all\n  tasks:\n    - block: []\n      vars:\n        {name}: x\n");
        assert_eq!(deploy(&block_vars), lr(&[(5, "A14")]), "{name}");
        let fact = format!("- hosts: all\n  tasks:\n    - ansible.builtin.set_fact: {{{name}: x}}\n");
        assert_eq!(deploy(&fact), lr(&[(3, "A14")]), "{name}");
        let entry = format!("- hosts: all\n  roles:\n    - role: web\n      {name}: x\n");
        let files =
            [("playbooks/site.yml", entry.as_str()), ("roles/web/tasks/main.yml", "- ansible.builtin.meta: noop\n")];
        assert_eq!(lines(&files), ["playbooks/site.yml:4:A14"], "{name}");
    }
}

#[test]
fn p9_5_the_connection_variable_depends_on_its_value() {
    let hosts = |value: &str| {
        lines(&[(
            "inventories/production/hosts.yml",
            &format!("all:\n  hosts:\n    web-01:\n      ansible_connection: {value}\n"),
        )])
    };
    assert!(hosts("ssh").is_empty());
    assert!(hosts("local").is_empty());
    for bad in ["winrm", "docker", "\"{{ c }}\"", "3", "paramiko_ssh"] {
        assert_eq!(hosts(bad), ["inventories/production/hosts.yml:4:A14"], "{bad}");
    }
    let vars = |value: &str| {
        lines(&[("inventories/production/group_vars/all.yml", &format!("ansible_connection: {value}\n"))])
    };
    assert!(vars("ssh").is_empty());
    assert_eq!(vars("winrm"), ["inventories/production/group_vars/all.yml:1:A14"]);
    // A task never sets the variable, also with a good value.
    let text = play("    - ansible.builtin.set_fact: {ansible_connection: local}\n");
    assert_eq!(deploy(&text), lr(&[(4, "A14")]));
}

#[test]
fn p9_5_the_permitted_variables_stay_valid() {
    let hosts = "all:\n  hosts:\n    web-01:\n      ansible_host: 192.0.2.10\n      ansible_user: deploy\n      ansible_port: 22\n      ansible_become: true\n      ansible_python_interpreter: /usr/bin/python3\n";
    assert!(lines(&[("inventories/production/hosts.yml", hosts)]).is_empty());
    let ini =
        "[web]\nweb-01 ansible_host=192.0.2.10 ansible_user=deploy ansible_port=22\n[web:vars]\nansible_become=true\n";
    assert!(lines(&[("inventories/production/hosts", ini)]).is_empty());
    let vars = "ansible_user: deploy\nansible_become: true\n";
    assert!(lines(&[("inventories/production/group_vars/all.yml", vars)]).is_empty());
}

#[test]
fn p9_5_the_ini_form_of_a_hosts_file_is_read_as_well() {
    let ini = "[web]\nweb-01 ansible_ssh_args=\"-o X=y\" ansible_user=deploy\n[web:vars]\nansible_password=secret\nansible_connection=winrm\n";
    assert_eq!(
        lines(&[("inventories/production/hosts", ini)]),
        [
            "inventories/production/hosts:2:A14",
            "inventories/production/hosts:4:A14",
            "inventories/production/hosts:5:A14"
        ]
    );
}

#[test]
fn p9_10_a_name_that_starts_with_pupitre_is_reserved_in_each_place() {
    for name in ["pupitre_check", "pupitre_run_id", "pupitre_render_dir", "pupitre_other"] {
        let vars = format!("{name}: 1\n");
        for path in [
            "inventories/production/group_vars/all.yml",
            "inventories/production/host_vars/web-01.yml",
            "roles/web/defaults/main.yml",
            "roles/web/vars/main.yml",
        ] {
            assert_eq!(lines(&[(path, &vars)]), [format!("{path}:1:A14")], "{path} {name}");
        }
        let inventory = format!("all:\n  vars:\n    {name}: 1\n");
        assert_eq!(
            lines(&[("inventories/production/hosts.yml", &inventory)]),
            ["inventories/production/hosts.yml:3:A14"]
        );
        let ini = format!("[web]\nweb-01 {name}=1\n");
        assert_eq!(lines(&[("inventories/production/hosts", &ini)]), ["inventories/production/hosts:2:A14"]);
        let play_vars = format!("- hosts: all\n  vars:\n    {name}: 1\n  tasks: []\n");
        assert_eq!(deploy(&play_vars), lr(&[(3, "A14")]));
        let fact = play(&format!("    - ansible.builtin.set_fact: {{{name}: 1}}\n"));
        assert_eq!(deploy(&fact), lr(&[(4, "A14")]));
        let reg = play(&format!("    - ansible.builtin.stat: {{path: /a}}\n      register: {name}\n"));
        assert_eq!(deploy(&reg), lr(&[(5, "A14")]));
    }
    // The reserved variables are read, never set.
    let text = play("    - ansible.builtin.debug: {msg: \"{{ pupitre_run_id }}\"}\n      when: not pupitre_check\n");
    assert_eq!(deploy(&text), lr(&[]));
}

#[test]
fn p9_3_a14_a_variables_file_named_by_a_play_or_a_task_is_read() {
    let files = [
        (
            "playbooks/site.yml",
            "- hosts: all\n  vars_files: [vars/v.yml]\n  tasks:\n    - ansible.builtin.include_vars: vars/w.yml\n",
        ),
        ("playbooks/vars/v.yml", "ansible_ssh_args: x\n"),
        ("playbooks/vars/w.yml", "pupitre_check: 1\n"),
    ];
    assert_eq!(lines(&files), ["playbooks/vars/v.yml:1:A14", "playbooks/vars/w.yml:1:A14"]);
}

// ---- A16 ---------------------------------------------------------------------------------------

#[test]
fn p9_3_a16_remote_user_stays_on_the_play() {
    let text = "\
- hosts: all
  remote_user: deploy
  tasks:
    - ansible.builtin.debug: {msg: x}
      remote_user: root
    - block:
        - ansible.builtin.debug: {msg: x}
          remote_user: root
      remote_user: root
  handlers:
    - name: h
      ansible.builtin.debug: {msg: x}
      remote_user: root
";
    assert_eq!(deploy(text), lr(&[(5, "A16"), (8, "A16"), (9, "A16"), (13, "A16")]));
    let text = "- hosts: all\n  roles:\n    - {role: web, remote_user: root}\n";
    let files = [("playbooks/site.yml", text), ("roles/web/tasks/main.yml", "- ansible.builtin.meta: noop\n")];
    assert_eq!(lines(&files), ["playbooks/site.yml:3:A16"]);
    let files = [("roles/web/tasks/main.yml", "- ansible.builtin.meta: noop\n  remote_user: root\n")];
    assert_eq!(lines(&files), ["roles/web/tasks/main.yml:2:A16"]);
}

#[test]
fn p9_3_a16_the_user_of_the_play_and_of_the_host_stay_valid() {
    assert_eq!(deploy("- hosts: all\n  remote_user: deploy\n  tasks: []\n"), lr(&[]));
    assert!(
        lines(&[("inventories/production/hosts.yml", "all:\n  hosts:\n    web-01:\n      ansible_user: deploy\n")])
            .is_empty()
    );
}

// ---- controller plays (9.7) ----------------------------------------------------------------------

#[test]
fn p9_7_a_controller_play_writes_only_in_the_render_folder() {
    let text = "\
- hosts: web
  connection: local
  tasks:
    - ansible.builtin.copy: {content: x, dest: \"{{ pupitre_render_dir }}\"}
    - ansible.builtin.copy: {content: x, dest: \"{{ pupitre_render_dir }}/out/a.conf\"}
    - ansible.builtin.copy: {content: x, dest: \"{{pupitre_render_dir}}/a.conf\"}
    - ansible.builtin.copy: {content: x, dest: out.conf}
    - ansible.builtin.copy: {content: x, dest: /etc/a.conf}
    - ansible.builtin.copy: {content: x, dest: \"{{ other }}/a.conf\"}
    - ansible.builtin.copy: {content: x, dest: \"{{ pupitre_render_dir }}/../a.conf\"}
    - ansible.builtin.copy: {content: x, dest: \"{{ pupitre_render_dir }}x\"}
    - ansible.builtin.copy: content=x dest={{ pupitre_render_dir }}/a.conf
    - ansible.builtin.copy: content=x dest=a.conf
";
    assert_eq!(deploy(text), lr(&[(8, "A8"), (9, "A8"), (10, "A8"), (11, "A8"), (12, "A8")]));
    // A play that is not a controller play writes where it needs.
    let text = "- hosts: web\n  tasks:\n    - ansible.builtin.copy: {content: x, dest: /etc/a.conf}\n    - ansible.builtin.copy: {content: x, dest: \"{{ conf_dir }}/a\"}\n";
    assert_eq!(deploy(text), lr(&[]));
}

#[test]
fn p9_7_the_check_follows_an_include_and_a_role_of_a_controller_play() {
    let files = [
        (
            "playbooks/site.yml",
            "- hosts: web\n  connection: local\n  roles: [web]\n  tasks:\n    - ansible.builtin.include_tasks: more.yml\n",
        ),
        ("playbooks/more.yml", "- ansible.builtin.copy: {content: x, dest: /etc/a}\n"),
        ("roles/web/tasks/main.yml", "- ansible.builtin.copy: {content: x, dest: /etc/b}\n"),
        // A file that is not refused: the role folder stays a role folder (9.3, A9).
        ("roles/web/files/keep.txt", "x\n"),
    ];
    assert_eq!(lines(&files), ["playbooks/more.yml:1:A8", "roles/web/tasks/main.yml:1:A8"]);
    // The role of a play that is not a controller play is free.
    let files = [
        ("playbooks/site.yml", "- hosts: web\n  roles: [web]\n"),
        ("roles/web/tasks/main.yml", "- ansible.builtin.copy: {content: x, dest: /etc/b}\n"),
    ];
    assert!(lines(&files).is_empty());
}
