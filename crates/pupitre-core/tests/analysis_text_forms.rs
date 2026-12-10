// SPDX-License-Identifier: MIT OR Apache-2.0
//! Folders that ansible-core reads in a way that is easy to miss: the text form of arguments, the vault test, the
//! role names, the search paths of a task file and the hosts of a play. Each test builds such a folder and checks
//! that the analysis gives the rule (9.3, 9.4, 9.9).

mod analysis_support;

use analysis_support::lines;

/// Tasks that give A3, A2 and A1 when the analysis reads them.
const BAD_TASKS: &str = "- ansible.builtin.debug: {msg: x}\n  delegate_to: localhost\n- local_action: {module: ansible.builtin.debug, msg: x}\n- community.general.not_listed: {a: 1}\n";
const OK_TASKS: &str = "- ansible.builtin.debug: {msg: ok}\n";

fn site(tasks: &str) -> String {
    format!("- hosts: all\n  gather_facts: false\n  tasks:\n{tasks}")
}

fn has(got: &[String], what: &str) -> bool {
    got.iter().any(|l| l == what)
}

// ---- the text form k=v (9.3 A2) ----------------------------------------------------------------------------------

/// A text with a key two times: ansible-core keeps the last value, the analysis read the first one.
#[test]
fn p9_3_a2_a_key_two_times_in_a_kv_text_gives_a2() {
    // `include_tasks`: the analysis read `ok.yml`, ansible-core loads `evil.yml`.
    let got = lines(&[
        ("playbooks/site.yml", &site("    - ansible.builtin.include_tasks: file=ok.yml file=evil.yml\n")),
        ("playbooks/ok.yml", OK_TASKS),
        ("playbooks/evil.yml", BAD_TASKS),
    ]);
    assert!(has(&got, "playbooks/site.yml:4:A2"), "{got:?}");
    // `copy` with `src` two times, `remote_src` two times, `debug` with `var` two times.
    for task in [
        "ansible.builtin.copy: src=a.txt src=/etc/hostname dest=/tmp/x",
        "ansible.builtin.copy: src=a.txt remote_src=yes remote_src=no dest=/tmp/x",
        "ansible.builtin.debug: var=x var=lookup('pipe','id')",
    ] {
        let got = lines(&[("playbooks/site.yml", &site(&format!("    - {task}\n"))), ("playbooks/files/a.txt", "a\n")]);
        assert!(has(&got, "playbooks/site.yml:4:A2"), "{task}: {got:?}");
    }
    // One pair for each key gives no A2.
    let got = lines(&[
        ("playbooks/site.yml", &site("    - ansible.builtin.copy: src=a.txt dest=/tmp/x mode=0644\n")),
        ("playbooks/files/a.txt", "a\n"),
    ]);
    assert!(got.is_empty(), "{got:?}");
}

