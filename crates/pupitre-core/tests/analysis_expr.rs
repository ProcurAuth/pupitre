// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rules about expressions and templates: A6 (lookups), A7 (safe expressions) and A15 (no Jinja
//! header), and the forms that ansible-core reads in another way than a first reader (9.3, 9.16).
//! Each test of a form that two readers could read in two ways names a case that an earlier version
//! of the analysis missed and that a real ansible-core ran.

mod analysis_support;

use analysis_support::{deploy, lines, lr, pb, play};

// ---- A6 ----------------------------------------------------------------------------------------

#[test]
fn p9_3_a6_a_lookup_outside_the_list_in_each_place() {
    let text = "\
- hosts: all
  vars:
    a: \"{{ lookup('file', 'x') }}\"
    b: \"{{ lookup('pipe', 'id') }}\"
  tasks:
    - ansible.builtin.debug: {msg: \"{{ query('env', 'HOME') }}\"}
      when: lookup('pipe', 'id') == 'x'
    - ansible.builtin.debug: {msg: x}
      loop: \"{{ q('pipe', 'id') }}\"
    - ansible.builtin.debug: {msg: x}
      with_items: [1]
    - ansible.builtin.debug: {msg: x}
      with_file: [a]
    - ansible.builtin.assert: {that: [\"lookup('pipe', 'a')\"]}
    - ansible.builtin.debug: {var: \"lookup('pipe', 'a')\"}
";
    assert_eq!(deploy(text), lr(&[(4, "A6"), (6, "A6"), (7, "A6"), (9, "A6"), (11, "A6"), (14, "A6"), (15, "A6")]));
}

#[test]
fn p9_3_a6_each_form_that_the_reader_cannot_prove() {
    for expr in [
        "lookup('pi' ~ 'pe')",
        "lookup(name)",
        "lookup('file' | lower)",
        "(lookup)('file', 'x')",
        "lookup",
        "query",
        "lookup()",
        "lookup('fi' 'le')",
    ] {
        let text = format!("- hosts: all\n  vars:\n    a: \"{{{{ {expr} }}}}\"\n");
        assert_eq!(deploy(&text), lr(&[(3, "A6")]), "{expr}");
    }
}

#[test]
fn p9_3_a6_the_full_name_of_a_builtin_lookup_is_the_short_name() {
    use analysis_support::{config, limits, texts};
    use pupitre_core::analysis::analyse;
    let files = texts(&[(
        "playbooks/site.yml",
        "- hosts: all\n  vars:\n    a: \"{{ lookup('ansible.builtin.file', 'x') }}\"\n    b: \"{{ lookup('file', 'x') }}\"\n    c: \"{{ lookup('ansible.builtin.env', 'x') }}\"\n",
    )]);
    let mut cfg = config();
    cfg.lookups = vec!["file".to_string()];
    let a = analyse(&files, &cfg, &limits());
    let lines: Vec<u32> = a.problems.values().flatten().map(|p| p.line).collect();
    assert_eq!(lines, vec![5]);
    // The list can hold the full form. The short name and the full name give the same lookup.
    cfg.lookups = vec!["ansible.builtin.file".to_string()];
    let a = analyse(&files, &cfg, &limits());
    let lines: Vec<u32> = a.problems.values().flatten().map(|p| p.line).collect();
    assert_eq!(lines, vec![5]);
    // An empty list refuses each lookup (6.13).
    cfg.lookups = vec![];
    let a = analyse(&files, &cfg, &limits());
    let lines: Vec<u32> = a.problems.values().flatten().map(|p| p.line).collect();
    assert_eq!(lines, vec![3, 4, 5]);
}

#[test]
fn p9_3_a6_with_name_is_a_call_of_the_lookup() {
    let text = play(
        "    - ansible.builtin.debug: {msg: x}\n      with_items: [1]\n    - ansible.builtin.debug: {msg: x}\n      with_file: [a]\n    - ansible.builtin.debug: {msg: x}\n      with_: [a]\n",
    );
    assert_eq!(deploy(&text), lr(&[(5, "A6"), (9, "A6")]));
}

// ---- A7 ----------------------------------------------------------------------------------------

#[test]
fn p9_3_a7_double_underscore_attr_and_the_names_of_jinja() {
    for expr in [
        "x.__class__",
        "x['__class__']",
        "x | attr('a')",
        "self",
        "cycler",
        "joiner",
        "namespace",
        "lipsum",
        "a @ b",
        "(((((((((((((((((((((((((((((((((1)))))))))))))))))))))))))))))))))",
    ] {
        let text = format!("- hosts: all\n  vars:\n    a: \"{{{{ {expr} }}}}\"\n");
        assert_eq!(deploy(&text), lr(&[(3, "A7")]), "{expr}");
    }
    assert_eq!(deploy("- hosts: all\n  vars:\n    a: \"{% filter attr('x') %}y{% endfilter %}\"\n"), lr(&[(3, "A7")]));
    assert_eq!(deploy("- hosts: all\n  vars:\n    a: \"{{ x \"\n"), lr(&[(3, "A7")]));
}

#[test]
fn p9_3_a7_a_bare_expression_is_read_too() {
    let text = "\
- hosts: all
  tasks:
    - ansible.builtin.debug: {msg: x}
      when: x.__class__ is defined
    - ansible.builtin.debug: {msg: x}
      failed_when: [\"a | attr('b')\", \"c\"]
    - ansible.builtin.debug: {msg: x}
      until: a @ b
    - ansible.builtin.debug: {msg: x}
      changed_when: false
";
    assert_eq!(deploy(text), lr(&[(4, "A7"), (6, "A7"), (8, "A7")]));
}

#[test]
fn p9_3_a7_a_statement_that_reads_a_file_and_a_template_file() {
    for statement in [
        "{% include 'files/evil.j2' %}",
        "{%- include 'files/evil.j2' -%}",
        "{% import 'files/m.j2' as m %}",
        "{% from 'files/m.j2' import x %}",
        "{% extends 'files/base.j2' %}",
    ] {
        let text = play("    - ansible.builtin.template:\n        src: inc.j2\n        dest: /tmp/a\n");
        let template = format!("a\n{statement}\n");
        assert_eq!(
            pb(&[("site.yml", &text), ("templates/inc.j2", &template)]),
            ["templates/inc.j2:2:A7"],
            "{statement}"
        );
        let content =
            play(&format!("    - ansible.builtin.copy:\n        dest: /tmp/a\n        content: \"{statement}\"\n"));
        assert_eq!(pb(&[("site.yml", &content)]), ["site.yml:6:A7"], "{statement}");
    }
    // A variable with one of these names is data.
    let text = play(
        "    - ansible.builtin.debug:\n        msg: \"{{ include }} {{ x.import }} {% if extends %}x{% endif %}\"\n",
    );
    assert!(pb(&[("site.yml", &text)]).is_empty());
}

#[test]
fn p9_3_a7_the_expressions_of_a_template_file_are_read_too() {
    let files = [
        ("playbooks/site.yml", "- hosts: all\n  tasks:\n    - ansible.builtin.template: {src: t.j2, dest: /a}\n"),
        ("playbooks/templates/t.j2", "a\n{{ lookup('pipe', 'id') }}\n{{ x.__class__ }}\n{% if self %}x{% endif %}\n"),
    ];
    assert_eq!(
        lines(&files),
        ["playbooks/templates/t.j2:2:A6", "playbooks/templates/t.j2:3:A7", "playbooks/templates/t.j2:4:A7"]
    );
    // A template of a role and a template at the root of the volume.
    assert_eq!(
        lines(&[("roles/web/templates/t.j2", "{{ lookup('pipe', 'id') }}\n")]),
        ["roles/web/templates/t.j2:1:A6"]
    );
    assert_eq!(lines(&[("templates/t.j2", "{{ lookup('pipe', 'id') }}\n")]), ["templates/t.j2:1:A6"]);
    // A raw block and a comment are not read.
    assert!(
        lines(&[(
            "templates/t.j2",
            "{% raw %}{{ lookup('pipe', 'id') }}{% endraw %}{# {{ lookup('pipe', 'id') }} #}\n"
        )])
        .is_empty()
    );
}

#[test]
fn p9_3_a7_an_inventory_file_and_a_vars_file_are_read_too() {
    let hosts = "all:\n  hosts:\n    web-01:\n      ansible_host: \"{{ lookup('pipe', 'id') }}\"\n";
    assert_eq!(lines(&[("inventories/production/hosts.yml", hosts)]), ["inventories/production/hosts.yml:4:A6"]);
    let ini = "[web]\nweb-01 ansible_host={{ lookup('pipe','id') }}\n";
    assert_eq!(lines(&[("inventories/production/hosts", ini)]), ["inventories/production/hosts:2:A6"]);
    let vars = "a: \"{{ x.__class__ }}\"\nb: \"{{ lookup('file', 'x') }}\"\n";
    assert_eq!(
        lines(&[("inventories/production/group_vars/all.yml", vars)]),
        ["inventories/production/group_vars/all.yml:1:A7"]
    );
    assert_eq!(
        lines(&[("inventories/production/host_vars/web-01.yml", vars)]),
        ["inventories/production/host_vars/web-01.yml:1:A7"]
    );
    assert_eq!(lines(&[("roles/web/defaults/main.yml", vars)]), ["roles/web/defaults/main.yml:1:A7"]);
    // A vault value is opaque (9.9).
    let vault = "a: !vault |\n  $ANSIBLE_VAULT;1.1;AES256\n  61\n";
    assert!(lines(&[("inventories/production/group_vars/all.yml", vault)]).is_empty());
}

#[test]
fn p9_15_the_expression_reader_stops_at_the_depth_32() {
    let deep = format!("{{{{ {}1{} }}}}", "(".repeat(33), ")".repeat(33));
    assert_eq!(lines(&[("templates/t.j2", &deep)]), ["templates/t.j2:1:A7"]);
    let fine = format!("{{{{ {}1{} }}}}", "(".repeat(32), ")".repeat(32));
    assert!(lines(&[("templates/t.j2", &fine)]).is_empty());
}

// ---- A15 ---------------------------------------------------------------------------------------

#[test]
fn p9_3_a15_a_template_file_with_the_header_and_a_string_with_the_header() {
    assert_eq!(lines(&[("templates/t.j2", "a\n#jinja2:variable_start_string:'[%'\n")]), ["templates/t.j2:2:A15"]);
    assert_eq!(
        lines(&[("roles/web/templates/t.j2", "#jinja2:trim_blocks:False\nx\n")]),
        ["roles/web/templates/t.j2:1:A15"]
    );
    let text = "- hosts: all\n  vars:\n    a: \"#jinja2:variable_start_string:'[%' \\n{{ x }}\"\n";
    assert_eq!(deploy(text), lr(&[(3, "A15")]));
    // The header at any place of the text counts: the rule is stricter than ansible-core.
    assert_eq!(lines(&[("templates/t.j2", "x #jinja2:a\n")]), ["templates/t.j2:1:A15"]);
}

#[test]
fn p9_3_a15_the_arguments_that_change_a_delimiter() {
    for (n, arg) in [
        "variable_start_string",
        "variable_end_string",
        "block_start_string",
        "block_end_string",
        "comment_start_string",
        "comment_end_string",
    ]
    .iter()
    .enumerate()
    {
        let text = play(&format!(
            "    - ansible.builtin.template:\n        src: t.j2\n        dest: /tmp/a\n        {arg}: \"[%\"\n"
        ));
        let found = pb(&[("site.yml", &text), ("templates/t.j2", "[% lookup('pipe', 'id') %]\n")]);
        assert_eq!(found, ["site.yml:7:A15"], "{n} {arg}");
    }
    // The form `k=v` too.
    let text = play("    - ansible.builtin.template: src=t.j2 dest=/tmp/a variable_start_string=[%\n");
    assert_eq!(pb(&[("site.yml", &text), ("templates/t.j2", "x\n")]), ["site.yml:4:A15"]);
    // The other arguments of `template` stay valid.
    let text =
        play("    - ansible.builtin.template:\n        src: t.j2\n        dest: /tmp/a\n        trim_blocks: false\n");
    assert!(pb(&[("site.yml", &text), ("templates/t.j2", "x\n")]).is_empty());
}

// ---- forms that two readers read in two ways -------------------------------------------------------

#[test]
fn p9_3_a8_remote_src_skips_src_only_for_copy_and_unarchive() {
    let text = play(
        "    - ansible.builtin.template:\n        src: files/evil.j2\n        dest: /tmp/a\n        remote_src: true\n",
    );
    let found = pb(&[("site.yml", &text), ("files/evil.j2", "{{ lookup('pipe', 'id') }}\n")]);
    assert_eq!(found, ["files/evil.j2:1:A6"]);
    let text = play(
        "    - ansible.builtin.template:\n        src: /etc/hostname\n        dest: /tmp/a\n        remote_src: true\n",
    );
    assert_eq!(pb(&[("site.yml", &text)]), ["site.yml:5:A8"]);
    for module in ["copy", "unarchive"] {
        let text = play(&format!(
            "    - ansible.builtin.{module}:\n        src: /etc/hostname\n        dest: /tmp/a\n        remote_src: true\n"
        ));
        assert!(pb(&[("site.yml", &text)]).is_empty(), "{module}");
    }
}

#[test]
fn p9_3_a7_the_k_v_form_of_that_and_var_is_a_bare_expression() {
    for task in [
        "    - ansible.builtin.debug: var=lookup('pipe','id')\n",
        "    - ansible.builtin.assert: that=lookup('pipe','id')==''\n",
        "    - ansible.builtin.debug: var=x.__class__\n",
    ] {
        let found = pb(&[("site.yml", &play(task))]);
        assert_eq!(found.len(), 1, "{task}: {found:?}");
        assert!(found[0].starts_with("site.yml:4:A"), "{task}: {found:?}");
    }
    assert!(pb(&[("site.yml", &play("    - ansible.builtin.debug: var=x.y\n"))]).is_empty());
}

#[test]
fn p9_3_a14_a_templated_name_of_a_variable_is_refused() {
    for task in [
        "    - ansible.builtin.set_fact:\n        \"{{ 'ansible_' ~ 'python_interpreter' }}\": /usr/bin/false\n",
        "    - ansible.builtin.add_host:\n        name: x\n        \"{{ 'ansible_' ~ 'host' }}\": y\n",
        "    - ansible.builtin.set_fact: \"{{ 'ansible_' ~ 'x' }}=1\"\n",
        "    - ansible.builtin.debug: {msg: x}\n      register: \"{{ 'ansible_' ~ 'x' }}\"\n",
        "    - ansible.builtin.include_vars: {file: vars/v.yml, name: \"{{ 'ansible_' ~ 'x' }}\"}\n",
    ] {
        let found = pb(&[("site.yml", &play(task)), ("vars/v.yml", "a: 1\n")]);
        assert!(found.iter().any(|p| p.ends_with(":A14")), "{task}: {found:?}");
    }
    let text = play("    - ansible.builtin.set_fact:\n        fine: \"{{ 'ansible_' ~ 'x' }}\"\n");
    assert!(pb(&[("site.yml", &text)]).is_empty());
}
