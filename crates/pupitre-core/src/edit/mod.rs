// SPDX-License-Identifier: MIT OR Apache-2.0
//! The edit of one value and the creation of files (2.13, 2.14). The functions are
//! pure: the store gives the bytes and writes the result.
//!
//! | File | Content |
//! | --- | --- |
//! | `values.rs` | The checks of a new value, the view of a node as JSON, the comparison of trees |
//! | `spans.rs` | The byte spans of the nodes of a YAML text |
//! | `render.rs` | The text of a new YAML value |
//! | `yaml_edit.rs` | The splice in a YAML file and its verification |
//! | `ini_edit.rs` | The splice in an INI hosts file |
//! | `cfg_edit.rs` | The splice in `ansible.cfg` |
//! | `digest.rs` | The folder reader as the check of an INI or `ansible.cfg` edit |
//! | `hosts.rs` | A new host in a YAML or an INI hosts file |
//! | `files.rs` | The creation of files |
//! | `line.rs` | The line of the target of an edit (5.16) |

mod cfg_edit;
mod digest;
mod files;
mod hosts;
mod ini_edit;
mod line;
mod render;
mod spans;
mod values;
mod yaml_edit;

pub use line::target_line;

use std::fmt;

use crate::etag::Etag;
use crate::folder::model::{FileClass, FileEntry, FileMap, FolderLimits, GroupName, HostName, RelPath};
use crate::json::Json;

use self::digest::FileKind;

/// One step of a key path in a YAML file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathStep {
    /// A key of a mapping.
    Key(String),
    /// An index of a sequence, from 0.
    Index(u32),
}

/// The target of an edit: one of the five closed forms of 2.13.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditTarget {
    /// A key path in a YAML file.
    YamlPath(Vec<PathStep>),
    /// A host variable in an INI inventory.
    IniHostVar {
        /// The host.
        host: HostName,
        /// The name of the variable.
        name: String,
    },
    /// A group variable in an INI inventory.
    IniGroupVar {
        /// The group.
        group: GroupName,
        /// The name of the variable.
        name: String,
    },
    /// A section and a key in `ansible.cfg`.
    CfgKey {
        /// The section.
        section: String,
        /// The key.
        key: String,
    },
    /// A new host in a group of the hosts file.
    NewHost {
        /// The group.
        group: GroupName,
        /// The host.
        host: HostName,
    },
}

/// The request of a value edit (2.13, 5.16).
#[derive(Debug, Clone, PartialEq)]
pub struct EditRequest {
    /// The target.
    pub target: EditTarget,
    /// The new value, in the type of its source.
    pub new: Json,
    /// The old value that the page read. `None` means that the target had no value.
    pub expected: Option<Json>,
    /// The etag that the page read. `None` makes the edit compare the values.
    pub etag: Option<Etag>,
}

/// The result of an edit that did not fail.
#[derive(Debug, Clone, PartialEq)]
pub enum EditOutcome {
    /// The new bytes of the file, and the new value in the Ansible types.
    Written {
        /// The bytes of the whole file after the splice.
        bytes: Vec<u8>,
        /// The new value, as it reads back.
        value: Json,
    },
    /// The target already has the new value. Nothing is written.
    Unchanged,
}

/// The faults of an edit or a creation (2.13, 2.14, 5.16, 5.17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// The target has another value than `expected`.
    Conflict {
        /// The current value. `None` when the target has no value.
        current_value: Option<Json>,
        /// The current etag of the file. `None` when the file is absent.
        current_etag: Option<Etag>,
    },
    /// A host name that the file already has, or a path that exists.
    AlreadyExists,
    /// A form that the table of 2.13 does not name, or a verification that failed.
    Unsupported {
        /// The reason, as plain text.
        reason: String,
    },
    /// A text that breaks 2.4 or 2.5, or a template marker in a typed value (`invalid_file`).
    Invalid(String),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::Conflict { .. } => f.write_str("the value changed"),
            EditError::AlreadyExists => f.write_str("already exists"),
            EditError::Unsupported { reason } => write!(f, "edit_unsupported: {reason}"),
            EditError::Invalid(reason) => write!(f, "invalid_file: {reason}"),
        }
    }
}

impl std::error::Error for EditError {}

/// Change one value of a file (2.13). `current` is the bytes of the file, or `None` for an absent
/// file. `current_etag` is its etag. The function applies the compare and set, the splice and the
/// verification of 2.13. It writes nothing. A hosts file has the format that its name gives (2.2):
/// `hosts` and `hosts.ini` take the INI edits only, `hosts.yml` and `hosts.yaml` take the YAML edits
/// only. The function reads no text to find the format, so an empty file and a file with comments
/// only have the format of their name too. A path with another name gives no format, and the
/// function reads the text of an inventory file.
pub fn edit_value_at(
    path: &RelPath,
    current: Option<&[u8]>,
    current_etag: Option<&Etag>,
    class: FileClass,
    request: &EditRequest,
    limits: &FolderLimits,
) -> Result<EditOutcome, EditError> {
    let format = if class == FileClass::Inventory { hosts::format_of_name(path) } else { None };
    edit_with(current, current_etag, class, format, request, limits)
}

