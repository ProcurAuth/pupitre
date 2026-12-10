// SPDX-License-Identifier: MIT OR Apache-2.0
//! The analysis of the safe subset (part 9). It finds the files of the Ansible folder
//! that are outside the closed, safe subset of Ansible, and it gives the data of the Rules page.
//!
//! | File | Content |
//! | --- | --- |
//! | `rule.rs` | The table of 9.3 and the problem of one rule |
//! | `lists.rs` | The forbidden keywords (9.4), the refused variables (9.5) and the reserved names (9.10) |
//! | `code.rs` | The walk over the plays, the tasks, the roles and the files that they name |
//! | `scan.rs`, `lexer.rs` | The reader of the expressions (rules A6, A7 and A15) |
//! | `args.rs` | The arguments of a module, also in the form `k=v` |
//! | `page.rs` | The data of the Rules page (9.14) |
//! | `plugin_dirs.rs` | The folder names that rule `F6` refuses as code folders (9.11) |
//!
//! The analysis is incomplete by design. It finds mistakes and slows an attacker, but it does not stop
//! an author who wants to run code (9.1, 7.13). The real barriers are the sandbox, the broker and the
//! signer.
//!
//! # What the analysis gives
//!
//! [`analyse`] gives the problems of the rules `A1` to `A17` and of the rule `F6`. The rules `F3`, `F4` and `F5` come
//! from `folder::read`, and the rules `F1` and `F2` come from the scan of the folder on disk (2.17). The
//! caller joins the three lists. The rule `A17` uses `runner.forks` (6.12), which is `AnalysisConfig::max_forks`.

mod args;
mod code;
mod lexer;
mod lists;
mod page;
mod plugin_dirs;
mod rule;
mod scan;

use std::collections::{BTreeMap, BTreeSet};

use crate::folder::model::{FileClass, FileEntry, FileMap, FolderLimits, FolderModel, Layout, RelPath, VarModel};
use crate::problem::Problem;

use code::{Ctx, Item, Kind, Setup, Walk};

pub use lists::{
    ANSIBLE_CONNECTION, FORBIDDEN_KEYWORDS, ForbiddenKeyword, PUPITRE_VARIABLES, PupitreVariable, REFUSED_VARIABLES,
    RefusedVariable, is_protected_name,
};
pub use page::rules_page;
pub use plugin_dirs::{EXTRA_CODE_DIRS, PLUGIN_LOADER_DIRS, is_code_folder_name};
pub use rule::Rule;

/// The configuration of the analysis: the two closed lists of 6.13, the role depth of 6.14 and the forks of 6.12.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisConfig {
    /// `playbooks.modules` (9.6).
    pub modules: Vec<String>,
    /// `playbooks.lookups` (9.6).
    pub lookups: Vec<String>,
    /// `limits.max_role_depth` (9.15).
    pub max_role_depth: u32,
    /// `runner.forks` (6.12): the largest value of `forks` that `ansible.cfg` may set (A17, 4.12).
    pub max_forks: u32,
}

/// The result of the analysis: the problems of each file (9.12). A file with a problem is a
/// refused file (2.7). A file with no problem has no entry.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Analysis {
    /// The problems, by path, in the order of the lines.
    pub problems: BTreeMap<RelPath, Vec<Problem>>,
}

/// Run the checks of part 9 on the files of a volume (9.1, 9.13). The function reads no file
/// and gives the same result for the same input. The rule `A17` uses `config.max_forks`.
pub fn analyse(files: &FileMap, config: &AnalysisConfig, limits: &FolderLimits) -> Analysis {
    run(files, config, limits)
}

fn is_excluded(path: &RelPath, layout: &Layout) -> bool {
    layout.excluded_dirs.iter().any(|dir| path.is_under(dir))
}

/// True when the file is a YAML file of an inventory folder (2.3). A file directly in `group_vars` or
/// `host_vars` is YAML with each name: its name is the full name of a group or a host (2.2).
fn is_inventory_yaml(path: &RelPath, layout: &Layout) -> bool {
    if crate::folder::classify::is_direct_vars_file(path, layout) {
        return true;
    }
    let name = path.file_name();
    match name.rsplit_once('.') {
        Some((_, ext)) => matches!(ext, "yml" | "yaml" | "json"),
        None => true,
    }
}

