// SPDX-License-Identifier: MIT OR Apache-2.0
//! The splice of one value, or one host, in an INI hosts file (2.13).
//!
//! The module finds the line of the target with its own scan of the lines. It tries each form
//! of the new value that can read back as the same type. The folder reader of 2.2 checks each
//! try, and the first try that reads back as the new value wins.

use crate::folder::model::{FolderLimits, GroupName, HostName};
use crate::json::Json;
use crate::yaml::Value;

use super::EditError;
use super::digest::{Digest, FileKind, read_model};
use super::values::{json_to_node, node_to_json, unsupported};
use super::yaml_edit::Splice;

/// One line of the file: the offset of its start, the offset of its end before the line end, and
/// the offset of the next line.
#[derive(Debug, Clone, Copy)]
pub(super) struct Line {
    pub start: usize,
    pub end: usize,
    pub next: usize,
}

pub(super) fn lines(text: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let mut start = 0;
    for (at, c) in text.char_indices() {
        if c == '\n' {
            out.push(Line { start, end: at, next: at + 1 });
            start = at + 1;
        }
    }
    if start < text.len() {
        out.push(Line { start, end: text.len(), next: text.len() });
    }
    out
}

/// The kind of a section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Section {
    Hosts,
    Children,
    Vars,
}

/// A section header: the group and the kind. `trimmed` is the line with no spacing.
pub(super) fn header(trimmed: &str) -> Option<(&str, Section)> {
    if !trimmed.starts_with('[') {
        return None;
    }
    let end = trimmed.find(']')?;
    let inner = &trimmed[1..end];
    Some(match inner.split_once(':') {
        None => (inner, Section::Hosts),
        Some((name, "children")) => (name, Section::Children),
        Some((name, "vars")) => (name, Section::Vars),
        Some((name, _)) => (name, Section::Hosts),
    })
}

/// True for a blank line and a comment line.
pub(super) fn is_skipped(trimmed: &str) -> bool {
    trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';')
}

/// A token of a host line, with its raw span. `text` is the token as `shlex` of Python cuts it.
#[derive(Debug, Clone)]
struct Token {
    start: usize,
    end: usize,
    text: String,
}

/// Cut a host line like `shlex.split(line, comments=True)`. The offsets are in the line.
fn tokens(line: &str) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut start = 0usize;
    let mut in_token = false;
    let mut chars = line.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            ' ' | '\t' | '\r' | '\n' => {
                if in_token {
                    out.push(Token { start, end: at, text: std::mem::take(&mut current) });
                    in_token = false;
                }
            }
            '#' => {
                if in_token {
                    out.push(Token { start, end: at, text: std::mem::take(&mut current) });
                }
                return Some(out);
            }
            '\\' => {
                let (_, next) = chars.next()?;
                if !in_token {
                    in_token = true;
                    start = at;
                }
                current.push(next);
            }
            '\'' | '"' => {
                if !in_token {
                    in_token = true;
                    start = at;
                }
                loop {
                    let (_, next) = chars.next()?;
                    if next == c {
                        break;
                    }
                    if c == '"' && next == '\\' {
                        match chars.peek().copied() {
                            Some((_, e)) if e == '"' || e == '\\' => {
                                current.push(e);
                                chars.next();
                                continue;
                            }
                            Some(_) => {
                                current.push('\\');
                                continue;
                            }
                            None => return None,
                        }
                    }
                    current.push(next);
                }
            }
            _ => {
                if !in_token {
                    in_token = true;
                    start = at;
                }
                current.push(c);
            }
        }
    }
    if in_token {
        out.push(Token { start, end: line.len(), text: current });
    }
    Some(out)
}

