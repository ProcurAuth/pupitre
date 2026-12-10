// SPDX-License-Identifier: MIT OR Apache-2.0
//! The text of a new YAML value (2.13, "Types"). A scalar keeps the style of the old scalar when
//! the new text fits. A list or a map is written in block style.

use crate::json::Json;
use crate::yaml::{self, Value};

use super::spans::Style;
use super::values::is_empty_collection;

/// The width of the item marker `- `.
const SEQ_INDENT: usize = 2;

/// True when a text reads as a plain string in a block value and in a flow collection. The test
/// uses a short character list first, then the strict reader: so `yes`, `0644` and `1e3` are not
/// plain.
pub(super) fn plain_ok(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else { return false };
    if !(first.is_ascii_alphanumeric() || matches!(first, '_' | '/' | '.')) {
        return false;
    }
    if text.ends_with(' ') || text.contains("  ") {
        return false;
    }
    // A text that looks like a number in some reader is quoted: `1e3`, `.5`, `inf`, `0o14`.
    if text.parse::<f64>().is_ok() || text.starts_with("0o") || text.starts_with("0O") {
        return false;
    }
    if !text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '.' | '/' | '@' | '+' | '=' | '-')) {
        return false;
    }
    matches!(
        yaml::read(&format!("k: {text}\n"), 4),
        Ok(node) if node.get("k").is_some_and(|v| v.value == Value::Str(text.to_string()))
    )
}

fn single_ok(text: &str) -> bool {
    !text.chars().any(|c| c.is_control())
}

/// A string in single quotes.
fn single(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// A string in double quotes, with escapes.
fn double(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\x{:02x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The text of a scalar value. `old` is the style of the scalar that the edit replaces. A text
/// keeps a quote style when it fits. Else it gets double quotes. `None` for a list or a map that
/// holds an item.
pub(super) fn scalar(value: &Json, old: Option<Style>) -> Option<String> {
    Some(match value {
        Json::Null => "null".to_string(),
        Json::Bool(true) => "true".to_string(),
        Json::Bool(false) => "false".to_string(),
        Json::Int(i) => i.to_string(),
        Json::Str(text) => match old {
            Some(Style::Double) => double(text),
            Some(Style::Single) if single_ok(text) => single(text),
            _ => {
                if plain_ok(text) {
                    text.clone()
                } else {
                    double(text)
                }
            }
        },
        Json::Arr(items) if items.is_empty() => "[]".to_string(),
        Json::Obj(members) if members.is_empty() => "{}".to_string(),
        Json::Arr(_) | Json::Obj(_) => return None,
    })
}

/// The text of a key of a map.
pub(super) fn key(name: &str) -> String {
    if plain_ok(name) { name.to_string() } else { double(name) }
}

/// The lines of a list or a map that holds items, in block style, at `indent` spaces. `step` is
/// the indent of a nested map. The lines have no line end.
pub(super) fn block_lines(value: &Json, indent: usize, step: usize, out: &mut Vec<String>) {
    let pad = " ".repeat(indent);
    match value {
        Json::Obj(members) => {
            for (name, member) in members {
                entry(&pad, &key(name), member, indent, step, out);
            }
        }
        Json::Arr(items) => {
            for item in items {
                match item {
                    Json::Obj(m) if !m.is_empty() => nested_item(item, indent, step, out),
                    Json::Arr(a) if !a.is_empty() => nested_item(item, indent, step, out),
                    other => out.push(format!("{pad}- {}", scalar(other, None).unwrap_or_default())),
                }
            }
        }
        other => out.push(format!("{pad}{}", scalar(other, None).unwrap_or_default())),
    }
}

/// The lines of one `key: value` entry of a block map.
pub(super) fn entry(pad: &str, key_text: &str, value: &Json, indent: usize, step: usize, out: &mut Vec<String>) {
    if is_empty_collection(value) || !super::values::is_collection(value) {
        out.push(format!("{pad}{key_text}: {}", scalar(value, None).unwrap_or_default()));
    } else {
        out.push(format!("{pad}{key_text}:"));
        block_lines(value, indent + step, step, out);
    }
}

/// An item of a list that is a list or a map: `- ` and the first line of the item.
fn nested_item(item: &Json, indent: usize, step: usize, out: &mut Vec<String>) {
    let mut inner = Vec::new();
    block_lines(item, indent + SEQ_INDENT, step, &mut inner);
    let pad = " ".repeat(indent);
    for (i, line) in inner.into_iter().enumerate() {
        if i == 0 {
            out.push(format!("{pad}- {}", &line[indent + SEQ_INDENT..]));
        } else {
            out.push(line);
        }
    }
}

/// The lines of a new key path: `k1:`, `k2:` ... then the last key with its leaf. `leaf` is
/// `None` for a key that has no value (`name:`).
pub(super) fn path_lines(keys: &[String], leaf: Option<&Json>, indent: usize, step: usize) -> Vec<String> {
    let mut out = Vec::new();
    for (i, name) in keys.iter().enumerate() {
        let pad = " ".repeat(indent + i * step);
        let key_text = key(name);
        if i + 1 < keys.len() {
            out.push(format!("{pad}{key_text}:"));
        } else {
            match leaf {
                None => out.push(format!("{pad}{key_text}:")),
                Some(value) => entry(&pad, &key_text, value, indent + i * step, step, &mut out),
            }
        }
    }
    out
}
