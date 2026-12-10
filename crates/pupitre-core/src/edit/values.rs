// SPDX-License-Identifier: MIT OR Apache-2.0
//! The values of an edit: the checks of a new value, the view of a node as JSON, and the
//! comparison of two trees (2.13, "Types" and "Verification").

use crate::json::Json;
use crate::yaml::text::reason_of;
use crate::yaml::{Node, Value};

use super::EditError;

/// The deepest new value that an edit accepts. The reader has its own bound: this bound keeps
/// the recursion of the writer short for each configuration.
pub(super) const MAX_NEW_DEPTH: usize = 64;

/// The most steps in a key path.
pub(super) const MAX_PATH_STEPS: usize = 64;

/// The template markers that a typed value never holds (2.13, "Types").
fn has_marker(text: &str) -> bool {
    text.contains("{{") || text.contains("{%") || text.contains("{#")
}

/// Check a new value before the splice (2.13, "Types"). A template marker, a character that 2.4
/// refuses, or a depth above the bound gives `invalid_file`.
pub(super) fn check_new_value(value: &Json, max_depth: u32) -> Result<(), EditError> {
    let bound = usize::try_from(max_depth).unwrap_or(MAX_NEW_DEPTH).min(MAX_NEW_DEPTH);
    let mut stack: Vec<(&Json, usize)> = vec![(value, 0)];
    while let Some((item, depth)) = stack.pop() {
        match item {
            Json::Str(text) => check_text(text)?,
            Json::Arr(items) => {
                if depth >= bound {
                    return Err(EditError::Invalid(format!("the new value is deeper than {bound} levels")));
                }
                stack.extend(items.iter().map(|i| (i, depth + 1)));
            }
            Json::Obj(members) => {
                if depth >= bound {
                    return Err(EditError::Invalid(format!("the new value is deeper than {bound} levels")));
                }
                for (name, member) in members {
                    check_text(name)?;
                    stack.push((member, depth + 1));
                }
            }
            Json::Null | Json::Bool(_) | Json::Int(_) => {}
        }
    }
    Ok(())
}

fn check_text(text: &str) -> Result<(), EditError> {
    if has_marker(text) {
        return Err(EditError::Invalid("a template marker is not valid in a value that Pupitre writes".to_string()));
    }
    if let Some(c) = text.chars().find(|c| reason_of(*c).is_some()) {
        return Err(EditError::Invalid(format!(
            "the new value has the character U+{:04X}, which 2.4 refuses",
            u32::from(c)
        )));
    }
    Ok(())
}

/// True when the value is a list or a map that holds an item.
pub(super) fn is_collection(value: &Json) -> bool {
    matches!(value, Json::Arr(_) | Json::Obj(_))
}

/// True when the value is an empty list or an empty map.
pub(super) fn is_empty_collection(value: &Json) -> bool {
    match value {
        Json::Arr(items) => items.is_empty(),
        Json::Obj(members) => members.is_empty(),
        _ => false,
    }
}

/// The node as JSON, or `None` when JSON cannot hold it: a float, a date, a vault value, an
/// integer above the safe range, a key that is not a string, or a depth above the bound.
pub(super) fn node_to_json(node: &Node) -> Option<Json> {
    fn inner(node: &Node, depth: usize) -> Option<Json> {
        if depth > MAX_NEW_DEPTH {
            return None;
        }
        Some(match &node.value {
            Value::Null => Json::Null,
            Value::Bool(b) => Json::Bool(*b),
            Value::Int(i) => {
                let n = i64::try_from(*i).ok()?;
                if n.unsigned_abs() > crate::json::MAX_SAFE_INTEGER.unsigned_abs() {
                    return None;
                }
                Json::Int(n)
            }
            Value::Str(s) => Json::Str(s.clone()),
            Value::Float(_) | Value::Timestamp(_) | Value::Vault(_) => return None,
            Value::Seq(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    out.push(inner(item, depth + 1)?);
                }
                Json::Arr(out)
            }
            Value::Map(pairs) => {
                let mut out = std::collections::BTreeMap::new();
                for (key, value) in pairs {
                    let name = key.as_str()?;
                    out.insert(name.to_string(), inner(value, depth + 1)?);
                }
                Json::Obj(out)
            }
        })
    }
    inner(node, 0)
}

/// The JSON value as a node, with no place. The depth is below `MAX_NEW_DEPTH`: the caller
/// calls `check_new_value` first.
pub(super) fn json_to_node(value: &Json) -> Node {
    let value = match value {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Bool(*b),
        Json::Int(i) => Value::Int(i128::from(*i)),
        Json::Str(s) => Value::Str(s.clone()),
        Json::Arr(items) => Value::Seq(items.iter().map(json_to_node).collect()),
        Json::Obj(members) => Value::Map(
            members
                .iter()
                .map(|(name, member)| (json_to_node(&Json::Str(name.clone())), json_to_node(member)))
                .collect(),
        ),
    };
    Node { line: 0, column: 0, unsafe_tag: false, value }
}

/// Compare two trees by value. The comparison ignores the place of each node, and the flag
/// `unsafe_tag` of a key (a name of a JSON object has it). It has no recursion on the depth.
pub(super) fn same_tree(a: &Node, b: &Node) -> bool {
    let mut stack: Vec<(&Node, &Node, bool)> = vec![(a, b, false)];
    while let Some((x, y, is_key)) = stack.pop() {
        if !is_key && x.unsafe_tag != y.unsafe_tag {
            return false;
        }
        match (&x.value, &y.value) {
            (Value::Seq(p), Value::Seq(q)) => {
                if p.len() != q.len() {
                    return false;
                }
                stack.extend(p.iter().zip(q).map(|(m, n)| (m, n, false)));
            }
            (Value::Map(p), Value::Map(q)) => {
                if p.len() != q.len() {
                    return false;
                }
                for ((k1, v1), (k2, v2)) in p.iter().zip(q) {
                    stack.push((k1, k2, true));
                    stack.push((v1, v2, false));
                }
            }
            (Value::Float(p), Value::Float(q)) => {
                if p.to_bits() != q.to_bits() {
                    return false;
                }
            }
            (p, q) => {
                if std::mem::discriminant(p) != std::mem::discriminant(q) || p != q {
                    return false;
                }
            }
        }
    }
    true
}

/// A rule of 2.13 gave no way to write the edit.
pub(super) fn unsupported(reason: impl Into<String>) -> EditError {
    EditError::Unsupported { reason: reason.into() }
}
