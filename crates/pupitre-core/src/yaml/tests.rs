// SPDX-License-Identifier: MIT OR Apache-2.0
//! The unit tests of the reader (2.5). The test `parity` compares the reader with ansible-core.

use super::*;

/// A YAML text must end with a line end (see `guard_crate_panics`). The helpers add it, so a test
/// reads as the text of the case.
fn with_line_end(text: &str) -> String {
    if text.is_empty() || text.ends_with('\n') { text.to_string() } else { format!("{text}\n") }
}

fn ok(text: &str) -> Node {
    read(&with_line_end(text), DEFAULT_MAX_DEPTH).unwrap_or_else(|e| panic!("{text:?}: {e}"))
}

fn refused(text: &str) -> YamlError {
    match read(&with_line_end(text), DEFAULT_MAX_DEPTH) {
        Ok(node) => panic!("{text:?} gave {node:?}"),
        Err(e) => e,
    }
}

fn reason(text: &str) -> Reason {
    refused(text).reason
}

fn s(text: &str) -> Value {
    Value::Str(text.to_string())
}

#[test]
fn a_mapping_keeps_the_line_and_the_order() {
    let node = ok("a: 1\nb:\n  - x\n  - y: 2\n");
    assert_eq!((node.line, node.column), (1, 1));
    let pairs = node.as_map().unwrap();
    assert_eq!(pairs.len(), 2);
    assert_eq!(pairs[0].0.value, s("a"));
    assert_eq!(pairs[0].1.value, Value::Int(1));
    assert_eq!(pairs[1].1.line, 3);
    let items = pairs[1].1.as_seq().unwrap();
    assert_eq!(items[1].line, 4);
    assert_eq!(items[1].get("y").unwrap().line, 4);
    assert_eq!(items[1].get("y").unwrap().column, 8);
}

#[test]
fn the_types_follow_yaml_1_1_as_ansible_does() {
    let node = ok("mode: 0644\nbecome: yes\nname: no\nlist: [on, off, ~, null, 1.5, 0x10]\nversion: 1.10\nempty:\n");
    assert_eq!(node.get("mode").unwrap().value, Value::Int(0o644));
    assert_eq!(node.get("become").unwrap().value, Value::Bool(true));
    assert_eq!(node.get("name").unwrap().value, Value::Bool(false));
    let items: Vec<Value> = node.get("list").unwrap().as_seq().unwrap().iter().map(|n| n.value.clone()).collect();
    assert_eq!(
        items,
        vec![Value::Bool(true), Value::Bool(false), Value::Null, Value::Null, Value::Float(1.5), Value::Int(16)]
    );
    assert_eq!(node.get("version").unwrap().value, Value::Float(1.1));
    assert_eq!(node.get("empty").unwrap().value, Value::Null);
}

#[test]
fn quoted_and_block_scalars_are_strings() {
    let node = ok("a: \"yes\"\nb: 'no'\nc: |\n  0644\nd: >\n  on\n");
    assert_eq!(node.get("a").unwrap().value, s("yes"));
    assert_eq!(node.get("b").unwrap().value, s("no"));
    assert_eq!(node.get("c").unwrap().value, s("0644\n"));
    assert_eq!(node.get("d").unwrap().value, s("on\n"));
}

#[test]
fn an_empty_text_or_a_text_of_comments_is_null() {
    assert_eq!(ok("").value, Value::Null);
    assert_eq!(ok("# a comment\n").value, Value::Null);
    assert_eq!(ok("---\n").value, Value::Null);
}

#[test]
fn one_document_start_marker_is_valid() {
    let node = ok("---\na: 1\n");
    assert_eq!(node.get("a").unwrap().line, 2);
    assert_eq!(ok("# header\n---\n- a\n").as_seq().unwrap().len(), 1);
}

