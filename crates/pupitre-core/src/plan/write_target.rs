// SPDX-License-Identifier: MIT OR Apache-2.0
//! The write target of a value (10.14): the file and the closed edit form of 2.13 for each place
//! where the user edits.
//!
//! | Where the user edits | Target |
//! |---|---|
//! | Run tab, a `play` variable | `[0, "vars", name]` in the playbook |
//! | Run tab, a `prompt` variable | `[0, "vars_prompt", i, "default"]` in the playbook |
//! | Run tab, a `spec` variable | `[0, "vars", name]` in the playbook |
//! | Hosts tab, a cell | The host layer that defines the value, else `host_vars/<host>.yml` |
//! | Details tab, Variables view | The file of the layer that wins for the host of the view |
//! | Ansible options block | `ansible.cfg` |

use std::fmt;

use super::playbook;
use super::sources::Resolver;
use super::types::{Layer, Outline, RunVar, RunVarKind, WriteTarget};
use crate::edit::{EditTarget, PathStep};
use crate::folder::model::{FileMap, FolderModel, GroupName, HostName, HostsFormat, InventoryName, RelPath};
use crate::yaml::{self, Node, Value};

/// A place where the user edits a value.
#[derive(Debug, Clone, Copy)]
pub enum Spot<'a> {
    /// A Run variable of the Run tab.
    RunVar(&'a RunVar),
    /// A cell of the Hosts tab for one host and one variable.
    HostCell {
        /// The host of the cell.
        host: &'a HostName,
        /// The name of the variable.
        name: &'a str,
    },
    /// A variable of the Variables view of the Details tab, for one host and the sets of a step.
    DetailsVariable {
        /// The host of the view.
        host: &'a HostName,
        /// The name of the variable.
        name: &'a str,
        /// The ids of the sets that the step sees (10.8).
        sets: &'a [u32],
    },
    /// An option of the Ansible options block.
    Option {
        /// The section of `ansible.cfg`.
        section: &'a str,
        /// The key.
        key: &'a str,
    },
}

/// The reason that a place has no write target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetError {
    /// The place has no file that holds the value, or no closed form of 2.13 fits it. The server
    /// gives `edit_unsupported`.
    Unsupported(String),
}

impl fmt::Display for TargetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let TargetError::Unsupported(reason) = self;
        f.write_str(reason)
    }
}

impl std::error::Error for TargetError {}

fn unsupported<T>(reason: &str) -> Result<T, TargetError> {
    Err(TargetError::Unsupported(reason.to_string()))
}

/// The key path of a Run variable in the playbook (5.10). `None` when the variable is
/// read only.
pub fn run_var_path(outline: &Outline, files: &FileMap, max_depth: usize, var: &RunVar) -> Option<Vec<PathStep>> {
    if var.read_only {
        return None;
    }
    match var.kind {
        RunVarKind::Play | RunVarKind::Spec => {
            Some(vec![PathStep::Index(0), PathStep::Key("vars".to_string()), PathStep::Key(var.name.clone())])
        }
        RunVarKind::Prompt => {
            let plays = playbook::plays(outline, files, max_depth);
            let (entries, _) = playbook::key(plays.first()?, "vars_prompt")?;
            let index = entries
                .as_seq()?
                .iter()
                .position(|e| playbook::key(e, "name").and_then(|(n, _)| n.as_str()) == Some(var.name.as_str()))?;
            Some(vec![
                PathStep::Index(0),
                PathStep::Key("vars_prompt".to_string()),
                PathStep::Index(u32::try_from(index).ok()?),
                PathStep::Key("default".to_string()),
            ])
        }
    }
}