fn edit_with(
    current: Option<&[u8]>,
    current_etag: Option<&Etag>,
    class: FileClass,
    named: Option<FileKind>,
    request: &EditRequest,
    limits: &FolderLimits,
) -> Result<EditOutcome, EditError> {
    let file_etag: Option<Etag> = match (current, current_etag) {
        (Some(_), Some(etag)) => Some(*etag),
        (Some(bytes), None) => Some(Etag::of(bytes)),
        (None, _) => None,
    };
    let depth = usize::try_from(limits.max_yaml_depth).unwrap_or(usize::MAX);
    match &request.target {
        EditTarget::NewHost { group, host } => {
            require_class(class, &[FileClass::Inventory])?;
            hosts::add_host(current, named, group, host, depth, limits)
        }
        target => {
            values::check_new_value(&request.new, limits.max_yaml_depth)?;
            match target {
                EditTarget::YamlPath(path) => {
                    require_class(
                        class,
                        &[
                            FileClass::Inventory,
                            FileClass::GroupVars,
                            FileClass::HostVars,
                            FileClass::Playbook,
                            FileClass::Role,
                        ],
                    )?;
                    // A key path works on a YAML file. A hosts file in INI form has its own targets.
                    // The name of the file gives the form when the caller has it, else the text.
                    let ini = match named {
                        Some(kind) => kind == FileKind::IniHosts,
                        None => current.is_some_and(|bytes| hosts::is_ini_hosts(bytes, limits)),
                    };
                    if class == FileClass::Inventory && ini {
                        return Err(values::unsupported(
                            "a key path works on a YAML hosts file, and this hosts file is in the INI form",
                        ));
                    }
                    edit_yaml(current, file_etag.as_ref(), path, request, depth)
                }
                EditTarget::IniHostVar { host, name } => {
                    require_class(class, &[FileClass::Inventory])?;
                    require_ini(named)?;
                    let bytes = current.ok_or_else(|| values::unsupported("the hosts file does not exist"))?;
                    let read = ini_edit::read_host_var(bytes, host, name, limits)?;
                    if decide(request, file_etag.as_ref(), read.current.as_ref())? {
                        return Ok(EditOutcome::Unchanged);
                    }
                    let done = ini_edit::write_host_var(bytes, &read, host, name, &request.new, limits)?;
                    Ok(EditOutcome::Written { bytes: done.bytes, value: done.value })
                }
                EditTarget::IniGroupVar { group, name } => {
                    require_class(class, &[FileClass::Inventory])?;
                    require_ini(named)?;
                    let bytes = current.ok_or_else(|| values::unsupported("the hosts file does not exist"))?;
                    let read = ini_edit::read_group_var(bytes, group, name, limits)?;
                    if decide(request, file_etag.as_ref(), read.current.as_ref())? {
                        return Ok(EditOutcome::Unchanged);
                    }
                    let done = ini_edit::write_group_var(bytes, &read, group, name, &request.new, limits)?;
                    Ok(EditOutcome::Written { bytes: done.bytes, value: done.value })
                }
                EditTarget::CfgKey { section, key } => {
                    require_class(class, &[FileClass::AnsibleCfg])?;
                    edit_cfg(current, file_etag.as_ref(), section, key, request, limits)
                }
                EditTarget::NewHost { .. } => Err(values::unsupported("a new host has no value")),
            }
        }
    }
}

/// Refuse an INI target on a hosts file that its name makes a YAML file.
fn require_ini(named: Option<FileKind>) -> Result<(), EditError> {
    if named == Some(FileKind::YamlHosts) {
        return Err(values::unsupported(
            "a host variable or a group variable of this kind works on an INI hosts file, and this hosts file is YAML",
        ));
    }
    Ok(())
}

/// Refuse a file of a class that the target does not work on (2.3).
fn require_class(class: FileClass, allowed: &[FileClass]) -> Result<(), EditError> {
    if allowed.contains(&class) {
        Ok(())
    } else {
        Err(values::unsupported(format!(
            "a value edit of this kind does not work on a file of the class {}",
            class.name()
        )))
    }
}

/// The compare and set of 2.13, steps 3 and 4. `Ok(true)` means `unchanged`. The caller reads
/// `current` at the target: `None` when the target has no value.
fn decide(request: &EditRequest, file_etag: Option<&Etag>, current: Option<&Json>) -> Result<bool, EditError> {
    if current == Some(&request.new) {
        return Ok(true);
    }
    let etag_matches = matches!((&request.etag, file_etag), (Some(a), Some(b)) if a == b);
    if !etag_matches && current != request.expected.as_ref() {
        return Err(EditError::Conflict { current_value: current.cloned(), current_etag: file_etag.copied() });
    }
    Ok(false)
}