#[test]
fn the_tag_unsafe_is_valid_on_a_scalar_only() {
    let node = ok("a: !unsafe \"{{ x }}\"\nb: !unsafe plain\nc: !unsafe 5\n");
    let a = node.get("a").unwrap();
    assert!(a.unsafe_tag);
    assert_eq!(a.value, s("{{ x }}"));
    assert!(node.get("b").unwrap().unsafe_tag);
    // A plain scalar under !unsafe is typed as a plain scalar.
    assert_eq!(node.get("c").unwrap().value, Value::Int(5));
    assert_eq!(reason("a: !unsafe [1]\n"), Reason::Tag);
    assert_eq!(reason("a: !unsafe {b: 1}\n"), Reason::Tag);
}

#[test]
fn a_quoted_scalar_under_unsafe_that_ansible_types_is_refused() {
    // For ansible-core, `!unsafe "5"` is the integer 5.
    for text in ["a: !unsafe \"5\"\n", "a: !unsafe 'yes'\n", "a: !unsafe \"null\"\n", "a: !unsafe \"2001-12-14\"\n"] {
        assert_eq!(reason(text), Reason::Tag, "{text}");
    }
    assert_eq!(ok("a: !unsafe \"five\"\n").get("a").unwrap().value, s("five"));
}

#[test]
fn each_refused_tag() {
    for text in [
        "a: !!python/object/apply:os.system [id]\n",
        "a: !!str 5\n",
        "a: !!int \"5\"\n",
        "a: !custom x\n",
        "a: ! x\n",
        "a: !!binary aGk=\n",
        "a: !<tag:yaml.org,2002:str> x\n",
        "!!set {a, b}\n",
        "a: !!seq [1]\n",
        "a: !!map {b: 1}\n",
        "a: !vault-encrypted x\n",
    ] {
        assert_eq!(reason(text), Reason::Tag, "{text}");
    }
}

#[test]
fn p2_5_a_vault_tag_on_a_string_scalar_gives_a_vault_value() {
    let node = ok("a: !vault |\n  $ANSIBLE_VAULT;1.1;AES256\n  3139\nb: !vault \"x\"\nc: !vault y\nd: [!vault z]\n");
    assert_eq!(node.get("a").unwrap().value, Value::Vault("$ANSIBLE_VAULT;1.1;AES256\n3139\n".into()));
    assert_eq!(node.get("a").unwrap().line, 1);
    assert_eq!(node.get("b").unwrap().value, Value::Vault("x".into()));
    assert_eq!(node.get("c").unwrap().value, Value::Vault("y".into()));
    assert_eq!(node.get("d").unwrap().as_seq().unwrap()[0].value, Value::Vault("z".into()));
    assert!(!node.get("a").unwrap().unsafe_tag);
}

#[test]
fn p2_5_a_vault_tag_is_refused_off_a_string_scalar() {
    // ansible-core: "The '!vault' tag requires a string value."
    for text in ["a: !vault 5\n", "a: !vault yes\n", "a: !vault\n", "a: !vault ~\n", "a: !vault 1.5\n"] {
        assert_eq!(reason(text), Reason::Tag, "{text}");
    }
    assert_eq!(reason("a: !vault [x]\n"), Reason::Tag);
    assert_eq!(reason("a: !vault {b: c}\n"), Reason::Tag);
    // A vault value is no key.
    assert_eq!(reason("!vault x: 1\n"), Reason::KeyType);
    // ansible-core types a quoted scalar under `!vault` as a plain scalar: `!vault "5"` is refused too.
    for text in ["a: !vault \"5\"\n", "a: !vault 'yes'\n", "a: !vault |\n  5\n"] {
        assert_eq!(reason(text), Reason::Tag, "{text}");
    }
    assert_eq!(ok("a: !vault \"five\"\n").get("a").unwrap().value, Value::Vault("five".into()));
}

#[test]
fn a_verbatim_unsafe_tag_is_the_same_tag() {
    let node = ok("a: !<!unsafe> x\n");
    assert!(node.get("a").unwrap().unsafe_tag);
}

