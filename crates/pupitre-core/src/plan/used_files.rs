// SPDX-License-Identifier: MIT OR Apache-2.0
//! The used files of a pair (10.11) and the need for a vault password (10.18).
//!
//! The used files are the files that the helper read (the playbook, its roles, task files,
//! templates and vars files), the hosts file, the `group_vars` files of the groups of the selected
//! hosts with `all` and each parent group, the `host_vars` files of the selected hosts, and
//! `ansible.cfg`. The list is in byte order. A refused file never reaches the copy, so the plan
//! finds it by its path: a refused file of the folder `group_vars` or `host_vars` of the inventory
//! is a used file when its owner is a selected host or a group of one.

use std::collections::BTreeSet;

use super::sources::Resolver;
use super::types::{Outline, RefusedUse, StepFlag, UsedFile};
use crate::folder::model::{FileClass, FileMap, FolderModel, HostName, InventoryName, RelPath};
use crate::yaml::{self, Node, Value};

/// The result of 10.11 and 10.18.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedFiles {
    /// The used files, in byte order.
    pub files: Vec<UsedFile>,
    /// The refused files of the used files and of the inventory files, with their rule ids.
    pub refused: Vec<RefusedUse>,
    /// The count of problems in these refused files (9.12).
    pub problems_count: u32,
    /// True when a used file is a vault file or holds a `!vault` value (10.18).
    pub vault_needed: bool,
}

/// The list is above `runner.plan.max_files` (10.11, 10.23).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverLimit {
    /// The bound.
    pub max: usize,
    /// The count that the pair has.
    pub found: usize,
}

/// The owner that a path below `group_vars/` or `host_vars/` names (2.2). The rule is the function of the
/// folder reader, so the plan and the model of the folder never disagree.
fn owner(rest: &str) -> Option<String> {
    let segments: Vec<&str> = rest.split('/').collect();
    crate::folder::vars::owner(&segments)
}

fn holds_vault(node: &Node) -> bool {
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        match &n.value {
            Value::Vault(_) => return true,
            Value::Seq(items) => stack.extend(items.iter()),
            Value::Map(pairs) => stack.extend(pairs.iter().flat_map(|(_, v)| [v])),
            _ => {}
        }
    }
    false
}

/// The text of a path where each `{{ ... }}` is a wildcard `*`. `None` when the text has no template.
fn wildcard(target: &str) -> Option<String> {
    if !target.contains("{{") && !target.contains("{%") {
        return None;
    }
    let mut out = String::new();
    let mut rest = target;
    while let Some(at) = rest.find(['{']) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let close = if tail.starts_with("{{") {
            "}}"
        } else if tail.starts_with("{%") {
            "%}"
        } else if tail.starts_with("{#") {
            "#}"
        } else {
            out.push('{');
            rest = &tail[1..];
            continue;
        };
        let end = tail[2..].find(close)?;
        out.push('*');
        rest = &tail[2 + end + 2..];
    }
    out.push_str(rest);
    Some(out)
}

/// The files that the templated paths of the includes of the outline can reach (10.11). For an include of
/// tasks the folders are the folder of the file of the step, the folder of the playbook and the folders `tasks`
/// and `vars` of the role of the step. Each folder gives two globs: `<glob>` and `tasks/<glob>`. For an
/// `include_role` with a template in the name, the glob is `roles/<glob>/` with each file below it. A `*` of
/// the glob crosses `/`, so a file at any depth below the role matches.
fn glob_matches(outline: &Outline, files: &FileMap) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let playbook_dir = outline.playbook.as_str().rsplit_once('/').map_or("", |(d, _)| d).to_string();
    for step in outline.plays.iter().flat_map(|p| p.steps.iter().chain(&p.handlers)) {
        let Some(include) = &step.include else { continue };
        let Some(pattern) = wildcard(&include.target) else { continue };
        let step_dir = step.file.rsplit_once('/').map_or("", |(d, _)| d).to_string();
        let mut globs: Vec<String> = Vec::new();
        if include.kind.ends_with("_role") {
            globs.push(format!("roles/{pattern}/*"));
        } else {
            let mut bases = vec![step_dir, playbook_dir.clone()];
            if let Some(role) = &step.role {
                bases.push(format!("roles/{role}/tasks"));
                bases.push(format!("roles/{role}/vars"));
            }
            for base in bases {
                for tail in [pattern.clone(), format!("tasks/{pattern}")] {
                    globs.push(if base.is_empty() { tail } else { format!("{base}/{tail}") });
                }
            }
        }
        for glob in globs {
            let Ok(matcher) = super::regex::Regex::glob(&glob) else { continue };
            for entry in files.iter() {
                if matcher.is_match(entry.path.as_str()) {
                    found.insert(entry.path.as_str().to_string());
                }
            }
        }
    }
    found
}