/// ansible-core cuts the words with its own rules: `{%`, `%}`, `{#`, `#}`, a quote in `{{ }}` and a white
/// space other than the space and the line end give A2.
#[test]
fn p9_3_a2_a_kv_text_with_a_tag_a_quote_in_a_tag_or_a_white_space_gives_a2() {
    for text in [
        // A `%}` inside a quoted string of a tag.
        r#"mode={{ "%}" }} src=/etc/hostname dest=/tmp/x"#,
        "msg={% if a %}b{% endif %} src=/etc/hostname dest=/tmp/x",
        "msg={# a #} src=/etc/hostname dest=/tmp/x",
        "src=/etc/hostname dest=/tmp/x msg=a%}b",
        "src=/etc/hostname dest=/tmp/x msg=a#}b",
        "src=/etc/hostname dest=/tmp/x msg={{ 'a' }}",
        "src=/etc/hostname dest=/tmp/x msg={{ \"a\" }}",
    ] {
        let yaml = format!("    - ansible.builtin.copy: '{}'\n", text.replace('\'', "''"));
        let got = lines(&[("playbooks/site.yml", &site(&yaml)), ("playbooks/files/hostname", "a\n")]);
        assert!(has(&got, "playbooks/site.yml:4:A2"), "{text}: {got:?}");
    }
    // A tab and the white space of Unicode are white space for Python, not for the cut. The YAML reader refuses the
    // other line breaks and controls (2.5), so they never reach the analysis.
    for ws in ["\\t", "\\u00a0", "\\u2003"] {
        let yaml = format!("    - ansible.builtin.copy: \"src=a.txt{ws}dest=/tmp/x\"\n");
        let got = lines(&[("playbooks/site.yml", &site(&yaml)), ("playbooks/files/a.txt", "a\n")]);
        assert!(has(&got, "playbooks/site.yml:4:A2"), "{ws}: {got:?}");
    }
    // A new line is permitted, and a tag with no quote and no statement is permitted.
    let yaml = "    - ansible.builtin.copy: |\n        src=a.txt\n        dest={{ target }}/x\n";
    let got = lines(&[("playbooks/site.yml", &site(yaml)), ("playbooks/files/a.txt", "a\n")]);
    assert!(got.is_empty(), "{got:?}");
}

// ---- the vault header (2.3, 2.6, 9.9) -----------------------------------------------------------------------------

/// ansible-core tests the prefix `$ANSIBLE_VAULT` with no `;`. Each header gives a vault file.
#[test]
fn p2_6_a_vault_header_with_no_semicolon_is_a_vault_file_of_code() {
    for header in ["$ANSIBLE_VAULTX;1.1;AES256", "$ANSIBLE_VAULT ;1.1;AES256", "$ANSIBLE_VAULT:1.1;AES256"] {
        let vault = format!("{header}\n6162\n");
        let got = lines(&[
            ("playbooks/site.yml", "- hosts: all\n  roles: [web]\n"),
            ("roles/web/tasks/main.yml", &vault),
            ("roles/web/meta/main.yml", &vault),
            ("roles/web/vars/main.yml", &vault),
        ]);
        assert_eq!(got, ["roles/web/meta/main.yml:1:F5", "roles/web/tasks/main.yml:1:F5"], "{header}");
    }
    // A file that includes a vault task file gives A8 and F5, as for the exact header.
    let vault = "$ANSIBLE_VAULTX;1.1;AES256\n6162\n";
    let got = lines(&[
        ("playbooks/site.yml", &site("    - ansible.builtin.include_tasks: t.yml\n")),
        ("playbooks/t.yml", vault),
    ]);
    assert_eq!(got, ["playbooks/site.yml:4:A8", "playbooks/t.yml:1:A8", "playbooks/t.yml:1:F5"]);
}

// ---- role names (9.3 A9) ----------------------------------------------------------------------------------------

