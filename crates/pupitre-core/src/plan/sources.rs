// SPDX-License-Identifier: MIT OR Apache-2.0
//! The sources of a value (10.13): the layers of Ansible for one variable on one host.
//!
//! The order is the order of `VariableManager.get_vars` of ansible-core 2.19 to 2.21, as 10.13 lists
//! it. Pupitre reads the `group_vars` and the `host_vars` of the folder of the inventory only (2.2).
//!
//! - The layers of the inventory come from the folder model: the hosts file, `group_vars` and
//!   `host_vars`. The groups of a host are in the order of `sort_groups`: the depth, then
//!   `ansible_group_priority`, then the name. The last group wins.
//! - The layers of the code come from the sets of variables of the outline (10.8). The outline
//!   gives each step the ids of the sets that it sees, in the order from the play to the step. Two
//!   sets of one layer give the win to the later one.
//! - The Run variables are the strongest layer (`-e`).
//!
//! `hash_behaviour = replace` (4.12) applies: a layer never merges with another, so the winner is
//! the whole value.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use super::types::{ChainItem, Layer, Outline, SetSource, SetValue, Source, ValueKind, VarSet, VarType};
use super::value::{FileIndex, Val, val_of};
use crate::folder::model::{
    FileMap, FolderModel, GroupModel, HostModel, HostName, InventoryModel, InventoryName, RelPath, VarModel,
    VarsFileModel,
};
use crate::json::Json;
use crate::yaml;

/// A definition of a name in one layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Def {
    /// The layer.
    pub layer: Layer,
    /// The file.
    pub file: RelPath,
    /// The line of the name.
    pub line: u32,
    /// The value.
    pub val: Val,
    /// The group of a layer of a group.
    pub group: Option<String>,
    /// The role of a set of a role.
    pub role: Option<String>,
}

impl Def {
    /// The item of a chain (10.13).
    pub fn chain_item(&self) -> ChainItem {
        ChainItem { layer: self.layer, file: self.file.clone(), line: self.line, value: self.val.json.clone() }
    }
}

/// The layer of a set of the outline.
pub fn layer_of(source: SetSource) -> Layer {
    match source {
        SetSource::PlayVars => Layer::PlayVars,
        SetSource::VarsFile => Layer::PlayVarsFiles,
        SetSource::IncludeVars => Layer::IncludeVars,
        SetSource::RoleDefault => Layer::RoleDefaults,
        SetSource::RoleVars => Layer::RoleVars,
        SetSource::BlockVars | SetSource::TaskVars => Layer::BlockTaskVars,
        SetSource::RoleParam => Layer::RoleParams,
        SetSource::IncludeParam => Layer::IncludeParams,
    }
}

/// The text of a float in the form of 5.3. A text that is not a number stays as it is.
fn float_wire_text(text: &str) -> String {
    match text.trim().parse::<f64>() {
        Ok(f) => crate::yaml::float_text(f),
        Err(_) => text.to_string(),
    }
}

/// The value of a variable of a set when the file gives no tree: the member `value` of the outline.
fn fallback(value: &SetValue) -> Val {
    let text = value.text.clone();
    let scalar =
        |var_type: VarType, json: Option<Json>| Val { json, var_type, hidden: false, template: false, nested: false };
    match value.kind {
        ValueKind::Text => scalar(VarType::Text, text.map(Json::Str)),
        ValueKind::Integer => scalar(VarType::Integer, text.and_then(|t| t.parse::<i64>().ok()).map(Json::Int)),
        // The helper writes a float as Python does (`1e+16`). The wire form is the form of 5.3.
        ValueKind::Float => scalar(VarType::Float, text.map(|t| Json::Str(float_wire_text(&t)))),
        ValueKind::Boolean => scalar(
            VarType::Boolean,
            text.and_then(|t| match t.to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" => Some(Json::Bool(true)),
                "false" | "no" | "off" => Some(Json::Bool(false)),
                _ => None,
            }),
        ),
        ValueKind::Null => scalar(VarType::Text, Some(Json::Null)),
        ValueKind::Template => Val { template: true, ..scalar(VarType::Text, text.map(Json::Str)) },
        ValueKind::Object => scalar(VarType::Object, None),
        ValueKind::List => scalar(VarType::List, None),
        ValueKind::Encrypted => Val { hidden: true, ..scalar(VarType::Text, None) },
    }
}

