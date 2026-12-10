// SPDX-License-Identifier: MIT OR Apache-2.0
//! The splice of one option in `ansible.cfg` (2.13). A row keeps its spacing and the comment at
//! the end of its line. The folder reader of 2.2 checks the result.

use std::collections::BTreeMap;

use crate::folder::cfg;
use crate::folder::model::{CfgRow, FolderLimits};
use crate::json::Json;

use super::EditError;
use super::digest::{FileKind, read_model};
use super::ini_edit::{Line, lines, section_lead};
use super::values::unsupported;
use super::yaml_edit::Splice;

/// The text of a new value: the type of the source, written as `ansible.cfg` holds it.
pub(super) fn render(value: &Json) -> Option<String> {
    Some(match value {
        Json::Str(s) => s.clone(),
        Json::Int(i) => i.to_string(),
        Json::Bool(true) => "True".to_string(),
        Json::Bool(false) => "False".to_string(),
        Json::Null | Json::Arr(_) | Json::Obj(_) => return None,
    })
}

fn bool_word(text: &str) -> Option<bool> {
    match text.to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "t" | "y" | "yes" => Some(true),
        "0" | "off" | "false" | "f" | "n" | "no" => Some(false),
        _ => None,
    }
}

/// True when the text of a row reads as the value: the same text, or the same boolean.
pub(super) fn same_value(row_text: &str, value: &Json) -> bool {
    let Some(rendered) = render(value) else { return false };
    if rendered == row_text {
        return true;
    }
    matches!(value, Json::Bool(b) if bool_word(row_text) == Some(*b))
}

/// The rows of the file, by section and key.
fn rows(bytes: &[u8], limits: &FolderLimits) -> Result<Vec<CfgRow>, EditError> {
    Ok(read_model(FileKind::Cfg, bytes, limits)?.ansible_cfg)
}

/// The text of the row for a target, or `None`.
pub(super) fn current(
    bytes: &[u8],
    section: &str,
    key: &str,
    limits: &FolderLimits,
) -> Result<Option<String>, EditError> {
    let key = key.to_ascii_lowercase();
    let found = rows(bytes, limits)?.into_iter().find(|r| r.section == section && r.key == key);
    match found {
        Some(row) if row.value.contains('\n') => Err(unsupported("the value is on continuation lines")),
        Some(row) => Ok(Some(row.value)),
        None => Ok(None),
    }
}

/// Cut a line at an inline comment that starts with `;` at the start or after a space.
fn without_comment(line: &str) -> &str {
    let mut previous_space = true;
    for (at, c) in line.char_indices() {
        if c == ';' && previous_space {
            return &line[..at];
        }
        previous_space = c.is_whitespace();
    }
    line
}

fn valid_names(section: &str, key: &str) -> Result<(), EditError> {
    // The reader of 2.2 refuses a section line that is not exactly `[name]`, and the section
    // `DEFAULT`. A key that starts with `[`, `#` or `;` is a section line or a comment line.
    let bad_section = section.is_empty()
        || section.contains(['[', ']', '\n', '\r'])
        || section.trim() != section
        || section == "DEFAULT";
    if bad_section {
        return Err(unsupported("the section name has a character that ansible.cfg does not accept"));
    }
    let bad_key = key.is_empty()
        || !key.is_ascii()
        || key.starts_with(['[', '#', ';'])
        || key.contains(|c: char| c.is_whitespace() || c == '=' || c == ':');
    if bad_key {
        return Err(unsupported("the key has a character that ansible.cfg does not accept"));
    }
    Ok(())
}

/// Splice an option: replace the text of the row, add a line to its section, or add the section.
pub(super) fn write(
    bytes: &[u8],
    section: &str,
    key: &str,
    new: &Json,
    limits: &FolderLimits,
) -> Result<Vec<u8>, EditError> {
    let text = std::str::from_utf8(bytes).map_err(|_| unsupported("the file is not a UTF-8 text"))?;
    valid_names(section, key)?;
    let value = render(new).ok_or_else(|| unsupported("an option holds a text, a number or a boolean"))?;
    let before = rows(bytes, limits)?;
    let lower = key.to_ascii_lowercase();
    let row = before.iter().find(|r| r.section == section && r.key == lower);
    let all = lines(text);
    let splice = if let Some(row) = row {
        if row.value.contains('\n') {
            return Err(unsupported("the value is on continuation lines"));
        }
        let index = usize::try_from(row.line).unwrap_or(0).saturating_sub(1);
        let line: Line = *all.get(index).ok_or_else(|| unsupported("the row has no line"))?;
        let raw = &text[line.start..line.end];
        let content = without_comment(raw);
        let lead = raw.len() - raw.trim_start().len();
        let trimmed = content.trim();
        let Some(delimiter) = trimmed.find(['=', ':']) else { return Err(unsupported("the row has no = and no :")) };
        let after = lead + delimiter + 1;
        let vend = lead + trimmed.len();
        let rest = &raw[after..vend];
        let skip = rest.len() - rest.trim_start().len();
        if rest.trim().is_empty() {
            Splice { lo: line.start + after, hi: line.start + vend, text: format!(" {value}") }
        } else {
            Splice { lo: line.start + after + skip, hi: line.start + vend, text: value.clone() }
        }
    } else {
        // The last content line of the section, with its continuation lines. The lines of the section
        // come from the reader of 2.2: a line with more spacing than its row is a continuation, also
        // when it looks like a section line.
        let scan = cfg::scan(text).map_err(|_| unsupported("the file is not a valid ansible.cfg"))?;
        let last = scan
            .sections
            .iter()
            .find(|s| s.name == section)
            .and_then(|s| usize::try_from(s.last).ok())
            .and_then(|n| all.get(n.checked_sub(1)?))
            .map(|line| line.next);
        match last {
            Some(at) => {
                let lead = if at > 0 && !text[..at].ends_with('\n') { "\n" } else { "" };
                Splice { lo: at, hi: at, text: format!("{lead}{key} = {value}\n") }
            }
            None => {
                let lead = section_lead(text);
                Splice { lo: text.len(), hi: text.len(), text: format!("{lead}[{section}]\n{key} = {value}\n") }
            }
        }
    };
    let after = splice.apply(text);
    if !splice.keeps_outside(text, &after) {
        return Err(unsupported("the splice changed a byte outside its span"));
    }
    let digest_of = |rows: &[CfgRow]| -> BTreeMap<(String, String), String> {
        rows.iter().map(|r| ((r.section.clone(), r.key.clone()), r.value.clone())).collect()
    };
    let mut expected = digest_of(&before);
    expected.insert((section.to_string(), lower), value);
    let got = digest_of(&rows(after.as_bytes(), limits)?);
    if got != expected {
        return Err(unsupported("the result has a tree that is not the expected tree"));
    }
    Ok(after.into_bytes())
}