fn is_yaml_file(path: &str) -> bool {
    path.ends_with(".yml") || path.ends_with(".yaml") || path.ends_with(".json")
}

/// Rule `F6` (9.11): a file in a code folder, in a variables folder or a `roles` folder below the playbooks
/// folder, a `.py` file below the playbooks folder, or a code file of a role that has no YAML extension.
fn in_code_folder(path: &RelPath, layout: &Layout) -> bool {
    let segments: Vec<&str> = path.segments().collect();
    let folders = &segments[..segments.len() - 1];
    if folders.iter().any(|s| is_code_folder_name(s)) {
        return true;
    }
    // ansible-core reads a role file with no extension, for example `tasks/main` (9.11).
    if segments.len() >= 4
        && segments[0] == "roles"
        && matches!(segments[2], "tasks" | "handlers" | "vars" | "defaults" | "meta")
        && !is_yaml_file(path.as_str())
    {
        return true;
    }
    if path.is_under(&layout.playbooks_dir) {
        let below = layout.playbooks_dir.depth();
        // ansible-core runs a local task with the folder of the playbook as the working directory. A Python
        // program that starts with no file name imports a module from that folder, at any depth (9.11).
        if path.file_name().ends_with(".py") {
            return true;
        }
        // ansible-core reads `<playbook folder>/roles/<name>` before the roles folder (9.11).
        return folders.iter().skip(below).any(|s| matches!(*s, "group_vars" | "host_vars" | "roles"));
    }
    false
}

/// True when a vault file is code that ansible-core reads: a task file, a handler file, `meta/main.yml` and
/// `meta/argument_specs.yml` of a role, or a template (9.9). The path gives the kind: the bytes of a vault file are opaque.
fn is_vault_code(path: &RelPath, layout: &Layout) -> bool {
    match crate::folder::classify(path, b"", layout) {
        FileClass::Template => true,
        FileClass::Role => {
            role_item(path.as_str()).is_some_and(|item| matches!(item.kind, Kind::Tasks | Kind::Meta | Kind::Strings))
        }
        _ => false,
    }
}

/// The item of a role file that the walk reads at the start, or `None` (2.2, 2.3).
fn role_item(path: &str) -> Option<Item> {
    let segments: Vec<&str> = path.split('/').collect();
    if segments.len() < 4 || segments[0] != "roles" {
        return None;
    }
    let dir = format!("roles/{}", segments[1]);
    let rest = &segments[3..];
    let (kind, ctx) = match segments[2] {
        "tasks" | "handlers" if is_yaml_file(path) => (Kind::Tasks, Ctx::Role(dir)),
        "defaults" | "vars" if is_yaml_file(path) => (Kind::Vars, Ctx::Any),
        "meta" if rest.len() == 1 && is_yaml_file(path) => match rest[0].rsplit_once('.') {
            Some(("main", _)) => (Kind::Meta, Ctx::Role(dir)),
            Some(("argument_specs", _)) => (Kind::Strings, Ctx::Any),
            _ => return None,
        },
        _ => return None,
    };
    Some(Item { path: path.to_string(), kind, ctx, controller: false })
}