#[test]
fn anchors_aliases_and_merge_keys() {
    assert_eq!(reason("a: &x 1\n"), Reason::Anchor);
    assert_eq!(reason("a: &x [1]\n"), Reason::Anchor);
    assert_eq!(reason("a: &x {b: 1}\n"), Reason::Anchor);
    assert_eq!(reason("a: &x 1\nb: *x\n"), Reason::Anchor);
    assert_eq!(reason("a: *x\n"), Reason::Alias);
    assert_eq!(reason("base: {a: 1}\nb:\n  <<: {c: 2}\n"), Reason::Merge);
    assert_eq!(reason("a: <<\n"), Reason::Merge);
    assert_eq!(reason("- <<\n"), Reason::Merge);
    // Quotes make a string of it.
    assert_eq!(ok("\"<<\": 1\n").as_map().unwrap()[0].0.value, s("<<"));
    assert_eq!(ok("'<<': 1\n").as_map().unwrap()[0].0.value, s("<<"));
}

#[test]
fn the_value_equals_of_yaml_1_1() {
    assert_eq!(reason("a: =\n"), Reason::Equals);
    assert_eq!(ok("a: \"=\"\n").get("a").unwrap().value, s("="));
    assert_eq!(ok("a: ==\n").get("a").unwrap().value, s("=="));
}

#[test]
fn directives_documents_and_end_markers() {
    assert_eq!(reason("%YAML 1.1\n---\na: 1\n"), Reason::Directive);
    assert_eq!(reason("%TAG !e! tag:example.com,2000:\n---\na: !e!x 1\n"), Reason::Directive);
    assert_eq!(reason("a: 1\n---\nb: 2\n"), Reason::MultipleDocuments);
    assert_eq!(reason("---\na: 1\n---\nb: 2\n"), Reason::MultipleDocuments);
    assert_eq!(reason("a: 1\n...\n"), Reason::DocumentEnd);
    assert_eq!(reason("---\na: 1\n...\n---\nb: 2\n"), Reason::DocumentEnd);
    assert_eq!(reason("a: 1\n...\nb: 2\n"), Reason::DocumentEnd);
    assert_eq!(refused("a: 1\n---\nb: 2\n").line, 2);
}

#[test]
fn complex_keys() {
    assert_eq!(reason("? a\n: b\n"), Reason::ComplexKey);
    assert_eq!(reason("? [a, b]\n: c\n"), Reason::ComplexKey);
    assert_eq!(reason("? {a: 1}\n: c\n"), Reason::ComplexKey);
    assert_eq!(reason("{ ? a : b }\n"), Reason::ComplexKey);
    assert_eq!(reason("[a, b]: c\n"), Reason::ComplexKey);
    assert_eq!(reason("{a: 1}: c\n"), Reason::ComplexKey);
    assert_eq!(reason("a:\n  ?\n    b\n  : c\n"), Reason::ComplexKey);
    // A plain scalar that starts with a question mark is not an indicator.
    assert_eq!(ok("?a: 1\n").as_map().unwrap()[0].0.value, s("?a"));
    assert_eq!(ok("a: ?b\n").get("a").unwrap().value, s("?b"));
    assert_eq!(ok("\"? a\": 1\n").as_map().unwrap()[0].0.value, s("? a"));
    // The mark of a token counts bytes: a non-ASCII text before the key does not shift the check.
    assert_eq!(reason("é: 1\n? a\n: b\n"), Reason::ComplexKey);
    assert_eq!(ok("é: ?x\nü: 2\n").as_map().unwrap().len(), 2);
}

