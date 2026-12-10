// SPDX-License-Identifier: MIT OR Apache-2.0
//! The two tables of 4.12 in `docs/04-runs.md` against the tables of the code (`forced.rs`, `permitted.rs`).
//!
//! A row, an option, an order or a value that differs is a failure. So the specification and the code
//! name the same options.

use super::bytes::RunPaths;
use super::forced::{self, FORCED, Val};
use super::permitted::{Effect, PERMITTED};

const SPEC: &str = include_str!("../../../../docs/04-runs.md");

/// The text of the section 4.12.
fn section() -> &'static str {
    let start = SPEC.find("### 4.12 ").expect("the heading of 4.12");
    let rest = &SPEC[start..];
    let end = rest.find("\n### 4.13 ").expect("the heading of 4.13");
    &rest[..end]
}

/// The cells of each row of the first table that has the header, without the header and the rule.
fn table(text: &str, header: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if line.trim() == header {
            inside = true;
            continue;
        }
        if !inside {
            continue;
        }
        if !line.starts_with('|') {
            break;
        }
        if line.starts_with("|---") {
            continue;
        }
        let cells: Vec<String> = line.trim_matches('|').split('|').map(|c| c.trim().to_string()).collect();
        rows.push(cells);
    }
    assert!(!rows.is_empty(), "no table with the header {header:?}");
    rows
}

/// The texts between backticks of a cell.
fn spans(cell: &str) -> Vec<String> {
    cell.split('`').skip(1).step_by(2).map(str::to_string).collect()
}

/// The name of a section of a cell, for example `[defaults]` gives `defaults`.
fn section_names(cell: &str) -> Vec<String> {
    spans(cell)
        .into_iter()
        .map(|s| s.strip_prefix('[').and_then(|s| s.strip_suffix(']')).expect("a section in brackets").to_string())
        .collect()
}

/// The value of a forced option for a run with these named places, or `None` for no row.
fn code_value(row: &forced::Forced) -> Option<String> {
    let paths = RunPaths {
        run: "<run>",
        private: "<private>",
        inventory: "<inventory>",
        roles: "<roles>",
        collections_paths: &[],
        sealed: true,
    };
    forced::value(row, &paths)
}

/// The text that the table of 4.12 must hold in the column `Value` for a forced option.
fn expected_value(row: &forced::Forced) -> String {
    let text = code_value(row);
    match (row.val, text) {
        (Val::Unset, _) => "No row".to_string(),
        (Val::Fixed(""), _) => "Empty".to_string(),
        (Val::Fixed(t), _) if t.starts_with("-F /dev/null") => "The fixed list below".to_string(),
        (Val::Fixed(_) | Val::Run(_) | Val::Private(_), Some(t)) => format!("`{t}`"),
        (Val::Inventory, _) => "The inventory file of the copy".to_string(),
        (Val::Roles, _) => "The roles folder of the copy (2.2)".to_string(),
        (Val::Collections, _) => "`runner.collections_paths`, joined with `:`; else `<run>/empty`".to_string(),
        (Val::VaultPass, _) => "`<private>/vault-pass`; no row when the run has no sealed inputs".to_string(),
        (Val::InventoryPlugin, _) => {
            "`ini` for the hosts file `hosts` or `hosts.ini`. `yaml` for `hosts.yml` or `hosts.yaml`".to_string()
        }
        (Val::Fixed(_) | Val::Run(_) | Val::Private(_), None) => unreachable!("a fixed value always has a text"),
    }
}

#[test]
fn p4_12_the_forced_table_of_the_specification_is_the_forced_table_of_the_code() {
    let rows = table(section(), "| Section | Option | Value | Why |");
    let mut doc: Vec<(String, String, String)> = Vec::new();
    for cells in &rows {
        let sections = section_names(&cells[0]);
        assert_eq!(sections.len(), 1, "a forced row has one section: {cells:?}");
        let options = spans(&cells[1]);
        assert!(!options.is_empty(), "{cells:?}");
        // One value for each option, as in `ssh`, `scp`, `sftp`: the value of the option at this place.
        let values = spans(&cells[2]);
        let each = options.len() > 1 && values.len() == options.len() && cells[2].split("`, `").count() == values.len();
        for (at, option) in options.into_iter().enumerate() {
            let value = if each { format!("`{}`", values[at]) } else { cells[2].clone() };
            doc.push((sections[0].clone(), option, value));
        }
    }
    let code: Vec<(String, String, String)> =
        FORCED.iter().map(|r| (r.section.to_string(), r.key.to_string(), expected_value(r))).collect();
    let doc_pairs: Vec<_> = doc.iter().map(|(s, k, _)| (s.as_str(), k.as_str())).collect();
    let code_pairs: Vec<_> = code.iter().map(|(s, k, _)| (s.as_str(), k.as_str())).collect();
    assert_eq!(doc_pairs, code_pairs, "the options of the forced table, in order");
    for (d, c) in doc.iter().zip(&code) {
        assert_eq!(d.2, c.2, "the value of [{}] {}", d.0, d.1);
    }
}

#[test]
fn p4_12_the_ssh_args_list_of_the_specification_is_the_forced_value() {
    let text = section();
    let after = text.split("**The `ssh_args` value.**").nth(1).expect("the paragraph of ssh_args");
    let block = after.split("```text\n").nth(1).and_then(|b| b.split("\n```").next()).expect("the block");
    let row = forced::find("ssh_connection", "ssh_args").expect("the row");
    assert_eq!(Some(block.to_string()), code_value(row));
}

/// The text that the table of 4.12 must hold in the column `Same effect as` for a permitted option.
fn effect_ok(cell: &str, key: &str, effect: Effect) -> bool {
    match effect {
        Effect::Forks => cell == "None. The value is at most `runner.forks` (rule `A17`)",
        Effect::Look => cell == "The look of the output",
        Effect::Keyword(k) => {
            cell == format!("The play keyword `{k}`") || (k == key && cell == "The play keywords of the same names")
        }
        Effect::Variable(v) => {
            cell == format!("The variable `{v}`") || cell.starts_with(&format!("The variable `{v}` ("))
        }
        Effect::KeywordOrVariable(k, v) => cell == format!("The play keyword `{k}`, or the variable `{v}`"),
    }
}

#[test]
fn p4_12_the_permitted_table_of_the_specification_is_the_permitted_table_of_the_code() {
    let rows = table(section(), "| Section | Option | Same effect as |");
    let colors: Vec<String> = super::data::catalog("2.19")
        .expect("the catalog")
        .options
        .iter()
        .filter(|d| d.section == "colors")
        .map(|d| d.key.clone())
        .collect();
    let mut doc: Vec<(String, String, String)> = Vec::new();
    for cells in &rows {
        let options = if cells[1] == "Each option" { colors.clone() } else { spans(&cells[1]) };
        assert!(!options.is_empty(), "{cells:?}");
        for section in section_names(&cells[0]) {
            for option in &options {
                doc.push((section.clone(), option.clone(), cells[2].clone()));
            }
        }
    }
    let doc_pairs: Vec<_> = doc.iter().map(|(s, k, _)| (s.as_str(), k.as_str())).collect();
    let code_pairs: Vec<_> = PERMITTED.iter().map(|r| (r.section, r.key)).collect();
    assert_eq!(doc_pairs, code_pairs, "the options of the permitted table, in order");
    for (d, c) in doc.iter().zip(PERMITTED) {
        assert!(
            effect_ok(&d.2, &d.1, c.effect),
            "the effect of [{}] {}: the text is {:?}, the code {:?}",
            d.0,
            d.1,
            d.2,
            c.effect
        );
    }
}