/// The key path of the mapping key `name` that sits on `line` in a YAML tree.
pub fn find_path(root: &Node, name: &str, line: u32) -> Option<Vec<PathStep>> {
    let mut stack: Vec<(&Node, Vec<PathStep>)> = vec![(root, Vec::new())];
    while let Some((node, path)) = stack.pop() {
        match &node.value {
            Value::Map(pairs) => {
                for (key, value) in pairs {
                    let Some(k) = key.as_str() else { continue };
                    let mut here = path.clone();
                    here.push(PathStep::Key(k.to_string()));
                    if k == name && key.line == line {
                        return Some(here);
                    }
                    stack.push((value, here));
                }
            }
            Value::Seq(items) => {
                for (i, item) in items.iter().enumerate() {
                    let mut here = path.clone();
                    here.push(PathStep::Index(u32::try_from(i).ok()?));
                    stack.push((item, here));
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_tree(files: &FileMap, file: &RelPath, max_depth: usize) -> Option<Node> {
    let entry = files.get(file)?;
    yaml::read(std::str::from_utf8(&entry.bytes).ok()?, max_depth).ok()
}

/// The target of the definition that wins for a host: the file of the layer, and the form of 2.13.
fn target_of_def(
    resolver: &Resolver<'_>,
    files: &FileMap,
    def: &super::sources::Def,
    host: &HostName,
    name: &str,
) -> Result<WriteTarget, TargetError> {
    let in_hosts_file = resolver.inventory().hosts_file.as_ref() == Some(&def.file);
    if in_hosts_file {
        // The hosts file: an INI file has two forms, a YAML file has a key path.
        if resolver.inventory().format == Some(HostsFormat::Ini) {
            let target = match def.layer {
                Layer::InventoryHostVars => EditTarget::IniHostVar { host: host.clone(), name: name.to_string() },
                Layer::InventoryGroupVars => {
                    let group = def.group.as_deref().unwrap_or("all");
                    let group = GroupName::parse(group).map_err(|_| TargetError::Unsupported("group name".into()))?;
                    EditTarget::IniGroupVar { group, name: name.to_string() }
                }
                _ => return unsupported("the layer is not in the hosts file"),
            };
            return Ok(WriteTarget { file: def.file.clone(), target });
        }
    }
    if matches!(def.layer, Layer::ExtraVars) {
        return unsupported("the layer -e has no file");
    }
    let tree = parse_tree(files, &def.file, resolver.max_yaml_depth())
        .ok_or_else(|| TargetError::Unsupported("the file is not readable".into()))?;
    // A vars file has the variables at its root, a play and a task have them below keys: the
    // line of the name finds its path in each case.
    match find_path(&tree, name, def.line) {
        Some(path) => Ok(WriteTarget { file: def.file.clone(), target: EditTarget::YamlPath(path) }),
        None => unsupported("the variable has no place in the file"),
    }
}

/// The write target of a place (10.14).
pub fn write_target(
    outline: &Outline,
    model: &FolderModel,
    files: &FileMap,
    inventory: &InventoryName,
    spot: Spot<'_>,
) -> Result<WriteTarget, TargetError> {
    match spot {
        Spot::RunVar(var) => {
            let Some(path) = run_var_path(outline, files, model.max_yaml_depth, var) else {
                return unsupported("the Run variable is read only");
            };
            Ok(WriteTarget { file: outline.playbook.clone(), target: EditTarget::YamlPath(path) })
        }
        Spot::Option { section, key } => Ok(WriteTarget {
            file: RelPath::parse("ansible.cfg", 4).map_err(|_| TargetError::Unsupported("path".into()))?,
            target: EditTarget::CfgKey { section: section.to_string(), key: key.to_string() },
        }),
        Spot::HostCell { host, name } => {
            let Some(resolver) = Resolver::new(outline, model, files, inventory) else {
                return unsupported("the inventory is unknown");
            };
            let defs = resolver.inventory_defs(host, name);
            if let Some(def) = defs.iter().rev().find(|d| matches!(d.layer, Layer::InventoryHostVars | Layer::HostVars))
            {
                return target_of_def(&resolver, files, def, host, name);
            }
            // No host layer defines the name: add a line to `host_vars/<host>.yml`.
            let dir = resolver
                .inventory()
                .hosts_file
                .as_ref()
                .and_then(|f| f.as_str().rsplit_once('/').map(|(d, _)| d.to_string()))
                .ok_or_else(|| TargetError::Unsupported("the inventory has no hosts file".into()))?;
            let folder = format!("{dir}/host_vars/{host}/");
            if resolver.inventory().host_vars.iter().any(|f| f.path.as_str().starts_with(&folder)) {
                // Ansible reads the folder and never the file `<host>.yml` beside it.
                return unsupported("the host has a folder host_vars and no file that defines the name");
            }
            let file = RelPath::parse(&format!("{dir}/host_vars/{host}.yml"), 64)
                .map_err(|_| TargetError::Unsupported("path".into()))?;
            Ok(WriteTarget { file, target: EditTarget::YamlPath(vec![PathStep::Key(name.to_string())]) })
        }
        Spot::DetailsVariable { host, name, sets } => {
            let Some(resolver) = Resolver::new(outline, model, files, inventory) else {
                return unsupported("the inventory is unknown");
            };
            let defs = resolver.defs(host, sets, name);
            match defs.last() {
                Some(def) => target_of_def(&resolver, files, def, host, name),
                None => unsupported("no layer defines the variable"),
            }
        }
    }
}