#[test]
fn duplicate_keys_as_python_compares_them() {
    assert_eq!(reason("a: 1\na: 2\n"), Reason::DuplicateKey);
    assert_eq!(reason("{a: 1, a: 2}\n"), Reason::DuplicateKey);
    assert_eq!(reason("x:\n  b: 1\n  b: 2\n"), Reason::DuplicateKey);
    assert_eq!(reason("\"a\": 1\na: 2\n"), Reason::DuplicateKey);
    assert_eq!(reason("1: a\n0x1: b\n"), Reason::DuplicateKey);
    assert_eq!(reason("yes: a\ntrue: b\n"), Reason::DuplicateKey);
    assert_eq!(reason("1: a\ntrue: b\n"), Reason::DuplicateKey);
    assert_eq!(reason("1: a\n1.0: b\n"), Reason::DuplicateKey);
    assert_eq!(reason("0: a\n-0.0: b\n"), Reason::DuplicateKey);
    assert_eq!(reason("~: a\nnull: b\n"), Reason::DuplicateKey);
    assert_eq!(reason(".inf: a\n+.inf: b\n"), Reason::DuplicateKey);
    // Two keys in two mappings are two keys.
    assert_eq!(ok("a: {b: 1}\nc: {b: 2}\n").as_map().unwrap().len(), 2);
    // 1 and "1" are two keys.
    assert_eq!(ok("1: a\n\"1\": b\n").as_map().unwrap().len(), 2);
}

#[test]
fn a_key_that_python_cannot_compare_is_refused() {
    assert_eq!(reason(".nan: a\n"), Reason::KeyType);
    assert_eq!(reason("2001-12-14: a\n"), Reason::KeyType);
    assert_eq!(reason("{2001-12-14 10:00:00: a}\n"), Reason::KeyType);
}

#[test]
fn a_tab_in_the_indentation() {
    assert_eq!(reason("a:\n\tb: 1\n"), Reason::Syntax);
    assert_eq!(reason("a:\n  b: 1\n\tc: 2\n"), Reason::Syntax);
    assert_eq!(reason("- a\n\t- b\n"), Reason::Syntax);
    assert_eq!(reason("a:\n  \tb: 1\n"), Reason::Syntax);
    // A tab after the key is a separator, as in libyaml.
    assert_eq!(ok("a:\t1\n").get("a").unwrap().value, Value::Int(1));
    assert_eq!(ok("a: [1,\t2]\n").get("a").unwrap().as_seq().unwrap().len(), 2);
    // A tab inside a literal block is text.
    assert_eq!(ok("a: |\n  x\ty\n").get("a").unwrap().value, s("x\ty\n"));
}

#[test]
fn the_depth_bound_is_exact_and_the_check_runs_while_the_text_is_read() {
    let seq = |n: usize| format!("{}1{}\n", "[".repeat(n), "]".repeat(n));
    assert!(read(&seq(32), 32).is_ok());
    let e = read(&seq(33), 32).unwrap_err();
    assert_eq!(e.reason, Reason::Depth);
    assert_eq!(e.column, 33);
    let map = |n: usize| {
        let mut t = String::new();
        for i in 0..n {
            t.push_str(&"  ".repeat(i));
            t.push_str("k:\n");
        }
        t
    };
    assert!(read(&map(32), 32).is_ok());
    assert_eq!(read(&map(33), 32).unwrap_err().reason, Reason::Depth);
    // A flow mapping and a block sequence count the same.
    let mixed = "- {a: x}\n".to_string();
    assert!(read(&mixed, 2).is_ok());
    assert_eq!(read(&mixed, 1).unwrap_err().reason, Reason::Depth);
}

#[test]
fn a_very_deep_text_gives_an_error_and_never_a_stack_overflow() {
    for open in ["[", "{a: ", "- ", "a:\n  "] {
        let n = 200_000 / open.len();
        let text = match open {
            "- " => (0..n.min(20_000)).map(|i| format!("{}- \n", " ".repeat(i % 50))).collect::<String>(),
            _ => format!("{}1", open.repeat(n)),
        };
        // The text may be a syntax error or a depth error. Both are errors, and the call returns.
        assert!(read(&text, 32).is_err(), "{open:?}");
    }
    // The same for JSON.
    let json = format!("{}1{}", "[".repeat(100_000), "]".repeat(100_000));
    assert_eq!(read(&json, 32).unwrap_err().reason, Reason::Depth);
    let json_obj = format!("{}1{}", "{\"a\":".repeat(100_000), "}".repeat(100_000));
    assert_eq!(read(&json_obj, 32).unwrap_err().reason, Reason::Depth);
    // A huge limit and a deep text: the call returns, and the tree drops without a deep drop of the
    // limit of 6.14.
    assert!(read(&format!("{}1{}", "[".repeat(5_000), "]".repeat(5_000)), 100).is_err());
}