/// The forms of a string that a host line can hold, in the order of the tries.
fn host_candidates(value: &Json) -> Option<Vec<String>> {
    Some(match value {
        Json::Null => vec!["None".to_string()],
        Json::Bool(true) => vec!["True".to_string()],
        Json::Bool(false) => vec!["False".to_string()],
        Json::Int(i) => vec![i.to_string()],
        Json::Str(s) => {
            let mut out: Vec<String> = Vec::new();
            let bare = !s.is_empty() && !s.chars().any(|c| c.is_whitespace() || matches!(c, '#' | '\'' | '"' | '\\'));
            if bare {
                out.push(s.clone());
            }
            let wrap = |t: &str| -> Option<String> {
                if !t.contains('\'') && !t.contains('\\') {
                    Some(format!("'{t}'"))
                } else if !t.contains('"') && !t.contains('\\') {
                    Some(format!("\"{t}\""))
                } else {
                    None
                }
            };
            let literal_ok = !s.contains(['\\', '\'', '"', '\n']);
            if let Some(w) = wrap(s) {
                out.push(w);
            }
            if literal_ok {
                if let Some(w) = wrap(&format!("\"{s}\"")) {
                    out.push(w);
                }
                if let Some(w) = wrap(&format!("'{s}'")) {
                    out.push(w);
                }
            }
            out
        }
        Json::Arr(_) | Json::Obj(_) => return None,
    })
}

/// The forms of a value on a line of a `[group:vars]` section: the raw text.
fn group_candidates(value: &Json) -> Option<Vec<String>> {
    Some(match value {
        Json::Str(s) => {
            let mut out = Vec::new();
            if s.trim() == s && !s.contains('\n') && !s.is_empty() {
                out.push(s.clone());
            }
            if !s.contains(['\\', '\'', '"', '\n']) {
                out.push(format!("\"{s}\""));
                out.push(format!("'{s}'"));
            }
            out
        }
        other => host_candidates(other)?,
    })
}

fn ini_text(bytes: &[u8]) -> Result<&str, EditError> {
    std::str::from_utf8(bytes).map_err(|_| unsupported("the file is not a UTF-8 text"))
}

fn too_deep() -> EditError {
    unsupported("a list or a map has no form in an INI file")
}

/// What the splice builder gives for a try.
type Build<'a> = dyn Fn(&str) -> Result<Splice, EditError> + 'a;

/// Try each form until one reads back as the expected digest. Give the bytes of the first that does.
fn attempt(
    text: &str,
    candidates: &[String],
    build: &Build<'_>,
    expected: &Digest,
    limits: &FolderLimits,
) -> Result<String, EditError> {
    let mut last: Option<EditError> = None;
    for candidate in candidates {
        let splice = build(candidate)?;
        let after = splice.apply(text);
        if !splice.keeps_outside(text, &after) {
            last = Some(unsupported("the splice changed a byte outside its span"));
            continue;
        }
        match read_model(FileKind::IniHosts, after.as_bytes(), limits) {
            Ok(model) if &Digest::of(&model) == expected => return Ok(after),
            Ok(_) => last = Some(unsupported("the result has a tree that is not the expected tree")),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| unsupported("the value has no form in an INI file")))
}

/// What an INI edit gives back to the caller.
pub(super) struct Edited {
    pub bytes: Vec<u8>,
    pub value: Json,
}

/// The data that the first reading of an INI value gives.
pub(super) struct HostVarRead {
    pub current: Option<Json>,
    digest: Digest,
}

/// Read the current value of a host variable (2.13).
pub(super) fn read_host_var(
    bytes: &[u8],
    host: &HostName,
    name: &str,
    limits: &FolderLimits,
) -> Result<HostVarRead, EditError> {
    let model = read_model(FileKind::IniHosts, bytes, limits)?;
    let digest = Digest::of(&model);
    let inventory = model.inventories.first().ok_or_else(|| unsupported("the file has no inventory"))?;
    let host_model = inventory
        .hosts
        .iter()
        .find(|h| h.name == *host)
        .ok_or_else(|| unsupported("the host is not in the hosts file"))?;
    let current = match host_model.vars.iter().find(|v| v.name == name) {
        Some(v) => Some(
            node_to_json(&v.value)
                .ok_or_else(|| unsupported("the value has a type that the edit does not write: a float or a date"))?,
        ),
        None => None,
    };
    Ok(HostVarRead { current, digest })
}

