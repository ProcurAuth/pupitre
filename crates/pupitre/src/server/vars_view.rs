// SPDX-License-Identifier: MIT OR Apache-2.0
//! The vars view of a file (5.14): for one host, each variable of a file of `group_vars` or
//! `host_vars`, with the layer that wins (10.13).
//!
//! The view reads the layers that the folder of the inventory holds: the group variables of the
//! hosts file, `group_vars/all`, `group_vars/<group>`, the host variables of the hosts file and
//! `host_vars/<host>`. The layers of the playbook and of the run are the work of the plan:
//! this view does not list them.

use pupitre_core::folder::model::{FolderModel, HostName, InventoryModel, InventoryName, RelPath, VarModel};
use pupitre_core::json::Json;
use pupitre_core::plan::types::{Layer, VarType};
use pupitre_core::plan::value::val_of;
use pupitre_core::yaml::{Node, Value};

/// One layer that defines a name for the host, with the place of the definition.
struct Definition {
    layer: Layer,
    file: String,
    line: u32,
}

fn type_of(node: &Node) -> VarType {
    match &node.value {
        Value::Bool(_) => VarType::Boolean,
        Value::Int(_) => VarType::Integer,
        Value::Float(_) => VarType::Float,
        Value::Seq(_) => VarType::List,
        Value::Map(_) => VarType::Object,
        _ => VarType::Text,
    }
}

/// The groups of a host and their ancestors, from the weakest to the strongest: by depth, then by
/// `ansible_group_priority`, then by name (10.13). The group `all` is not in the list.
fn ordered_groups(inventory: &InventoryModel, host: &HostName) -> Vec<String> {
    let Some(h) = inventory.hosts.iter().find(|h| h.name == *host) else { return Vec::new() };
    let parents = |g: &str| -> Vec<String> {
        inventory
            .groups
            .iter()
            .filter(|p| p.children.iter().any(|c| c.as_str() == g))
            .map(|p| p.name.as_str().to_string())
            .collect()
    };
    fn depth(g: &str, parents: &dyn Fn(&str) -> Vec<String>, seen: &mut Vec<String>) -> usize {
        if seen.iter().any(|s| s == g) {
            return 1;
        }
        seen.push(g.to_string());
        let d = 1 + parents(g).iter().filter(|p| *p != "all").map(|p| depth(p, parents, seen)).max().unwrap_or(0);
        seen.pop();
        d
    }
    let mut all: Vec<String> = Vec::new();
    let mut stack: Vec<String> = h.groups.iter().map(|g| g.as_str().to_string()).collect();
    while let Some(g) = stack.pop() {
        if g == "all" || all.contains(&g) {
            continue;
        }
        stack.extend(parents(&g));
        all.push(g);
    }
    let priority = |g: &str| -> i128 {
        let from_hosts = inventory
            .groups
            .iter()
            .find(|x| x.name.as_str() == g)
            .and_then(|x| x.vars.iter().find(|v| v.name == "ansible_group_priority"));
        let from_file = inventory
            .group_vars
            .iter()
            .find(|f| f.owner == g)
            .and_then(|f| f.vars.iter().find(|v| v.name == "ansible_group_priority"));
        match from_file.or(from_hosts).map(|v| &v.value.value) {
            Some(Value::Int(n)) => *n,
            _ => 1,
        }
    };
    let mut keyed: Vec<(usize, i128, String)> = all
        .into_iter()
        .map(|g| {
            let d = depth(&g, &parents, &mut Vec::new());
            let p = priority(&g);
            (d, p, g)
        })
        .collect();
    keyed.sort();
    keyed.into_iter().map(|(_, _, g)| g).collect()
}

/// The layers that define `name` for `host`, weakest first.
fn chain(inventory: &InventoryModel, host: &HostName, name: &str) -> Vec<Definition> {
    let groups = ordered_groups(inventory, host);
    let hosts_file = inventory.hosts_file.as_ref().map(RelPath::as_str).unwrap_or_default().to_string();
    let mut out = Vec::new();
    let find = |vars: &[VarModel]| vars.iter().find(|v| v.name == name).map(|v| v.line);
    for g in &groups {
        if let Some(gm) = inventory.groups.iter().find(|x| x.name.as_str() == g)
            && let Some(line) = find(&gm.vars)
        {
            out.push(Definition { layer: Layer::InventoryGroupVars, file: hosts_file.clone(), line });
        }
    }
    for f in inventory.group_vars.iter().filter(|f| f.owner == "all") {
        if let Some(line) = find(&f.vars) {
            out.push(Definition { layer: Layer::GroupVarsAll, file: f.path.as_str().to_string(), line });
        }
    }
    for g in &groups {
        for f in inventory.group_vars.iter().filter(|f| f.owner == *g) {
            if let Some(line) = find(&f.vars) {
                out.push(Definition { layer: Layer::GroupVars, file: f.path.as_str().to_string(), line });
            }
        }
    }
    if let Some(h) = inventory.hosts.iter().find(|h| h.name == *host)
        && let Some(line) = find(&h.vars)
    {
        out.push(Definition { layer: Layer::InventoryHostVars, file: hosts_file, line });
    }
    for f in inventory.host_vars.iter().filter(|f| f.owner == host.as_str()) {
        if let Some(line) = find(&f.vars) {
            out.push(Definition { layer: Layer::HostVars, file: f.path.as_str().to_string(), line });
        }
    }
    out
}

/// The vars view of the file `path` for `host` of `inventory`, or `None` when the file holds no
/// variables of a layer (a file of another class).
pub fn vars_view(model: &FolderModel, inventory: &InventoryName, host: &HostName, path: &RelPath) -> Option<Json> {
    let inv = model.inventories.iter().find(|i| i.name == *inventory)?;
    let (file, layer) = if let Some(f) = inv.group_vars.iter().find(|f| f.path == *path) {
        (f, if f.owner == "all" { Layer::GroupVarsAll } else { Layer::GroupVars })
    } else {
        (inv.host_vars.iter().find(|f| f.path == *path)?, Layer::HostVars)
    };
    let mut items = Vec::new();
    for var in &file.vars {
        let definitions = chain(inv, host, &var.name);
        let winner = definitions.last();
        let wins = winner.is_some_and(|w| w.file == path.as_str() && w.line == var.line);
        let hidden = matches!(var.value.value, Value::Vault(_));
        let shadowed_by = match winner {
            Some(w) if !wins => Json::object([
                ("file", Json::str(w.file.clone())),
                ("line", Json::Int(i64::from(w.line))),
                ("layer", Json::str(w.layer.name())),
            ]),
            _ => Json::Null,
        };
        items.push(Json::object([
            ("name", Json::str(var.name.clone())),
            ("line", Json::Int(i64::from(var.line))),
            ("type", Json::str(type_of(&var.value).name())),
            // A float goes as the text of its scalar, with `type` `float` (5.3, 2.10).
            ("value", if hidden { Json::Null } else { val_of(&var.value).json.unwrap_or(Json::Null) }),
            ("hidden", Json::Bool(hidden)),
            ("wins", Json::Bool(wins)),
            ("layer", Json::str(layer.name())),
            ("shadowed_by", shadowed_by),
        ]));
    }
    Some(Json::object([("host", Json::str(host.as_str())), ("items", Json::Arr(items))]))
}
