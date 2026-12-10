// SPDX-License-Identifier: MIT OR Apache-2.0
//! The file rules of 9.3, the refused folders and files of 9.11, the rule A17 of `ansible.cfg`, and
//! the use of the verdicts (2.7, 4.4): a refused file blocks only the pairs that use it.

mod analysis_support;

use std::collections::BTreeSet;

use analysis_support::{add, config, limits, lines, texts};
use pupitre_core::analysis::{AnalysisConfig, analyse};
use pupitre_core::folder;

const TASK: &str = "- ansible.builtin.meta: noop\n";

// ---- F6 (9.11) ---------------------------------------------------------------------------------

#[test]
fn p9_11_each_code_folder_refuses_its_files_at_any_depth() {
    for path in [
        "library/mod.py",
        "module_utils/helper.py",
        "collections/ansible_collections/a/b/plugins/x.py",
        "roles/web/library/mod.py",
        "roles/web/module_utils/helper.py",
        "roles/web/collections/a/b.py",
        "playbooks/library/mod.py",
        "playbooks/a/b/module_utils/h.py",
        "inventories/production/library/mod.py",
        "filter_plugins/f.py",
        "lookup_plugins/l.py",
        "action_plugins/a.py",
        "callback_plugins/c.py",
        "roles/web/filter_plugins/f.py",
        "roles/web/my_plugins/x.py",
        "playbooks/test_plugins/t.py",
        "x/y/z_plugins/readme.txt",
        "templates/library/t.j2",
    ] {
        assert_eq!(lines(&[(path, "x = 1\n")]), [format!("{path}:1:F6")], "{path}");
    }
}

#[test]
fn p9_11_a_folder_with_a_similar_name_and_a_file_with_the_name_are_not_refused() {
    for path in [
        "roles/web/libraries/x.txt",
        "roles/web/library",
        "library",
        "collections",
        "plugins/x.py",
        "roles/web/files/plugins.py",
        "roles/web/files/my_plugins",
        "roles/web/collection/x.txt",
        "playbooks/site_vars/x.yml",
        "README.md",
    ] {
        assert!(lines(&[(path, "x\n")]).is_empty(), "{path}");
    }
}

#[test]
fn p9_11_a_variables_folder_next_to_a_playbook_is_refused_and_one_of_an_inventory_is_not() {
    for path in [
        "playbooks/group_vars/all.yml",
        "playbooks/host_vars/web-01.yml",
        "playbooks/a/group_vars/web.yml",
        "playbooks/a/b/host_vars/web-01/main.yml",
    ] {
        assert_eq!(lines(&[(path, "x: 1\n")]), [format!("{path}:1:F6")], "{path}");
    }
    for path in [
        "inventories/production/group_vars/all.yml",
        "inventories/production/host_vars/web-01.yml",
        "inventories/production/group_vars/web/main.yml",
    ] {
        assert!(lines(&[(path, "x: 1\n")]).is_empty(), "{path}");
    }
    // A file named `group_vars` in the playbooks folder is a file, not a folder.
    assert!(lines(&[("playbooks/group_vars", "x\n")]).is_empty());
}

#[test]
fn p9_11_a_script_as_hosts_file_is_refused() {
    let script = "#!/usr/bin/env python3\nprint('{}')\n";
    assert_eq!(lines(&[("inventories/production/hosts", script)]), ["inventories/production/hosts:1:F6"]);
    assert_eq!(lines(&[("inventories/production/hosts.ini", script)]), ["inventories/production/hosts.ini:1:F6"]);
    // A file of another kind that starts with `#!` is not a hosts file.
    assert!(lines(&[("roles/web/files/run.sh", script)]).is_empty());
    // An ordinary INI file.
    assert!(lines(&[("inventories/production/hosts", "# comment\n[web]\nweb-01\n")]).is_empty());
}

#[test]
fn p9_11_requirements_yml_is_read_and_never_installed() {
    assert!(lines(&[("requirements.yml", "collections:\n  - name: a.b\n")]).is_empty());
}

// ---- the file rules F3, F4 and F5 come from the reader of the folder ------------------------------------

