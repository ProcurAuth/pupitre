// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rejected entries of a walk as the refused files of the folder model (2.7, 9.3).
//!
//! The store never reads a link, a device, a file with more than one link, a file above the size
//! limit or a name outside 2.1. It lists each such entry in `Loaded::rejected` and `Changes::rejected`.
//! The caller makes the model with `folder::read`, then calls [`merge_rejected`]. So the tree lists
//! each entry in red with its problems.

use pupitre_core::folder::model::{FolderModel, RefusedFile};
use pupitre_core::problem::Problem;

use crate::types::{RejectReason, Rejected};

fn problem(path: &str, rule: &str, title: &str, change: &str) -> Problem {
    Problem {
        file: path.to_string(),
        line: 1,
        rule: rule.to_string(),
        title: title.to_string(),
        change: change.to_string(),
    }
}

/// The problem of one rejected entry. The rule is the rule of 9.3 that names the kind.
fn problem_of(rejected: &Rejected) -> Problem {
    let path = rejected.path.as_str();
    match rejected.reason {
        RejectReason::NotRegular => problem(
            path,
            "F1",
            "The entry is a symbolic link, a device or another file that is not a regular file.",
            "Replace the link by a copy of the file.",
        ),
        RejectReason::LinkCount => {
            problem(path, "F1", "The file has more than one hard link.", "Replace the link by a copy of the file.")
        }
        RejectReason::TooLarge => {
            problem(path, "F3", "The file is above limits.max_file_bytes.", "Split the file in smaller files.")
        }
        RejectReason::BadName => problem(
            path,
            "F4",
            "The name breaks the rule of 2.1.",
            "Rename the file or the folder. Use the names of the rules of 2.1.",
        ),
        RejectReason::TooDeep => problem(
            path,
            "F4",
            "The path has more segments than limits.max_file_depth.",
            "Rename the file or the folder. Use the names of the rules of 2.1.",
        ),
    }
}

/// The refused files of a list of rejected entries, in the order of the list. A path has one entry.
pub fn refused_files(rejected: &[Rejected]) -> Vec<RefusedFile> {
    rejected.iter().map(|r| RefusedFile { path: r.path.clone(), problems: vec![problem_of(r)], stale: false }).collect()
}

/// Add the rejected entries to `FolderModel::refused`. A path that the model refuses already gets the
/// new problem too. The list stays in the byte order of the paths.
pub fn merge_rejected(model: &mut FolderModel, rejected: &[Rejected]) {
    for entry in refused_files(rejected) {
        match model.refused.iter_mut().find(|r| r.path == entry.path) {
            Some(existing) => {
                existing.problems.extend(entry.problems);
                existing.problems.sort_by_key(|p| p.line);
            }
            None => model.refused.push(entry),
        }
    }
    model.refused.sort_by(|a, b| a.path.cmp(&b.path));
}
