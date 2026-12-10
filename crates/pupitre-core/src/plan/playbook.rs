// SPDX-License-Identifier: MIT OR Apache-2.0
//! The playbook as a YAML tree. The outline (10.8) does not carry the keys of a play that the
//! rollout, the connection and the Run variables need (`serial`, `remote_user`, `vars_prompt`,
//! `roles`). The plan reads them from the file of the playbook with the strict reader of 2.5.

use super::types::Outline;
use crate::folder::model::FileMap;
use crate::yaml::{self, Node, Value};

/// The plays of the playbook of the outline: the items of the top list that are mappings.
/// `max_depth` is `limits.max_yaml_depth` (7.10), as `FolderModel::max_yaml_depth` gives it. The
/// reader of the folder refused a playbook that is not a list of mappings (9.3), so a file that
/// fails here gives no play.
pub fn plays(outline: &Outline, files: &FileMap, max_depth: usize) -> Vec<Node> {
    let Some(entry) = files.get(&outline.playbook) else { return Vec::new() };
    let Ok(text) = std::str::from_utf8(&entry.bytes) else { return Vec::new() };
    let Ok(root) = yaml::read(text, max_depth) else { return Vec::new() };
    match root.value {
        Value::Seq(items) => items.into_iter().filter(|i| matches!(i.value, Value::Map(_))).collect(),
        _ => Vec::new(),
    }
}

/// The value and the node of a key of a play, with the line of the key.
pub fn key<'a>(play: &'a Node, name: &str) -> Option<(&'a Node, u32)> {
    play.as_map()?.iter().find(|(k, _)| k.as_str() == Some(name)).map(|(k, v)| (v, k.line))
}

/// The text of a scalar node as Ansible gives it to a keyword: a text, an integer or a boolean.
pub fn scalar_text(node: &Node) -> Option<String> {
    match &node.value {
        Value::Str(s) => Some(s.clone()),
        Value::Int(i) => Some(i.to_string()),
        Value::Bool(true) => Some("True".to_string()),
        Value::Bool(false) => Some("False".to_string()),
        Value::Float(f) => Some(crate::yaml::float_text(*f)),
        _ => None,
    }
}

/// The comment lines directly above a line of a text, as one text. The lines join with one space.
/// A blank line or a line of code ends the comment. `line` counts from 1.
pub fn comment_above(text: &str, line: u32) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut at = usize::try_from(line).ok()?.checked_sub(1)?;
    let mut parts: Vec<&str> = Vec::new();
    while at > 0 {
        let above = lines.get(at - 1)?.trim();
        match above.strip_prefix('#') {
            Some(rest) => parts.push(rest.trim()),
            None => break,
        }
        at -= 1;
    }
    parts.reverse();
    let joined = parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ");
    if joined.is_empty() { None } else { Some(joined) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p10_12_the_description_is_the_comment_above_the_line() {
        let text = "- hosts: all\n  vars:\n    # The release.\n    # Two lines.\n    release: 1\n    other: 2\n";
        assert_eq!(comment_above(text, 5).as_deref(), Some("The release. Two lines."));
        assert_eq!(comment_above(text, 6), None);
        assert_eq!(comment_above(text, 1), None);
    }
}
