// SPDX-License-Identifier: MIT OR Apache-2.0
//! The parity test of 2.5 and 8.9: the reader and the parser of ansible-core read the same tree.
//!
//! The script `tests/ci/yaml-parity.sh` runs ansible-core in Docker. It writes the tree of each
//! fixture and of each mutated text in the parity form (see `tests/ci/yaml-parity/ansible_tree.py`).
//! The test below writes the same form for the tree of this reader, and compares the lines. The test
//! is `ignore`d: it needs the output of the script, so `cargo test` alone does not run it.
//!
//! | Folder | What the test asserts |
//! | --- | --- |
//! | `same` | The reader accepts the text. The two trees are equal. |
//! | `refused` | The reader refuses the text, with the reason that the name of the file gives. |
//! | `line-ends` | The reader refuses the text. Ansible accepts it, and it reads U+0085, U+2028 and U+2029 as line ends (the premise of 2.4). A name that starts with `struct-` also has the tree of the text with U+000A. |
//! | `mut` | A text with random changes. When the reader accepts it, Ansible accepts it with the same tree. |

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use super::{DEFAULT_MAX_DEPTH, Node, Value, read};

fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        let code = u32::from(c);
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ if (0x20..0x7F).contains(&code) => out.push(c),
            _ => {
                let _ = write!(out, "\\u{{{code:x}}}");
            }
        }
    }
    out.push('"');
    out
}

/// The parity form of a tree. The Python script writes the same form.
pub(super) fn form(node: &Node) -> String {
    match &node.value {
        Value::Null => "N".into(),
        Value::Bool(true) => "T".into(),
        Value::Bool(false) => "F".into(),
        Value::Int(i) => format!("I{i}"),
        Value::Float(f) if f.is_nan() => "Dnan".into(),
        Value::Float(f) => format!("D{:016x}", f.to_bits()),
        Value::Str(s) => format!("{}{}", if node.unsafe_tag { 'U' } else { 'S' }, quote(s)),
        Value::Vault(s) => format!("V{}", quote(s)),
        Value::Timestamp(t) if t.is_empty() => "Zt".into(),
        Value::Timestamp(t) => format!("Z{t}"),
        Value::Seq(items) => format!("[{}]", items.iter().map(form).collect::<Vec<_>>().join(",")),
        Value::Map(pairs) => {
            format!(
                "{{{}}}",
                pairs.iter().map(|(k, v)| format!("{}:{}", form(k), form(v))).collect::<Vec<_>>().join(",")
            )
        }
    }
}

#[test]
fn the_form_of_a_tree() {
    let node = read("a: [yes, 1.5, ~, x]\n\"b\": !unsafe '{{ y }}'\nc: 2001-12-14\n", DEFAULT_MAX_DEPTH).unwrap();
    assert_eq!(form(&node), "{S\"a\":[T,D3ff8000000000000,N,S\"x\"],S\"b\":U\"{{ y }}\",S\"c\":Z2001-12-14}");
    assert_eq!(form(&read("1e3", 32).unwrap()), "D408f400000000000");
    assert_eq!(form(&read("a: \u{e9}\u{1F600}\n", 32).unwrap()), "{S\"a\":S\"\\u{e9}\\u{1f600}\"}");
}

/// What the script wrote for one text.
struct Ansible {
    accepted: bool,
    detail: String,
}

fn ansible_result(path: &Path) -> Option<Ansible> {
    let text = fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    let accepted = match lines.next()? {
        "OK" => true,
        "ERR" => false,
        other => panic!("{}: unknown first line {other}", path.display()),
    };
    Some(Ansible { accepted, detail: lines.next().unwrap_or_default().to_string() })
}

fn files_below(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else { return out };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            out.extend(files_below(&path));
        } else {
            out.push(path);
        }
    }
    out
}

#[derive(Default)]
struct Counts {
    same: usize,
    refused: usize,
    line_ends: usize,
    mutated_equal: usize,
    mutated_refused_by_both: usize,
    mutated_refused_by_us_only: usize,
}