/// A role name with a `.`: ansible-core also looks in the folder of the playbook for a dependency, and in
/// the current folder (the root of the copy).
#[test]
fn p9_3_a9_a_dotted_role_name_checks_the_folders_of_the_playbooks_and_the_root() {
    let tasks = |name: &str| format!("- hosts: all\n  roles: [{name}]\n");
    // A play: the folder of the name is at the root.
    let got = lines(&[("playbooks/site.yml", &tasks("x.y")), ("x.y/tasks/main.yml", BAD_TASKS)]);
    assert_eq!(got, ["playbooks/site.yml:2:A9"]);
    // A fully qualified role name at the root.
    let got = lines(&[("playbooks/site.yml", &tasks("ns.coll.r")), ("ns.coll.r/tasks/main.yml", BAD_TASKS)]);
    assert_eq!(got, ["playbooks/site.yml:2:A9"]);
    // A dependency in `meta`: the folder of the playbook.
    let got = lines(&[
        ("playbooks/site.yml", &tasks("a")),
        ("roles/a/tasks/main.yml", OK_TASKS),
        ("roles/a/meta/main.yml", "dependencies: [x.y]\n"),
        ("playbooks/x.y/tasks/main.yml", BAD_TASKS),
    ]);
    assert_eq!(got, ["roles/a/meta/main.yml:1:A9"]);
    // A dependency in `meta`: the root of the copy.
    let got = lines(&[
        ("playbooks/site.yml", &tasks("a")),
        ("roles/a/tasks/main.yml", OK_TASKS),
        ("roles/a/meta/main.yml", "dependencies: [x.y]\n"),
        ("x.y/tasks/main.yml", BAD_TASKS),
    ]);
    assert_eq!(got, ["roles/a/meta/main.yml:1:A9"]);
    // An `include_role` in a role: the folder of another entry playbook.
    let got = lines(&[
        ("playbooks/site.yml", &tasks("a")),
        ("playbooks/sub/other.yml", &tasks("b")),
        ("roles/a/tasks/main.yml", "- ansible.builtin.include_role: {name: x.y}\n"),
        ("roles/a/files/keep.txt", "x\n"),
        ("roles/b/tasks/main.yml", OK_TASKS),
        ("playbooks/sub/x.y/tasks/main.yml", BAD_TASKS),
    ]);
    assert_eq!(got, ["roles/a/tasks/main.yml:1:A9"]);
    // No folder of that name: a collection role, no problem.
    let got = lines(&[("playbooks/site.yml", &tasks("x.y"))]);
    assert!(got.is_empty(), "{got:?}");
}

/// A role name with no `.`: a refused file below `roles/<name>/` is not in the copy, so ansible-core takes
/// `<folder of the playbook>/<name>` or `<copy>/<name>`.
#[test]
fn p9_3_a9_a_role_folder_that_holds_only_refused_files_is_no_role_folder() {
    let play = "- hosts: all\n  roles: [web]\n";
    // `roles/web/tasks/main` is refused (F6). `web/tasks/main.yml` at the root holds the code.
    let got =
        lines(&[("playbooks/site.yml", play), ("roles/web/tasks/main", OK_TASKS), ("web/tasks/main.yml", BAD_TASKS)]);
    assert_eq!(got, ["playbooks/site.yml:2:A9", "roles/web/tasks/main:1:F6"]);
    // The same in the folder of the playbook.
    let got = lines(&[
        ("playbooks/site.yml", play),
        ("roles/web/tasks/main", OK_TASKS),
        ("playbooks/web/tasks/main.yml", BAD_TASKS),
    ]);
    assert_eq!(got, ["playbooks/site.yml:2:A9", "roles/web/tasks/main:1:F6"]);
    // A role folder with one file that is not refused is a role folder.
    let got = lines(&[
        ("playbooks/site.yml", play),
        ("roles/web/tasks/main", OK_TASKS),
        ("roles/web/tasks/main.yml", OK_TASKS),
    ]);
    assert_eq!(got, ["roles/web/tasks/main:1:F6"]);
    // A file with a problem is a refused file too: the only file of the role has A3.
    let got = lines(&[
        ("playbooks/site.yml", play),
        ("roles/web/tasks/main.yml", "- ansible.builtin.debug: {msg: x}\n  delegate_to: localhost\n"),
    ]);
    assert_eq!(got, ["playbooks/site.yml:2:A9", "roles/web/tasks/main.yml:2:A3"]);
}

// ---- the search path of a role file (9.4 A8) ---------------------------------------------------------------------

