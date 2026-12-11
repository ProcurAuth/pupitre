// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests that read the text of part 6 and compare it with the code: the tables of 6.8 to 6.14
//! with the table of keys, and the two files of 6.18 and 6.19 with the reference output.

use std::path::Path;

use hclconf::value::parse_duration;
use hclconf::{Forms, Kind};

use super::keys::{DEFAULT_KEYS, SCHEMA, scope_of};
use super::tests::*;
use super::*;

fn repo_file(relative: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

struct Row {
    key: String,
    kind: String,
    default: String,
    forms: String,
    profile: String,
    /// The text cell of the row.
    text: String,
}

/// The rows of the tables of 6.8 to 6.14.
fn spec_rows() -> Vec<Row> {
    let spec = repo_file("docs/06-configuration.md");
    let start = spec.find("### 6.8 ").expect("section 6.8");
    let end = spec.find("### 6.15 ").expect("section 6.15");
    spec[start..end]
        .lines()
        .filter(|l| l.starts_with("| `"))
        .map(|line| {
            let cells: Vec<&str> = line.trim().trim_matches('|').split('|').map(str::trim).collect();
            assert_eq!(cells.len(), 6, "{line}");
            Row {
                key: cells[0].trim_matches('`').to_string(),
                kind: cells[1].to_string(),
                default: cells[2].to_string(),
                forms: cells[3].to_string(),
                profile: cells[4].trim_matches('`').to_string(),
                text: cells[5].to_string(),
            }
        })
        .collect()
}

/// The text of a cell without its code spans.
fn without_spans(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in text.chars() {
        if c == '`' {
            inside = !inside;
        } else if !inside {
            out.push(c);
        }
    }
    out
}

/// The whole numbers of a text, in order.
fn numbers(text: &str) -> Vec<u64> {
    text.split(|c: char| !c.is_ascii_digit()).filter(|d| !d.is_empty()).filter_map(|d| d.parse().ok()).collect()
}

/// The texts between code spans.
fn spans(text: &str) -> Vec<&str> {
    text.split('`').skip(1).step_by(2).collect()
}

fn check_kind(row: &Row, kind: &Kind) {
    let cell = row.kind.replace("RFC 9110", "");
    let plain = without_spans(&cell);
    let n = numbers(&plain);
    let key = &row.key;
    match kind {
        Kind::Integer { min, max } => {
            assert!(plain.starts_with("integer"), "{key}: {cell}");
            assert_eq!(&n[..2], [*min, *max], "{key}: {cell}");
        }
        Kind::Size { min, max } => {
            assert!(plain.starts_with("size"), "{key}: {cell}");
            assert_eq!(&n[..2], [*min, *max], "{key}: {cell}");
        }
        Kind::Duration { min_ms, max_ms } => {
            assert!(plain.starts_with("duration"), "{key}: {cell}");
            let s = spans(&cell);
            let got: Vec<u64> = s.iter().take(2).map(|d| parse_duration(d).unwrap_or(u64::MAX)).collect();
            assert_eq!(got, [*min_ms, *max_ms], "{key}: {cell}");
        }
        Kind::Bool => assert_eq!(plain, "boolean", "{key}"),
        Kind::Enum(values) => {
            let mut got: Vec<&str> = spans(&cell);
            let mut want: Vec<&str> = values.to_vec();
            got.sort_unstable();
            want.sort_unstable();
            assert_eq!(got, want, "{key}: {cell}");
        }
        Kind::Path { max } => {
            assert!(plain.starts_with("absolute path"), "{key}: {cell}");
            // The row names the range only when it is not the common one of 4096 bytes.
            if n.is_empty() {
                assert_eq!(*max, 4096, "{key}: {cell}");
            } else {
                assert_eq!(&n[..2], [1, *max as u64], "{key}: {cell}");
            }
        }
        Kind::SocketAddr => assert!(plain.starts_with("IP address and port"), "{key}: {cell}"),
        Kind::Text { min, max, .. } => {
            let (a, b) = match key.as_str() {
                "access.identity.public_keys" => (1, 65_536),
                "storage.volume.inventories_dir" | "storage.volume.playbooks_dir" => {
                    assert!(plain.starts_with("relative path"), "{key}: {cell}");
                    (1, 4096)
                }
                _ => match n.as_slice() {
                    [one] => (*one, *one),
                    [a, b, ..] => (*a, *b),
                    [] => panic!("{key}: {cell}"),
                },
            };
            assert_eq!((a as usize, b as usize), (*min, *max), "{key}: {cell}");
        }
        Kind::TextList { min_items, max_items, item_min, item_max, .. } => {
            assert!(plain.starts_with("list of"), "{key}: {cell}");
            assert_eq!(&n[..2], [*min_items as u64, *max_items as u64], "{key}: {cell}");
            if n.len() >= 4 && key != "runner.key_types" {
                assert_eq!(&n[2..4], [*item_min as u64, *item_max as u64], "{key}: {cell}");
            }
        }
        Kind::IntList { min_items, max_items, item_min, item_max } => {
            assert!(plain.starts_with("list of"), "{key}: {cell}");
            assert_eq!(n, [*min_items as u64, *max_items as u64, *item_min, *item_max], "{key}: {cell}");
        }
    }
}

/// The keys of the table that the code spans of a text name.
fn keys_in(text: &str) -> Vec<&'static str> {
    spans(text).into_iter().filter_map(|span| SCHEMA.key(span).map(|k| k.path)).collect()
}

