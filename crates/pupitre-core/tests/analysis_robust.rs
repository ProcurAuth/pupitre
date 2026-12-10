// SPDX-License-Identifier: MIT OR Apache-2.0
//! The bounds of the analysis (9.15): deep nesting gives a problem and never a stack overflow, a random text
//! never panics, and the work stays small for a big volume.

mod analysis_support;

use analysis_support::{config, deploy, limits, lines, lr, texts};
use pupitre_core::analysis::analyse;

#[test]
fn p9_15_deep_nesting_gives_a_problem_and_never_an_overflow() {
    let deep = 100_000;
    // YAML: the reader stops at its depth. The file is a refused file (F5) of the reader of the folder, and the
    // analysis walks nothing. When an include names the file, the include is a problem of A8.
    let flow = format!("- hosts: all\n  vars: {}{}\n", "[".repeat(deep), "]".repeat(deep));
    assert_eq!(deploy(&flow), lr(&[]));
    let named = [
        ("playbooks/site.yml", "- hosts: all\n  tasks:\n    - ansible.builtin.include_tasks: t.yml\n"),
        ("playbooks/t.yml", flow.as_str()),
    ];
    assert_eq!(lines(&named), ["playbooks/site.yml:3:A8", "playbooks/t.yml:2:A8"]);
    // Jinja in a string: 100,000 brackets, parentheses, braces and blocks.
    for open in ["(", "[", "{"] {
        let text = format!("- hosts: all\n  vars:\n    a: \"{{{{ {} \"\n", open.repeat(deep));
        assert_eq!(deploy(&text), lr(&[(3, "A7")]), "{open}");
    }
    let blocks = format!("- hosts: all\n  vars:\n    a: \"{}\"\n", "{% if a %}".repeat(deep));
    assert_eq!(deploy(&blocks), lr(&[]));
    let text =
        format!("- hosts: all\n  tasks:\n    - ansible.builtin.meta: noop\n      when: \"{}\"\n", "(".repeat(deep));
    assert_eq!(deploy(&text), lr(&[(4, "A7")]));
    assert_eq!(lines(&[("templates/t.j2", &format!("{{{{ {} }}}}", "(".repeat(deep)))]), ["templates/t.j2:1:A7"]);
}

#[test]
fn p9_15_a_file_below_the_depth_limit_is_read_and_one_above_is_not() {
    let nest = |n: usize| {
        format!(
            "- hosts: all\n  vars:\n    a: {}1{}\n  tasks:\n    - ansible.builtin.shell: id\n",
            "[".repeat(n),
            "]".repeat(n)
        )
    };
    // The play and the `vars` mapping are two levels, the brackets add the rest: 32 levels in all.
    assert_eq!(deploy(&nest(29)), lr(&[(5, "A1")]));
    assert_eq!(deploy(&nest(31)), lr(&[]));
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[(self.next() % items.len() as u64) as usize]
    }
}

#[test]
fn p9_16_a_random_text_never_panics_and_gives_the_same_result_again() {
    let parts = [
        "- hosts: all\n",
        "  tasks:\n",
        "    - ",
        "      ",
        "ansible.builtin.copy: ",
        "ansible.builtin.include_tasks: ",
        "{src: a, dest: /b}",
        "t.yml",
        "{{ ",
        " }}",
        "{% ",
        " %}",
        "{# ",
        " #}",
        "lookup('pipe', 'x')",
        "lookup('file', 'x')",
        "x.__class__",
        "\n",
        ": ",
        "- ",
        "[",
        "]",
        "{",
        "}",
        "\"",
        "'",
        "when: ",
        "roles: [r1]\n",
        "role: r1",
        "delegate_to: x",
        "connection: local\n",
        "vars:\n",
        "ansible_user: x",
        "pupitre_check: 1",
        "#jinja2:",
        "dest: ",
        "{{ pupitre_render_dir }}/a",
        "dependencies: [r1]\n",
        "&a ",
        "*a",
        "!vault |\n",
        "\t",
        "\\",
        "$",
        "~",
        "..",
        "/",
    ];
    let paths = [
        "playbooks/site.yml",
        "playbooks/t.yml",
        "playbooks/templates/t.j2",
        "roles/r1/tasks/main.yml",
        "roles/r1/meta/main.yml",
        "roles/r1/defaults/main.yml",
        "roles/r1/templates/x.j2",
        "inventories/production/hosts.yml",
        "inventories/production/hosts",
        "inventories/production/group_vars/all.yml",
        "inventories/production/host_vars/web-01.yml",
        "ansible.cfg",
        "templates/t.j2",
    ];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..1_500 {
        let mut set: Vec<(&str, String)> = Vec::new();
        for path in paths {
            if !rng.next().is_multiple_of(3) {
                let n = (rng.next() % 16) as usize + 1;
                set.push((path, (0..n).map(|_| rng.pick(&parts)).collect()));
            }
        }
        let refs: Vec<(&str, &str)> = set.iter().map(|(p, t)| (*p, t.as_str())).collect();
        let map = texts(&refs);
        let first = analyse(&map, &config(), &limits());
        let second = analyse(&map, &config(), &limits());
        assert_eq!(first, second);
        for (path, problems) in &first.problems {
            assert!(problems.iter().all(|p| p.file == path.as_str() && p.line >= 1));
        }
    }
}

#[test]
fn p9_15_a_big_volume_gives_a_result_in_a_short_time() {
    // 300 playbooks, 300 roles, each role needs the next one, and each play names one role.
    let mut owned: Vec<(String, String)> = Vec::new();
    for n in 0..300 {
        owned.push((
            format!("playbooks/p{n}.yml"),
            format!("- hosts: all\n  roles: [r{n}]\n  tasks:\n    - ansible.builtin.include_tasks: t.yml\n"),
        ));
        owned.push((
            format!("roles/r{n}/tasks/main.yml"),
            format!("- ansible.builtin.template: {{src: x{n}.j2, dest: /a}}\n"),
        ));
        // One name for each role: the same name in two roles gives A8 (9.4).
        owned.push((format!("roles/r{n}/templates/x{n}.j2"), "{{ a }}\n".to_string()));
        owned.push((format!("roles/r{n}/meta/main.yml"), format!("dependencies: [r{}]\n", (n + 1) % 300)));
    }
    owned.push(("playbooks/t.yml".to_string(), "- ansible.builtin.meta: noop\n".to_string()));
    let refs: Vec<(&str, &str)> = owned.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    let map = texts(&refs);
    let start = std::time::Instant::now();
    let analysis = analyse(&map, &config(), &limits());
    assert!(start.elapsed() < std::time::Duration::from_secs(20), "{:?}", start.elapsed());
    // The roles make a cycle of 300: each play reaches the cycle, and the refs that close or pass the depth are flagged.
    assert!(!analysis.problems.is_empty());
    assert!(analysis.problems.values().flatten().all(|p| p.rule == "A9"));
}
