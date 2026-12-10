// SPDX-License-Identifier: MIT OR Apache-2.0
//! `folder::read`: the files of a volume to the model of the folder (2.2 to 2.7, 2.30).

use std::collections::BTreeMap;

use crate::problem::Problem;
use crate::yaml::{self, Node, Value};

use super::builder::Parsed;
use super::classify::{
    HOSTS_FILE_NAMES, classify, extension, inventory_place, is_excluded, is_vault_lookalike, is_yaml_file,
};
use super::model::{
    CfgRow, FileClass, FileEntry, FileMap, FolderError, FolderLimits, FolderModel, HostsFormat, InventoryModel,
    InventoryName, PlaybookModel, RefusedFile, RelPath, RoleModel, VarsFileModel,
};
use super::refuse::{Refusal, bad_name, text_of, too_big, unreadable};
use super::{cfg, ini, vars, yaml_inventory};

/// What one hosts file gave.
struct HostsFile {
    path: RelPath,
    format: HostsFormat,
    parsed: Option<Parsed>,
}

/// What one inventory folder holds.
#[derive(Default)]
struct InventoryAcc {
    hosts_files: Vec<HostsFile>,
    group_vars: Vec<VarsFileModel>,
    host_vars: Vec<VarsFileModel>,
}

fn over(limit: &'static str, max: u64, found: u64) -> FolderError {
    FolderError::OverLimit { limit, max, found }
}

fn yaml_refusal(error: &yaml::YamlError) -> Refusal {
    Refusal::new(error.line, error.to_string())
}

/// Read a YAML file of the volume with the reader of 2.5.
fn read_yaml(text: &str, limits: &FolderLimits) -> Result<Node, Refusal> {
    let depth = usize::try_from(limits.max_yaml_depth).unwrap_or(usize::MAX);
    yaml::read(text, depth).map_err(|error| yaml_refusal(&error))
}

struct Collector {
    refused: BTreeMap<String, Vec<Problem>>,
    inventories: BTreeMap<InventoryName, InventoryAcc>,
    playbooks: Vec<PlaybookModel>,
    roles: BTreeMap<String, Vec<RelPath>>,
    cfg_rows: Vec<CfgRow>,
}

impl Collector {
    fn refuse(&mut self, problem: Problem) {
        self.refused.entry(problem.file.clone()).or_default().push(problem);
    }

    fn refuse_unreadable(&mut self, path: &RelPath, refusal: &Refusal) {
        self.refuse(unreadable(path.as_str(), refusal));
    }
}