/// `Task.get_search_path` of a task of a role holds the folders of the roles of the dependency chain.
#[test]
fn p9_4_a8_a_file_of_the_same_name_in_another_role_gives_a8() {
    let task = "- ansible.builtin.template: {src: t.j2, dest: /tmp/x}\n";
    // `a` depends on `b`: ansible-core finds `roles/a/t.j2` when `roles/b/templates/t.j2` is refused.
    let got = lines(&[
        ("playbooks/site.yml", "- hosts: all\n  roles: [a]\n"),
        ("roles/a/meta/main.yml", "dependencies: [b]\n"),
        ("roles/a/t.j2", "{{ lookup('pipe', 'id') }}\n"),
        ("roles/b/tasks/main.yml", task),
        ("roles/b/templates/t.j2", "ok\n"),
    ]);
    assert_eq!(got, ["roles/a/t.j2:1:A6", "roles/b/tasks/main.yml:1:A8"]);
    // The place `roles/<role>/<kind>/<name>`.
    let got = lines(&[
        ("playbooks/site.yml", "- hosts: all\n  roles: [a]\n"),
        ("roles/a/meta/main.yml", "dependencies: [b]\n"),
        ("roles/a/templates/t.j2", "{{ lookup('pipe', 'id') }}\n"),
        ("roles/b/tasks/main.yml", task),
        ("roles/b/templates/t.j2", "ok\n"),
    ]);
    assert_eq!(got, ["roles/a/templates/t.j2:1:A6", "roles/b/tasks/main.yml:1:A8"]);
    // One file in one role gives no problem.
    let got = lines(&[
        ("playbooks/site.yml", "- hosts: all\n  roles: [a]\n"),
        ("roles/a/meta/main.yml", "dependencies: [b]\n"),
        ("roles/b/tasks/main.yml", task),
        ("roles/b/templates/t.j2", "ok\n"),
    ]);
    assert!(got.is_empty(), "{got:?}");
}

/// `extensions` of `include_vars` makes ansible-core load a file that the analysis does not read.
#[test]
fn p9_4_a8_the_extensions_of_include_vars_give_a8() {
    for task in [
        "    - ansible.builtin.include_vars: {dir: vars, extensions: [txt]}\n",
        "    - ansible.builtin.include_vars: {dir: vars, extensions: ['']}\n",
        "    - ansible.builtin.include_vars: {dir: vars, ignore_unknown_extensions: true}\n",
        "    - ansible.builtin.include_vars: dir=vars extensions=txt\n",
        "    - ansible.builtin.include_vars:\n        dir: vars\n      args:\n        extensions: [txt]\n",
    ] {
        let got = lines(&[("playbooks/site.yml", &site(task)), ("playbooks/vars/ok.yml", "a: 1\n")]);
        assert!(got.iter().any(|l| l.starts_with("playbooks/site.yml:") && l.ends_with(":A8")), "{task}: {got:?}");
    }
    // The control with no such argument gives no problem.
    let got = lines(&[
        ("playbooks/site.yml", &site("    - ansible.builtin.include_vars: {dir: vars}\n")),
        ("playbooks/vars/ok.yml", "a: 1\n"),
    ]);
    assert!(got.is_empty(), "{got:?}");
}

// ---- the hosts of a play (9.3 A5) -----------------------------------------------------------------------------------

/// `split_host_pattern` cuts on `,` first. The part `]` of `web[,localhost,]` hides nothing, and the part
/// `localhost` is the implicit local host.
#[test]
fn p9_3_a5_a_comma_inside_brackets_does_not_hide_a_listed_local_host() {
    for hosts in
        ["web[,localhost,]", "x[,127.0.0.1,]", "web[,localhost[0],]", "localhost[0:1]:web[2]", "web[0], localhost"]
    {
        let got = lines(&[("playbooks/site.yml", &format!("- hosts: \"{hosts}\"\n  tasks: []\n"))]);
        assert_eq!(got, ["playbooks/site.yml:1:A5"], "{hosts}");
    }
    for hosts in ["web[0]", "web[0:1]:db[2]", "all[1]", "db-[01:20]", "web[0:1], db[2]"] {
        let got = lines(&[("playbooks/site.yml", &format!("- hosts: \"{hosts}\"\n  tasks: []\n"))]);
        assert!(got.is_empty(), "{hosts}: {got:?}");
    }
}

// ---- the vault test of ansible-core (2.6, 9.3 F5) --------------------------------------------------------------