/// The used files for the selected hosts (10.11). `max_files` is `runner.plan.max_files`.
pub fn used_files(
    outline: &Outline,
    model: &FolderModel,
    files: &FileMap,
    inventory: &InventoryName,
    selected: &[HostName],
    max_files: usize,
) -> Result<UsedFiles, OverLimit> {
    let mut dynamic: BTreeSet<String> = outline
        .plays
        .iter()
        .flat_map(|p| p.steps.iter().chain(&p.handlers))
        .filter(|s| s.flags.contains(&StepFlag::Dynamic))
        .map(|s| s.file.clone())
        .collect();
    let mut paths: BTreeSet<String> = outline.files.keys().map(|p| p.as_str().to_string()).collect();
    paths.insert(outline.playbook.as_str().to_string());
    let mut inventory_dir = None;
    let mut owners_group: BTreeSet<String> = BTreeSet::from(["all".to_string()]);
    let mut owners_host: BTreeSet<String> = BTreeSet::new();
    if let Some(resolver) = Resolver::new(outline, model, files, inventory) {
        let inv = resolver.inventory();
        if let Some(hosts_file) = &inv.hosts_file {
            paths.insert(hosts_file.as_str().to_string());
            inventory_dir = hosts_file.as_str().rsplit_once('/').map(|(d, _)| format!("{d}/"));
        }
        // The helper reads the folder of the inventory for every host: keep only what the
        // selected hosts use.
        if let Some(dir) = &inventory_dir {
            paths.retain(|p| !p.starts_with(dir.as_str()) || inv.hosts_file.as_ref().is_some_and(|h| h.as_str() == p));
        }
        for host in selected {
            if resolver.host(host).is_none() {
                continue;
            }
            owners_host.insert(host.as_str().to_string());
            for group in resolver.host_groups(host) {
                owners_group.insert(group.name.as_str().to_string());
            }
            for file in resolver.host_files(host) {
                paths.insert(file.path.as_str().to_string());
            }
        }
        for group in &owners_group {
            for file in resolver.group_files(group) {
                paths.insert(file.path.as_str().to_string());
            }
        }
    }
    if files.get(&RelPath::parse("ansible.cfg", 4).expect("a constant path")).is_some() {
        paths.insert("ansible.cfg".to_string());
    }
    // A path with a template: each template becomes a wildcard, and each file that the glob matches is a
    // used file marked `dynamic` (10.11).
    for found in glob_matches(outline, files) {
        dynamic.insert(found.clone());
        paths.insert(found);
    }
    // A refused file is not in the copy. Its owner tells whether the selected hosts use it.
    let mut refused: Vec<RefusedUse> = Vec::new();
    let mut problems_count = 0u32;
    for file in &model.refused {
        let in_inventory = inventory_dir.as_ref().is_some_and(|d| file.path.starts_with(d.as_str()));
        let used_by_owner = inventory_dir.as_ref().is_some_and(|d| {
            file.path.strip_prefix(d.as_str()).is_some_and(|rest| {
                if let Some(rest) = rest.strip_prefix("group_vars/") {
                    owner(rest).is_some_and(|o| owners_group.contains(&o))
                } else if let Some(rest) = rest.strip_prefix("host_vars/") {
                    owner(rest).is_some_and(|o| owners_host.contains(&o))
                } else {
                    false
                }
            })
        });
        if used_by_owner {
            paths.insert(file.path.clone());
        }
        if in_inventory || paths.contains(&file.path) {
            let mut rules: Vec<String> = file.problems.iter().map(|p| p.rule.clone()).collect();
            rules.sort();
            rules.dedup();
            problems_count = problems_count.saturating_add(u32::try_from(file.problems.len()).unwrap_or(u32::MAX));
            refused.push(RefusedUse { path: file.path.clone(), rules });
        }
    }
    if paths.len() > max_files {
        return Err(OverLimit { max: max_files, found: paths.len() });
    }
    let refused_paths: BTreeSet<&str> = model.refused.iter().map(|r| r.path.as_str()).collect();
    let mut vault_needed = false;
    let mut list = Vec::with_capacity(paths.len());
    for path in &paths {
        let is_refused = refused_paths.contains(path.as_str());
        let entry = if is_refused { None } else { RelPath::parse(path, 64).ok().and_then(|p| files.get(&p)) };
        if let Some(entry) = entry {
            if entry.class == FileClass::Vault {
                vault_needed = true;
            } else if !vault_needed && entry.bytes.windows(6).any(|w| w == b"!vault") {
                let tree =
                    std::str::from_utf8(&entry.bytes).ok().and_then(|t| yaml::read(t, model.max_yaml_depth).ok());
                vault_needed = tree.is_some_and(|t| holds_vault(&t));
            }
        }
        let Ok(path_rel) = RelPath::parse(path, 64) else { continue };
        list.push(UsedFile { path: path_rel, dynamic: dynamic.contains(path), refused: is_refused });
    }
    Ok(UsedFiles { files: list, refused, problems_count, vault_needed })
}