/// Splice a host variable.
pub(super) fn write_host_var(
    bytes: &[u8],
    read: &HostVarRead,
    host: &HostName,
    name: &str,
    new: &Json,
    limits: &FolderLimits,
) -> Result<Edited, EditError> {
    let text = ini_text(bytes)?;
    let candidates = host_candidates(new).ok_or_else(too_deep)?;
    let expected_value: Value = json_to_node(new).value;
    let expected = read
        .digest
        .with_host_var(host.as_str(), name, expected_value)
        .ok_or_else(|| unsupported("the host is not in the hosts file"))?;
    let all = lines(text);
    // The host lines, with the section that holds them.
    let mut section = Section::Hosts;
    let mut host_lines: Vec<usize> = Vec::new();
    for (index, line) in all.iter().enumerate() {
        let raw = &text[line.start..line.end];
        let trimmed = raw.trim();
        if is_skipped(trimmed) {
            continue;
        }
        if let Some((_, kind)) = header(trimmed) {
            section = kind;
            continue;
        }
        if section == Section::Hosts
            && let Some(first) = tokens(trimmed).and_then(|t| t.into_iter().next())
            && first.text == host.as_str()
        {
            host_lines.push(index);
        }
    }
    // The last token with the name on the last host line that has it.
    let mut found: Option<(usize, usize)> = None;
    for index in &host_lines {
        let line = all[*index];
        let raw = &text[line.start..line.end];
        let Some(list) = tokens(raw) else { return Err(unsupported("a host line does not read")) };
        for token in list.iter().skip(1) {
            let raw_token = &raw[token.start..token.end];
            let Some(eq) = raw_token.find('=') else { continue };
            if raw_token[..eq] == *name && token.text.split_once('=').is_some_and(|(k, _)| k == name) {
                found = Some((line.start + token.start + eq + 1, line.start + token.end));
            }
        }
    }
    let build = |candidate: &str| -> Result<Splice, EditError> {
        if let Some((lo, hi)) = found {
            return Ok(Splice { lo, hi, text: candidate.to_string() });
        }
        let Some(&index) = host_lines.last() else { return Err(unsupported("the host has no line")) };
        let line = all[index];
        let raw = &text[line.start..line.end];
        let list = tokens(raw).ok_or_else(|| unsupported("a host line does not read"))?;
        let last = list.last().ok_or_else(|| unsupported("a host line has no token"))?;
        let at = line.start + last.end;
        Ok(Splice { lo: at, hi: at, text: format!(" {name}={candidate}") })
    };
    let after = attempt(text, &candidates, &build, &expected, limits)?;
    Ok(Edited { bytes: after.into_bytes(), value: new.clone() })
}

/// The data of a group variable read.
pub(super) struct GroupVarRead {
    pub current: Option<Json>,
    digest: Digest,
}

pub(super) fn read_group_var(
    bytes: &[u8],
    group: &GroupName,
    name: &str,
    limits: &FolderLimits,
) -> Result<GroupVarRead, EditError> {
    let model = read_model(FileKind::IniHosts, bytes, limits)?;
    let digest = Digest::of(&model);
    let inventory = model.inventories.first().ok_or_else(|| unsupported("the file has no inventory"))?;
    let group_model = inventory
        .groups
        .iter()
        .find(|g| g.name == *group)
        .ok_or_else(|| unsupported("the group is not in the hosts file"))?;
    let current = match group_model.vars.iter().find(|v| v.name == name) {
        Some(v) => Some(
            node_to_json(&v.value)
                .ok_or_else(|| unsupported("the value has a type that the edit does not write: a float or a date"))?,
        ),
        None => None,
    };
    Ok(GroupVarRead { current, digest })
}

/// The offset after the last content line of the last section that matches, or the header.
/// `None` when the file has no such section.
fn section_end(text: &str, all: &[Line], group: &str, wanted: Section) -> Option<usize> {
    let mut in_section = false;
    let mut last: Option<usize> = None;
    for line in all {
        let trimmed = text[line.start..line.end].trim();
        if is_skipped(trimmed) {
            continue;
        }
        if let Some((name, kind)) = header(trimmed) {
            in_section = name == group && kind == wanted;
            if in_section {
                last = Some(line.next);
            }
            continue;
        }
        if in_section {
            last = Some(line.next);
        }
    }
    last
}