#[test]
fn each_refused_character_of_9_9_gives_the_reason_text() {
    for c in ['\u{85}', '\u{2028}', '\u{2029}', '\u{80}', '\u{9F}', '\u{200B}', '\u{202E}', '\u{FEFF}', '\r', '\0'] {
        let text = format!("a: x{c}y\n");
        let e = refused(&text);
        assert_eq!((e.reason, e.line), (Reason::Text, 1), "U+{:04X}", u32::from(c));
    }
    // The reader checks the text before it parses: a refused character inside a comment counts too.
    assert_eq!(reason("# note\u{2028}here\na: 1\n"), Reason::Text);
    assert_eq!(refused("a: 1\nb: 2\n# \u{202E}\n").line, 3);
}

#[test]
fn an_escape_cannot_bring_a_refused_character_into_a_value() {
    for text in [
        "a: \"\\N\"\n",
        "a: \"\\L\"\n",
        "a: \"\\P\"\n",
        "a: \"\\u202e\"\n",
        "a: \"\\x00\"\n",
        "a: \"\\r\"\n",
        "a: \"\\u0085\"\n",
        "a: \"\\x1b\"\n",
    ] {
        assert_eq!(reason(text), Reason::Scalar, "{text}");
    }
    assert_eq!(ok("a: \"\\t\\n\\\"\"\n").get("a").unwrap().value, s("\t\n\""));
}

#[test]
fn a_syntax_error_has_a_line() {
    let e = refused("a: [1, 2\nb: 3\n");
    assert_eq!(e.reason, Reason::Syntax);
    assert!(e.line >= 2);
    assert_eq!(reason("a: 'x\n"), Reason::Syntax);
    assert_eq!(reason("- a\nb: 1\n"), Reason::Syntax);
    // The message never holds a value of the file.
    let e = refused("password: hunter2: 3\n");
    assert!(!e.message.contains("hunter2"), "{}", e.message);
}

#[test]
fn a_scalar_that_python_cannot_build_is_refused() {
    assert_eq!(reason("a: 0b_\n"), Reason::Scalar);
    assert_eq!(reason("a: 0x_\n"), Reason::Scalar);
    assert_eq!(reason("a: 2001-02-30\n"), Reason::Scalar);
    assert_eq!(reason("a: 340282366920938463463374607431768211456\n"), Reason::Scalar);
}

mod json_first {
    use super::*;

    #[test]
    fn a_text_that_is_valid_json_has_the_tree_of_json() {
        // YAML 1.1 reads 1e3 as a string. Python reads the text as JSON first: a float.
        assert_eq!(ok("1e3").value, Value::Float(1000.0));
        assert_eq!(ok("[1.0e3, 2E+2]").as_seq().unwrap()[0].value, Value::Float(1000.0));
        assert_eq!(ok("{\"a\": 1e3}").get("a").unwrap().value, Value::Float(1000.0));
        // The same text in a form that is not JSON is YAML.
        assert_eq!(ok("a: 1e3\n").get("a").unwrap().value, s("1e3"));
        assert_eq!(ok("[1.0e3,]").as_seq().unwrap()[0].value, s("1.0e3"));
    }