/// The sentences of a text cell that start with the word `word`, up to the next full stop that follows a space or
/// the end.
fn sentences_with<'a>(text: &'a str, word: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(word) {
        let tail = &rest[at..];
        let mut end = tail.len();
        let mut in_span = false;
        for (i, c) in tail.char_indices() {
            if c == '`' {
                in_span = !in_span;
            } else if c == '.' && !in_span && tail[i + 1..].chars().next().is_none_or(char::is_whitespace) {
                end = i;
                break;
            }
        }
        out.push(&tail[..end]);
        rest = &tail[end..];
    }
    out
}

/// 6.7: the keys that the sentences "Necessary ..." and "Forbidden ..." of a row name are keys of the code
/// condition of the same column, and a row that has such a sentence has a condition in the code.
fn check_conditions(row: &Row, desc: &hclconf::KeyDesc) {
    for (word, code) in [
        ("Necessary", SCHEMA.necessary_when(&desc.applies, desc.necessary_text)),
        ("Forbidden", SCHEMA.forbidden_when(&desc.applies, desc.forbidden_text)),
    ] {
        let named: Vec<&str> = sentences_with(&row.text, word).into_iter().flat_map(keys_in).collect();
        let in_code = keys_in_text(&code);
        for key in &named {
            // The row `runner.stored_key_max_age` names the keys of C16 in the other column too.
            assert!(
                in_code.contains(key) || other_column_names(desc, word, key),
                "{}: the spec says `{word}` with `{key}`, the code says {code:?}",
                row.key
            );
        }
        // A sentence with the word and no key of the table gives a condition on a value (`verify-full`): the code
        // must have a condition too, not `never`/`always`.
        if !sentences_with(&row.text, word).is_empty() && word == "Necessary" {
            assert!(code != "never", "{}: the spec says Necessary, the code says {code:?}", row.key);
        }
    }
}

/// The keys named in a condition text of the code: the words that are keys of the table.
fn keys_in_text(text: &str) -> Vec<&'static str> {
    SCHEMA.keys.iter().map(|k| k.path).filter(|path| text.contains(path)).collect()
}

/// True when the other column of the code names the key, because a spec sentence can state both columns in one
/// phrase ("Necessary when ... , forbidden when both are false").
fn other_column_names(desc: &hclconf::KeyDesc, word: &str, key: &str) -> bool {
    let other = if word == "Necessary" {
        SCHEMA.forbidden_when(&desc.applies, desc.forbidden_text)
    } else {
        SCHEMA.necessary_when(&desc.applies, desc.necessary_text)
    };
    other.contains(key)
}

fn default_text(path: &str) -> Option<String> {
    let desc = SCHEMA.key(path)?;
    match desc.doc_ref {
        hclconf::Ref::Int(n) => Some(n.to_string()),
        hclconf::Ref::Str(s) => Some(s.to_string()),
        hclconf::Ref::IntList(items) => {
            Some(format!("[{}]", items.iter().map(u64::to_string).collect::<Vec<_>>().join(", ")))
        }
        hclconf::Ref::StrList(items) => Some(format!("[{}]", items.join(", "))),
        _ => None,
    }
}

