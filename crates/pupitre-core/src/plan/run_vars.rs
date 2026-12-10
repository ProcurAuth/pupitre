// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Run variables of the first play (10.12, 5.10).
//!
//! The outline holds the sets of variables, but not the form of `vars_prompt`, nor the role
//! entries, nor `argument_specs`. So this module reads the first play from the file of the
//! playbook, and the specifications of the arguments from `roles/<role>/meta/`.

use super::playbook::{self, comment_above};
use super::sources::Resolver;
use super::types::{HostMark, Layer, Outline, RunVar, RunVarKind, SetSource, VarType};
use super::value::{Val, val_of};
use crate::folder::model::{FileMap, FolderModel, HostName, InventoryName, RelPath};
use crate::json::Json;
use crate::yaml::{self, Node, Value};

/// The keys of a `roles` entry that are keywords of Ansible. Each other key is a parameter (10.13).
const ROLE_KEYWORDS: &[&str] = &[
    "role",
    "name",
    "vars",
    "when",
    "tags",
    "become",
    "become_user",
    "become_method",
    "become_flags",
    "become_exe",
    "environment",
    "connection",
    "delegate_to",
    "ignore_errors",
    "ignore_unreachable",
    "no_log",
    "check_mode",
    "diff",
    "module_defaults",
    "port",
    "remote_user",
    "timeout",
    "run_once",
    "any_errors_fatal",
    "debugger",
    "throttle",
    "args",
    "collections",
    "tasks_from",
    "vars_from",
    "defaults_from",
    "handlers_from",
    "public",
    "delegate_facts",
];

fn pupitre_type(spec: &str) -> Option<(VarType, bool)> {
    match spec {
        "str" | "path" => Some((VarType::Text, false)),
        "int" => Some((VarType::Integer, false)),
        "float" => Some((VarType::Float, false)),
        "bool" => Some((VarType::Boolean, false)),
        "list" => Some((VarType::List, false)),
        "dict" => Some((VarType::Object, false)),
        _ => None,
    }
}

/// The name of a role entry, and the names that its entry gives as parameters or variables.
fn role_entry(item: &Node) -> Option<(String, Vec<String>)> {
    match &item.value {
        Value::Str(name) => Some((name.clone(), Vec::new())),
        Value::Map(pairs) => {
            let name =
                playbook::key(item, "role").or_else(|| playbook::key(item, "name")).and_then(|(n, _)| n.as_str())?;
            let mut params = Vec::new();
            for (key, value) in pairs {
                let Some(k) = key.as_str() else { continue };
                if k == "vars" {
                    if let Some(map) = value.as_map() {
                        params.extend(map.iter().filter_map(|(k, _)| k.as_str().map(str::to_string)));
                    }
                } else if !ROLE_KEYWORDS.contains(&k) {
                    params.push(k.to_string());
                }
            }
            Some((name.to_string(), params))
        }
        _ => None,
    }
}

/// True when a key is truthy in a `vars_prompt` entry: the key exists and is not `null` or false.
fn present(entry: &Node, key: &str) -> bool {
    playbook::key(entry, key).is_some_and(|(n, _)| !matches!(n.value, Value::Null | Value::Bool(false)))
}

#[allow(clippy::too_many_arguments)]
fn build(
    name: &str,
    kind: RunVarKind,
    val: Option<&Val>,
    default: Option<Json>,
    required: bool,
    extra_read_only: bool,
    role: Option<String>,
    description: Option<String>,
    file: &RelPath,
    line: Option<u32>,
) -> RunVar {
    let (var_type, hidden, template, nested) = match val {
        Some(v) => (v.var_type, v.hidden, v.template, v.nested),
        None => (VarType::Text, false, false, false),
    };
    let read_only = extra_read_only
        || hidden
        || template
        || nested
        || matches!(var_type, VarType::Object | VarType::Float)
        || name.starts_with("ansible_");
    RunVar {
        name: name.to_string(),
        var_type,
        value: val.and_then(|v| v.json.clone()),
        default,
        required,
        read_only,
        hidden,
        kind,
        role,
        description,
        file: Some(file.clone()),
        line,
        path: None,
        host_mark: None,
    }
}