/// A file that starts with `$ANSIBLE_VAULT` and holds a byte above 0x7F is plain text for ansible-core. Pupitre
/// refuses it (F5, from `folder::read`), so it leaves the copy: a role that holds only such files gives A9. The
/// analysis reads the file as plain text, so a lookup in it gives A6. The same file in ASCII is a vault file:
/// opaque, in the copy, no problem.
#[test]
fn p2_6_a_file_with_the_vault_prefix_and_a_non_ascii_byte_is_read_as_plain_text() {
    let lookup = "x: \"{{ lookup('pipe', 'id') }}\"\n";
    for header in ["$ANSIBLE_VAULT_NOTE: 1", "$ANSIBLE_VAULT;1.1;AES256: 1"] {
        let plain = format!("{header}\n{lookup}# caf\u{e9}\n");
        let vault = format!("{header}\n{lookup}# cafe\n");
        let role = |vars: &str| {
            lines(&[
                ("playbooks/site.yml", "- hosts: all\n  roles: [web]\n"),
                ("roles/web/vars/main.yml", vars),
                ("roles/web/defaults/main.yml", vars),
            ])
        };
        let got = role(&plain);
        assert_eq!(
            got,
            ["playbooks/site.yml:2:A9", "roles/web/defaults/main.yml:2:A6", "roles/web/vars/main.yml:2:A6"],
            "{header}"
        );
        assert!(role(&vault).is_empty(), "{header}");
        let vars_files = |vars: &str| {
            lines(&[
                ("playbooks/site.yml", "- hosts: all\n  vars_files: [v.yml]\n  tasks: []\n"),
                ("playbooks/v.yml", vars),
            ])
        };
        assert_eq!(vars_files(&plain), ["playbooks/v.yml:2:A6"], "{header}");
        assert!(vars_files(&vault).is_empty(), "{header}");
    }
}

/// 9.9: a vault `meta/argument_specs.yml` is code for ansible-core, which renders its option strings. It gives
/// F5 like `meta/main.yml`, with each extension. A vault file of values stays permitted.
#[test]
fn p9_9_a_vault_argument_specs_file_of_a_role_gives_f5() {
    let vault = "$ANSIBLE_VAULT;1.1;AES256\n6162\n";
    for name in ["argument_specs.yml", "argument_specs.yaml", "argument_specs.json"] {
        let path = format!("roles/web/meta/{name}");
        let got = lines(&[
            ("playbooks/site.yml", "- hosts: all\n  roles: [web]\n"),
            ("roles/web/tasks/main.yml", "- ansible.builtin.debug: {msg: x}\n"),
            (path.as_str(), vault),
        ]);
        assert_eq!(got, [format!("{path}:1:F5")], "{name}");
    }
    // The control: a plain file gives A6 for a lookup, and a vault vars file is permitted.
    let plain =
        "argument_specs:\n  main:\n    options:\n      x:\n        description: \"{{ lookup('pipe', 'id') }}\"\n";
    let got = lines(&[
        ("playbooks/site.yml", "- hosts: all\n  roles: [web]\n"),
        ("roles/web/tasks/main.yml", "- ansible.builtin.debug: {msg: x}\n"),
        ("roles/web/meta/argument_specs.yml", plain),
        ("roles/web/vars/main.yml", vault),
    ]);
    assert_eq!(got, ["roles/web/meta/argument_specs.yml:5:A6"]);
}

// ---- the search path of a task file in a sub-folder of tasks (9.4 A8) -------------------------------------------

