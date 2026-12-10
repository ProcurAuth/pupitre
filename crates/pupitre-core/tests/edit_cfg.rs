// SPDX-License-Identifier: MIT OR Apache-2.0
//! The value edit of `ansible.cfg` (2.13): the replace of a row with its spacing and comment,
//! a new row, a new section, and each refusal.
mod edit_support;

use edit_support::*;
use pupitre_core::edit::{EditError, EditOutcome, EditTarget};
use pupitre_core::etag::Etag;
use pupitre_core::folder::model::FileClass;
use pupitre_core::json::Json;

const CFG: &str =
    "# top\n[defaults]\nforks = 5 ; five\nretry =True\nremote_user:  deploy\n\n[ssh_connection]\npipelining=True\n";

fn key(section: &str, name: &str) -> EditTarget {
    EditTarget::CfgKey { section: section.to_string(), key: name.to_string() }
}

fn edit(before: &str, target: EditTarget, new: Json) -> String {
    written(run(Some(before), FileClass::AnsibleCfg, &with_etag(before, request(target, new))))
}

#[test]
fn p2_13_a_row_keeps_its_spacing_and_the_comment_at_the_end_of_its_line() {
    assert_eq!(
        edit(CFG, key("defaults", "forks"), Json::Int(20)),
        CFG.replace("forks = 5 ; five", "forks = 20 ; five")
    );
    assert_eq!(edit(CFG, key("defaults", "retry"), Json::Bool(false)), CFG.replace("retry =True", "retry =False"));
    assert_eq!(
        edit(CFG, key("defaults", "remote_user"), s("ops")),
        CFG.replace("remote_user:  deploy", "remote_user:  ops")
    );
    assert_eq!(
        edit(CFG, key("ssh_connection", "pipelining"), Json::Bool(false)),
        CFG.replace("pipelining=True", "pipelining=False")
    );
}

#[test]
fn p2_13_the_key_is_matched_in_lower_case() {
    assert_eq!(edit("[defaults]\nFORKS = 5\n", key("defaults", "forks"), Json::Int(6)), "[defaults]\nFORKS = 6\n");
    assert_eq!(edit("[defaults]\nforks = 5\n", key("defaults", "FORKS"), Json::Int(6)), "[defaults]\nforks = 6\n");
}

#[test]
fn p2_13_a_row_with_no_value_gets_the_value_after_its_delimiter() {
    assert_eq!(edit("[defaults]\nforks =\n", key("defaults", "forks"), Json::Int(6)), "[defaults]\nforks = 6\n");
    assert_eq!(edit("[defaults]\nforks=\n", key("defaults", "forks"), Json::Int(6)), "[defaults]\nforks= 6\n");
}

#[test]
fn p2_13_a_new_row_goes_after_the_last_key_of_its_section() {
    assert_eq!(
        edit(CFG, key("defaults", "timeout"), Json::Int(20)),
        CFG.replace("remote_user:  deploy\n", "remote_user:  deploy\ntimeout = 20\n")
    );
    assert_eq!(edit(CFG, key("ssh_connection", "ssh_args"), s("-o X")), format!("{CFG}ssh_args = -o X\n"));
    // A file with no end of line.
    assert_eq!(edit("[a]\nk = 1", key("a", "j"), Json::Int(2)), "[a]\nk = 1\nj = 2\n");
}

#[test]
fn p2_13_a_new_section_goes_to_the_end_of_the_file() {
    assert_eq!(
        edit(CFG, key("privilege_escalation", "become"), Json::Bool(true)),
        format!("{CFG}\n[privilege_escalation]\nbecome = True\n")
    );
    assert_eq!(edit("", key("defaults", "forks"), Json::Int(5)), "[defaults]\nforks = 5\n");
    assert_eq!(edit("[a]\nk = 1\n\n", key("b", "j"), Json::Int(2)), "[a]\nk = 1\n\n[b]\nj = 2\n");
}