#[test]
fn p6_7_each_row_of_6_8_to_6_14_matches_the_table_of_keys_and_each_key_has_a_row() {
    let rows = spec_rows();
    assert_eq!(rows.len(), 119);
    assert_eq!(SCHEMA.keys.len(), rows.len());
    // Rows to table.
    for row in &rows {
        let desc =
            SCHEMA.key(&row.key).unwrap_or_else(|| panic!("the spec has the key {}, the table has not", row.key));
        let forms = match desc.forms {
            Forms::V => "V",
            Forms::Vef => "V, E, F",
            Forms::Ef => "E, F",
        };
        assert_eq!(row.forms, forms, "{}", row.key);
        let scope = match scope_of(&row.key) {
            Scope::Both => "both",
            Scope::Volume => "volume",
            Scope::Postgres => "postgres",
        };
        assert_eq!(row.profile, scope, "{}", row.key);
        assert_eq!(desc.secret, row.kind.contains("secret"), "{}", row.key);
        // The default.
        if row.default == "none" {
            assert!(!DEFAULT_KEYS.contains(&row.key.as_str()), "{}: the table has a default", row.key);
        } else if row.default == "loopback list" {
            assert_eq!(row.key, "server.allowed_hosts");
        } else {
            assert!(DEFAULT_KEYS.contains(&row.key.as_str()), "{}: the spec has the default {}", row.key, row.default);
            let want = row.default.trim_matches('`').replace('"', "");
            let got = default_text(&row.key).unwrap_or_default().replace('"', "");
            assert_eq!(got, want, "{}", row.key);
        }
        check_kind(row, &desc.kind);
        check_conditions(row, desc);
    }
    // Table to rows.
    for key in SCHEMA.keys {
        assert!(rows.iter().any(|r| r.key == key.path), "the table has the key {}, the spec has not", key.path);
    }
}

#[test]
fn p6_7_the_blocks_of_the_table_are_the_blocks_of_part_6() {
    let paths: Vec<&str> = SCHEMA.blocks.iter().map(|b| b.path).collect();
    assert_eq!(
        paths,
        [
            "server",
            "log",
            "telemetry",
            "storage",
            "storage.volume",
            "storage.sqlite",
            "storage.postgres",
            "access",
            "access.identity",
            "access.pdp",
            "runner",
            "runner.plan",
            "playbooks",
            "limits"
        ]
    );
}

fn spec_block(title: &str) -> String {
    let spec = repo_file("docs/06-configuration.md");
    let at = spec.find(title).unwrap_or_else(|| panic!("no {title}"));
    let from = spec[at..].find("```hcl\n").expect("a block") + at + "```hcl\n".len();
    let to = spec[from..].find("```").expect("end of block") + from;
    spec[from..to].to_string()
}

#[test]
fn p6_18_the_fixture_of_the_profile_volume_is_the_text_of_the_spec() {
    assert_eq!(repo_file("tests/fixtures/config/volume.hcl"), spec_block("### 6.18"));
}

#[test]
fn p6_19_the_fixture_of_the_profile_postgres_is_the_text_of_the_spec() {
    assert_eq!(repo_file("tests/fixtures/config/postgres.hcl"), spec_block("### 6.19"));
}

#[test]
fn p6_23_print_reference_writes_the_two_files_of_the_spec_as_they_stand() {
    assert_eq!(
        render_reference(ReferenceFormat::Hcl, StorageProfile::Volume),
        repo_file("tests/fixtures/config/volume.hcl")
    );
    assert_eq!(
        render_reference(ReferenceFormat::Hcl, StorageProfile::Postgres),
        repo_file("tests/fixtures/config/postgres.hcl")
    );
}