/// Process one file: give it to the collector, or refuse it.
fn process(entry: &FileEntry, class: FileClass, files: &FileMap, limits: &FolderLimits, out: &mut Collector) {
    let layout = files.layout();
    let path = &entry.path;
    let segments: Vec<&str> = path.segments().collect();
    if segments.len() >= 3 && segments[0] == "roles" {
        out.roles.entry(segments[1].to_string()).or_default().push(path.clone());
    }
    let place = inventory_place(path, layout);
    let inventory = match &place {
        Some(place) => match &place.name {
            Some(name) => {
                out.inventories.entry(name.clone()).or_default();
                Some(name.clone())
            }
            None => {
                out.refuse(bad_name(path.as_str(), "The name of the inventory folder breaks the rule of 2.1."));
                return;
            }
        },
        None => None,
    };
    // A hosts file keeps its place in its inventory also when it is refused (2.7).
    let rest = place.as_ref().map(|p| p.rest.as_slice()).unwrap_or(&[]);
    let is_hosts_file_place = rest.len() == 1 && HOSTS_FILE_NAMES.contains(&rest[0].as_str());
    if is_hosts_file_place && let Some(acc) = inventory.as_ref().and_then(|name| out.inventories.get_mut(name)) {
        let format =
            if matches!(extension(path.file_name()), ".yml" | ".yaml") { HostsFormat::Yaml } else { HostsFormat::Ini };
        acc.hosts_files.push(HostsFile { path: path.clone(), format, parsed: None });
    }
    if path.depth() > usize::try_from(limits.max_file_depth).unwrap_or(usize::MAX) {
        out.refuse(bad_name(path.as_str(), "The path has more segments than limits.max_file_depth."));
        return;
    }
    let size = entry.bytes.len() as u64;
    if size > limits.max_file_bytes {
        out.refuse(too_big(path.as_str(), limits.max_file_bytes, size));
        return;
    }
    if is_vault_lookalike(&entry.bytes) {
        let title =
            "The file starts with $ANSIBLE_VAULT and holds a byte above 0x7F. ansible-core reads it as plain text.";
        out.refuse_unreadable(path, &Refusal::new(1, title));
        return;
    }
    let text = match text_of(&entry.bytes) {
        Ok(text) => text,
        Err(refusal) => {
            out.refuse_unreadable(path, &refusal);
            return;
        }
    };
    if class == FileClass::Vault && is_hosts_file_place {
        out.refuse_unreadable(path, &Refusal::new(1, "A hosts file is a vault file. Pupitre cannot read it."));
        return;
    }
    let tree = if is_yaml_file(path, class, layout) {
        match read_yaml(text, limits) {
            Ok(tree) => Some(tree),
            Err(refusal) => {
                out.refuse_unreadable(path, &refusal);
                return;
            }
        }
    } else {
        None
    };
    match class {
        FileClass::Inventory => {
            let Some(inventory) = inventory else { return };
            let parsed = match &tree {
                Some(tree) => yaml_inventory::parse(tree),
                None => ini::parse(text),
            };
            match parsed {
                Ok(parsed) => {
                    if let Some(file) = out.inventories.get_mut(&inventory).and_then(|acc| acc.hosts_files.last_mut()) {
                        file.parsed = Some(parsed);
                    }
                }
                Err(refusal) => out.refuse_unreadable(path, &refusal),
            }
        }
        FileClass::GroupVars | FileClass::HostVars | FileClass::Vault => {
            let is_group = rest.first().is_some_and(|s| s == "group_vars");
            let is_host = rest.first().is_some_and(|s| s == "host_vars");
            if let Some(inventory) = inventory
                && rest.len() >= 2
                && (is_group || is_host)
                && let Some(owner) = vars::owner(&rest[1..])
            {
                let vars = match &tree {
                    Some(tree) => match vars::read(tree) {
                        Ok(vars) => vars,
                        Err(refusal) => {
                            out.refuse_unreadable(path, &refusal);
                            return;
                        }
                    },
                    // A vault file: opaque, with no variable that the model knows (2.6).
                    None => Vec::new(),
                };
                let model = VarsFileModel { path: path.clone(), etag: entry.etag, owner, vars };
                if let Some(acc) = out.inventories.get_mut(&inventory) {
                    if is_group { acc.group_vars.push(model) } else { acc.host_vars.push(model) }
                }
            }
        }
        FileClass::Playbook => {
            if let Some(Node { value: Value::Seq(plays), .. }) = &tree {
                out.playbooks.push(PlaybookModel {
                    path: path.clone(),
                    etag: entry.etag,
                    plays: u32::try_from(plays.len()).unwrap_or(u32::MAX),
                });
            }
        }
        FileClass::AnsibleCfg => match cfg::parse(text) {
            Ok(rows) => out.cfg_rows = rows,
            Err(refusal) => out.refuse_unreadable(path, &refusal),
        },
        // A role file with a YAML extension passed the reader above. The other files have no model.
        FileClass::Role | FileClass::Template | FileClass::Other => {}
    }
}

/// Rule 2.7 for the names in `group_vars` and `host_vars`. ansible-core reads one name for a group or a host: it
/// takes the first of `<name>`, `<name>.yml`, `<name>.yaml` and `<name>.json`, and it reads a folder `<name>.yml`
/// for the name `<name>`. So two names for one group or host are refused, each of the two, and a folder with
/// a YAML extension is refused with its files. A refused file gives no variable to the model.
fn refuse_vars_names(entries: &[&FileEntry], layout: &super::model::Layout, out: &mut Collector) {
    // The names of an owner, with the paths of each name.
    let mut owners: BTreeMap<(InventoryName, bool, String), BTreeMap<String, Vec<&RelPath>>> = BTreeMap::new();
    let mut folders: Vec<&RelPath> = Vec::new();
    for entry in entries {
        let Some(place) = inventory_place(&entry.path, layout) else { continue };
        let Some(inventory) = place.name else { continue };
        let is_group = match place.rest.first().map(String::as_str) {
            Some("group_vars") => true,
            Some("host_vars") => false,
            _ => continue,
        };
        if place.rest.len() < 2 {
            continue;
        }
        if place.rest.len() >= 3 && !vars::folder_extension(&place.rest[1]).is_empty() {
            folders.push(&entry.path);
        }
        if let Some(owner) = vars::owner(&place.rest[1..]) {
            owners
                .entry((inventory, is_group, owner))
                .or_default()
                .entry(place.rest[1].clone())
                .or_default()
                .push(&entry.path);
        }
    }
    let mut refused: BTreeMap<&RelPath, &str> = BTreeMap::new();
    for path in folders {
        refused.insert(path, "A folder of group_vars or host_vars has a name that ends in .yml, .yaml or .json.");
    }
    for names in owners.values().filter(|names| names.len() > 1) {
        for path in names.values().flatten() {
            refused.entry(path).or_insert("Two names in group_vars or host_vars name one group or one host.");
        }
    }
    for (path, title) in refused {
        out.refuse_unreadable(path, &Refusal::new(1, title));
        for acc in out.inventories.values_mut() {
            acc.group_vars.retain(|file| &file.path != path);
            acc.host_vars.retain(|file| &file.path != path);
        }
    }
}

