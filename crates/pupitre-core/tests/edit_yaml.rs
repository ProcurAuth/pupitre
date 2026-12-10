// SPDX-License-Identifier: MIT OR Apache-2.0
//! The value edit of a YAML file (2.13, 8.12 row Value edit): the rows of the table of the splice
//! rules, the types, the compare and set, and each refusal.
mod edit_support;

use edit_support::*;
use pupitre_core::edit::{EditError, EditOutcome, EditTarget};
use pupitre_core::etag::Etag;
use pupitre_core::folder::model::FileClass;
use pupitre_core::json::Json;

fn yaml(steps: &[&str]) -> EditTarget {
    EditTarget::YamlPath(path(steps))
}

fn obj(pairs: Vec<(&str, Json)>) -> Json {
    Json::Obj(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// One edit with the etag of the text, and the text that results.
fn edit(before: &str, steps: &[&str], new: Json) -> String {
    written(run(Some(before), FileClass::HostVars, &with_etag(before, request(yaml(steps), new))))
}

fn refused(before: &str, class: FileClass, steps: &[&str], new: Json) -> String {
    unsupported_reason(run(Some(before), class, &with_etag(before, request(yaml(steps), new))))
}

#[test]
fn p2_13_a_plain_scalar_is_replaced_in_its_span_with_the_comment_kept() {
    assert_eq!(edit("a: 80\n", &["a"], Json::Int(8080)), "a: 8080\n");
    assert_eq!(edit("a: x  # note\nb: 2\n", &["a"], s("long text")), "a: long text  # note\nb: 2\n");
    assert_eq!(edit("---\n# head\na: 1\n# tail\n", &["a"], Json::Int(2)), "---\n# head\na: 2\n# tail\n");
}

#[test]
fn p2_13_a_quote_style_is_kept_when_the_new_text_fits() {
    assert_eq!(edit("a: 'x'\n", &["a"], s("y z")), "a: 'y z'\n");
    assert_eq!(edit("a: 'x'\n", &["a"], s("it's")), "a: 'it''s'\n");
    assert_eq!(edit("a: \"x\"\n", &["a"], s("y")), "a: \"y\"\n");
    assert_eq!(edit("a: \"x\"\n", &["a"], s("tab\there \"q\" \\")), "a: \"tab\\there \\\"q\\\" \\\\\"\n");
}

#[test]
fn p2_13_a_text_that_does_not_fit_the_style_gets_double_quotes_with_escapes() {
    // A single-quoted scalar cannot hold a line end: the edit changes to double quotes.
    assert_eq!(edit("a: 'x'\n", &["a"], s("two\nlines")), "a: \"two\\nlines\"\n");
    // A plain scalar cannot hold `: ` or ` #`.
    assert_eq!(edit("a: x\n", &["a"], s("k: v")), "a: \"k: v\"\n");
    assert_eq!(edit("a: x\n", &["a"], s("x #y")), "a: \"x #y\"\n");
    assert_eq!(edit("a: x\n", &["a"], s("")), "a: \"\"\n");
    assert_eq!(edit("a: x\n", &["a"], s("-lead")), "a: \"-lead\"\n");
}

#[test]
fn p2_13_a_text_that_yaml_reads_as_another_type_is_quoted() {
    for text in ["yes", "No", "on", "0644", "1e3", "1.5", "null", "~", "2001-01-01", "0x1f", "1:30", ".inf", "="] {
        let after = edit("a: x\n", &["a"], s(text));
        assert_eq!(after, format!("a: \"{text}\"\n"), "{text}");
    }
    // The types of the source are written as they are: no conversion.
    assert_eq!(edit("a: x\n", &["a"], Json::Bool(true)), "a: true\n");
    assert_eq!(edit("a: x\n", &["a"], Json::Int(-5)), "a: -5\n");
    assert_eq!(edit("a: 'x'\n", &["a"], Json::Int(5)), "a: 5\n");
    assert_eq!(edit("a: 5\n", &["a"], Json::Null), "a: null\n");
}

#[test]
fn p2_13_a_scalar_in_a_flow_collection_is_replaced_in_place() {
    assert_eq!(edit("a: [1, 2, 3]\n", &["a", "1"], Json::Int(9)), "a: [1, 9, 3]\n");
    assert_eq!(edit("a: {x: 1, y: two}\n", &["a", "y"], s("three")), "a: {x: 1, y: three}\n");
}

#[test]
fn p2_13_an_empty_value_takes_a_scalar_after_its_colon() {
    assert_eq!(edit("a:\nb: 2\n", &["a"], Json::Int(1)), "a: 1\nb: 2\n");
    assert_eq!(edit("- \n- x\n", &["0"], s("y")), "- y \n- x\n");
}

#[test]
fn p2_13_a_list_or_a_map_is_replaced_in_block_style_at_the_same_indent() {
    assert_eq!(
        edit("a:\n  - x\n  - y\nb: 1\n", &["a"], Json::Arr(vec![Json::Int(1), s("two")])),
        "a:\n  - 1\n  - two\nb: 1\n"
    );
    assert_eq!(
        edit(
            "a:\n    b: 1\n    c: 2\nd: 3\n",
            &["a"],
            obj(vec![("z", Json::Int(1)), ("y", Json::Arr(vec![Json::Int(1)]))])
        ),
        "a:\n    y:\n        - 1\n    z: 1\nd: 3\n"
    );
    // An indentless list keeps its place.
    assert_eq!(edit("a:\n- x\nb: 1\n", &["a"], Json::Arr(vec![s("y"), s("z")])), "a:\n- y\n- z\nb: 1\n");
    // A map of a list item keeps the column of its first key.
    assert_eq!(
        edit("- name: web\n  vars:\n    a: 1\n", &["0", "vars"], obj(vec![("b", Json::Int(2))])),
        "- name: web\n  vars:\n    b: 2\n"
    );
}

#[test]
fn p2_13_a_flow_collection_changes_to_a_block_collection_below_its_key() {
    assert_eq!(
        edit("a: [1, 2]\nd: 3\n", &["a"], Json::Arr(vec![Json::Int(1), Json::Int(5)])),
        "a:\n  - 1\n  - 5\nd: 3\n"
    );
    assert_eq!(edit("a: {x: 1}\nd: 3\n", &["a"], obj(vec![("y", Json::Int(2))])), "a:\n  y: 2\nd: 3\n");
}

#[test]
fn p2_13_an_empty_new_collection_is_written_inline() {
    assert_eq!(edit("a:\n  - x\nb: 1\n", &["a"], Json::Arr(vec![])), "a: []\nb: 1\n");
    assert_eq!(edit("a:\n  b: 1\nc: 1\n", &["a"], obj(vec![])), "a: {}\nc: 1\n");
    assert_eq!(edit("- [1, 2]\n- x\n", &["0"], Json::Arr(vec![])), "- []\n- x\n");
}

#[test]
fn p2_13_a_comment_before_and_after_the_span_stays() {
    assert_eq!(
        edit("# before\na:\n  - x\n  - y\n# after\nb: 1\n", &["a"], Json::Arr(vec![s("z")])),
        "# before\na:\n  - z\n# after\nb: 1\n"
    );
}

#[test]
fn p2_13_a_comment_inside_the_span_is_refused() {
    let reason = refused("a:\n  - x\n  # inside\n  - y\nb: 1\n", FileClass::HostVars, &["a"], Json::Arr(vec![s("z")]));
    assert!(reason.contains("comment"), "{reason}");
    let reason = refused("a:  # note\n  - x\n", FileClass::HostVars, &["a"], Json::Arr(vec![s("z")]));
    assert!(reason.contains("comment"), "{reason}");
    // A `#` inside a scalar is not a comment.
    assert_eq!(edit("a:\n  - 'x # y'\n  - b#c\n", &["a"], Json::Arr(vec![s("z")])), "a:\n  - z\n");
}

#[test]
fn p2_13_a_key_that_is_absent_goes_after_the_last_entry_before_the_blank_lines_at_the_end() {
    assert_eq!(edit("a: 1\n\n\n", &["b"], Json::Int(2)), "a: 1\nb: 2\n\n\n");
    assert_eq!(edit("a: 1\nb: 2 # note\n# tail\n", &["c"], s("x")), "a: 1\nb: 2 # note\nc: x\n# tail\n");
    assert_eq!(edit("---\na: 1\n", &["b"], Json::Bool(false)), "---\na: 1\nb: false\n");
    // A nested parent: the new entry has the indent of its siblings.
    assert_eq!(
        edit("p:\n    a: 1\n    b: 2\nq: 1\n", &["p", "c"], Json::Int(3)),
        "p:\n    a: 1\n    b: 2\n    c: 3\nq: 1\n"
    );
    // The last entry holds a block collection.
    assert_eq!(
        edit("p:\n  a:\n    - 1\n    - 2\nq: 1\n", &["p", "b"], Json::Int(3)),
        "p:\n  a:\n    - 1\n    - 2\n  b: 3\nq: 1\n"
    );
    // The last entry holds a block scalar.
    assert_eq!(edit("a: |\n  text\n  more\n", &["b"], Json::Int(1)), "a: |\n  text\n  more\nb: 1\n");
}

#[test]
fn p2_13_a_new_key_in_a_map_of_a_list_item_takes_the_column_of_the_first_key() {
    let before = "- name: web\n  hosts: all\n  tasks: []\n";
    assert_eq!(
        written(run(
            Some(before),
            FileClass::Playbook,
            &with_etag(before, request(yaml(&["0", "serial"]), Json::Int(2)))
        )),
        "- name: web\n  hosts: all\n  tasks: []\n  serial: 2\n"
    );
}

#[test]
fn p2_13_a_new_key_with_a_list_or_a_map_value_is_written_in_block_style() {
    assert_eq!(edit("a: 1\n", &["b"], Json::Arr(vec![Json::Int(1), s("x")])), "a: 1\nb:\n  - 1\n  - x\n");
    assert_eq!(edit("a: 1\n", &["b"], obj(vec![("c", Json::Int(1))])), "a: 1\nb:\n  c: 1\n");
    assert_eq!(
        edit(
            "a: 1\n",
            &["b"],
            Json::Arr(vec![obj(vec![("k", Json::Int(1)), ("l", Json::Int(2))]), Json::Arr(vec![Json::Int(3)])])
        ),
        "a: 1\nb:\n  - k: 1\n    l: 2\n  - - 3\n"
    );
    assert_eq!(edit("a: 1\n", &["b"], Json::Arr(vec![])), "a: 1\nb: []\n");
}

#[test]
fn p2_13_a_missing_parent_key_is_made_with_the_key_below_it() {
    // 10.14: a `spec` variable goes to the `vars` of the first play, and `vars` is made when it is absent.
    let before = "- name: web\n  hosts: all\n  tasks: []\n";
    let after = written(run(
        Some(before),
        FileClass::Playbook,
        &with_etag(before, request(yaml(&["0", "vars", "port"]), Json::Int(80))),
    ));
    assert_eq!(after, "- name: web\n  hosts: all\n  tasks: []\n  vars:\n    port: 80\n");
    // The key `vars` exists with no value: the new entry goes below it.
    let before = "- name: web\n  vars:\n  tasks: []\n";
    let after = written(run(
        Some(before),
        FileClass::Playbook,
        &with_etag(before, request(yaml(&["0", "vars", "port"]), Json::Int(80))),
    ));
    assert_eq!(after, "- name: web\n  vars:\n    port: 80\n  tasks: []\n");
    // An explicit null is replaced, and the comment of its line stays.
    let before = "vars: null # none\nb: 1\n";
    assert_eq!(edit(before, &["vars", "port"], Json::Int(80)), "vars:  # none\n  port: 80\nb: 1\n");
    // A null value takes a map as a new value.
    assert_eq!(edit("vars:\nb: 1\n", &["vars"], obj(vec![("a", Json::Int(1))])), "vars:\n  a: 1\nb: 1\n");
}

#[test]
fn p2_13_an_absent_file_is_made_with_one_key_and_no_document_marker() {
    let after = written(run(None, FileClass::HostVars, &request(yaml(&["http_port"]), Json::Int(80))));
    assert_eq!(after, "http_port: 80\n");
    let reason = unsupported_reason(run(None, FileClass::HostVars, &request(yaml(&["a", "b"]), Json::Int(1))));
    assert!(reason.contains("one key"), "{reason}");
}

#[test]
fn p2_13_a_file_with_no_node_gets_the_key_at_the_end_at_indent_0() {
    assert_eq!(edit("---\n", &["a"], Json::Int(1)), "---\na: 1\n");
    assert_eq!(edit("---\n# only a comment\n\n", &["a"], s("x")), "---\n# only a comment\n\na: x\n");
    assert_eq!(edit("", &["a"], Json::Int(1)), "a: 1\n");
    let reason = refused("---\n", FileClass::HostVars, &["a", "b"], Json::Int(1));
    assert!(reason.contains("one key"), "{reason}");
}

#[test]
fn p2_13_the_empty_flow_map_is_the_only_flow_map_that_the_splice_changes() {
    assert_eq!(edit("vars: {}\nx: 1\n", &["vars", "a"], Json::Int(1)), "vars:\n  a: 1\nx: 1\n");
    assert_eq!(edit("- name: x\n  vars: {}\n", &["0", "vars", "a"], s("b")), "- name: x\n  vars:\n    a: b\n");
    let reason = refused("vars: {a: 1}\n", FileClass::HostVars, &["vars", "b"], Json::Int(1));
    assert!(reason.contains("flow"), "{reason}");
    let reason = refused("vars: [1]\n", FileClass::HostVars, &["vars", "b"], Json::Int(1));
    assert!(reason.contains("not a block map") || reason.contains("not a map"), "{reason}");
    let reason = refused("{}\n", FileClass::HostVars, &["b"], Json::Int(1));
    assert!(reason.contains("flow"), "{reason}");
}

#[test]
fn p2_13_a_collection_inside_a_flow_collection_is_refused() {
    let reason = refused("a: {b: [1]}\n", FileClass::HostVars, &["a", "b"], Json::Arr(vec![Json::Int(2)]));
    assert!(reason.contains("flow"), "{reason}");
}

#[test]
fn p2_13_a_vault_value_and_a_tagged_scalar_are_refused() {
    let vault = "secret: !vault |\n  $ANSIBLE_VAULT;1.1;AES256\n  3132\nb: 1\n";
    let reason = refused(vault, FileClass::HostVars, &["secret"], s("x"));
    assert!(reason.contains("vault"), "{reason}");
    let reason = refused("a: !unsafe '{x}'\n", FileClass::HostVars, &["a"], s("y"));
    assert!(reason.contains("tag"), "{reason}");
    let reason = refused("a: |\n  text\n", FileClass::HostVars, &["a"], s("y"));
    assert!(reason.contains("block scalar"), "{reason}");
    // A list that holds a vault value or a block scalar is not replaced.
    let reason = refused(
        "a:\n  - !vault |\n    $ANSIBLE_VAULT;1.1;AES256\n    3132\n",
        FileClass::HostVars,
        &["a"],
        Json::Arr(vec![]),
    );
    assert!(reason.contains("block") || reason.contains("tag") || reason.contains("vault"), "{reason}");
}

#[test]
fn p2_13_the_forms_that_the_table_does_not_name_are_refused() {
    // A scalar does not change to a collection, and a collection does not change to a scalar.
    assert!(refused("a: 1\n", FileClass::HostVars, &["a"], Json::Arr(vec![Json::Int(1)])).contains("list or a map"));
    assert!(refused("a: [1]\n", FileClass::HostVars, &["a"], Json::Int(1)).contains("list or a map"));
    // An index that does not exist, a key step in a list, an index step in a map.
    assert!(refused("a: [1]\n", FileClass::HostVars, &["a", "4"], Json::Int(1)).contains("outside"));
    assert!(refused("a: [1]\n", FileClass::HostVars, &["a", "b"], Json::Int(1)).contains("not a map"));
    assert!(refused("a: {b: 1}\n", FileClass::HostVars, &["a", "0"], Json::Int(1)).contains("not a list"));
    // A key step below a scalar.
    assert!(refused("a: 1\n", FileClass::HostVars, &["a", "b"], Json::Int(1)).contains("not a map"));
    // A new item in a list is not a form of the table.
    assert!(refused("a: [1]\n", FileClass::HostVars, &["b", "0"], Json::Int(1)).contains("index"));
    // An empty path.
    assert!(refused("a: 1\n", FileClass::HostVars, &[], Json::Int(1)).contains("no step"));
}

#[test]
fn p2_13_a_file_that_the_strict_reader_refuses_gives_no_edit() {
    for text in [
        "a: 1\n---\nb: 2\n",
        "a: &x 1\nb: *x\n",
        "a: 1\na: 2\n",
        "%YAML 1.1\n---\na: 1\n",
        "a: !!python/object x\n",
        "? [a]\n: b\n",
        "a: 1",
        "a: \"x\n",
    ] {
        let result = run(Some(text), FileClass::HostVars, &with_etag(text, request(yaml(&["a"]), Json::Int(5))));
        assert!(matches!(result, Err(EditError::Unsupported { .. })), "{text:?}: {result:?}");
    }
    // A text with U+0000, or one that is not UTF-8.
    let result = pupitre_core::edit::edit_value_at(
        &pupitre_core::folder::model::RelPath::parse("file.yml", 16).unwrap(),
        Some(b"a: \xff\n"),
        None,
        FileClass::HostVars,
        &request(yaml(&["a"]), Json::Int(1)),
        &limits(),
    );
    assert!(matches!(result, Err(EditError::Unsupported { .. })), "{result:?}");
}

#[test]
fn p2_13_a_template_marker_in_a_typed_value_is_invalid_file() {
    for text in ["{{ x }}", "a {% if %}", "{# c #}", "pre{{"] {
        let result = run(Some("a: 1\n"), FileClass::HostVars, &request(yaml(&["a"]), s(text)));
        assert!(matches!(result, Err(EditError::Invalid(_))), "{text}: {result:?}");
    }
    // A marker in a key or in a nested value.
    let nested = obj(vec![("k", Json::Arr(vec![s("{{ y }}")]))]);
    assert!(matches!(
        run(Some("a: 1\n"), FileClass::HostVars, &request(yaml(&["a"]), nested)),
        Err(EditError::Invalid(_))
    ));
    let key = obj(vec![("{{k}}", Json::Int(1))]);
    assert!(matches!(
        run(Some("a: 1\n"), FileClass::HostVars, &request(yaml(&["a"]), key)),
        Err(EditError::Invalid(_))
    ));
    // A character that 2.4 refuses.
    for c in ['\u{0}', '\r', '\u{85}', '\u{202E}', '\u{1}'] {
        let result = run(Some("a: 1\n"), FileClass::HostVars, &request(yaml(&["a"]), s(&format!("x{c}y"))));
        assert!(matches!(result, Err(EditError::Invalid(_))), "U+{:04X}: {result:?}", u32::from(c));
    }
    // A value that is deeper than the limit.
    let mut deep = Json::Int(1);
    for _ in 0..70 {
        deep = Json::Arr(vec![deep]);
    }
    assert!(matches!(
        run(Some("a: 1\n"), FileClass::HostVars, &request(yaml(&["a"]), deep)),
        Err(EditError::Invalid(_))
    ));
}

#[test]
fn p2_13_a_file_of_another_class_gives_no_value_edit() {
    for class in [FileClass::Vault, FileClass::Template, FileClass::Other, FileClass::AnsibleCfg] {
        let result = run(Some("a: 1\n"), class, &request(yaml(&["a"]), Json::Int(2)));
        assert!(matches!(result, Err(EditError::Unsupported { .. })), "{class:?}: {result:?}");
    }
    for class in [FileClass::Inventory, FileClass::GroupVars, FileClass::HostVars, FileClass::Playbook, FileClass::Role]
    {
        let result = run(Some("a: 1\n"), class, &with_etag("a: 1\n", request(yaml(&["a"]), Json::Int(2))));
        assert!(matches!(result, Ok(EditOutcome::Written { .. })), "{class:?}: {result:?}");
    }
}

#[test]
fn p2_13_the_same_value_gives_unchanged_and_writes_nothing() {
    let before = "a: 80\nb: [1, two]\nc: {d: x}\n";
    for (steps, new) in [
        (vec!["a"], Json::Int(80)),
        (vec!["b"], Json::Arr(vec![Json::Int(1), s("two")])),
        (vec!["c"], obj(vec![("d", s("x"))])),
        (vec!["c", "d"], s("x")),
    ] {
        let result = run(Some(before), FileClass::HostVars, &request(yaml(&steps), new.clone()));
        assert_eq!(result, Ok(EditOutcome::Unchanged), "{steps:?}");
        let result = run(Some(before), FileClass::HostVars, &with_etag(before, request(yaml(&steps), new)));
        assert_eq!(result, Ok(EditOutcome::Unchanged), "{steps:?} with etag");
    }
    // The type matters: the text "80" is not the integer 80, and `yes` is a boolean.
    assert_eq!(edit("a: 80\n", &["a"], s("80")), "a: \"80\"\n");
    assert_eq!(edit("a: yes\n", &["a"], s("yes")), "a: \"yes\"\n");
    assert_eq!(
        run(Some("a: yes\n"), FileClass::HostVars, &request(yaml(&["a"]), Json::Bool(true))),
        Ok(EditOutcome::Unchanged)
    );
}

#[test]
fn p2_13_a_value_that_another_writer_changed_gives_conflict_with_the_current_value_and_etag() {
    let before = "a: 9090\nb: 1\n";
    let etag = Etag::of(before.as_bytes());
    let mut req = request(yaml(&["a"]), Json::Int(8081));
    req.expected = Some(Json::Int(8080));
    req.etag = Some(Etag::of(b"another file"));
    let result = run(Some(before), FileClass::HostVars, &req);
    assert_eq!(result, Err(EditError::Conflict { current_value: Some(Json::Int(9090)), current_etag: Some(etag) }));
    // No etag: the same compare.
    req.etag = None;
    assert_eq!(
        run(Some(before), FileClass::HostVars, &req),
        Err(EditError::Conflict { current_value: Some(Json::Int(9090)), current_etag: Some(etag) })
    );
    // The expected old value is the current value: the edit works, also when another value of the file changed.
    req.expected = Some(Json::Int(9090));
    assert_eq!(written(run(Some(before), FileClass::HostVars, &req)), "a: 8081\nb: 1\n");
    // An absent `expected` means that the target had no value.
    let mut req = request(yaml(&["c"]), Json::Int(1));
    req.etag = Some(Etag::of(b"old"));
    assert_eq!(written(run(Some(before), FileClass::HostVars, &req)), "a: 9090\nb: 1\nc: 1\n");
    req.expected = Some(Json::Int(7));
    assert_eq!(
        run(Some(before), FileClass::HostVars, &req),
        Err(EditError::Conflict { current_value: None, current_etag: Some(etag) })
    );
    // A value that appeared after the page read the file.
    let mut req = request(yaml(&["b"]), Json::Int(5));
    req.etag = Some(Etag::of(b"old"));
    assert_eq!(
        run(Some(before), FileClass::HostVars, &req),
        Err(EditError::Conflict { current_value: Some(Json::Int(1)), current_etag: Some(etag) })
    );
}

#[test]
fn p2_13_the_etag_of_the_file_skips_the_compare_of_the_expected_value() {
    let before = "a: 1\n";
    let mut req = request(yaml(&["a"]), Json::Int(2));
    req.expected = Some(Json::Int(99));
    req.etag = Some(Etag::of(before.as_bytes()));
    assert_eq!(written(run(Some(before), FileClass::HostVars, &req)), "a: 2\n");
    // An absent file with an expected value is a conflict with no etag.
    let mut req = request(yaml(&["a"]), Json::Int(2));
    req.expected = Some(Json::Int(1));
    assert_eq!(
        run(None, FileClass::HostVars, &req),
        Err(EditError::Conflict { current_value: None, current_etag: None })
    );
}

#[test]
fn p2_13_a_value_that_json_cannot_hold_is_refused() {
    for before in ["a: 1.5\n", "a: 2001-01-01\n", "a: [1.5]\n"] {
        let reason = refused(before, FileClass::HostVars, &["a"], Json::Int(1));
        assert!(reason.contains("type"), "{before}: {reason}");
    }
}

#[test]
fn p2_13_the_edit_gives_the_new_value_as_it_reads_back() {
    let result = run(Some("a: 1\n"), FileClass::HostVars, &with_etag("a: 1\n", request(yaml(&["a"]), s("two"))));
    match result {
        Ok(EditOutcome::Written { bytes, value }) => {
            assert_eq!(bytes, b"a: two\n");
            assert_eq!(value, s("two"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn p2_13_a_file_with_four_space_indent_keeps_its_indent_in_new_nested_lines() {
    let before = "play:\n    hosts: all\n    vars: {}\n";
    assert_eq!(edit(before, &["play", "vars", "x"], Json::Int(1)), "play:\n    hosts: all\n    vars:\n        x: 1\n");
    let before = "play:\n    hosts: all\n";
    assert_eq!(
        edit(before, &["play", "env"], obj(vec![("a", Json::Int(1))])),
        "play:\n    hosts: all\n    env:\n        a: 1\n"
    );
}

#[test]
fn p2_13_a_playbook_variable_on_its_line_keeps_the_rest_of_the_play() {
    let before = "---\n- name: web\n  hosts: all\n  vars:\n    app_port: 8080   # the port\n    app_name: demo\n  tasks:\n    - name: t\n      debug:\n        msg: hi\n";
    let after = written(run(
        Some(before),
        FileClass::Playbook,
        &with_etag(before, request(yaml(&["0", "vars", "app_port"]), Json::Int(9090))),
    ));
    assert_eq!(after, before.replace("8080   # the port", "9090   # the port"));
    let after = written(run(
        Some(before),
        FileClass::Playbook,
        &with_etag(before, request(yaml(&["0", "vars", "app_name"]), s("shop"))),
    ));
    assert_eq!(after, before.replace("app_name: demo", "app_name: shop"));
}

#[test]
fn p2_13_a_text_with_non_ascii_characters_keeps_the_byte_spans_right() {
    assert_eq!(edit("a: \"é日\"\nb: 1\n", &["b"], Json::Int(2)), "a: \"é日\"\nb: 2\n");
    assert_eq!(edit("é: 1\nb: 1\n", &["c"], Json::Int(2)), "é: 1\nb: 1\nc: 2\n");
    assert_eq!(edit("k: 1\n", &["k"], s("é日")), "k: \"é日\"\n");
}

#[test]
fn p2_13_a_scalar_on_more_than_one_line_is_replaced_whole() {
    assert_eq!(edit("a: 'multi\n  line'\nb: 1\n", &["a"], s("one")), "a: 'one'\nb: 1\n");
    assert_eq!(edit("a: plain\n  continued\nb: 1\n", &["a"], s("one")), "a: one\nb: 1\n");
    assert_eq!(edit("a: \"x\n  y\"\nb: 1\n", &["a"], s("one")), "a: \"one\"\nb: 1\n");
}

#[test]
fn p2_13_a_json_file_takes_a_value_edit_in_place() {
    assert_eq!(edit("{\"a\": 1, \"b\": [1, 2]}\n", &["b", "1"], Json::Int(9)), "{\"a\": 1, \"b\": [1, 9]}\n");
    assert_eq!(edit("{\"a\": \"x\", \"b\": 2}\n", &["a"], s("y")), "{\"a\": \"y\", \"b\": 2}\n");
    // A JSON text that has no line end at the end gives no edit: the YAML reader needs one (2.4).
    assert!(refused("{\"a\": 1}", FileClass::HostVars, &["a"], Json::Int(2)).contains("line end"));
    // A key that the JSON text lacks: the top is a flow map.
    assert!(refused("{\"a\": 1}\n", FileClass::HostVars, &["c"], Json::Int(2)).contains("flow"));
}

#[test]
fn p2_13_a_quoted_key_is_found_and_a_tab_after_the_colon_stays() {
    assert_eq!(edit("\"a b\": 1\n'c': 2\n", &["a b"], Json::Int(3)), "\"a b\": 3\n'c': 2\n");
    assert_eq!(edit("\"a b\": 1\n'c': 2\n", &["d"], Json::Int(3)), "\"a b\": 1\n'c': 2\nd: 3\n");
    assert_eq!(edit("a:\t1\nb: 2\n", &["a"], Json::Int(5)), "a:\t5\nb: 2\n");
}

#[test]
fn p2_13_the_list_of_tasks_of_a_play_is_replaced_below_its_key() {
    let before = "- hosts: all\n  tasks:\n    - name: a\n      debug: {msg: x}\n  vars:\n    z: 1\n";
    let new = Json::Arr(vec![obj(vec![("name", s("b"))])]);
    let after =
        written(run(Some(before), FileClass::Playbook, &with_etag(before, request(yaml(&["0", "tasks"]), new))));
    assert_eq!(after, "- hosts: all\n  tasks:\n    - name: b\n  vars:\n    z: 1\n");
    let after = written(run(
        Some(before),
        FileClass::Playbook,
        &with_etag(before, request(yaml(&["0", "tasks"]), Json::Arr(vec![]))),
    ));
    assert_eq!(after, "- hosts: all\n  tasks: []\n  vars:\n    z: 1\n");
}

#[test]
fn p2_13_a_comment_after_a_multi_line_flow_value_stays_after_the_new_value() {
    let before = "a: 1\nb:\n  c: [\n    1,\n    2\n  ] # fold\n";
    assert_eq!(edit(before, &["b", "c"], Json::Arr(vec![Json::Int(3)])), "a: 1\nb:\n  c:\n    - 3 # fold\n");
    assert_eq!(edit(before, &["b", "d"], Json::Int(2)), format!("{before}  d: 2\n"));
}

#[test]
fn p2_13_a_new_key_goes_after_a_block_scalar_and_after_its_blank_lines() {
    assert_eq!(edit("a: >-\n  text\n\n\nb: 1\n", &["c"], Json::Int(2)), "a: >-\n  text\n\n\nb: 1\nc: 2\n");
    assert_eq!(edit("b: 1\na: >-\n  text\n", &["c"], Json::Int(2)), "b: 1\na: >-\n  text\nc: 2\n");
}

#[test]
fn p2_13_the_edit_of_a_target_inside_a_list_item_changes_that_item_only() {
    let before = "- name: one\n  port: 1\n- name: two\n  port: 2\n";
    let after = written(run(
        Some(before),
        FileClass::Playbook,
        &with_etag(before, request(yaml(&["1", "port"]), Json::Int(9))),
    ));
    assert_eq!(after, "- name: one\n  port: 1\n- name: two\n  port: 9\n");
}