fn run(files: &FileMap, config: &AnalysisConfig, limits: &FolderLimits) -> Analysis {
    let layout = files.layout();
    let entries: Vec<&FileEntry> = files.iter().filter(|e| !is_excluded(&e.path, layout)).collect();
    let modules: BTreeSet<String> = config.modules.iter().cloned().collect();
    let lookups: BTreeSet<String> = config.lookups.iter().cloned().collect();
    let setup = Setup {
        files: entries.iter().map(|e| (e.path.as_str(), *e)).collect(),
        modules: &modules,
        lookups: &lookups,
        max_yaml_depth: usize::try_from(limits.max_yaml_depth).unwrap_or(usize::MAX),
        max_file_bytes: limits.max_file_bytes,
        max_file_depth: usize::try_from(limits.max_file_depth).unwrap_or(usize::MAX),
        max_role_depth: config.max_role_depth,
    };
    let mut walk = Walk::new(setup);
    let mut extra: BTreeSet<(String, u32, Rule)> = BTreeSet::new();
    for entry in &entries {
        let path = entry.path.as_str();
        if in_code_folder(&entry.path, layout) {
            extra.insert((path.to_string(), 1, Rule::F6));
        }
        match crate::folder::classify(&entry.path, &entry.bytes, layout) {
            FileClass::Vault => {
                if is_vault_code(&entry.path, layout) {
                    extra.insert((path.to_string(), 1, Rule::F5));
                }
            }
            FileClass::AnsibleCfg | FileClass::Other => {}
            FileClass::Inventory => {
                if entry.bytes.starts_with(b"#!") {
                    // A script: an executable hosts file (9.11). The bit of the mode is not in the file map.
                    extra.insert((path.to_string(), 1, Rule::F6));
                }
                if path.ends_with(".yml") || path.ends_with(".yaml") {
                    walk.strings_of(path);
                } else {
                    walk.expressions_of(path);
                }
            }
            FileClass::GroupVars | FileClass::HostVars => {
                if is_inventory_yaml(&entry.path, layout) {
                    walk.strings_of(path);
                }
            }
            FileClass::Playbook => {
                if walk.is_play_file(path) {
                    let base = path.rsplit_once('/').map_or("", |(dir, _)| dir).to_string();
                    walk.add_play_dir(&base);
                    walk.queue(Item {
                        path: path.to_string(),
                        kind: Kind::Auto,
                        ctx: Ctx::Play(base),
                        controller: false,
                    });
                }
            }
            FileClass::Template => {
                walk.queue(Item { path: path.to_string(), kind: Kind::Template, ctx: Ctx::Any, controller: false });
            }
            FileClass::Role => {
                if let Some(item) = role_item(path) {
                    walk.queue(item);
                }
            }
        }
    }
    // A refused file is not in the copy of a run (2.7). The check of the role names (A9) needs these paths.
    let model = crate::folder::read(files, limits).ok();
    let mut refused: BTreeSet<String> = extra.iter().map(|(path, _, _)| path.clone()).collect();
    if let Some(model) = &model {
        refused.extend(model.refused.iter().map(|file| file.path.clone()));
    }
    walk.set_refused(refused);
    walk.finish();
    let mut found = std::mem::take(&mut walk.found);
    found.extend(extra);
    if let Some(model) = model {
        inventory_names(&model, &mut found);
        cfg_options(&model, config.max_forks, &mut found);
    }
    let by_path: BTreeMap<&str, &RelPath> = entries.iter().map(|e| (e.path.as_str(), &e.path)).collect();
    let mut problems: BTreeMap<RelPath, Vec<Problem>> = BTreeMap::new();
    for (path, line, rule) in found {
        if let Some(rel) = by_path.get(path.as_str()) {
            problems.entry((*rel).clone()).or_default().push(rule.problem(&path, line));
        }
    }
    Analysis { problems }
}

/// Rule `A14` for the variables of the inventory files (9.5, 9.10): the hosts file, `group_vars` and
/// `host_vars`. The model of the folder gives the names, for the two formats of a hosts file.
fn inventory_names(model: &FolderModel, found: &mut BTreeSet<(String, u32, Rule)>) {
    let mut check = |path: &str, var: &VarModel| {
        let connection_ok = matches!(var.value.as_str(), Some("ssh" | "local"));
        if is_protected_name(&var.name) || (var.name == ANSIBLE_CONNECTION && !connection_ok) {
            found.insert((path.to_string(), var.line, Rule::A14));
        }
    };
    for inventory in &model.inventories {
        if let Some(hosts_file) = &inventory.hosts_file {
            for host in &inventory.hosts {
                host.vars.iter().for_each(|var| check(hosts_file.as_str(), var));
            }
            for group in &inventory.groups {
                group.vars.iter().for_each(|var| check(hosts_file.as_str(), var));
            }
        }
        for file in inventory.group_vars.iter().chain(&inventory.host_vars) {
            file.vars.iter().for_each(|var| check(file.path.as_str(), var));
        }
    }
}

/// Rule `A17` (4.12): a row of `ansible.cfg` that is neither forced nor permitted, or a `forks` above
/// `max_forks`. The function [`crate::options::a17_refusals`] decides. Each refusal gives one problem at its line.
fn cfg_options(model: &FolderModel, max_forks: u32, found: &mut BTreeSet<(String, u32, Rule)>) {
    for refusal in crate::options::a17_refusals(&model.ansible_cfg, max_forks) {
        found.insert(("ansible.cfg".to_string(), refusal.line, Rule::A17));
    }
}
