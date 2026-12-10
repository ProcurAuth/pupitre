// SPDX-License-Identifier: MIT OR Apache-2.0
//! Rule `F6` and a `.py` file below the playbooks folder (9.11), and the play keyword `validate_argspec` (9.3 `A10`,
//! 9.4). ansible-core runs a local task with the folder of the playbook as its working directory. A Python program that
//! starts with no file name then imports a module of that folder.

mod analysis_support;

use analysis_support::{add, deploy, limits, lines, lr, texts};
use pupitre_core::analysis::{FORBIDDEN_KEYWORDS, Rule};
use pupitre_core::folder::model::FileMap;
use pupitre_core::folder::{self};

const PLAYBOOK: &str = "- hosts: all\n  gather_facts: false\n  tasks:\n    - ansible.builtin.meta: noop\n";

#[test]
fn p9_11_a_py_file_in_a_folder_of_the_playbooks_is_refused() {
    // The names of the wrapper of the module runner (`datetime`, `__future__`) and of a module that probes an
    // interpreter (`apt`) are the edge cases. Each depth is a working directory of a play.
    for path in [
        "playbooks/app/datetime.py",
        "playbooks/__future__.py",
        "playbooks/apt.py",
        "playbooks/datetime.py",
        "playbooks/a/b/c/d/resource.py",
        "playbooks/a/__init__.py",
        "playbooks/sub/pkg/__init__.py",
        "playbooks/x.py",
    ] {
        assert_eq!(lines(&[(path, "x = 1\n")]), [format!("{path}:1:F6")], "{path}");
    }
}

#[test]
fn p9_11_a_py_file_beside_a_playbook_is_refused_and_the_playbook_is_not() {
    let got = lines(&[("playbooks/site.yml", PLAYBOOK), ("playbooks/datetime.py", "x = 1\n")]);
    assert_eq!(got, ["playbooks/datetime.py:1:F6"]);
}

#[test]
fn p9_11_a_py_file_outside_the_playbooks_folder_is_not_refused() {
    // A role folder keeps its data files: it is not a working directory. F6 for the plugin folders stays as it is.
    for path in [
        "roles/r/files/x.py",
        "roles/r/templates/x.py",
        "roles/r/files/pkg/__init__.py",
        "templates/x.py",
        "x.py",
        "inventories/production/x.py",
        "scripts/tool.py",
    ] {
        assert!(lines(&[(path, "x = 1\n")]).is_empty(), "{path}");
    }
}

#[test]
fn p9_11_only_the_suffix_py_is_refused_below_the_playbooks_folder() {
    for path in [
        "playbooks/x.pyi",
        "playbooks/x.pyw",
        "playbooks/x.py.txt",
        "playbooks/x.python",
        "playbooks/py",
        "playbooks/py/notes.txt",
        "playbooks/xpy",
    ] {
        assert!(lines(&[(path, "x\n")]).is_empty(), "{path}");
    }
}

/// The paths of the refused files of a map and the rule of their problems.
fn refused(files: &[(&str, &[u8])]) -> Vec<(String, String)> {
    let mut map = FileMap::new(analysis_support::layout());
    for (path, bytes) in files {
        add(&mut map, path, bytes);
    }
    let model = folder::read(&map, &limits()).expect("the folder reads");
    model.refused.iter().flat_map(|r| r.problems.iter().map(|p| (r.path.clone(), p.rule.clone()))).collect()
}

#[test]
fn p9_11_a_compiled_python_file_never_passes_the_text_rules() {
    // A `.pyc` has the magic number of Python 3.12 with a carriage return and a NUL. A `.so` is an ELF file.
    let pyc: &[u8] = b"\xcb\x0d\x0d\x0a\x00\x00\x00\x00\x00\x00\x00\x00\xe3\x00\x00\x00";
    let so: &[u8] = b"\x7fELF\x02\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x03\x00\x3e\x00";
    for (path, bytes) in [
        ("playbooks/x.pyc", pyc),
        ("playbooks/x.so", so),
        ("playbooks/__pycache__/x.cpython-312.pyc", pyc),
        ("playbooks/app/x.cpython-312-x86_64-linux-gnu.so", so),
    ] {
        assert_eq!(refused(&[(path, bytes)]), [(path.to_string(), "F5".to_string())], "{path}");
    }
}

#[test]
fn p9_3_the_play_keyword_validate_argspec_gives_a10() {
    // ansible-core 2.20 and 2.21 read `<playbook>.meta` for this keyword. The analysis never reads that file.
    for value in ["true", "false", "\"{{ x }}\"", "1"] {
        let text = format!("- hosts: all\n  validate_argspec: {value}\n  tasks:\n    - ansible.builtin.meta: noop\n");
        assert_eq!(deploy(&text), lr(&[(2, "A10")]), "{value}");
    }
}

#[test]
fn p9_3_validate_argspec_gives_a10_in_a_controller_play_with_roles() {
    let text = "- hosts: all\n  connection: local\n  validate_argspec: true\n  roles:\n    - r\n";
    let files = [("playbooks/site.yml", text), ("roles/r/tasks/main.yml", "- ansible.builtin.meta: noop\n")];
    assert_eq!(lines(&files), ["playbooks/site.yml:3:A10"]);
}

#[test]
fn p9_3_a_play_without_validate_argspec_has_no_a10() {
    assert!(deploy(PLAYBOOK).is_empty());
    // The word is a value or a name of a task, not a keyword of the play.
    let text = "- hosts: all\n  gather_facts: false\n  vars:\n    note: validate_argspec\n  tasks:\n    - name: validate_argspec\n      ansible.builtin.meta: noop\n";
    assert!(deploy(text).is_empty());
}

#[test]
fn p9_4_validate_argspec_is_in_the_table_of_the_forbidden_keywords() {
    let row = FORBIDDEN_KEYWORDS.iter().find(|k| k.keyword == "validate_argspec").expect("a row");
    assert_eq!(row.rule, Rule::A10);
    assert!(Rule::A10.what().contains("validate_argspec"));
}

#[test]
fn p9_3_a_file_map_with_a_py_file_and_a_clean_playbook_blocks_only_the_py_file() {
    let map = texts(&[("playbooks/site.yml", PLAYBOOK), ("playbooks/datetime.py", "x = 1\n")]);
    let analysis = analysis_support::run(&map);
    let paths: Vec<&str> = analysis.problems.keys().map(|p| p.as_str()).collect();
    assert_eq!(paths, ["playbooks/datetime.py"]);
}