#[test]
#[ignore = "needs the output of tests/ci/yaml-parity.sh"]
fn parity_with_ansible_core() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/ci/yaml-parity");
    let out = base.join("out");
    let mut versions: Vec<PathBuf> = fs::read_dir(&out)
        .unwrap_or_else(|_| panic!("run tests/ci/yaml-parity.sh: no folder {}", out.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n != "mut"))
        .collect();
    versions.sort();
    assert!(!versions.is_empty(), "no result of ansible-core in {}", out.display());
    let mut failures: Vec<String> = Vec::new();
    for version in &versions {
        let name = version.file_name().unwrap().to_string_lossy().into_owned();
        let mut counts = Counts::default();
        for result_path in files_below(version) {
            let rel = result_path.strip_prefix(version).unwrap().to_string_lossy().into_owned();
            let Some(stem) = rel.strip_suffix(".txt") else { continue };
            if stem.ends_with(".nl") {
                continue;
            }
            let (source, group) = if let Some(r) = stem.strip_prefix("fixtures/") {
                (base.join("fixtures").join(r), r.split('/').next().unwrap_or("").to_string())
            } else if let Some(r) = stem.strip_prefix("mut/") {
                (out.join("mut").join(r), "mut".to_string())
            } else {
                continue;
            };
            let Ok(text) = fs::read_to_string(&source) else { continue };
            let theirs = ansible_result(&result_path).unwrap();
            let ours = read(&text, DEFAULT_MAX_DEPTH);
            let label = format!("{name}/{stem}");
            match group.as_str() {
                "same" => match (&ours, theirs.accepted) {
                    (Ok(node), true) => {
                        let expected = fs::read_to_string(&result_path).unwrap();
                        let expected = expected.lines().nth(1).unwrap_or_default();
                        if form(node) == expected {
                            counts.same += 1;
                        } else {
                            failures.push(format!(
                                "{label}: trees differ\n  ours:    {}\n  ansible: {expected}",
                                form(node)
                            ));
                        }
                    }
                    (Err(e), _) => failures.push(format!("{label}: the reader refuses a text of `same`: {e}")),
                    (Ok(_), false) => {
                        failures.push(format!("{label}: ansible refuses a text of `same`: {}", theirs.detail))
                    }
                },
                "refused" => {
                    let file = source.file_name().unwrap().to_string_lossy().into_owned();
                    let code = file.split('-').next().unwrap_or_default();
                    match ours {
                        Ok(node) => failures.push(format!("{label}: the reader accepts it: {}", form(&node))),
                        Err(e) if e.reason.code() == code => counts.refused += 1,
                        Err(e) => failures.push(format!("{label}: reason {} instead of {code}: {e}", e.reason.code())),
                    }
                }
                "line-ends" => {
                    match &ours {
                        Err(e) if e.reason == super::Reason::Text => {}
                        other => failures.push(format!("{label}: expected the reason text, found {other:?}")),
                    }
                    if !theirs.accepted {
                        failures.push(format!(
                            "{label}: ansible refuses it, so the premise of 2.4 has no proof: {}",
                            theirs.detail
                        ));
                    }
                    let file = source.file_name().unwrap().to_string_lossy().into_owned();
                    if file.starts_with("struct-") {
                        let nl = ansible_result(&version.join(format!("{stem}.nl.txt"))).unwrap();
                        let a = fs::read_to_string(&result_path).unwrap();
                        let b = fs::read_to_string(version.join(format!("{stem}.nl.txt"))).unwrap();
                        if !(nl.accepted && a == b) {
                            failures.push(format!(
                                "{label}: ansible does not read the YAML 1.1 line end as U+000A\n  {a}  {b}"
                            ));
                        }
                    }
                    counts.line_ends += 1;
                }
                "mut" => match (&ours, theirs.accepted) {
                    (Ok(node), true) => {
                        let expected = fs::read_to_string(&result_path).unwrap();
                        let expected = expected.lines().nth(1).unwrap_or_default();
                        if form(node) == expected {
                            counts.mutated_equal += 1;
                        } else {
                            failures.push(format!(
                                "{label}: trees differ for {text:?}\n  ours:    {}\n  ansible: {expected}",
                                form(node)
                            ));
                        }
                    }
                    (Ok(node), false) => failures.push(format!(
                        "{label}: the reader accepts {text:?} ({}), ansible refuses it: {}",
                        form(node),
                        theirs.detail
                    )),
                    (Err(_), true) => counts.mutated_refused_by_us_only += 1,
                    (Err(_), false) => counts.mutated_refused_by_both += 1,
                },
                other => failures.push(format!("{label}: unknown folder {other}")),
            }
        }
        println!(
            "{name}: same {}, refused {}, line ends {}, mutated: equal {}, refused by both {}, refused by us only {}",
            counts.same,
            counts.refused,
            counts.line_ends,
            counts.mutated_equal,
            counts.mutated_refused_by_both,
            counts.mutated_refused_by_us_only
        );
        assert!(counts.same > 0, "no result for the folder `same` in {name}");
    }
    assert!(failures.is_empty(), "{} difference(s):\n{}", failures.len(), failures.join("\n"));
}
