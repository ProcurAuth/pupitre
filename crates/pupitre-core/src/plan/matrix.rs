// SPDX-License-Identifier: MIT OR Apache-2.0
//! The host variables of the selected hosts (10.13, 5.12): a matrix with one row for each
//! variable and one cell for each host that defines it.
//!
//! A row is a name that the plan reads (a use of a step or of a template value, or a role default)
//! and that a host-level layer defines for at least one selected host. The layers are the role
//! defaults, the hosts file, `group_vars` and `host_vars` (10.13). The cell holds the winner. The
//! section of a row is the weakest layer that defines the name: a role, a group or a host.

use std::collections::{BTreeMap, BTreeSet};

use super::playbook::comment_above;
use super::sources::{Def, Resolver};
use super::types::{Layer, Matrix, MatrixCell, MatrixRow, MatrixSection, Outline, SectionKind, SetSource};
use crate::folder::model::{FileMap, FolderModel, HostName, InventoryName};

/// The names that the plan reads: the uses of the steps and of the template values, and the names
/// that the role defaults define.
fn read_names(outline: &Outline) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for play in &outline.plays {
        for step in play.steps.iter().chain(&play.handlers) {
            names.extend(step.uses.iter().flatten().map(|u| u.name.clone()));
        }
    }
    for set in &outline.sets {
        for var in &set.variables {
            names.extend(var.value.uses.iter().map(|u| u.name.clone()));
        }
    }
    names
}

fn section_of(base: &Def, inventory_dir: &str) -> (SectionKind, String, String) {
    match base.layer {
        Layer::RoleDefaults => {
            let role = base.role.clone().unwrap_or_else(|| "role".to_string());
            (SectionKind::Role, format!("{role} defaults"), format!("roles/{role}/defaults/"))
        }
        Layer::InventoryGroupVars | Layer::GroupVarsAll | Layer::GroupVars => {
            let group = base.group.clone().unwrap_or_else(|| "all".to_string());
            (SectionKind::Group, format!("group_vars/{group}"), format!("{inventory_dir}/group_vars/"))
        }
        _ => (SectionKind::Host, "host_vars".to_string(), format!("{inventory_dir}/host_vars/")),
    }
}

/// The host variables of the selected hosts (10.13, 5.12).
pub fn matrix(
    outline: &Outline,
    model: &FolderModel,
    files: &FileMap,
    inventory: &InventoryName,
    selected: &[HostName],
) -> Matrix {
    let empty = Matrix { hosts: selected.to_vec(), sections: Vec::new() };
    let Some(resolver) = Resolver::new(outline, model, files, inventory) else { return empty };
    let role_sets = resolver.role_default_sets();
    // The sets of the layers that are stronger than each host layer: `play_vars`,
    // `play_vars_files` and `role_vars` (10.13).
    let play_sets: Vec<u32> = outline
        .sets
        .iter()
        .filter(|s| matches!(s.source, SetSource::PlayVars | SetSource::VarsFile | SetSource::RoleVars))
        .map(|s| s.id)
        .collect();
    let mut role_names: BTreeSet<String> = BTreeSet::new();
    for set in outline.sets.iter().filter(|s| s.source == SetSource::RoleDefault) {
        role_names.extend(set.variables.iter().map(|v| v.name.clone()));
    }
    let mut candidates: BTreeSet<String> = BTreeSet::new();
    let reads = read_names(outline);
    for host in selected {
        for name in resolver.inventory_names(host) {
            if reads.contains(&name) {
                candidates.insert(name);
            }
        }
    }
    candidates.extend(role_names);
    let inventory_dir = resolver
        .inventory()
        .hosts_file
        .as_ref()
        .and_then(|f| f.as_str().rsplit_once('/').map(|(d, _)| d.to_string()))
        .unwrap_or_else(|| format!("{}/{}", files.layout().inventories_dir.as_str(), inventory.as_str()));

    // Each section, by its weakest layer, its kind and its label.
    let mut sections: BTreeMap<(Layer, String, String), MatrixSection> = BTreeMap::new();
    for name in &candidates {
        let mut cells: BTreeMap<HostName, MatrixCell> = BTreeMap::new();
        let mut base: Option<Def> = None;
        let mut hidden = false;
        let mut row_type = None;
        // True when a layer of the play also defines the name (10.13).
        let play_wins = !resolver.set_defs(&play_sets, name).is_empty();
        for host in selected {
            if resolver.host(host).is_none() {
                continue;
            }
            // The layers of the inventory and the role defaults: the host layers of 10.13.
            let mut defs = resolver.inventory_defs(host, name);
            defs.extend(resolver.set_defs(&role_sets, name));
            defs.sort_by_key(|d| d.layer);
            let Some(winner) = defs.last().cloned() else { continue };
            let overrides = matches!(winner.layer, Layer::InventoryHostVars | Layer::HostVars)
                && defs.iter().any(|d| d.layer == Layer::RoleDefaults);
            hidden |= winner.val.hidden;
            row_type.get_or_insert(winner.val.var_type);
            if base.as_ref().is_none_or(|b| defs[0].layer < b.layer) {
                base = Some(defs[0].clone());
            }
            cells.insert(
                host.clone(),
                MatrixCell {
                    value: if winner.val.hidden { None } else { winner.val.json.clone() },
                    layer: winner.layer,
                    file: winner.file.clone(),
                    line: winner.line,
                    overrides,
                    play_wins,
                },
            );
        }
        let (Some(base), Some(var_type)) = (base, row_type) else { continue };
        let (kind, label, path) = section_of(&base, &inventory_dir);
        let description = files
            .get(&base.file)
            .and_then(|e| std::str::from_utf8(&e.bytes).ok())
            .and_then(|text| comment_above(text, base.line));
        let section = sections
            .entry((base.layer.min(Layer::HostVars), label.clone(), path.clone()))
            .or_insert_with(|| MatrixSection { kind, label, path, rows: Vec::new() });
        section.rows.push(MatrixRow { name: name.clone(), var_type, description, hidden, cells });
    }
    Matrix { hosts: selected.to_vec(), sections: sections.into_values().collect() }
}