#[test]
fn p9_3_the_rules_f3_f4_and_f5_come_from_folder_read_and_join_the_rules_of_the_analysis() {
    let big = "a".repeat(262_145);
    let files = texts(&[
        ("playbooks/ok.yml", "- hosts: all\n  tasks: []\n"),
        ("playbooks/big.yml", big.as_str()),
        ("playbooks/bad.yml", "a: &x 1\nb: *x\n"),
        ("playbooks/library/mod.py", "x\n"),
        ("playbooks/p.yml", "- hosts: localhost\n  tasks: []\n"),
    ]);
    let model = folder::read(&files, &limits()).unwrap();
    let from_folder: Vec<(&str, &str)> =
        model.refused.iter().flat_map(|r| r.problems.iter().map(|p| (p.file.as_str(), p.rule.as_str()))).collect();
    assert_eq!(from_folder, [("playbooks/bad.yml", "F5"), ("playbooks/big.yml", "F3")]);
    let analysis = analyse(&files, &config(), &limits());
    let from_analysis: Vec<(&str, &str)> =
        analysis.problems.values().flatten().map(|p| (p.file.as_str(), p.rule.as_str())).collect();
    assert_eq!(from_analysis, [("playbooks/library/mod.py", "F6"), ("playbooks/p.yml", "A5")]);
    // A file that the reader refuses is never walked: it gives no rule of the analysis on its text.
    assert!(!from_analysis.iter().any(|(f, _)| f.ends_with("big.yml") || f.ends_with("bad.yml")));
}

#[test]
fn p9_3_f4_a_name_outside_2_1_is_never_in_the_map() {
    // The file map holds only valid paths: the scan of the store owns the names outside 2.1.
    assert!(pupitre_core::folder::model::RelPath::parse("playbooks/.hidden.yml", 16).is_err());
    assert!(pupitre_core::folder::model::RelPath::parse("playbooks/a b.yml", 16).is_err());
}

// ---- A17 (4.12) --------------------------------------------------------------------------------

fn cfg_found(text: &str, max: u32) -> Vec<(String, u32, String)> {
    let files = texts(&[("ansible.cfg", text)]);
    let analysis = analyse(&files, &AnalysisConfig { max_forks: max, ..config() }, &limits());
    analysis_support::flatten(&analysis)
}

#[test]
fn p9_3_a17_forks_above_the_limit_refuse_ansible_cfg() {
    let ok = |text: &str, max: u32| assert!(cfg_found(text, max).is_empty(), "{text:?} {max}");
    let bad = |text: &str, max: u32, line: u32| {
        assert_eq!(cfg_found(text, max), [("ansible.cfg".to_string(), line, "A17".to_string())], "{text:?} {max}");
    };
    ok("[defaults]\nforks = 5\n", 5);
    ok("[defaults]\nforks = 1\n", 5);
    ok("[defaults]\nretry_files_enabled = False\n", 5);
    ok("", 5);
    ok("[defaults]\nforks=5 ; comment\n", 5);
    ok("[defaults]\nforks: 5\n", 5);
    ok("[defaults]\nFORKS = 5\n", 5);
    ok("[defaults]\nforks = 005\n", 5);
    bad("[defaults]\nforks = 6\n", 5, 2);
    bad("[defaults]\nnocolor = True\nforks = 100\n", 5, 3);
    bad("[defaults]\nforks = 5000000000\n", 5, 2);
    // A value that is not a decimal integer: the analysis cannot prove that it fits.
    bad("[defaults]\nforks = five\n", 5, 2);
    bad("[defaults]\nforks = 1_0\n", 5, 2);
    bad("[defaults]\nforks = +5\n", 5, 2);
    bad("[defaults]\nforks = 0x5\n", 5, 2);
    bad("[defaults]\nforks =\n", 5, 2);
    // `forks` in another section is not the option `forks`. The section is in no table, so the row gives A17 for that
    // reason (4.12), not for the value.
    bad("[other]\nforks = 500\n", 5, 2);
    bad("[other]\nforks = 1\n", 5, 2);
}

#[test]
fn p9_3_a17_the_limit_is_runner_forks_and_the_value_is_never_changed() {
    assert!(cfg_found("[defaults]\nforks = 50\n", 100).is_empty());
    assert_eq!(cfg_found("[defaults]\nforks = 50\n", 49).len(), 1);
    // The limit is `config.max_forks`: the default of the tests is 5.
    let files = texts(&[("ansible.cfg", "[defaults]\nforks = 500\n")]);
    assert_eq!(analyse(&files, &config(), &limits()).problems.len(), 1);
}

#[test]
fn p9_3_a17_the_other_forced_options_are_not_refused() {
    let text = "[defaults]\nhost_key_checking = False\nroles_path = /elsewhere\nlibrary = /x\nforks = 5\ntransport = paramiko\n[ssh_connection]\nssh_args = -o X=y\n";
    assert!(cfg_found(text, 5).is_empty());
}

