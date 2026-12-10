// SPDX-License-Identifier: MIT OR Apache-2.0
//! The JSON text of the Run variables (4.14, 4.16): the form of Python `json.dumps` with
//! `ensure_ascii=False`, one key on each line.

use crate::json::{Json, string_form};
use crate::run::RunVarValue;

/// The block of the Run variables: `{`, one `"name": value` line for each variable with 4
/// spaces of indent, and `  }` with 2 spaces. The text has no final line end. The caller gives
/// at least one variable.
pub(super) fn block(vars: &[RunVarValue]) -> String {
    let mut out = String::from("{\n");
    for (i, var) in vars.iter().enumerate() {
        out.push_str("    ");
        out.push_str(&string_form(&var.name));
        out.push_str(": ");
        inline(&mut out, &var.value);
        out.push_str(if i + 1 < vars.len() { ",\n" } else { "\n" });
    }
    out.push_str("  }");
    out
}

/// One value on one line, with the separators `, ` and `: `.
fn inline(out: &mut String, value: &Json) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Int(n) => out.push_str(&n.to_string()),
        Json::Str(s) => out.push_str(&string_form(s)),
        Json::Arr(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                inline(out, item);
            }
            out.push(']');
        }
        Json::Obj(map) => {
            out.push('{');
            for (i, (name, item)) in map.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&string_form(name));
                out.push_str(": ");
                inline(out, item);
            }
            out.push('}');
        }
    }
}