/// The Run variables of the first play (10.12). `selected` are the selected hosts, for the host
/// mark (10.13).
pub fn run_vars(
    outline: &Outline,
    model: &FolderModel,
    files: &FileMap,
    inventory: &InventoryName,
    selected: &[HostName],
) -> Vec<RunVar> {
    let plays = playbook::plays(outline, files, model.max_yaml_depth);
    let Some(first) = plays.first() else { return Vec::new() };
    let text = files.get(&outline.playbook).and_then(|e| std::str::from_utf8(&e.bytes).ok()).unwrap_or("");
    let file = &outline.playbook;
    let mut vars: Vec<RunVar> = Vec::new();

    // `vars:` of the play.
    if let Some((node, _)) = playbook::key(first, "vars") {
        for (key, value) in node.as_map().unwrap_or(&[]) {
            let Some(name) = key.as_str() else { continue };
            let val = val_of(value);
            vars.push(build(
                name,
                RunVarKind::Play,
                Some(&val),
                None,
                false,
                false,
                None,
                comment_above(text, key.line),
                file,
                Some(key.line),
            ));
        }
    }

    // The entries of `vars_prompt`.
    if let Some((node, _)) = playbook::key(first, "vars_prompt") {
        for entry in node.as_seq().unwrap_or(&[]) {
            let Some((name_node, name_line)) = playbook::key(entry, "name") else { continue };
            let Some(name) = name_node.as_str() else { continue };
            let default = playbook::key(entry, "default").map(|(n, _)| val_of(n));
            // With `encrypt` or `confirm`, `-e` makes Ansible skip the prompt and give the clear value.
            let locked = present(entry, "encrypt") || present(entry, "confirm");
            let description = playbook::key(entry, "prompt").and_then(|(n, _)| n.as_str()).map(str::to_string);
            let default_json = default.as_ref().and_then(|v| v.json.clone());
            vars.push(build(
                name,
                RunVarKind::Prompt,
                default.as_ref(),
                default_json,
                false,
                locked,
                None,
                description.or_else(|| comment_above(text, name_line)),
                file,
                Some(name_line),
            ));
        }
    }

    // The required arguments of the roles of the play that have no value.
    let mut given: Vec<String> = vars.iter().map(|v| v.name.clone()).collect();
    if let Some((node, _)) = playbook::key(first, "roles") {
        for item in node.as_seq().unwrap_or(&[]) {
            let Some((role, params)) = role_entry(item) else { continue };
            given.extend(params);
            for set in outline.sets.iter().filter(|s| {
                s.role.as_deref() == Some(role.as_str())
                    && matches!(s.source, SetSource::RoleDefault | SetSource::RoleVars)
            }) {
                given.extend(set.variables.iter().map(|v| v.name.clone()));
            }
            for spec in argument_specs(files, model.max_yaml_depth, &role) {
                if !spec.required
                    || spec.default.is_some()
                    || given.contains(&spec.name)
                    || vars.iter().any(|v| v.name == spec.name)
                {
                    continue;
                }
                let (var_type, odd) = match spec.kind.as_deref() {
                    Some(t) => pupitre_type(t).unwrap_or((VarType::Text, true)),
                    None => (VarType::Text, false),
                };
                let probe = Val { json: None, var_type, hidden: false, template: false, nested: false };
                vars.push(build(
                    &spec.name,
                    RunVarKind::Spec,
                    Some(&probe),
                    spec.default.clone(),
                    spec.default.is_none(),
                    odd,
                    Some(role.clone()),
                    spec.description.clone(),
                    file,
                    None,
                ));
            }
        }
    }

    // The mark `-e`: the first selected host whose own layer also defines the name (10.13).
    if let Some(resolver) = Resolver::new(outline, model, files, inventory) {
        for var in &mut vars {
            for host in selected {
                let defs = resolver.inventory_defs(host, &var.name);
                if let Some(def) =
                    defs.iter().rev().find(|d| matches!(d.layer, Layer::InventoryHostVars | Layer::HostVars))
                {
                    var.host_mark = Some(HostMark { host: host.clone(), file: def.file.clone(), line: def.line });
                    break;
                }
            }
        }
    }
    for var in &mut vars {
        let path = super::write_target::run_var_path(outline, files, model.max_yaml_depth, var);
        var.path = path;
    }
    vars
}

/// One argument of `argument_specs`.
struct Argument {
    name: String,
    kind: Option<String>,
    required: bool,
    default: Option<Json>,
    description: Option<String>,
}

/// The arguments of the entry point `main` of a role, in the order of the file. The function reads
/// `meta/argument_specs.yml` (or `.yaml`). When the role has no such file, it reads the key
/// `argument_specs` of `meta/main.yml` (or `.yaml`) (10.12).
fn argument_specs(files: &FileMap, max_depth: usize, role: &str) -> Vec<Argument> {
    let mut out = Vec::new();
    for name in ["argument_specs.yml", "argument_specs.yaml", "main.yml", "main.yaml"] {
        let Ok(path) = RelPath::parse(&format!("roles/{role}/meta/{name}"), 16) else { continue };
        let Some(entry) = files.get(&path) else { continue };
        let Ok(text) = std::str::from_utf8(&entry.bytes) else { continue };
        let Ok(root) = yaml::read(text, max_depth) else { continue };
        let options = root
            .get("argument_specs")
            .and_then(|s| s.get("main"))
            .and_then(|m| m.get("options"))
            .and_then(Node::as_map);
        for (key, spec) in options.unwrap_or(&[]) {
            let Some(arg) = key.as_str() else { continue };
            let required = matches!(spec.get("required").map(|n| &n.value), Some(Value::Bool(true)));
            let default = spec.get("default").map(val_of).and_then(|v| v.json);
            let description = match spec.get("description").map(|n| &n.value) {
                Some(Value::Str(s)) => Some(s.clone()),
                Some(Value::Seq(items)) => {
                    Some(items.iter().filter_map(Node::as_str).collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty())
                }
                _ => None,
            };
            out.push(Argument {
                name: arg.to_string(),
                kind: spec.get("type").and_then(Node::as_str).map(str::to_string),
                required,
                default,
                description,
            });
        }
        break;
    }
    out
}