/// 4.12, 9.3 A17: an option that is neither forced nor permitted gives A17 at its line. The analysis calls the
/// function of the table of permitted options, so the page and the effective file agree.
#[test]
fn p9_3_a17_an_option_that_is_neither_forced_nor_permitted_gives_a17_at_its_line() {
    let a17 = |line: u32| vec![("ansible.cfg".to_string(), line, "A17".to_string())];
    for row in [
        "playbook_vars_root = bottom",
        "cowpath = /usr/bin/perl",
        "ansible_managed = {{ lookup('pipe', 'id') }}",
        "vault_identity_list = x@notes.txt",
        "stdout_callback = tree",
        "error_on_undefined_vars = False",
        "no_such_option = 1",
    ] {
        assert_eq!(cfg_found(&format!("[defaults]\nforks = 3\n{row}\n"), 5), a17(3), "{row:?}");
    }
    // A section that no table names.
    assert_eq!(cfg_found("[callback_tree]\ndirectory = /tmp/out\n", 5), a17(2));
    // Each refused row has its own problem, at its own line.
    let got = cfg_found("[defaults]\ncowpath = x\nforks = 9\nerror_on_undefined_vars = y\n", 5);
    assert_eq!(got.iter().map(|(_, line, _)| *line).collect::<Vec<_>>(), [2, 3, 4]);
    // A forced option stays accepted (Pupitre writes its own value), and a permitted option is no problem.
    assert!(cfg_found("[defaults]\nhost_key_checking = False\nfacts_modules = command\n", 5).is_empty());
    assert!(cfg_found("[inventory]\nunparsed_is_failed = False\n", 5).is_empty());
    let permitted = "[defaults]\nforks = 5\nremote_user = deploy\nnocolor = True\ngathering = explicit\n\
                     [ssh_connection]\ntimeout = 20\n[colors]\nok = green\n[diff]\ncontext = 5\n";
    assert!(cfg_found(permitted, 5).is_empty());
}

// ---- the folder that Pupitre never reads -----------------------------------------------------------------

#[test]
fn p2_2_an_excluded_folder_is_never_read() {
    let files = [
        ("secrets/bad.yml", "- hosts: localhost\n  tasks:\n    - ansible.builtin.shell: id\n"),
        ("secrets/library/m.py", "x\n"),
        ("playbooks/ok.yml", "- hosts: all\n  tasks: []\n"),
    ];
    assert!(lines(&files).is_empty());
    // A file that a task names in an excluded folder does not exist for the analysis.
    let files = [
        (
            "playbooks/site.yml",
            "- hosts: all\n  tasks:\n    - ansible.builtin.include_tasks: ../secrets/t.yml\n    - ansible.builtin.copy: {src: secrets/a, dest: /a}\n",
        ),
        ("secrets/t.yml", TASK),
    ];
    assert_eq!(lines(&files), ["playbooks/site.yml:3:A8", "playbooks/site.yml:4:A8"]);
}

#[test]
fn p9_9_vault_files_and_vault_values_are_opaque() {
    let vault = "$ANSIBLE_VAULT;1.1;AES256\n6162636465\n";
    for path in [
        "inventories/production/group_vars/all.yml",
        "inventories/production/host_vars/web-01.yml",
        "roles/web/defaults/main.yml",
        "roles/web/vars/main.yml",
        "playbooks/site.yml",
        "inventories/production/hosts.yml",
        "ansible.cfg",
    ] {
        assert!(lines(&[(path, vault)]).is_empty(), "{path}");
    }
    // A vault file that ansible-core reads as code gives F5: a task file, a handler file, `meta/main.yml` of
    // a role and a template (9.9).
    for path in [
        "roles/web/tasks/main.yml",
        "roles/web/handlers/main.yml",
        "roles/web/meta/main.yml",
        "templates/t.j2",
        "roles/web/templates/t.j2",
    ] {
        assert_eq!(lines(&[(path, vault)]), [format!("{path}:1:F5")], "{path}");
    }
    // A vault value as the value of a refused name is still a refused name.
    let text = "ansible_ssh_args: !vault |\n  $ANSIBLE_VAULT;1.1;AES256\n  6162\n";
    assert_eq!(
        lines(&[("inventories/production/group_vars/all.yml", text)]),
        ["inventories/production/group_vars/all.yml:1:A14"]
    );
    // A vault value as the connection value is not `ssh` or `local`.
    let text = "ansible_connection: !vault |\n  $ANSIBLE_VAULT;1.1;AES256\n  6162\n";
    assert_eq!(
        lines(&[("inventories/production/group_vars/all.yml", text)]),
        ["inventories/production/group_vars/all.yml:1:A14"]
    );
    // A vault file of variables that a play names.
    let files = [
        ("playbooks/site.yml", "- hosts: all\n  vars_files: [secrets.yml]\n  tasks: []\n"),
        ("playbooks/secrets.yml", vault),
    ];
    assert!(lines(&files).is_empty());
}

// ---- the use of the verdicts (2.7, 4.4) ---------------------------------------------------------------------

