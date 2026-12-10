// SPDX-License-Identifier: MIT OR Apache-2.0
//! The files that the code names: rule A8 (literal file sources) with the search paths of
//! ansible-core 2.19 to 2.21, rule A9 (literal role names and the depth of the chain of roles), and the
//! files that an include joins to the analysis (9.3, 9.15, 9.16).

mod analysis_support;

use analysis_support::{config, limits, lines, pb, play, texts};
use pupitre_core::analysis::analyse;

// ---- A8 ----------------------------------------------------------------------------------------

const FILES: [(&str, &str); 3] = [("files/a.conf", "x\n"), ("templates/t.j2", "{{ x }}\n"), ("vars/v.yml", "a: 1\n")];

fn with_files(text: &str) -> Vec<String> {
    let mut files = vec![("site.yml", text)];
    files.extend(FILES);
    pb(&files)
}

#[test]
fn p9_3_a8_src_is_a_literal_relative_path_of_the_folder() {
    let text = "\
- hosts: all
  vars_files: [vars/v.yml, nope.yml]
  tasks:
    - ansible.builtin.copy: {src: a.conf, dest: /a}
    - ansible.builtin.copy: {src: /etc/passwd, dest: /a}
    - ansible.builtin.copy: {src: ../x, dest: /a}
    - ansible.builtin.copy: {src: \"{{ x }}\", dest: /a}
    - ansible.builtin.template: {src: t.j2, dest: /a}
    - ansible.builtin.template: {src: missing.j2, dest: /a}
    - ansible.builtin.copy: {src: \"/x\", dest: /a, remote_src: true}
    - ansible.builtin.copy: {src: \"$HOME/x\", dest: /a}
    - ansible.builtin.copy: {src: \"~/x\", dest: /a}
    - ansible.builtin.copy: {src: [a.conf], dest: /a}
    - ansible.builtin.unarchive: {dest: /a}
    - ansible.builtin.copy: {src: files//a.conf, dest: /a}
    - ansible.builtin.copy: {content: x, dest: /a}
    - ansible.builtin.copy: src=a.conf dest=/a
    - ansible.builtin.copy: src=/etc/passwd dest=/a
    - ansible.builtin.copy: {src: \"{{ pupitre_render_dir }}/x\", dest: /a}
";
    let expected: Vec<String> =
        [2, 5, 6, 7, 9, 11, 12, 13, 14, 15, 18, 19].iter().map(|l| format!("site.yml:{l}:A8")).collect();
    assert_eq!(with_files(text), expected);
}

#[test]
fn p9_3_a8_the_files_that_an_include_names_join_the_analysis() {
    let files = [
        (
            "site.yml",
            "- hosts: all\n  tasks:\n    - ansible.builtin.include_tasks: files/t.yml\n    - ansible.builtin.import_tasks: {file: files/u.yml}\n    - ansible.builtin.include_tasks: \"{{ x }}\"\n    - ansible.builtin.include_tasks: nope.yml\n    - ansible.builtin.include_vars: vars/v.yml\n    - ansible.builtin.include_tasks: {}\n",
        ),
        ("files/t.yml", "- ansible.builtin.shell: id\n- ansible.builtin.include_tasks: files/t.yml\n"),
        ("files/u.yml", "- ansible.builtin.copy: {content: x, dest: /a}\n  delegate_to: z\n"),
        ("vars/v.yml", "ansible_ssh_args: x\n"),
    ];
    assert_eq!(
        pb(&files),
        ["files/t.yml:1:A1", "files/u.yml:2:A3", "site.yml:5:A8", "site.yml:6:A8", "site.yml:8:A8", "vars/v.yml:1:A14"]
    );
}

#[test]
fn p9_3_a8_a_named_file_that_is_not_code_gives_a_problem() {
    let files = [
        ("site.yml", "- hosts: all\n  tasks:\n    - ansible.builtin.include_tasks: files/t.yml\n"),
        ("files/t.yml", "a: &x 1\nb: *x\n"),
    ];
    assert_eq!(pb(&files), ["files/t.yml:1:A8", "site.yml:3:A8"]);
    // A vault file with tasks hides its code: A8 on the include and F5 on the file (9.9). A vault file of
    // variables is permitted.
    let vault = "$ANSIBLE_VAULT;1.1;AES256\n6162\n";
    let files = [
        (
            "site.yml",
            "- hosts: all\n  tasks:\n    - ansible.builtin.include_tasks: files/t.yml\n    - ansible.builtin.include_vars: vars/s.yml\n",
        ),
        ("files/t.yml", vault),
        ("vars/s.yml", vault),
    ];
    assert_eq!(pb(&files), ["files/t.yml:1:A8", "files/t.yml:1:F5", "site.yml:3:A8"]);
    // A file that is too big or too deep is not readable code either.
    let big = format!("- ansible.builtin.meta: noop\n# {}\n", "x".repeat(300_000));
    let files = [
        ("site.yml", "- hosts: all\n  tasks:\n    - ansible.builtin.include_tasks: files/t.yml\n"),
        ("files/t.yml", big.as_str()),
    ];
    assert_eq!(pb(&files), ["files/t.yml:1:A8", "site.yml:3:A8"]);
}

#[test]
fn p9_3_a8_include_vars_with_a_folder() {
    let files = [
        (
            "site.yml",
            "- hosts: all\n  tasks:\n    - ansible.builtin.include_vars: {dir: vars}\n    - ansible.builtin.include_vars: {dir: nope}\n",
        ),
        ("vars/a.yml", "ansible_ssh_args: 1\n"),
    ];
    assert_eq!(pb(&files), ["site.yml:4:A8", "vars/a.yml:1:A14"]);
}

#[test]
fn p9_3_a8_a_template_in_the_folder_files_is_read_as_a_template() {
    let files = [
        ("site.yml", "- hosts: all\n  tasks:\n    - ansible.builtin.template: {src: files/odd.j2, dest: /a}\n"),
        ("files/odd.j2", "a\n{{ lookup('pipe', 'id') }}\n#jinja2:variable_start_string:'[%'\n"),
    ];
    assert_eq!(pb(&files), ["files/odd.j2:2:A6", "files/odd.j2:3:A15"]);
}

#[test]
fn p9_3_a8_two_files_in_the_places_of_a_name_refuse_the_name() {
    // The two places `files/a.conf` and `a.conf` of the folder of the playbook hold a file each.
    let text = play("    - ansible.builtin.copy: {src: a.conf, dest: /a}\n");
    assert_eq!(pb(&[("site.yml", &text), ("files/a.conf", "x\n"), ("a.conf", "y\n")]), ["site.yml:4:A8"]);
    assert!(pb(&[("site.yml", &text), ("files/a.conf", "x\n")]).is_empty());
    assert!(pb(&[("site.yml", &text), ("a.conf", "y\n")]).is_empty());
}

#[test]
fn p9_3_a8_the_base_of_a_playbook_is_its_own_folder() {
    // Two playbooks in two folders read two files with the same name.
    let text = play("    - ansible.builtin.template: {src: t.j2, dest: /a}\n");
    let files = [
        ("a/site.yml", text.as_str()),
        ("a/templates/t.j2", "{{ lookup('pipe', 'id') }}\n"),
        ("b/site.yml", text.as_str()),
        ("b/templates/t.j2", "ok\n"),
    ];
    assert_eq!(pb(&files), ["a/templates/t.j2:1:A6"]);
    // A file of the other folder is not in reach.
    let files = [("a/site.yml", text.as_str()), ("b/templates/t.j2", "ok\n")];
    assert_eq!(pb(&files), ["a/site.yml:4:A8"]);
}

#[test]
fn p9_3_a8_a_role_reads_its_own_folders() {
    let tasks = "\
- ansible.builtin.template: {src: t.j2, dest: /a}
- ansible.builtin.copy: {src: c.txt, dest: /a}
- ansible.builtin.include_tasks: more.yml
- ansible.builtin.include_vars: v.yml
- ansible.builtin.template: {src: other.j2, dest: /a}
";
    let files = [
        ("roles/web/tasks/main.yml", tasks),
        ("roles/web/templates/t.j2", "{{ lookup('pipe', 'id') }}\n"),
        ("roles/web/files/c.txt", "x\n"),
        ("roles/web/tasks/more.yml", "- ansible.builtin.shell: id\n"),
        ("roles/web/vars/v.yml", "ansible_ssh_args: x\n"),
    ];
    assert_eq!(
        lines(&files),
        [
            "roles/web/tasks/main.yml:5:A8",
            "roles/web/tasks/more.yml:1:A1",
            "roles/web/templates/t.j2:1:A6",
            "roles/web/vars/v.yml:1:A14"
        ]
    );
}

// ---- what ansible-core 2.19 to 2.21 reads ---------------------------------------------------

/// A nested `include_tasks` looks for its name first in the folder of each include above it
/// (`IncludedFile`). So `files/x.yml` in `files/more.yml` runs `files/files/x.yml` when it exists. The analysis
/// reads `files/x.yml`, so another file below the base that ends with `/files/x.yml` gives A8.
#[test]
fn p9_3_a8_a_nested_include_with_another_file_in_reach_is_refused() {
    let shown = ("files/x.yml", "- name: Shown\n  ansible.builtin.debug: {msg: shown}\n");
    let runs = ("files/files/x.yml", "- name: Runs\n  ansible.builtin.command: echo ran\n");
    for parent in ["include_tasks", "import_tasks"] {
        let text = play(&format!("    - name: Outer\n      ansible.builtin.{parent}: files/more.yml\n"));
        let more = ("files/more.yml", "- name: Inner include\n  ansible.builtin.include_tasks: files/x.yml\n");
        assert_eq!(pb(&[("site.yml", &text), more, shown, runs]), ["files/more.yml:2:A8"], "{parent}");
        // With no other file in reach, the analysis reads files/x.yml, the file that ansible-core runs.
        let only = ("files/x.yml", runs.1);
        assert!(pb(&[("site.yml", &text), more, only]).is_empty(), "{parent}");
    }
    // An include in the playbook has no include above it.
    let text = play("    - ansible.builtin.include_tasks: files/x.yml\n");
    assert!(pb(&[("site.yml", &text), shown, runs]).is_empty());
}

/// The search path of a task in an included file starts with the folder of that file, so `template`, `copy` and
/// `include_vars` there can read a file next to it.
#[test]
fn p9_3_a8_a_name_in_an_included_file_has_the_places_of_ansible() {
    let text = play("    - ansible.builtin.include_tasks: files/a.yml\n");
    let a = "- ansible.builtin.template:\n    src: t.j2\n    dest: /tmp/t\n- ansible.builtin.include_vars: v.yml\n- ansible.builtin.copy:\n    src: c.txt\n    dest: /tmp/c\n";
    let files = [
        ("site.yml", text.as_str()),
        ("files/a.yml", a),
        ("templates/t.j2", "benign\n"),
        ("files/templates/t.j2", "{{ lookup('pipe', 'id') }}\n"),
        ("vars/v.yml", "v: benign\n"),
        ("files/vars/v.yml", "v: \"{{ lookup('pipe', 'id') }}\"\n"),
        ("files/c.txt", "one\n"),
        ("files/files/c.txt", "two\n"),
    ];
    // Two files in the places of each name: the name is refused, and each file is read.
    assert_eq!(
        pb(&files),
        [
            "files/a.yml:2:A8",
            "files/a.yml:4:A8",
            "files/a.yml:6:A8",
            "files/templates/t.j2:1:A6",
            "files/vars/v.yml:1:A6"
        ]
    );
    // One file in the places: the analysis reads the file of ansible-core.
    let files = [
        ("site.yml", text.as_str()),
        (
            "files/a.yml",
            "- ansible.builtin.template:\n    src: t.j2\n    dest: /tmp/t\n- ansible.builtin.include_vars: v.yml\n",
        ),
        ("files/templates/t.j2", "{{ lookup('pipe', 'id') }}\n"),
        ("files/vars/v.yml", "ansible_ssh_args: x\n"),
    ];
    assert_eq!(pb(&files), ["files/templates/t.j2:1:A6", "files/vars/v.yml:1:A14"]);
    // A task file below a folder `tasks`: ansible-core can see a role there and try two more places.
    let text = play("    - ansible.builtin.include_tasks: files/tasks/x/a.yml\n");
    let files = [
        ("site.yml", text.as_str()),
        ("files/tasks/x/a.yml", "- ansible.builtin.template:\n    src: t.j2\n    dest: /tmp/t\n"),
        ("templates/t.j2", "benign\n"),
        ("files/templates/t.j2", "{{ lookup('pipe', 'id') }}\n"),
    ];
    assert_eq!(pb(&files), ["files/tasks/x/a.yml:2:A8", "files/templates/t.j2:1:A6"]);
}

/// ansible-core 2.19 and 2.20 compare the first segment of the name (bytes) with the folder (a text), so they
/// try `<folder of the task>/<folder>/<name>` and `<folder>/<name>` also when the name starts with the folder.
/// 2.21 does not. The analysis reads each file in the places of the three versions.
#[test]
fn p9_3_a8_a_name_that_starts_with_its_folder_has_the_places_of_ansible_2_19() {
    let text = play("    - ansible.builtin.include_tasks: files/a.yml\n");
    let a = "- ansible.builtin.template:\n    src: templates/t.j2\n    dest: /tmp/t\n- ansible.builtin.include_vars: vars/v.yml\n";
    let hidden_template = ("files/templates/templates/t.j2", "{{ lookup('pipe', 'id') }}\n");
    let hidden_vars = ("files/vars/vars/v.yml", "ansible_ssh_args: x\nv: \"{{ lookup('pipe', 'id') }}\"\n");
    let files = [
        ("site.yml", text.as_str()),
        ("files/a.yml", a),
        ("templates/t.j2", "benign\n"),
        hidden_template,
        ("vars/v.yml", "v: benign\n"),
        hidden_vars,
    ];
    assert_eq!(
        pb(&files),
        [
            "files/a.yml:2:A8",
            "files/a.yml:4:A8",
            "files/templates/templates/t.j2:1:A6",
            "files/vars/vars/v.yml:1:A14",
            "files/vars/vars/v.yml:2:A6"
        ]
    );
    let files = [("site.yml", text.as_str()), ("files/a.yml", a), hidden_template, hidden_vars];
    assert_eq!(
        pb(&files),
        ["files/templates/templates/t.j2:1:A6", "files/vars/vars/v.yml:1:A14", "files/vars/vars/v.yml:2:A6"]
    );
    // `<folder>/<name>` from the folder of the playbook: 2.19 and 2.20 read it, 2.21 finds no file.
    let template = "- ansible.builtin.template:\n    src: templates/t.j2\n    dest: /tmp/t\n";
    let files = [("site.yml", text.as_str()), ("files/a.yml", template), ("templates/templates/t.j2", "benign\n")];
    assert!(pb(&files).is_empty());
    // `copy` in an included file: `files/files/files/c.txt` comes first on 2.19 and 2.20.
    let copy = "- ansible.builtin.copy:\n    src: files/c.txt\n    dest: /tmp/c\n";
    let files = [
        ("site.yml", text.as_str()),
        ("files/a.yml", copy),
        ("files/c.txt", "one\n"),
        ("files/files/files/c.txt", "two\n"),
    ];
    assert_eq!(pb(&files), ["files/a.yml:2:A8"]);
    let files = [("site.yml", text.as_str()), ("files/a.yml", copy), ("files/c.txt", "one\n")];
    assert!(pb(&files).is_empty());
}

/// A task of the playbook has the folder of the playbook as its search path. On 2.19 and 2.20, `src: templates/t.j2`
/// reads `templates/templates/t.j2` first.
#[test]
fn p9_3_a8_a_name_that_starts_with_its_folder_in_the_playbook() {
    let text = play(
        "    - ansible.builtin.template:\n        src: templates/t.j2\n        dest: /tmp/t\n    - ansible.builtin.copy:\n        src: files/c.txt\n        dest: /tmp/c\n",
    );
    let files = [
        ("site.yml", text.as_str()),
        ("templates/t.j2", "one\n"),
        ("templates/templates/t.j2", "{{ lookup('pipe', 'id') }}\n"),
        ("files/c.txt", "one\n"),
        ("files/files/c.txt", "two\n"),
    ];
    assert_eq!(pb(&files), ["site.yml:5:A8", "site.yml:8:A8", "templates/templates/t.j2:1:A6"]);
    let files = [("site.yml", text.as_str()), ("templates/t.j2", "one\n"), ("files/c.txt", "one\n")];
    assert!(pb(&files).is_empty());
}

// ---- A9 ----------------------------------------------------------------------------------------

#[test]
fn p9_3_a9_a_role_is_named_with_a_literal_text() {
    let text = "\
- hosts: all
  roles:
    - relay
    - {role: Bad}
    - \"{{ x }}\"
    - {role: relay, tasks_from: \"{{ y }}\"}
    - {role: a.b.c}
    - {name: other, vars_from: v.yml}
    - {tasks_from: x.yml}
    - 3
    - a/b
    - /abs/role
  tasks:
    - ansible.builtin.include_role: {name: third, tasks_from: x.yml}
    - ansible.builtin.import_role: {name: \"{{ n }}\"}
    - ansible.builtin.include_role: {tasks_from: x.yml}
    - ansible.builtin.include_role: {name: third, handlers_from: \"../x\"}
    - ansible.builtin.include_role: {name: third, defaults_from: \"{{ d }}\"}
";
    let expected: Vec<String> =
        [5, 6, 9, 10, 11, 12, 15, 16, 17, 18].iter().map(|l| format!("site.yml:{l}:A9")).collect();
    // Each literal name has a folder of `roles`, so only the names that are not literal give A9.
    let roles = ["relay", "Bad", "other", "third"].map(|r| format!("roles/{r}/tasks/main.yml"));
    let mut files: Vec<(&str, &str)> = vec![("site.yml", text)];
    files.extend(roles.iter().map(|r| (r.as_str(), "- ansible.builtin.meta: noop\n")));
    assert_eq!(pb(&files), expected);
}

#[test]
fn p9_3_a9_the_dependencies_of_a_role() {
    let files = [
        (
            "roles/relay/meta/main.yml",
            "dependencies:\n  - base\n  - {role: \"{{ x }}\"}\n  - {role: other.col.name}\n  - {role: ok, ansible_user: root}\n  - {role: ok, tasks_from: \"{{ f }}\"}\n",
        ),
        ("roles/base/tasks/main.yml", "- ansible.builtin.meta: noop\n"),
        ("roles/ok/tasks/main.yml", "- ansible.builtin.meta: noop\n"),
    ];
    assert_eq!(
        lines(&files),
        ["roles/relay/meta/main.yml:3:A9", "roles/relay/meta/main.yml:5:A14", "roles/relay/meta/main.yml:6:A9"]
    );
}

fn chain(len: usize) -> Vec<(String, String)> {
    let mut files = vec![("playbooks/site.yml".to_string(), "- hosts: all\n  roles:\n    - r1\n".to_string())];
    for n in 1..=len {
        files.push((format!("roles/r{n}/tasks/main.yml"), "- ansible.builtin.meta: noop\n".to_string()));
        if n < len {
            files.push((format!("roles/r{n}/meta/main.yml"), format!("dependencies:\n  - r{}\n", n + 1)));
        }
    }
    files
}

fn run_chain(files: &[(String, String)], depth: u32) -> Vec<String> {
    let refs: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    let mut cfg = config();
    cfg.max_role_depth = depth;
    let map = texts(&refs);
    let analysis = analyse(&map, &cfg, &limits());
    analysis.problems.values().flatten().map(|p| format!("{}:{}:{}", p.file, p.line, p.rule)).collect()
}

#[test]
fn p9_15_the_chain_of_the_roles_has_at_most_max_role_depth_levels() {
    // A chain of 8 roles fits the depth 8. A chain of 9 does not: the ref to the ninth role is the problem.
    assert!(run_chain(&chain(8), 8).is_empty());
    assert_eq!(run_chain(&chain(9), 8), ["roles/r8/meta/main.yml:2:A9"]);
    assert_eq!(run_chain(&chain(3), 2), ["roles/r2/meta/main.yml:2:A9"]);
    assert!(run_chain(&chain(1), 1).is_empty());
    assert_eq!(run_chain(&chain(2), 1), ["roles/r1/meta/main.yml:2:A9"]);
}

#[test]
fn p9_15_the_include_of_a_role_counts_in_the_chain() {
    let files = vec![
        ("playbooks/site.yml".to_string(), "- hosts: all\n  roles: [r1]\n".to_string()),
        ("roles/r1/tasks/main.yml".to_string(), "- ansible.builtin.include_role: {name: r2}\n".to_string()),
        ("roles/r2/tasks/main.yml".to_string(), "- ansible.builtin.import_role: {name: r3}\n".to_string()),
        ("roles/r3/tasks/main.yml".to_string(), "- ansible.builtin.meta: noop\n".to_string()),
        // A file that is not refused in each role: a role folder with no such file is no role (9.3, A9).
        ("roles/r1/files/keep.txt".to_string(), "x\n".to_string()),
        ("roles/r2/files/keep.txt".to_string(), "x\n".to_string()),
    ];
    assert!(run_chain(&files, 3).is_empty());
    assert_eq!(run_chain(&files, 2), ["roles/r2/tasks/main.yml:1:A9"]);
}

#[test]
fn p9_15_a_cycle_of_roles_is_a_chain_with_no_end() {
    let files = vec![
        ("playbooks/site.yml".to_string(), "- hosts: all\n  roles: [r1]\n".to_string()),
        ("roles/r1/meta/main.yml".to_string(), "dependencies: [r2]\n".to_string()),
        ("roles/r2/meta/main.yml".to_string(), "dependencies:\n  - r1\n".to_string()),
        ("roles/r1/files/keep.txt".to_string(), "x\n".to_string()),
        ("roles/r2/files/keep.txt".to_string(), "x\n".to_string()),
    ];
    assert_eq!(run_chain(&files, 8), ["roles/r2/meta/main.yml:2:A9"]);
    // A role that needs itself.
    let files = vec![
        ("playbooks/site.yml".to_string(), "- hosts: all\n  roles: [r1]\n".to_string()),
        ("roles/r1/meta/main.yml".to_string(), "dependencies: [r1]\n".to_string()),
        ("roles/r1/files/keep.txt".to_string(), "x\n".to_string()),
    ];
    assert_eq!(run_chain(&files, 8), ["roles/r1/meta/main.yml:1:A9"]);
}

#[test]
fn p9_15_a_wide_graph_of_roles_is_bounded() {
    // Each role needs the next two: the paths are many, the work stays small.
    let mut files = vec![("playbooks/site.yml".to_string(), "- hosts: all\n  roles: [r1]\n".to_string())];
    for n in 1..=30 {
        files.push((format!("roles/r{n}/meta/main.yml"), format!("dependencies: [r{}, r{}]\n", n + 1, n + 2)));
    }
    let found = run_chain(&files, 8);
    assert!(!found.is_empty());
    assert!(found.iter().all(|p| p.ends_with(":A9")));
}