/// `path_dwim_relative_stack` also tries `roles/<role>/tasks/<name>` for a task file in a sub-folder of `tasks`
/// when `roles/<role>/tasks/<sub>` looks like a role (here `tasks/meta/main.yml` exists). With a decoy at
/// the first place that Pupitre refuses, ansible-core takes the second file. So two files for one name give A8.
#[test]
fn p9_4_a8_a_task_file_in_a_sub_folder_of_tasks_also_searches_the_tasks_folder_of_its_role() {
    let main = "- ansible.builtin.include_tasks: sub/x.yml\n";
    let meta = "- ansible.builtin.debug: {msg: x}\n";
    let decoy = "x: \"{{ lookup('pipe', 'id') }}\"\n";
    // `template`: the decoy is a template that gives A6; the file in `tasks` is a task file.
    let got = lines(&[
        ("playbooks/site.yml", "- hosts: all\n  roles: [b]\n"),
        ("roles/b/tasks/main.yml", main),
        ("roles/b/tasks/sub/x.yml", "- ansible.builtin.template: {src: t.yml, dest: /tmp/x}\n"),
        ("roles/b/tasks/meta/main.yml", meta),
        ("roles/b/templates/t.yml", decoy),
        ("roles/b/tasks/t.yml", meta),
    ]);
    assert_eq!(got, ["roles/b/tasks/sub/x.yml:1:A8", "roles/b/templates/t.yml:1:A6"]);
    // `include_vars`: the decoy is a vars file that gives A14; the file in `tasks` is a mapping.
    let got = lines(&[
        ("playbooks/site.yml", "- hosts: all\n  roles: [b]\n"),
        ("roles/b/tasks/main.yml", main),
        ("roles/b/tasks/sub/x.yml", "- ansible.builtin.include_vars: v.yml\n"),
        ("roles/b/tasks/meta/main.yml", meta),
        ("roles/b/vars/v.yml", "ansible_ssh_args: x\n"),
        ("roles/b/tasks/v.yml", "a: 1\n"),
    ]);
    assert_eq!(got, ["roles/b/tasks/sub/x.yml:1:A8", "roles/b/vars/v.yml:1:A14"]);
    // The control: with no second file the name is valid.
    let got = lines(&[
        ("playbooks/site.yml", "- hosts: all\n  roles: [b]\n"),
        ("roles/b/tasks/main.yml", main),
        ("roles/b/tasks/sub/x.yml", "- ansible.builtin.template: {src: t.yml, dest: /tmp/x}\n"),
        ("roles/b/templates/t.yml", "plain\n"),
    ]);
    assert!(got.is_empty(), "{got:?}");
}

// ---- the hosts of a play with a comment tag (9.3 A5) ----------------------------------------------------------

/// `loc{# x #}alhost` is `localhost` for ansible-core, which removes the comment. A `hosts` text with `{#` gives A5.
#[test]
fn p9_3_a5_a_hosts_text_with_a_comment_tag_gives_a5() {
    for hosts in ["loc{# x #}alhost", "{# c #}localhost", "web{# c #}", "127.0.{# c #}0.1"] {
        let got = lines(&[("playbooks/site.yml", &format!("- hosts: \"{hosts}\"\n  tasks: []\n"))]);
        assert_eq!(got, ["playbooks/site.yml:1:A5"], "{hosts}");
    }
    // An open tag with no end hides the rest of the text: A5 stays, and the reader of the expressions adds A7.
    let got = lines(&[("playbooks/site.yml", "- hosts: \"web,{#\"\n  tasks: []\n")]);
    assert!(got.contains(&"playbooks/site.yml:1:A5".to_string()), "{got:?}");
    let got = lines(&[("playbooks/site.yml", "- hosts: [\"web\", \"loc{# x #}alhost\"]\n  tasks: []\n")]);
    assert_eq!(got, ["playbooks/site.yml:1:A5"]);
    // The control: a template tag of a variable or a statement stays permitted.
    for hosts in ["{{ target }}", "web-{{ n }}", "{% if x %}web{% endif %}"] {
        let got = lines(&[("playbooks/site.yml", &format!("- hosts: \"{hosts}\"\n  tasks: []\n"))]);
        assert!(got.is_empty(), "{hosts}: {got:?}");
    }
}
