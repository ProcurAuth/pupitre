// SPDX-License-Identifier: MIT OR Apache-2.0
//! The plan (part 10): the types, and the three functions that turn an outline and
//! the folder model into what the Run, Hosts and Details tabs show.

pub mod connection;
pub mod input;
pub mod locks;
pub mod matrix;
pub mod outline;
pub mod pattern;
pub mod playbook;
pub mod problems;
pub mod regex;
pub mod rollout;
pub mod run_vars;
pub mod sources;
pub mod step_key;
pub mod targets;
pub mod testkit;
pub mod types;
pub mod used_files;
pub mod value;
pub mod write_target;

use crate::folder::model::{FileMap, FolderModel, HostName, InventoryName};
use crate::json::Json;
use types::{Matrix, Outline, RunVar, TargetedHost};

/// What `targets` gives: the targeted hosts and the Run variables that feed a `hosts:`
/// pattern (10.10).
#[derive(Debug, Clone, PartialEq)]
pub struct Targets {
    /// The targeted hosts, in inventory order.
    pub hosts: Vec<TargetedHost>,
    /// The names of the Run variables that feed a `hosts:` pattern.
    pub hosts_vars: Vec<String>,
    /// True when a pattern cannot be read.
    pub unreadable: bool,
}

/// The targeted hosts of a pair (10.10, 10.16). `values` are the typed values of the names that
/// feed a `hosts:` pattern. `files` is the copy of the volume: the function reads the
/// `remote_user` and the `connection:` of each play from the playbook file (10.15).
pub fn targets(
    outline: &Outline,
    model: &FolderModel,
    files: &FileMap,
    inventory: &InventoryName,
    values: &[(String, Json)],
) -> Targets {
    targets::targets(outline, model, files, inventory, values)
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
    run_vars::run_vars(outline, model, files, inventory, selected)
}

/// The host variables of the selected hosts (10.13, 5.12).
pub fn matrix(
    outline: &Outline,
    model: &FolderModel,
    files: &FileMap,
    inventory: &InventoryName,
    selected: &[HostName],
) -> Matrix {
    matrix::matrix(outline, model, files, inventory, selected)
}
