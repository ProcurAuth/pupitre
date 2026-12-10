// SPDX-License-Identifier: MIT OR Apache-2.0
//! The problems of the plan (10.19): facts that a person should read before an Apply.
//!
//! A problem has the shape of 9.12. Its `rule` is a code of the closed list below.
//!
//! | Code | Level | Rule |
//! | --- | --- | --- |
//! | `undefined` | error | A use that is not guarded has the source `undefined` on a host that the play targets. |
//! | `replaced` | error | The winner of a use has no entry at the path, and a lower layer has the path (10.13). |
//! | `unknown` | info | A reason of 10.7 applies to a step. |
//!
//! The functions read the outline and the folder only. They never run a task and never render a
//! template. A problem never stops a run, because a plan can be wrong where it is unknown.
//!
//! The layer `-e` is the Run variables of a run. A caller that shows the plan of a run gives them
//! as `extra`. A caller that shows a pair with no run gives none (10.19).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::rollout;
use super::sources::{Def, Resolver};
use super::targets;
use super::types::{Layer, Outline, PathSeg, Source, VarType};
use super::value::Val;
use crate::folder::model::{FileMap, FolderModel, HostName, InventoryName};
use crate::json::Json;
use crate::problem::Problem;

/// The rule of a problem of a variable that no layer defines.
pub const UNDEFINED: &str = "undefined";
/// The rule of a problem of a value that a stronger layer replaces.
pub const REPLACED: &str = "replaced";
/// The rule of a problem of a reason of 10.7.
pub const UNKNOWN: &str = "unknown";

/// The most hosts that the title of a problem names. The title then gives the count of the rest.
const NAMED_HOSTS: usize = 5;

/// The level of a code of 10.19: `error`, or `info` for `unknown`. Another text gives `None`.
pub fn level(rule: &str) -> Option<&'static str> {
    match rule {
        UNDEFINED | REPLACED => Some("error"),
        UNKNOWN => Some("info"),
        _ => None,
    }
}

/// The definition of the layer `-e` for a name: the Run value with the place of the playbook. The
/// Run variables of a run come from no file, so the place is the first line of the playbook.
pub fn extra_def(outline: &Outline, value: &Json) -> Def {
    let var_type = match value {
        Json::Bool(_) => VarType::Boolean,
        Json::Int(_) => VarType::Integer,
        Json::Arr(_) => VarType::List,
        Json::Obj(_) => VarType::Object,
        Json::Null | Json::Str(_) => VarType::Text,
    };
    Def {
        layer: Layer::ExtraVars,
        file: outline.playbook.clone(),
        line: 1,
        val: Val { json: Some(value.clone()), var_type, hidden: false, template: false, nested: false },
        group: None,
        role: None,
    }
}

/// True when the value has an entry at each segment of the path.
fn has_path(value: &Json, path: &[PathSeg]) -> bool {
    let mut at = value;
    for segment in path {
        let next = match (segment, at) {
            (PathSeg::Name(name), Json::Obj(map)) => map.get(name),
            (PathSeg::Index(index), Json::Arr(items)) => usize::try_from(*index).ok().and_then(|i| items.get(i)),
            _ => None,
        };
        match next {
            Some(v) => at = v,
            None => return false,
        }
    }
    true
}

fn path_text(name: &str, path: &[PathSeg]) -> String {
    let mut out = name.to_string();
    for segment in path {
        match segment {
            PathSeg::Name(n) => {
                out.push('.');
                out.push_str(n);
            }
            PathSeg::Index(i) => out.push_str(&format!("[{i}]")),
        }
    }
    out
}

fn hosts_text(hosts: &[String]) -> String {
    let shown: Vec<&str> = hosts.iter().take(NAMED_HOSTS).map(String::as_str).collect();
    let rest = hosts.len().saturating_sub(NAMED_HOSTS);
    if rest == 0 { shown.join(", ") } else { format!("{} and {rest} more", shown.join(", ")) }
}

/// The definitions of a name for a host and the sets of a step, kept for the steps that share them.
struct Memo<'a, 'r> {
    resolver: &'r Resolver<'a>,
    defs: HashMap<(String, Vec<u32>, String), Vec<Def>>,
}

impl Memo<'_, '_> {
    fn defs(&mut self, host: &HostName, sets: &[u32], name: &str) -> &[Def] {
        let key = (host.as_str().to_string(), sets.to_vec(), name.to_string());
        self.defs.entry(key).or_insert_with(|| self.resolver.defs(host, sets, name))
    }
}