fn edit_yaml(
    current: Option<&[u8]>,
    file_etag: Option<&Etag>,
    path: &[PathStep],
    request: &EditRequest,
    depth: usize,
) -> Result<EditOutcome, EditError> {
    use yaml_edit::{Doc, Leaf, Located, Splice};
    if path.is_empty() || path.len() > values::MAX_PATH_STEPS {
        return Err(values::unsupported("the key path has no step, or too many steps"));
    }
    let leaf = Leaf::Value(&request.new);
    let Some(bytes) = current else {
        // The file is absent (2.13, row 4).
        if decide(request, None, None)? {
            return Ok(EditOutcome::Unchanged);
        }
        let [PathStep::Key(key)] = path else {
            return Err(values::unsupported("an absent file takes a target of one key"));
        };
        let mut text = render::path_lines(std::slice::from_ref(key), Some(&request.new), 0, 2).join("\n");
        text.push('\n');
        let expected =
            Doc::parse("", depth)?.expected(path, leaf).ok_or_else(|| values::unsupported("no expected tree"))?;
        let splice = Splice { lo: 0, hi: 0, text };
        yaml_edit::verify("", &splice, &splice.apply(""), &expected, depth)?;
        return Ok(EditOutcome::Written { bytes: splice.text.into_bytes(), value: request.new.clone() });
    };
    let text = std::str::from_utf8(bytes).map_err(|_| values::unsupported("the file is not a UTF-8 text"))?;
    let doc = Doc::parse(text, depth)?;
    let located = doc.locate(path);
    let current_value = match &located {
        Located::Found { node, .. } => {
            if matches!(node.value, crate::yaml::Value::Vault(_)) {
                return Err(values::unsupported("the value is a vault value (2.6)"));
            }
            Some(values::node_to_json(node).ok_or_else(|| {
                values::unsupported(
                    "the value has a type that the edit does not write: a float, a date or a vault value",
                )
            })?)
        }
        Located::Missing { .. } | Located::Blocked(_) => None,
    };
    if decide(request, file_etag, current_value.as_ref())? {
        return Ok(EditOutcome::Unchanged);
    }
    let splice = match &located {
        Located::Found { span, node, chain } => doc.replace(span, node, chain, &request.new)?,
        Located::Missing { depth: at, span, node, chain } => doc.insert(*at, *span, node, chain, path, leaf)?,
        Located::Blocked(reason) => return Err(values::unsupported(reason.clone())),
    };
    let expected =
        doc.expected(path, leaf).ok_or_else(|| values::unsupported("the target cannot be placed in the tree"))?;
    let after = splice.apply(text);
    yaml_edit::verify(text, &splice, &after, &expected, depth)?;
    Ok(EditOutcome::Written { bytes: after.into_bytes(), value: request.new.clone() })
}

fn edit_cfg(
    current: Option<&[u8]>,
    file_etag: Option<&Etag>,
    section: &str,
    key: &str,
    request: &EditRequest,
    limits: &FolderLimits,
) -> Result<EditOutcome, EditError> {
    let bytes = current.ok_or_else(|| values::unsupported("the file ansible.cfg does not exist"))?;
    let row = cfg_edit::current(bytes, section, key, limits)?;
    if row.as_deref().is_some_and(|text| cfg_edit::same_value(text, &request.new)) {
        return Ok(EditOutcome::Unchanged);
    }
    let etag_matches = matches!((&request.etag, file_etag), (Some(a), Some(b)) if a == b);
    let expected_matches = match (&row, &request.expected) {
        (None, None) => true,
        (Some(text), Some(expected)) => cfg_edit::same_value(text, expected),
        _ => false,
    };
    if !etag_matches && !expected_matches {
        return Err(EditError::Conflict { current_value: row.map(Json::Str), current_etag: file_etag.copied() });
    }
    let after = cfg_edit::write(bytes, section, key, &request.new, limits)?;
    Ok(EditOutcome::Written { bytes: after, value: request.new.clone() })
}

/// The kind of a new file that the New menu makes (2.14, 12.15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewFileKind {
    /// A new vars file of a host: the line `---`.
    HostVars,
    /// A new playbook: four lines.
    Playbook,
    /// A new hosts file: three lines.
    HostsFile,
    /// A file with the text that the request gives.
    Upload,
}

/// One file of a creation request (2.14, 5.17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFile {
    /// The path of the new file.
    pub path: RelPath,
    /// The kind.
    pub kind: NewFileKind,
    /// The text of an upload. `None` for the other kinds.
    pub text: Option<String>,
}

/// Make the files of one creation request, all or none (2.14). A path that exists in `existing`
/// gives `AlreadyExists`. A path or a text that breaks 2.1 to 2.4 gives `Invalid`.
pub fn new_files(requests: &[NewFile], existing: &FileMap, limits: &FolderLimits) -> Result<Vec<FileEntry>, EditError> {
    files::new_files(requests, existing, limits)
}