/// A splice that adds lines after the offset `at`, which is the start of a line or the end of
/// the file.
fn add_after(text: &str, at: usize, content: &str) -> Splice {
    let lead = if at > 0 && !text[..at].ends_with('\n') { "\n" } else { "" };
    Splice { lo: at, hi: at, text: format!("{lead}{content}\n") }
}

/// The text that starts a new section at the end of a file: a line end when the last line has
/// none, and a blank line when the last line is not blank.
pub(super) fn section_lead(text: &str) -> String {
    let mut lead = String::new();
    if text.is_empty() {
        return lead;
    }
    if !text.ends_with('\n') {
        lead.push('\n');
    }
    if !text.lines().last().is_some_and(|l| l.trim().is_empty()) {
        lead.push('\n');
    }
    lead
}

/// A splice that adds a section at the end of the file, after a blank line.
fn add_section(text: &str, content: &str) -> Splice {
    Splice { lo: text.len(), hi: text.len(), text: format!("{}{content}\n", section_lead(text)) }
}

/// Splice a group variable.
pub(super) fn write_group_var(
    bytes: &[u8],
    read: &GroupVarRead,
    group: &GroupName,
    name: &str,
    new: &Json,
    limits: &FolderLimits,
) -> Result<Edited, EditError> {
    let text = ini_text(bytes)?;
    let candidates = group_candidates(new).ok_or_else(too_deep)?;
    let expected_value: Value = json_to_node(new).value;
    let expected = read
        .digest
        .with_group_var(group.as_str(), name, expected_value)
        .ok_or_else(|| unsupported("the group is not in the hosts file"))?;
    let all = lines(text);
    // The last line in a vars section of the group that holds the variable.
    let mut in_vars = false;
    let mut found: Option<(usize, usize)> = None;
    for line in &all {
        let raw = &text[line.start..line.end];
        let trimmed = raw.trim();
        if is_skipped(trimmed) {
            continue;
        }
        if let Some((g, kind)) = header(trimmed) {
            in_vars = g == group.as_str() && kind == Section::Vars;
            continue;
        }
        if in_vars
            && let Some(eq) = raw.find('=')
            && raw[..eq].trim() == name
        {
            let after_eq = &raw[eq + 1..];
            let lead = after_eq.len() - after_eq.trim_start().len();
            let lo = line.start + eq + 1 + lead;
            let hi = line.start + raw.trim_end().len();
            found = Some((lo, hi.max(lo)));
        }
    }
    let build = |candidate: &str| -> Result<Splice, EditError> {
        if let Some((lo, hi)) = found {
            return Ok(Splice { lo, hi, text: candidate.to_string() });
        }
        let content = format!("{name}={candidate}");
        Ok(match section_end(text, &all, group.as_str(), Section::Vars) {
            Some(at) => add_after(text, at, &content),
            None => add_section(text, &format!("[{}:vars]\n{content}", group.as_str())),
        })
    };
    let after = attempt(text, &candidates, &build, &expected, limits)?;
    Ok(Edited { bytes: after.into_bytes(), value: new.clone() })
}

/// Add a host to a group of an INI hosts file (2.13).
pub(super) fn add_host(
    bytes: &[u8],
    group: &GroupName,
    host: &HostName,
    limits: &FolderLimits,
) -> Result<Edited, EditError> {
    let text = ini_text(bytes)?;
    let model = read_model(FileKind::IniHosts, bytes, limits)?;
    let digest = Digest::of(&model);
    let Some(expected) = digest.with_host(group.as_str(), host.as_str()) else {
        return Err(EditError::AlreadyExists);
    };
    let all = lines(text);
    let splice = match section_end(text, &all, group.as_str(), Section::Hosts) {
        Some(at) => add_after(text, at, host.as_str()),
        None => add_section(text, &format!("[{}]\n{}", group.as_str(), host.as_str())),
    };
    let after = splice.apply(text);
    if !splice.keeps_outside(text, &after) {
        return Err(unsupported("the splice changed a byte outside its span"));
    }
    let model = read_model(FileKind::IniHosts, after.as_bytes(), limits)?;
    if Digest::of(&model) != expected {
        return Err(unsupported("the result has a tree that is not the expected tree"));
    }
    Ok(Edited { bytes: after.into_bytes(), value: Json::Str(host.as_str().to_string()) })
}
