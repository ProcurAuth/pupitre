// SPDX-License-Identifier: MIT OR Apache-2.0
//! The value of a YAML node as the plan shows it (10.12, 10.13): the JSON form, the type, and the
//! two marks `hidden` (a vault value) and `template` (a text with a template marker).
//!
//! JSON of 2.9 has no float and no date. A float or a date is shown as its text, and the type of
//! the row says `float`. A vault value is never shown, also when it is inside a list or a mapping.

use std::collections::{BTreeMap, HashMap};

use super::types::VarType;
use crate::json::{Json, MAX_SAFE_INTEGER};
use crate::yaml::{Node, Value};

/// The deepest value that the plan converts. The reader of 2.5 bounds the depth already.
const MAX_DEPTH: usize = 64;

/// The plan view of one value.
#[derive(Debug, Clone, PartialEq)]
pub struct Val {
    /// The value as JSON. `None` for a vault value.
    pub json: Option<Json>,
    /// The type of 10.12.
    pub var_type: VarType,
    /// True for a vault value, or a value that holds one.
    pub hidden: bool,
    /// True when a text of the value has a template marker (4.14).
    pub template: bool,
    /// True for a list with an item that is a list or a mapping.
    pub nested: bool,
}

/// True when the text has a template marker of Jinja (`{{`, `{%` or `{#`).
pub fn has_marker(text: &str) -> bool {
    text.contains("{{") || text.contains("{%") || text.contains("{#")
}

/// The type of a node.
pub fn type_of(node: &Node) -> VarType {
    match &node.value {
        Value::Bool(_) => VarType::Boolean,
        Value::Int(_) => VarType::Integer,
        Value::Float(_) => VarType::Float,
        Value::Seq(_) => VarType::List,
        Value::Map(_) => VarType::Object,
        _ => VarType::Text,
    }
}

fn scalar_text(node: &Node) -> String {
    match &node.value {
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => crate::yaml::float_text(*f),
        Value::Timestamp(t) | Value::Str(t) | Value::Vault(t) => t.clone(),
        Value::Seq(_) | Value::Map(_) => String::new(),
    }
}

struct Walk {
    hidden: bool,
    template: bool,
    nested: bool,
}

fn convert(node: &Node, depth: usize, walk: &mut Walk) -> Json {
    if depth > MAX_DEPTH {
        walk.hidden = true;
        return Json::Null;
    }
    match &node.value {
        Value::Null => Json::Null,
        Value::Bool(b) => Json::Bool(*b),
        Value::Int(i) => match i64::try_from(*i) {
            Ok(n) if n.abs() <= MAX_SAFE_INTEGER => Json::Int(n),
            _ => Json::Str(i.to_string()),
        },
        Value::Float(_) | Value::Timestamp(_) => Json::Str(scalar_text(node)),
        Value::Str(s) => {
            if has_marker(s) && !node.unsafe_tag {
                walk.template = true;
            }
            Json::Str(s.clone())
        }
        Value::Vault(_) => {
            walk.hidden = true;
            Json::Null
        }
        Value::Seq(items) => {
            if items.iter().any(|i| matches!(i.value, Value::Seq(_) | Value::Map(_))) {
                walk.nested = true;
            }
            Json::Arr(items.iter().map(|i| convert(i, depth + 1, walk)).collect())
        }
        Value::Map(pairs) => {
            let mut out = BTreeMap::new();
            for (key, value) in pairs {
                out.insert(scalar_text(key), convert(value, depth + 1, walk));
            }
            Json::Obj(out)
        }
    }
}

/// The plan view of a node.
pub fn val_of(node: &Node) -> Val {
    let mut walk = Walk { hidden: false, template: false, nested: false };
    let json = convert(node, 0, &mut walk);
    Val {
        json: if walk.hidden { None } else { Some(json) },
        var_type: type_of(node),
        hidden: walk.hidden,
        template: walk.template,
        nested: walk.nested,
    }
}

/// The values of the mapping entries of a file, by name and line of the key. A set of the outline
/// names a variable by its name and its line, and this index gives the value of that variable.
#[derive(Debug, Default)]
pub struct FileIndex {
    entries: HashMap<(u32, String), Val>,
}

impl FileIndex {
    /// Index each mapping key of the tree that is a text. The walk has no recursion on the depth.
    pub fn of(root: &Node) -> FileIndex {
        let mut entries = HashMap::new();
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            match &node.value {
                Value::Seq(items) => stack.extend(items.iter()),
                Value::Map(pairs) => {
                    for (key, value) in pairs {
                        if let Value::Str(name) = &key.value {
                            entries.entry((key.line, name.clone())).or_insert_with(|| val_of(value));
                        }
                        stack.push(value);
                    }
                }
                _ => {}
            }
        }
        FileIndex { entries }
    }

    /// The value of the key `name` on `line`.
    pub fn get(&self, line: u32, name: &str) -> Option<&Val> {
        self.entries.get(&(line, name.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yaml;

    fn val(text: &str) -> Val {
        val_of(&yaml::read(&format!("{text}\n"), 32).unwrap())
    }

    #[test]
    fn p10_12_a_value_has_the_type_of_its_yaml_node() {
        assert_eq!(val("5").var_type, VarType::Integer);
        assert_eq!(val("yes").var_type, VarType::Boolean);
        assert_eq!(val("1.5").var_type, VarType::Float);
        assert_eq!(val("[1, 2]").var_type, VarType::List);
        assert_eq!(val("{a: 1}").var_type, VarType::Object);
        assert_eq!(val("text").var_type, VarType::Text);
        assert_eq!(val("1.5").json, Some(Json::Str("1.5".into())));
    }

    /// 5.3: a float goes as a text, the shortest text that reads back as the same number.
    #[test]
    fn p5_3_a_float_goes_as_its_round_trip_text() {
        for (yaml_text, wire) in [
            ("0.5", "0.5"),
            ("1e3", "1000.0"),
            ("1.0e+16", "1e16"),
            ("0.0001", "0.0001"),
            ("1.0e-5", "1e-5"),
            (".inf", ".inf"),
            ("-.inf", "-.inf"),
            (".nan", ".nan"),
        ] {
            let v = val(yaml_text);
            assert_eq!(v.var_type, VarType::Float, "{yaml_text}");
            assert_eq!(v.json, Some(Json::Str(wire.into())), "{yaml_text}");
        }
        // A float inside a list is a text too.
        assert_eq!(val("[2.5]").json, Some(Json::Arr(vec![Json::Str("2.5".into())])));
    }

    #[test]
    fn p2_6_a_vault_value_is_hidden_also_inside_a_list() {
        let v = val("[1, !vault \"$ANSIBLE_VAULT;1.1;AES256\\n6162\"]");
        assert!(v.hidden);
        assert_eq!(v.json, None);
    }

    #[test]
    fn p10_12_a_template_marker_is_found_in_a_text_but_not_under_unsafe() {
        assert!(val("a: \"{{ x }}\"").template);
        assert!(val("[\"{% if x %}\"]").template);
        assert!(!val("a: !unsafe \"{{ x }}\"").template);
        assert!(!val("plain").template);
        assert!(val("[[1], 2]").nested);
        assert!(!val("[1, 2]").nested);
    }
}