/// The problems of the plan for one pair (10.19), in the order of the plays, the steps and the
/// uses. `values` are the typed values of the names that feed a `hosts:` pattern (10.10). `extra` are
/// the Run variables of a run, as `(name, value)`: the layer `-e`. The result is empty when the
/// folder has no such inventory.
pub fn problems(
    outline: &Outline,
    model: &FolderModel,
    files: &FileMap,
    inventory: &InventoryName,
    values: &[(String, Json)],
    extra: &[(String, Json)],
) -> Vec<Problem> {
    let Some(resolver) = Resolver::new(outline, model, files, inventory) else { return Vec::new() };
    let tp = targets::plan_with(outline, rollout::view(resolver.inventory(), files, resolver.max_yaml_depth()), values);
    let extras: BTreeMap<&str, Def> =
        extra.iter().map(|(name, value)| (name.as_str(), extra_def(outline, value))).collect();
    let mut memo = Memo { resolver: &resolver, defs: HashMap::new() };
    let mut out = Vec::new();
    for (play_index, play) in outline.plays.iter().enumerate() {
        let hosts: Vec<HostName> = if tp.plays.get(play_index).is_some_and(|p| !p.unreadable) {
            targets::host_names(&tp, play_index)
        } else {
            Vec::new()
        };
        for (step_index, step) in play.steps.iter().chain(&play.handlers).enumerate() {
            if !step.unknown.is_empty() {
                let reasons: BTreeSet<&str> = step.unknown.iter().map(|u| u.reason.name()).collect();
                out.push(Problem {
                    file: step.file.clone(),
                    line: step.line,
                    rule: UNKNOWN.to_string(),
                    title: format!(
                        "The plan cannot read the step \"{}\". The reasons are: {}.",
                        step.name,
                        reasons.into_iter().collect::<Vec<_>>().join(", ")
                    ),
                    change: "Read the step in the code. The plan shows no value for it.".to_string(),
                });
            }
            for used in step.uses.iter().flatten() {
                let extra_def = extras.get(used.name.as_str());
                // A use of `hostvars["<host>"]` reads another host. Else the step reads the hosts of the play.
                let targets: Vec<HostName> = match &used.host {
                    Some(name) => {
                        HostName::parse(name).ok().filter(|h| resolver.host(h).is_some()).into_iter().collect()
                    }
                    None => hosts.clone(),
                };
                let mut missing: Vec<String> = Vec::new();
                let mut replaced: Vec<String> = Vec::new();
                for host in &targets {
                    let defs = memo.defs(host, &step.sets, &used.name).to_vec();
                    if defs.is_empty() && extra_def.is_none() {
                        let unguarded = !used.guarded;
                        let source = resolver.source_of(play_index, step_index, host, &used.name, None);
                        if unguarded && source == Source::Undefined {
                            missing.push(host.as_str().to_string());
                        }
                        continue;
                    }
                    if used.path.is_empty() {
                        continue;
                    }
                    let mut layers = defs;
                    if let Some(def) = extra_def {
                        layers.push(def.clone());
                    }
                    let Some(winner) = layers.last() else { continue };
                    // A hidden or a templated value has no tree: the plan cannot tell.
                    let Some(winner_json) = winner.val.json.as_ref().filter(|_| !winner.val.template) else { continue };
                    if has_path(winner_json, &used.path) {
                        continue;
                    }
                    let lower_has = layers[..layers.len() - 1]
                        .iter()
                        .any(|d| d.val.json.as_ref().is_some_and(|j| has_path(j, &used.path)));
                    if lower_has {
                        replaced.push(host.as_str().to_string());
                    }
                }
                let shown = path_text(&used.name, &used.path);
                if !missing.is_empty() {
                    out.push(Problem {
                        file: step.file.clone(),
                        line: step.line,
                        rule: UNDEFINED.to_string(),
                        title: format!(
                            "The step \"{}\" reads \"{shown}\" and no layer defines \"{}\" on {}.",
                            step.name,
                            used.name,
                            hosts_text(&missing)
                        ),
                        change: "Define the variable in a layer, or give the use a default.".to_string(),
                    });
                }
                if !replaced.is_empty() {
                    out.push(Problem {
                        file: step.file.clone(),
                        line: step.line,
                        rule: REPLACED.to_string(),
                        title: format!(
                            "The step \"{}\" reads \"{shown}\". The winning value of \"{}\" has no such entry on {}.",
                            step.name,
                            used.name,
                            hosts_text(&replaced)
                        ),
                        change: "Add the entry to the winning value. Ansible does not merge two values.".to_string(),
                    });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p10_19_the_levels_are_the_closed_list() {
        assert_eq!(level("undefined"), Some("error"));
        assert_eq!(level("replaced"), Some("error"));
        assert_eq!(level("unknown"), Some("info"));
        assert_eq!(level("A1"), None);
    }

    #[test]
    fn p10_19_a_path_is_found_in_a_value_by_names_and_indexes() {
        let value =
            Json::object([("limits", Json::object([("max", Json::Int(3))])), ("list", Json::Arr(vec![Json::Int(1)]))]);
        assert!(has_path(&value, &[PathSeg::Name("limits".into()), PathSeg::Name("max".into())]));
        assert!(has_path(&value, &[PathSeg::Name("list".into()), PathSeg::Index(0)]));
        assert!(!has_path(&value, &[PathSeg::Name("list".into()), PathSeg::Index(1)]));
        assert!(!has_path(&value, &[PathSeg::Name("limits".into()), PathSeg::Name("min".into())]));
        assert!(!has_path(&value, &[PathSeg::Name("limits".into()), PathSeg::Index(0)]));
    }

    #[test]
    fn p10_19_the_title_names_five_hosts_and_counts_the_rest() {
        let hosts: Vec<String> = (1..=7).map(|i| format!("h{i}")).collect();
        assert_eq!(hosts_text(&hosts), "h1, h2, h3, h4, h5 and 2 more");
        assert_eq!(hosts_text(&hosts[..2]), "h1, h2");
    }
}