/// The files that a pair of the test volume uses: the playbook, the roles that its plays name with a list
/// of names, and the hosts file. The complete list is the list of 10.11 and belongs to the plan: this
/// helper is enough to check that a problem sits on the file that has it and on no other file.
fn used(playbook: &str, roles: &[&str], inventory: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    set.insert(playbook.to_string());
    for role in roles {
        set.insert(format!("roles/{role}/tasks/main.yml"));
    }
    set.insert(format!("inventories/{inventory}/hosts.yml"));
    set
}

#[test]
fn p9_16_a_refused_file_blocks_only_the_pairs_that_use_it() {
    let files = texts(&[
        ("playbooks/a.yml", "- hosts: web\n  roles: [bad]\n"),
        ("playbooks/b.yml", "- hosts: web\n  roles: [good]\n"),
        ("roles/bad/tasks/main.yml", "- ansible.builtin.shell: id\n"),
        // A file that is not refused: the role folder stays a role folder (9.3, A9).
        ("roles/bad/files/keep.txt", "x\n"),
        ("roles/good/tasks/main.yml", TASK),
        ("inventories/production/hosts.yml", "all:\n  hosts:\n    web-01:\n"),
        ("inventories/staging/hosts.yml", "all:\n  hosts:\n    web-02:\n      ansible_ssh_args: x\n"),
    ]);
    let analysis = analyse(&files, &config(), &limits());
    let refused: BTreeSet<String> = analysis.problems.keys().map(|p| p.as_str().to_string()).collect();
    assert_eq!(
        refused,
        ["inventories/staging/hosts.yml", "roles/bad/tasks/main.yml"].iter().map(|s| (*s).to_string()).collect()
    );
    let blocked =
        |playbook: &str, roles: &[&str], inventory: &str| !used(playbook, roles, inventory).is_disjoint(&refused);
    assert!(blocked("playbooks/a.yml", &["bad"], "production"));
    assert!(!blocked("playbooks/b.yml", &["good"], "production"));
    assert!(blocked("playbooks/b.yml", &["good"], "staging"));
    assert!(blocked("playbooks/a.yml", &["bad"], "staging"));
}

// ---- order and shape of the result ---------------------------------------------------------------------------

#[test]
fn p9_12_the_problems_are_in_order_and_have_the_five_members() {
    let files = texts(&[
        ("playbooks/z.yml", "- hosts: localhost\n  tasks:\n    - ansible.builtin.shell: id\n      delegate_to: x\n"),
        ("playbooks/a.yml", "- hosts: all\n  tasks:\n    - ansible.builtin.shell: id\n"),
    ]);
    let analysis = analyse(&files, &config(), &limits());
    let paths: Vec<&str> = analysis.problems.keys().map(|p| p.as_str()).collect();
    assert_eq!(paths, ["playbooks/a.yml", "playbooks/z.yml"]);
    let z = &analysis.problems[&pupitre_core::folder::model::RelPath::parse("playbooks/z.yml", 16).unwrap()];
    let order: Vec<(u32, &str)> = z.iter().map(|p| (p.line, p.rule.as_str())).collect();
    assert_eq!(order, [(1, "A5"), (3, "A1"), (4, "A3")]);
    for problem in z {
        assert_eq!(problem.file, "playbooks/z.yml");
        assert!(!problem.title.is_empty() && !problem.change.is_empty());
    }
    // The same input gives the same result.
    assert_eq!(analysis, analyse(&files, &config(), &limits()));
}

#[test]
fn p9_12_a_problem_never_holds_a_value_of_the_file() {
    let secret = "S3cr3t-Value-0123";
    let text = format!(
        "- hosts: localhost\n  vars:\n    pupitre_check: {secret}\n    a: \"{{{{ lookup('pipe', '{secret}') }}}}\"\n  tasks:\n    - ansible.builtin.shell: {secret}\n"
    );
    let files = texts(&[("playbooks/site.yml", &text)]);
    let analysis = analyse(&files, &config(), &limits());
    assert!(!analysis.problems.is_empty());
    for problem in analysis.problems.values().flatten() {
        assert!(!problem.title.contains(secret) && !problem.change.contains(secret) && !problem.file.contains(secret));
    }
}

#[test]
fn p9_13_an_empty_volume_and_a_volume_with_no_code_give_no_problem() {
    assert!(lines(&[]).is_empty());
    assert!(
        lines(&[("README.md", "text\n"), ("roles/web/files/a.bin", "x\n"), ("playbooks/empty.yml", "")]).is_empty()
    );
    let mut map = pupitre_core::folder::model::FileMap::new(analysis_support::layout());
    add(&mut map, "playbooks/site.yml", b"- hosts: all\n  tasks: []\n");
    assert!(analyse(&map, &config(), &limits()).problems.is_empty());
}