    #[test]
    fn json_types_and_lines() {
        let node = ok("{\n  \"a\": [1, -2, 3.5, true, false, null, \"x\\u00e9\\n\"],\n  \"b\": {}\n}\n");
        let a = node.get("a").unwrap().as_seq().unwrap();
        let values: Vec<Value> = a.iter().map(|n| n.value.clone()).collect();
        assert_eq!(
            values,
            vec![
                Value::Int(1),
                Value::Int(-2),
                Value::Float(3.5),
                Value::Bool(true),
                Value::Bool(false),
                Value::Null,
                s("xé\n")
            ]
        );
        assert_eq!(node.get("a").unwrap().line, 2);
        assert_eq!(node.get("b").unwrap().line, 3);
        assert_eq!(a[6].column, 40);
        assert_eq!(ok("\"yes\"").value, s("yes"));
        assert_eq!(ok("true").value, Value::Bool(true));
        assert_eq!(ok(" 5 \n").value, Value::Int(5));
        assert_eq!(ok("[]").value, Value::Seq(vec![]));
        assert_eq!(ok("{}").value, Value::Map(vec![]));
    }

    #[test]
    fn a_text_that_python_cannot_read_as_json_is_yaml() {
        // Each of these is invalid JSON, so the YAML reader gives the tree.
        assert_eq!(ok("0123").value, Value::Int(0o123));
        assert_eq!(ok("yes").value, Value::Bool(true));
        assert_eq!(ok("[1, 2,]").as_seq().unwrap().len(), 2);
        assert_eq!(ok("{'a': 1}").get("a").unwrap().value, Value::Int(1));
        assert_eq!(ok("{a: 1}").get("a").unwrap().value, Value::Int(1));
        assert_eq!(ok("-").as_seq().unwrap().len(), 1);
        assert_eq!(ok("1.").value, Value::Float(1.0));
        assert_eq!(ok("1 2").value, s("1 2"));
        assert_eq!(ok("nullx").value, s("nullx"));
        assert_eq!(reason("[1] x\n"), Reason::Syntax);
    }

    #[test]
    fn a_json_text_that_the_reader_cannot_hold_is_refused() {
        assert_eq!(reason("{\"a\": 1, \"a\": 2}"), Reason::DuplicateKey);
        assert_eq!(reason("NaN"), Reason::Json);
        assert_eq!(reason("[Infinity]"), Reason::Json);
        assert_eq!(reason("[-Infinity]"), Reason::Json);
        assert_eq!(reason("{\"__ansible_unsafe\": \"{{ x }}\"}"), Reason::Json);
        assert_eq!(reason("{\"a\": {\"__ansible_vault\": \"x\"}}"), Reason::Json);
        assert_eq!(reason("{\"__ansible_type\": \"x\"}"), Reason::Json);
        assert_eq!(reason("\"\\ud800\""), Reason::Scalar);
        assert_eq!(reason("\"\\u0000\""), Reason::Scalar);
        assert_eq!(reason("\"\\u202e\""), Reason::Scalar);
        assert_eq!(reason("99999999999999999999999999999999999999999"), Reason::Scalar);
        // A name that only starts like the special names is a name.
        assert!(read("{\"ansible_x\": 1, \"__ansible\": 2}", 32).is_ok());
        // The refusal counts only for a text that is JSON: this is YAML with a repeated key.
        assert_eq!(reason("{\"a\": 1, \"a\": 2,}"), Reason::DuplicateKey);
    }

    #[test]
    fn a_surrogate_pair_is_one_character() {
        assert_eq!(ok("\"\\ud83d\\ude00\"").value, s("\u{1F600}"));
    }

    #[test]
    fn json_strict_strings() {
        // A raw tab or line end in a JSON string is not JSON. YAML reads the quoted text.
        assert_eq!(ok("\"a\tb\"").value, s("a\tb"));
        assert_eq!(ok("\"a\\/b\"").value, s("a/b"));
        // An unknown escape is not JSON, and not YAML: a syntax error.
        assert_eq!(reason("\"a\\qb\""), Reason::Syntax);
    }
}

