// SPDX-License-Identifier: MIT OR Apache-2.0
//! The creation of files (2.14, 5.17): the text of each kind and the checks of a request.

use std::collections::BTreeSet;

use crate::folder;
use crate::folder::model::{FileClass, FileEntry, FileMap, FolderLimits, RelPath};
use crate::yaml::text::check;

use super::render::plain_ok;
use super::{EditError, NewFile, NewFileKind};

/// The most files in one request (7.10).
pub(super) const MAX_FILES: usize = 256;

fn invalid(reason: impl Into<String>) -> EditError {
    EditError::Invalid(reason.into())
}

/// The name of a file without its extension: the text up to the last dot.
fn stem(name: &str) -> &str {
    match name.rfind('.') {
        Some(at) if at > 0 => &name[..at],
        _ => name,
    }
}

/// The text of a new playbook: four lines (2.14). A name that YAML would read as another type
/// than a string gets double quotes.
fn playbook_text(name: &str) -> String {
    let shown = if plain_ok(name) { name.to_string() } else { format!("\"{name}\"") };
    format!("---\n- name: {shown}\n  hosts: all\n  tasks: []\n")
}

/// The text of a file, and a check of the kind against the class of the path.
fn text_of(file: &NewFile, class: FileClass) -> Result<String, EditError> {
    let name = file.path.file_name();
    match file.kind {
        NewFileKind::Upload => match &file.text {
            Some(text) => Ok(text.clone()),
            None => Err(invalid("an upload has no text")),
        },
        kind => {
            if file.text.is_some() {
                return Err(invalid("only an upload gives a text"));
            }
            match kind {
                NewFileKind::HostVars => {
                    if class != FileClass::HostVars {
                        return Err(invalid("a vars file of a host is a file of host_vars"));
                    }
                    Ok("---\n".to_string())
                }
                NewFileKind::Playbook => {
                    if class != FileClass::Playbook {
                        return Err(invalid("a playbook is a .yml or .yaml file in the folder of the playbooks"));
                    }
                    Ok(playbook_text(stem(name)))
                }
                NewFileKind::HostsFile => {
                    if class != FileClass::Inventory || !matches!(name, "hosts.yml" | "hosts.yaml") {
                        return Err(invalid("a new hosts file is hosts.yml or hosts.yaml in an inventory"));
                    }
                    Ok("---\nall:\n  hosts: {}\n".to_string())
                }
                NewFileKind::Upload => Err(invalid("an upload has a text")),
            }
        }
    }
}

/// Make the files of one creation request, all or none (2.14).
pub(super) fn new_files(
    requests: &[NewFile],
    existing: &FileMap,
    limits: &FolderLimits,
) -> Result<Vec<FileEntry>, EditError> {
    if requests.is_empty() {
        return Err(invalid("the request has no file"));
    }
    if requests.len() > MAX_FILES {
        return Err(invalid(format!("the request has more than {MAX_FILES} files")));
    }
    let layout = existing.layout();
    let max_depth = usize::try_from(limits.max_file_depth).unwrap_or(usize::MAX);
    let mut entries: Vec<FileEntry> = Vec::with_capacity(requests.len());
    let mut seen: BTreeSet<&RelPath> = BTreeSet::new();
    for file in requests {
        if file.path.depth() > max_depth {
            return Err(invalid(format!("the path {} has more than {max_depth} segments", file.path)));
        }
        if layout.excluded_dirs.iter().any(|d| file.path.is_under(d)) {
            return Err(invalid(format!("the path {} is in an excluded folder", file.path)));
        }
        if !seen.insert(&file.path) {
            return Err(invalid(format!("the request names the path {} two times", file.path)));
        }
        // The class decides which kinds fit. The bytes of the text change the class of a vault file only.
        let class_of_path = folder::classify(&file.path, b"", layout);
        let text = text_of(file, class_of_path)?;
        if let Err(problem) = check(&text) {
            return Err(invalid(format!("the text of {} breaks 2.4: {problem}", file.path)));
        }
        let bytes = text.into_bytes();
        let class = folder::classify(&file.path, &bytes, layout);
        entries.push(FileEntry::new(file.path.clone(), bytes, class));
    }
    // A path cannot be a file and a folder in one request.
    for a in requests {
        for b in requests {
            if a.path != b.path && b.path.is_under(&a.path) {
                return Err(invalid(format!("the path {} is a folder of the path {}", a.path, b.path)));
            }
        }
    }
    for file in requests {
        let clash = existing.get(&file.path).is_some()
            || existing.iter().any(|e| e.path.is_under(&file.path) || file.path.is_under(&e.path));
        if clash {
            return Err(EditError::AlreadyExists);
        }
    }
    Ok(entries)
}