/// The resolver of the layers for one inventory and one outline.
pub struct Resolver<'a> {
    outline: &'a Outline,
    inventory: &'a InventoryModel,
    files: &'a FileMap,
    max_yaml_depth: usize,
    sets: HashMap<u32, &'a VarSet>,
    parsed: RefCell<HashMap<RelPath, Option<Rc<FileIndex>>>>,
    depth: HashMap<String, u32>,
    parents: HashMap<String, Vec<String>>,
    inventory_dir: String,
}

impl<'a> Resolver<'a> {
    /// The resolver of an inventory. `None` when the folder has no such inventory.
    pub fn new(
        outline: &'a Outline,
        model: &'a FolderModel,
        files: &'a FileMap,
        inventory: &InventoryName,
    ) -> Option<Resolver<'a>> {
        let inv = model.inventories.iter().find(|i| &i.name == inventory)?;
        let mut parents: HashMap<String, Vec<String>> = HashMap::new();
        for group in &inv.groups {
            for child in &group.children {
                parents.entry(child.as_str().to_string()).or_default().push(group.name.as_str().to_string());
            }
        }
        let mut depth: HashMap<String, u32> = HashMap::new();
        // The depth of a group is the longest chain of parents up to `all` (`Group.depth`).
        let by_name: HashMap<&str, &GroupModel> = inv.groups.iter().map(|g| (g.name.as_str(), g)).collect();
        let mut stack: Vec<(&str, u32)> = vec![("all", 0)];
        while let Some((name, d)) = stack.pop() {
            if d > 256 || depth.get(name).is_some_and(|known| *known >= d) {
                continue;
            }
            depth.insert(name.to_string(), d);
            if let Some(group) = by_name.get(name) {
                for child in &group.children {
                    stack.push((child.as_str(), d + 1));
                }
            }
        }
        // The folder of the inventory is the folder of its hosts file. An inventory with no hosts
        // file has no host, so its folder does not matter.
        let inventory_dir = inv
            .hosts_file
            .as_ref()
            .and_then(|f| f.as_str().rsplit_once('/').map(|(dir, _)| dir.to_string()))
            .unwrap_or_else(|| format!("{}/{}", files.layout().inventories_dir.as_str(), inventory.as_str()));
        Some(Resolver {
            outline,
            inventory: inv,
            files,
            max_yaml_depth: model.max_yaml_depth,
            sets: outline.sets.iter().map(|s| (s.id, s)).collect(),
            parsed: RefCell::new(HashMap::new()),
            depth,
            parents,
            inventory_dir,
        })
    }

    /// `limits.max_yaml_depth` (7.10): the bound of each YAML file that the resolver reads.
    pub fn max_yaml_depth(&self) -> usize {
        self.max_yaml_depth
    }

    /// The inventory of the resolver.
    pub fn inventory(&self) -> &'a InventoryModel {
        self.inventory
    }

    /// The outline of the resolver.
    pub fn outline(&self) -> &'a Outline {
        self.outline
    }

    /// The host of the inventory.
    pub fn host(&self, name: &HostName) -> Option<&'a HostModel> {
        self.inventory.hosts.iter().find(|h| &h.name == name)
    }

    fn group(&self, name: &str) -> Option<&'a GroupModel> {
        self.inventory.groups.iter().find(|g| g.name.as_str() == name)
    }

    fn priority(group: &GroupModel) -> i64 {
        let Some(var) = group.vars.iter().find(|v| v.name == "ansible_group_priority") else { return 1 };
        match &var.value.value {
            yaml::Value::Int(i) => i64::try_from(*i).unwrap_or(1),
            yaml::Value::Str(s) => s.trim().parse().unwrap_or(1),
            _ => 1,
        }
    }

    /// The groups of a host without `all`, in the order of `sort_groups`: the weakest first. The
    /// groups are the direct groups of the host and all their ancestors.
    pub fn host_groups(&self, host: &HostName) -> Vec<&'a GroupModel> {
        let Some(model) = self.host(host) else { return Vec::new() };
        let mut names: BTreeSet<String> = BTreeSet::new();
        let mut stack: Vec<String> = model.groups.iter().map(|g| g.as_str().to_string()).collect();
        while let Some(name) = stack.pop() {
            if name == "all" || !names.insert(name.clone()) {
                continue;
            }
            if let Some(up) = self.parents.get(&name) {
                stack.extend(up.iter().cloned());
            }
        }
        let mut groups: Vec<&GroupModel> = names.iter().filter_map(|n| self.group(n)).collect();
        groups.sort_by(|a, b| {
            let da = self.depth.get(a.name.as_str()).copied().unwrap_or(1);
            let db = self.depth.get(b.name.as_str()).copied().unwrap_or(1);
            (da, Self::priority(a), a.name.as_str()).cmp(&(db, Self::priority(b), b.name.as_str()))
        });
        groups
    }

    fn index_of(&self, path: &RelPath) -> Option<Rc<FileIndex>> {
        if let Some(found) = self.parsed.borrow().get(path) {
            return found.clone();
        }
        let tree = self
            .files
            .get(path)
            .and_then(|e| std::str::from_utf8(&e.bytes).ok().map(str::to_string))
            .and_then(|text| yaml::read(&text, self.max_yaml_depth).ok());
        let index = tree.map(|t| Rc::new(FileIndex::of(&t)));
        self.parsed.borrow_mut().insert(path.clone(), index.clone());
        index
    }

    fn rel(&self, text: &str) -> Option<RelPath> {
        RelPath::parse(text, 64).ok()
    }

    /// The files of a vars folder for one owner, in the order that Ansible loads them: the first
    /// of `<owner>` (a file or a folder), `<owner>.yml`, `<owner>.yaml` and `<owner>.json` wins,
    /// and the files of a folder come in the order of their names.
    fn vars_files(&self, files: &'a [VarsFileModel], folder: &str, owner: &str) -> Vec<&'a VarsFileModel> {
        let prefix = format!("{}/{folder}/", self.inventory_dir);
        let mut candidates: Vec<(usize, Vec<String>, &VarsFileModel)> = Vec::new();
        for file in files.iter().filter(|f| f.owner == owner) {
            let Some(rest) = file.path.as_str().strip_prefix(&prefix) else { continue };
            let segments: Vec<String> = rest.split('/').map(str::to_string).collect();
            let rank = if segments.len() > 1 {
                0
            } else {
                let name = &segments[0];
                [("", 0), (".yml", 1), (".yaml", 2), (".json", 3)]
                    .iter()
                    .find(|(ext, _)| *name == format!("{owner}{ext}"))
                    .map_or(4, |(_, r)| *r)
            };
            candidates.push((rank, segments, file));
        }
        let Some(best) = candidates.iter().map(|c| c.0).min() else { return Vec::new() };
        let mut chosen: Vec<_> = candidates.into_iter().filter(|c| c.0 == best).collect();
        chosen.sort_by(|a, b| a.1.cmp(&b.1));
        chosen.into_iter().map(|c| c.2).collect()
    }

    fn var_def(layer: Layer, file: &RelPath, var: &VarModel, group: Option<&str>) -> Def {
        Def {
            layer,
            file: file.clone(),
            line: var.line,
            val: val_of(&var.value),
            group: group.map(str::to_string),
            role: None,
        }
    }

    /// The files of `group_vars` that Ansible loads for a group, in order.
    pub fn group_files(&self, group: &str) -> Vec<&'a VarsFileModel> {
        self.vars_files(&self.inventory.group_vars, "group_vars", group)
    }

    /// The files of `host_vars` that Ansible loads for a host, in order.
    pub fn host_files(&self, host: &HostName) -> Vec<&'a VarsFileModel> {
        self.vars_files(&self.inventory.host_vars, "host_vars", host.as_str())
    }

    /// The definitions of `name` in the layers of the inventory (10.13, layers 2 to 6), the weakest
    /// first.
    pub fn inventory_defs(&self, host: &HostName, name: &str) -> Vec<Def> {
        let mut out = Vec::new();
        let Some(model) = self.host(host) else { return out };
        let hosts_file = self.inventory.hosts_file.clone();
        let groups = self.host_groups(host);
        let all = self.group("all");
        // The variables of the groups in the hosts file: `all` first, then the other groups.
        if let Some(file) = &hosts_file {
            for group in all.into_iter().chain(groups.iter().copied()) {
                for var in group.vars.iter().filter(|v| v.name == name) {
                    out.push(Self::var_def(Layer::InventoryGroupVars, file, var, Some(group.name.as_str())));
                }
            }
        }
        for file in self.vars_files(&self.inventory.group_vars, "group_vars", "all") {
            for var in file.vars.iter().filter(|v| v.name == name) {
                out.push(Self::var_def(Layer::GroupVarsAll, &file.path, var, Some("all")));
            }
        }
        for group in &groups {
            for file in self.vars_files(&self.inventory.group_vars, "group_vars", group.name.as_str()) {
                for var in file.vars.iter().filter(|v| v.name == name) {
                    out.push(Self::var_def(Layer::GroupVars, &file.path, var, Some(group.name.as_str())));
                }
            }
        }
        if let Some(file) = &hosts_file {
            for var in model.vars.iter().filter(|v| v.name == name) {
                out.push(Self::var_def(Layer::InventoryHostVars, file, var, None));
            }
        }
        for file in self.vars_files(&self.inventory.host_vars, "host_vars", host.as_str()) {
            for var in file.vars.iter().filter(|v| v.name == name) {
                out.push(Self::var_def(Layer::HostVars, &file.path, var, None));
            }
        }
        out
    }

    /// Each name that a layer of the inventory defines for the host.
    pub fn inventory_names(&self, host: &HostName) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        let Some(model) = self.host(host) else { return names };
        let groups = self.host_groups(host);
        for group in self.group("all").into_iter().chain(groups.iter().copied()) {
            names.extend(group.vars.iter().map(|v| v.name.clone()));
        }
        let mut owners: Vec<(&str, &str, &'a [VarsFileModel])> =
            vec![("group_vars", "all", &self.inventory.group_vars)];
        owners.extend(groups.iter().map(|g| ("group_vars", g.name.as_str(), &self.inventory.group_vars[..])));
        owners.push(("host_vars", host.as_str(), &self.inventory.host_vars));
        for (folder, owner, list) in owners {
            for file in self.vars_files(list, folder, owner) {
                names.extend(file.vars.iter().map(|v| v.name.clone()));
            }
        }
        names.extend(model.vars.iter().map(|v| v.name.clone()));
        names
    }

    /// The definitions of `name` in the sets with these ids, in the order of the ids.
    pub fn set_defs(&self, ids: &[u32], name: &str) -> Vec<Def> {
        let mut out = Vec::new();
        for id in ids {
            let Some(set) = self.sets.get(id) else { continue };
            let Some(file) = self.rel(&set.file) else { continue };
            for var in set.variables.iter().filter(|v| v.name == name) {
                let val = self
                    .index_of(&file)
                    .and_then(|index| index.get(var.line, &var.name).cloned())
                    .unwrap_or_else(|| fallback(&var.value));
                out.push(Def {
                    layer: layer_of(set.source),
                    file: file.clone(),
                    line: var.line,
                    val,
                    group: None,
                    role: set.role.clone(),
                });
            }
        }
        out
    }

    /// The ids of the sets of role defaults, in the order of the outline.
    pub fn role_default_sets(&self) -> Vec<u32> {
        self.outline.sets.iter().filter(|s| s.source == SetSource::RoleDefault).map(|s| s.id).collect()
    }

    /// All the definitions of `name` for a host and the sets that a step or a play sees, the
    /// weakest first (10.13). A later definition of the same layer wins over an earlier one.
    pub fn defs(&self, host: &HostName, sets: &[u32], name: &str) -> Vec<Def> {
        let mut combined: Vec<Def> = self.inventory_defs(host, name);
        combined.extend(self.set_defs(sets, name));
        // A stable sort keeps the order inside a layer: the order of the sets of the outline.
        combined.sort_by_key(|d| d.layer);
        combined
    }

    /// The chain of `name` on a host for a step: each layer that defines the name, the winner
    /// first (10.13). `extra` is true when the run passes `name` with `-e`: then the layer
    /// `extra_vars` is the winner, with the place and the value of the Run variable.
    pub fn chain(&self, host: &HostName, sets: &[u32], name: &str, extra: Option<&Def>) -> Vec<ChainItem> {
        let mut defs = self.defs(host, sets, name);
        if let Some(extra) = extra {
            defs.push(extra.clone());
        }
        defs.iter().rev().map(Def::chain_item).collect()
    }

    /// The source of a name for a step on a host (10.13). `play` and `step` are indexes in the
    /// outline. A name that no layer defines is a fact, a registered value, a loop variable, a
    /// name of Ansible, unknown or undefined.
    pub fn source_of(&self, play: usize, step: usize, host: &HostName, name: &str, extra: Option<&Def>) -> Source {
        let Some(p) = self.outline.plays.get(play) else { return Source::Undefined };
        let Some(s) = p.steps.iter().chain(&p.handlers).nth(step) else { return Source::Undefined };
        let defs = self.defs(host, &s.sets, name);
        let winner = extra.map(|d| d.layer).or_else(|| defs.last().map(|d| d.layer));
        // The code can define the name: a loop variable of this step, or a `register` or a
        // `set_fact` of an earlier step. They win over each layer but the parameters and `-e`.
        let strong = matches!(winner, Some(Layer::RoleParams | Layer::IncludeParams | Layer::ExtraVars));
        if !strong {
            use super::types::DefineHow;
            if s.defines.iter().any(|d| d.name == name && d.how == DefineHow::LoopVar) {
                return Source::Loop;
            }
            for earlier in p.steps.iter().chain(&p.handlers).take(step) {
                if let Some(d) = earlier.defines.iter().find(|d| d.name == name) {
                    return match d.how {
                        DefineHow::Register => Source::Registered,
                        DefineHow::SetFact => Source::Fact,
                        DefineHow::LoopVar => continue,
                    };
                }
            }
        }
        if let Some(layer) = winner {
            return Source::Layer(layer);
        }
        if self.outline.reserved.iter().any(|r| r == name) {
            return Source::Ansible;
        }
        if name.starts_with("ansible_") && p.facts != super::types::FactsMode::No {
            return Source::Fact;
        }
        if !s.unknown.is_empty() {
            return Source::Unknown;
        }
        Source::Undefined
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p10_13_each_set_source_has_its_layer() {
        assert_eq!(layer_of(SetSource::RoleDefault), Layer::RoleDefaults);
        assert_eq!(layer_of(SetSource::PlayVars), Layer::PlayVars);
        assert_eq!(layer_of(SetSource::VarsFile), Layer::PlayVarsFiles);
        assert_eq!(layer_of(SetSource::RoleVars), Layer::RoleVars);
        assert_eq!(layer_of(SetSource::BlockVars), Layer::BlockTaskVars);
        assert_eq!(layer_of(SetSource::TaskVars), Layer::BlockTaskVars);
        assert_eq!(layer_of(SetSource::IncludeVars), Layer::IncludeVars);
        assert_eq!(layer_of(SetSource::RoleParam), Layer::RoleParams);
        assert_eq!(layer_of(SetSource::IncludeParam), Layer::IncludeParams);
    }

    /// 5.3: the float text of the helper (Python form) goes out in the form of 5.3.
    #[test]
    fn p5_3_the_float_text_of_the_outline_has_the_wire_form() {
        for (python, wire) in [
            ("0.5", "0.5"),
            ("1e+16", "1e16"),
            ("1e-05", "1e-5"),
            ("1000.0", "1000.0"),
            ("inf", ".inf"),
            ("-inf", "-.inf"),
            ("nan", ".nan"),
            ("not a number", "not a number"),
        ] {
            assert_eq!(float_wire_text(python), wire, "{python}");
        }
    }
}