/// Read the files of a volume into the model of the folder (2.2 to 2.7, 2.30).
pub(crate) fn read(files: &FileMap, limits: &FolderLimits) -> Result<FolderModel, FolderError> {
    let layout = files.layout();
    let entries: Vec<&FileEntry> = files.iter().filter(|entry| !is_excluded(&entry.path, layout)).collect();
    if entries.len() as u64 > u64::from(limits.max_volume_files) {
        return Err(over("limits.max_volume_files", u64::from(limits.max_volume_files), entries.len() as u64));
    }
    let total: u64 = entries.iter().map(|e| e.bytes.len() as u64).sum();
    if total > limits.max_volume_bytes {
        return Err(over("limits.max_volume_bytes", limits.max_volume_bytes, total));
    }
    let mut out = Collector {
        refused: BTreeMap::new(),
        inventories: BTreeMap::new(),
        playbooks: Vec::new(),
        roles: BTreeMap::new(),
        cfg_rows: Vec::new(),
    };
    for entry in &entries {
        let class = classify(&entry.path, &entry.bytes, layout);
        process(entry, class, files, limits, &mut out);
    }
    refuse_vars_names(&entries, layout, &mut out);
    let mut inventories = Vec::with_capacity(out.inventories.len());
    let acc_map = std::mem::take(&mut out.inventories);
    for (name, acc) in acc_map {
        let InventoryAcc { mut hosts_files, group_vars, host_vars } = acc;
        let (hosts_file, format, parsed) = if hosts_files.len() == 1 {
            let one = hosts_files.remove(0);
            (Some(one.path), Some(one.format), one.parsed)
        } else {
            for file in &hosts_files {
                let refusal = Refusal::new(1, "The inventory has more than one hosts file.");
                out.refuse_unreadable(&file.path, &refusal);
            }
            (None, None, None)
        };
        let (hosts, groups) = match parsed {
            Some(parsed) => (parsed.hosts, parsed.groups),
            None => (Vec::new(), Vec::new()),
        };
        if hosts.len() as u64 > u64::from(limits.max_hosts_per_inventory) {
            return Err(over(
                "limits.max_hosts_per_inventory",
                u64::from(limits.max_hosts_per_inventory),
                hosts.len() as u64,
            ));
        }
        inventories.push(InventoryModel { name, hosts_file, format, hosts, groups, group_vars, host_vars });
    }
    if inventories.len() as u64 > u64::from(limits.max_inventories) {
        return Err(over("limits.max_inventories", u64::from(limits.max_inventories), inventories.len() as u64));
    }
    if out.playbooks.len() as u64 > u64::from(limits.max_playbooks) {
        return Err(over("limits.max_playbooks", u64::from(limits.max_playbooks), out.playbooks.len() as u64));
    }
    let roles = out.roles.into_iter().map(|(name, files)| RoleModel { name, files }).collect();
    let refused = out
        .refused
        .into_iter()
        .map(|(path, mut problems)| {
            problems.sort_by_key(|p| p.line);
            RefusedFile { path, problems, stale: false }
        })
        .collect();
    let max_yaml_depth = usize::try_from(limits.max_yaml_depth).unwrap_or(usize::MAX);
    Ok(FolderModel { inventories, playbooks: out.playbooks, roles, ansible_cfg: out.cfg_rows, refused, max_yaml_depth })
}