#[test]
fn p2_13_a_value_on_continuation_lines_is_refused() {
    let before = "[defaults]\nhost_key = a\n  b\nforks = 2\n";
    let result =
        run(Some(before), FileClass::AnsibleCfg, &with_etag(before, request(key("defaults", "host_key"), s("x"))));
    assert!(matches!(result, Err(EditError::Unsupported { .. })), "{result:?}");
    // A new row after a row with continuation lines goes after the continuation.
    let after = edit(before, key("defaults", "new"), Json::Int(1));
    assert_eq!(after, "[defaults]\nhost_key = a\n  b\nforks = 2\nnew = 1\n");
}

#[test]
fn p2_13_an_option_holds_a_text_a_number_or_a_boolean() {
    for new in [Json::Null, Json::Arr(vec![]), Json::Obj(Default::default())] {
        let result = run(Some(CFG), FileClass::AnsibleCfg, &with_etag(CFG, request(key("defaults", "forks"), new)));
        assert!(matches!(result, Err(EditError::Unsupported { .. })), "{result:?}");
    }
    // A text that ansible.cfg cannot hold: a line end, a comment after a space, spacing at the ends.
    for text in ["a\nb", "a ;b", " a", "a "] {
        let result = run(Some(CFG), FileClass::AnsibleCfg, &with_etag(CFG, request(key("defaults", "forks"), s(text))));
        assert!(matches!(result, Err(EditError::Unsupported { .. })), "{text:?}: {result:?}");
    }
    // A section and a key that the format cannot hold.
    for (section, name) in [("a]b", "k"), ("", "k"), ("a", "k e y"), ("a", "k=v"), ("a", "")] {
        let result = run(Some(CFG), FileClass::AnsibleCfg, &with_etag(CFG, request(key(section, name), Json::Int(1))));
        assert!(matches!(result, Err(EditError::Unsupported { .. })), "{section:?} {name:?}: {result:?}");
    }
}

#[test]
fn p2_13_the_cfg_edit_has_the_compare_and_set_of_the_other_edits() {
    // Unchanged: the same text, and the same boolean under another spelling.
    assert_eq!(
        run(Some(CFG), FileClass::AnsibleCfg, &request(key("defaults", "forks"), Json::Int(5))),
        Ok(EditOutcome::Unchanged)
    );
    assert_eq!(
        run(Some(CFG), FileClass::AnsibleCfg, &request(key("defaults", "forks"), s("5"))),
        Ok(EditOutcome::Unchanged)
    );
    assert_eq!(
        run(Some(CFG), FileClass::AnsibleCfg, &request(key("defaults", "retry"), Json::Bool(true))),
        Ok(EditOutcome::Unchanged)
    );
    assert_eq!(
        run(Some("[a]\nb = yes\n"), FileClass::AnsibleCfg, &request(key("a", "b"), Json::Bool(true))),
        Ok(EditOutcome::Unchanged)
    );
    // Conflict with the current text.
    let mut req = request(key("defaults", "forks"), Json::Int(20));
    req.expected = Some(Json::Int(7));
    req.etag = Some(Etag::of(b"old"));
    assert_eq!(
        run(Some(CFG), FileClass::AnsibleCfg, &req),
        Err(EditError::Conflict { current_value: Some(s("5")), current_etag: Some(Etag::of(CFG.as_bytes())) })
    );
    req.expected = Some(Json::Int(5));
    assert!(matches!(run(Some(CFG), FileClass::AnsibleCfg, &req), Ok(EditOutcome::Written { .. })));
    // A new row with an expected value is a conflict.
    let mut req = request(key("defaults", "timeout"), Json::Int(20));
    req.expected = Some(Json::Int(7));
    assert_eq!(
        run(Some(CFG), FileClass::AnsibleCfg, &req),
        Err(EditError::Conflict { current_value: None, current_etag: Some(Etag::of(CFG.as_bytes())) })
    );
}

#[test]
fn p2_13_a_cfg_target_works_on_the_class_ansible_cfg_only() {
    for class in [FileClass::Inventory, FileClass::HostVars, FileClass::Other, FileClass::Playbook] {
        let result = run(Some(CFG), class, &with_etag(CFG, request(key("defaults", "forks"), Json::Int(1))));
        assert!(matches!(result, Err(EditError::Unsupported { .. })), "{class:?}");
    }
}