#[test]
fn a_tag_that_a_comma_follows_never_reaches_the_crate() {
    // The crate libyaml-safer panics on these texts. The reader refuses them.
    for text in
        ["[!a, b]\n", "{!a, b}\n", "[!<x>, b]\n", "a: [1, !t, 2]\n", "- [! , a]\n", "[]!, {x}\n", "[\"x\"!a, b]\n"]
    {
        let e = read(text, 32);
        assert!(e.is_err(), "{text:?}");
    }
    assert_eq!(ok("a: [!unsafe x]\n").get("a").unwrap().as_seq().unwrap().len(), 1);
}

#[test]
fn a_yaml_text_must_end_with_a_line_end() {
    // The crate panics at the end of such texts (see `guard_crate_panics`).
    for text in ["a: |\n  y", "a: !x |\n  y", "a: \"\\", "a: 1", "# note", "- a"] {
        let e = read(text, 32).unwrap_err();
        assert_eq!(e.reason, Reason::Syntax, "{text:?}");
        assert!(e.message.contains("end with a line end"), "{text:?}: {}", e.message);
    }
    assert_eq!(read("", 32).unwrap().value, Value::Null);
    assert_eq!(read("a: 1\n", 32).unwrap().get("a").unwrap().value, Value::Int(1));
    // A JSON text needs no line end: the crate does not read it.
    assert_eq!(read("{\"a\": 1}", 32).unwrap().get("a").unwrap().value, Value::Int(1));
}

/// A deterministic fuzz run: random changes of the fixtures never panic (the release build aborts
/// on a panic). The test catches each panic and names it.
#[test]
fn mutated_texts_never_panic() {
    const FUZZ_RUNS: u32 = 30_000;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/ci/yaml-parity/fixtures");
    let mut corpus: Vec<String> = Vec::new();
    let mut stack = vec![dir];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(t) = std::fs::read_to_string(&p)
                && t.len() < 3000
            {
                corpus.push(t);
            }
        }
    }
    corpus.sort();
    assert!(corpus.len() > 50, "the fixtures are missing");
    let alphabet: Vec<&str> = vec![
        ":",
        "-",
        "?",
        "[",
        "]",
        "{",
        "}",
        ",",
        "#",
        "&",
        "*",
        "!",
        "|",
        ">",
        "'",
        "\"",
        "%",
        "@",
        "`",
        "\t",
        " ",
        "\n",
        "...",
        "---",
        "<<",
        "=",
        "~",
        "!unsafe ",
        "!!str ",
        "&a ",
        "*a",
        "? ",
        ": ",
        "- ",
        "!<",
        "!a!b",
        "\\",
        "\\x",
        "\\u12",
        "|-",
        ">+",
        "|2",
        "%YAML 1.1\n",
        "%TAG ! x\n",
        "\u{e9}",
        "\u{1F600}",
    ];
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut panics: Vec<(String, String)> = Vec::new();
    for _ in 0..FUZZ_RUNS {
        let base = &corpus[(next() % corpus.len() as u64) as usize];
        let mut chars: Vec<char> = base.chars().collect();
        for _ in 0..(1 + next() % 4) {
            let at = (next() % (chars.len() as u64 + 1)) as usize;
            let piece: Vec<char> = alphabet[(next() % alphabet.len() as u64) as usize].chars().collect();
            match next() % 3 {
                0 => {
                    chars.splice(at..at, piece);
                }
                1 if at < chars.len() => {
                    chars.remove(at);
                }
                _ if at < chars.len() => {
                    chars.splice(at..=at, piece);
                }
                _ => {}
            }
        }
        let text: String = chars.into_iter().collect();
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let result = catch_unwind(AssertUnwindSafe(|| read(&text, 32)));
        std::panic::set_hook(previous);
        if let Err(payload) = result {
            let message = payload
                .downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_default();
            panics.push((message, text));
        }
    }
    let mut kinds: Vec<(String, String)> = Vec::new();
    for (m, t) in &panics {
        if !kinds.iter().any(|(k, _)| k == m) {
            kinds.push((m.clone(), t.clone()));
        }
    }
    assert!(panics.is_empty(), "{} panic(s), {} kind(s): {:?}", panics.len(), kinds.len(), kinds);
}
