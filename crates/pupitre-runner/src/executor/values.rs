// SPDX-License-Identifier: MIT OR Apache-2.0
//! Step 6 of 4.8: check the Run variables of the record again with the rules of 10.12.
//!
//! The server checked the variables when it made the run (4.4 steps 2 and 3). The MAC of the record
//! (4.8 step 1) shows that nobody changed them. The runner node checks them again with the files of
//! step 3 and the run plan, because the files can differ from the files of the server. A text of a
//! fault names the variable and the rule. It never holds a value.

use pupitre_core::json::Json;
use pupitre_core::plan::types::VarType;
use pupitre_core::run::RunRecord;

use super::copy::{Copied, read_plan};

/// The first character group of a name that 9.10 reserves.
const RESERVED_PREFIX: &str = "pupitre_";

/// True when a value or a text in it has a template marker (4.4 step 3, 4.14). The check covers a
/// text in a list or an object, and a key of an object.
fn has_marker(value: &Json) -> bool {
    match value {
        Json::Str(text) => pupitre_core::plan::value::has_marker(text),
        Json::Arr(items) => items.iter().any(has_marker),
        Json::Obj(members) => {
            members.iter().any(|(key, item)| pupitre_core::plan::value::has_marker(key) || has_marker(item))
        }
        Json::Null | Json::Bool(_) | Json::Int(_) => false,
    }
}

/// The type of a typed value (2.10): a request holds no `null` and no float.
fn type_of(value: &Json) -> Option<VarType> {
    match value {
        Json::Str(_) => Some(VarType::Text),
        Json::Int(_) => Some(VarType::Integer),
        Json::Bool(_) => Some(VarType::Boolean),
        Json::Arr(_) => Some(VarType::List),
        Json::Obj(_) => Some(VarType::Object),
        Json::Null => None,
    }
}

/// Check the Run variables of the record (10.12). `plan` is the run plan of step 5, or `None`.
///
/// - Each name is not reserved (9.10), and a text has no template marker (4.14). These checks need
///   no plan.
/// - With a plan, each name is a Run variable of the first play, it is not read only, and the type of
///   its value is the type of the Run variable.
///
/// The first fault gives the text. Without a plan, the runner node cannot know the Run variables of
/// the pair. It trusts the MAC of the record for them, as 4.8 says.
pub(super) fn check_values(record: &RunRecord, copied: &Copied, plan: Option<&[u8]>) -> Result<(), String> {
    for var in &record.vars {
        if var.name.starts_with(RESERVED_PREFIX) {
            return Err(format!("the Run variable {} has a reserved name (9.10)", var.name));
        }
        if has_marker(&var.value) {
            return Err(format!("the Run variable {} has a template marker (4.14)", var.name));
        }
        if type_of(&var.value).is_none() {
            return Err(format!("the Run variable {} has no value (2.10)", var.name));
        }
    }
    let Some(outline) = plan.and_then(read_plan) else { return Ok(()) };
    let known = pupitre_core::plan::run_vars(&outline, &copied.model, &copied.files, &record.inventory, &record.hosts);
    for var in &record.vars {
        let Some(found) = known.iter().find(|k| k.name == var.name) else {
            return Err(format!("the Run variable {} is not a Run variable of the pair (10.12)", var.name));
        };
        if found.read_only {
            return Err(format!("the Run variable {} is read only (10.12)", var.name));
        }
        let kind = type_of(&var.value);
        if kind != Some(found.var_type) {
            return Err(format!(
                "the Run variable {} has the type {}, and the type of the Run variable is {} (10.12)",
                var.name,
                kind.map_or("null", VarType::name),
                found.var_type.name()
            ));
        }
    }
    Ok(())
}