#[test]
fn p2_13_an_ansible_cfg_that_the_reader_refuses_gives_no_edit() {
    for text in ["forks = 5\n", "[a]\nk = 1\nk = 2\n", "[a]\n[a]\n", "[a]\nno delimiter\n"] {
        let result = run(Some(text), FileClass::AnsibleCfg, &with_etag(text, request(key("a", "k"), Json::Int(1))));
        assert!(matches!(result, Err(EditError::Unsupported { .. })), "{text:?}: {result:?}");
    }
    let result = run(None, FileClass::AnsibleCfg, &request(key("a", "k"), Json::Int(1)));
    assert!(matches!(result, Err(EditError::Unsupported { .. })), "{result:?}");
}

#[test]
fn p4_12_a_name_that_python_reads_as_a_section_line_or_a_comment_gets_no_edit() {
    // `[zz]x = 1` is the section `zz` for Python: the forced rows of 4.12 would move to it.
    for (section, name) in [
        ("defaults", "[zz]x"),
        ("defaults", "[zz]"),
        ("defaults", "#k"),
        ("defaults", ";k"),
        ("DEFAULT", "private_key_file"),
        ("zz]x", "k"),
        ("a[b", "k"),
        ("[a", "k"),
    ] {
        let result = run(Some(CFG), FileClass::AnsibleCfg, &with_etag(CFG, request(key(section, name), Json::Int(1))));
        assert!(matches!(result, Err(EditError::Unsupported { .. })), "{section:?} {name:?}: {result:?}");
    }
}

#[test]
fn p4_12_an_ansible_cfg_with_a_header_that_python_reads_in_another_way_gives_no_edit() {
    for text in [
        "[defaults]\n[zz]x = 1\n",
        "[defaults]\n[a]b]c = 1\n",
        "[defaults]\n[zz] x = 1\n",
        "[DEFAULT]\nprivate_key_file = /k\n",
        "[defaults]\nforks = 5\n[DEFAULT]\nx = 1\n",
    ] {
        let result =
            run(Some(text), FileClass::AnsibleCfg, &with_etag(text, request(key("defaults", "forks"), Json::Int(1))));
        assert!(matches!(result, Err(EditError::Unsupported { .. })), "{text:?}: {result:?}");
    }
}

/// 2.13, 2.2: the section of a line comes from the reader. A line with more spacing than its row
/// continues the row, also when it looks like a section line.
#[test]
fn p2_13_a_continuation_line_that_looks_like_a_section_line_does_not_change_the_place_of_a_new_row() {
    let text = "[a]\nk = v\n  [zz]\nj = 1\n";
    // A new row of the section `a` goes after its last row.
    assert_eq!(edit(text, key("a", "n"), Json::Int(5)), "[a]\nk = v\n  [zz]\nj = 1\nn = 5\n");
    // `zz` is no section: a new row of `zz` makes the section at the end.
    assert_eq!(edit(text, key("zz", "n"), Json::Int(5)), "[a]\nk = v\n  [zz]\nj = 1\n\n[zz]\nn = 5\n");
    // A continuation line at the end of the section keeps its place before the new row. A comment line
    // inside the section does not move the place.
    let text = "[a]\nk = v\n  [zz]\n# c\n[b]\nj = 1\n";
    assert_eq!(edit(text, key("a", "n"), Json::Int(5)), "[a]\nk = v\n  [zz]\nn = 5\n# c\n[b]\nj = 1\n");
    // A row of a section that has no other row.
    assert_eq!(edit("[a]\n[b]\nj = 1\n", key("a", "n"), Json::Int(5)), "[a]\nn = 5\n[b]\nj = 1\n");
}

/// 2.4, 2.13: the reader counts the spacing at the start of a line in characters, as Python does.
#[test]
fn p2_13_the_edit_counts_the_indent_in_characters() {
    // `U+3000` before `k` is one character: the line `  [zz]` has more spacing, so it continues the row.
    let text = "[defaults]\n\u{3000}k = 1\n  [zz]\nforks = 3\n";
    assert_eq!(edit(text, key("defaults", "forks"), Json::Int(4)), "[defaults]\n\u{3000}k = 1\n  [zz]\nforks = 4\n");
}