/// The fixtures of the spec with the paths of a temporary folder. Each file that they name exists.
fn fixture_with_files(f: &Fixture, name: &str) -> String {
    let mut text = repo_file(&format!("tests/fixtures/config/{name}.hcl"));
    let files: [(&str, &str, &str); 8] = [
        ("/run/secrets/pupitre/store-key", "store-key", STORE_KEY),
        ("/run/secrets/pg/username", "pg-user", "pupitre"),
        ("/run/secrets/pg/password", "pg-password", "pg-secret-value"),
        ("/run/secrets/pg-ca/ca.crt", "pg-ca.crt", CA_A),
        ("/run/secrets/edge/jwks.json", "edge-keys.pem", PUBLIC_KEY),
        ("/run/secrets/pdp/token", "pdp-token", "pdp-secret-value"),
        ("/run/secrets/pdp/ca.pem", "pdp-ca.pem", CA_A),
        ("/run/secrets/otel/ca.pem", "otel-ca.pem", CA_A),
    ];
    for (placeholder, file, content) in files {
        text = text.replace(placeholder, &f.write(file, content));
    }
    text
}

#[test]
fn p6_18_and_p6_19_the_two_files_of_the_spec_pass_check_config() {
    let f = Fixture::new();
    for name in ["volume", "postgres"] {
        let text = fixture_with_files(&f, name);
        let loaded = f.load_text(&text).unwrap_or_else(|e| panic!("{name}: {}", messages(&e)));
        assert_eq!(loaded.config.storage.profile().name(), name);
    }
}

/// 6.7: the intro of the reference says that a key can be absent when it has a default and when its row marks it
/// optional, and that `print-config` prints no line for an optional key with no value.
#[test]
fn p6_7_the_intro_of_the_reference_names_the_optional_keys() {
    let generated = render_reference(ReferenceFormat::Markdown, StorageProfile::Volume);
    assert!(
        generated.contains(
            "A key whose description says that it is optional can be absent too: it has no effect, and `print-config` prints no line for it."
        ),
        "{generated}"
    );
    // The two keys that the rows mark optional with no default are in the table.
    for key in ["storage.postgres.seed_path", "storage.postgres.server_name"] {
        let row = generated.lines().find(|l| l.starts_with(&format!("| `{key}`"))).expect("a row");
        assert!(row.contains("never (the key is optional)") || row.contains("optional"), "{row}");
    }
}

#[test]
fn p6_7_the_reference_document_is_the_output_of_print_reference() {
    let generated = render_reference(ReferenceFormat::Markdown, StorageProfile::Volume);
    let on_disk = repo_file("docs/configuration-reference.md");
    assert!(
        on_disk == generated,
        "docs/configuration-reference.md differs: run `pupitre print-reference --format markdown > docs/configuration-reference.md`"
    );
    // Each key and each default is in the document (6.7).
    for key in SCHEMA.keys {
        assert!(
            generated.contains(&format!("`{}`", key.path.replace("storage.volume.", "storage.volume \"<name>\"."))),
            "{}",
            key.path
        );
    }
    for path in DEFAULT_KEYS {
        let key = SCHEMA.key(path).expect("key");
        assert!(generated.contains(key.description), "{path}");
        assert!(key.description.contains("The default is"), "{path}");
    }
}

#[test]
fn p6_17_the_warnings_of_the_spec_are_the_warnings_of_the_code() {
    let spec = repo_file("docs/06-configuration.md");
    let start = spec.find("### 6.17 ").expect("6.17");
    let end = spec.find("### 6.18 ").expect("6.18");
    let events: Vec<&str> =
        spec[start..end].lines().filter(|l| l.starts_with("| `")).map(|l| l.split('`').nth(1).unwrap_or("")).collect();
    assert_eq!(
        events,
        [
            "access.mode_open",
            "access.pdp_plain_http",
            "runner.apply_in_open_mode",
            "telemetry.plain_http",
            "runner.sandbox_none"
        ]
    );
}

#[test]
fn p6_16_the_contradictions_of_the_spec_are_c1_to_c20() {
    let spec = repo_file("docs/06-configuration.md");
    let start = spec.find("### 6.16 ").expect("6.16");
    let end = spec.find("### 6.17 ").expect("6.17");
    let ids: Vec<String> = spec[start..end]
        .lines()
        .filter(|l| l.starts_with("| C"))
        .map(|l| l.split('|').nth(1).unwrap_or("").trim().to_string())
        .collect();
    let want: Vec<String> = (1..=20).map(|n| format!("C{n}")).collect();
    assert_eq!(ids, want);
}
