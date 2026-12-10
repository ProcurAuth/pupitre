// SPDX-License-Identifier: MIT OR Apache-2.0
//! The connection and the SSH user of a host (10.16, 4.13).
//!
//! The connection of a host in one play is `local` when the variable `ansible_connection` of the
//! host says `local`, or when it is absent and the `connection:` of the play says `local`. In
//! Ansible the variable wins over the keyword. A host is `local` when each play that targets it
//! says `local`. Else it is `ssh`.
//!
//! The SSH user is the first of: the value of `ansible_user`, the `remote_user` of the play, and
//! the `remote_user` of `ansible.cfg` (4.13). Two plays can give two users to one host: the run is
//! then refused, so the result keeps both. A user that is a template has no value: the plan never
//! evaluates a template.

use super::playbook;
use super::sources::Resolver;
use super::targets::TargetPlan;
use super::types::{Connection, Outline, Place};
use crate::folder::model::{FileMap, FolderModel, HostName, InventoryName, RelPath};
use crate::json::Json;

/// The SSH user of a host (4.13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserResult {
    /// No source gives a user.
    Missing,
    /// The first source is a template. The plan never evaluates it.
    Template(Place),
    /// One user.
    One {
        /// The user.
        user: String,
        /// The file and the line that give it.
        source: Place,
    },
    /// Two plays give two users: the run is refused (4.13).
    Conflict(Vec<(String, Place)>),
}

/// The connection of a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostConnection {
    /// The host.
    pub host: HostName,
    /// The connection.
    pub connection: Connection,
    /// The SSH user. For a local host it is `Missing` and has no meaning.
    pub user: UserResult,
    /// The SSH port: `ansible_port`, else `remote_port` of `ansible.cfg`, else 22.
    pub port: u16,
}

fn text_of(value: &Json) -> Option<String> {
    match value {
        Json::Str(s) => Some(s.clone()),
        Json::Int(i) => Some(i.to_string()),
        _ => None,
    }
}

fn cfg_row<'a>(model: &'a FolderModel, key: &str) -> Option<&'a crate::folder::model::CfgRow> {
    model.ansible_cfg.iter().rev().find(|r| r.section == "defaults" && r.key == key)
}

/// Resolve the connection and the user of each host in `hosts` (indexes in `InvView::hosts`),
/// in the same order. The function reads `connection:` and `remote_user` of each play from the
/// playbook file in `files` (10.15, 10.16).
pub fn resolve(
    outline: &Outline,
    model: &FolderModel,
    files: &FileMap,
    inventory: &InventoryName,
    plan: &TargetPlan,
    hosts: &[usize],
) -> Vec<HostConnection> {
    let resolver = Resolver::new(outline, model, files, inventory);
    let docs = playbook::plays(outline, files, model.max_yaml_depth);
    let cfg_user = cfg_row(model, "remote_user");
    let cfg_port = cfg_row(model, "remote_port").and_then(|r| r.value.trim().parse::<u16>().ok());
    let mut out = Vec::new();
    for index in hosts {
        let name = HostName::parse(&plan.view.hosts[*index]);
        let Ok(host) = name else { continue };
        let mut local_all = true;
        let mut users: Vec<(String, Place)> = Vec::new();
        let mut template: Option<Place> = None;
        let mut port: Option<u16> = None;
        // The plays that target the host. A host that no play targets (an outline with no play, 4.5) has the layers
        // of the inventory only: one context with no play layer and no play keyword.
        let mut contexts: Vec<(&[u32], Option<_>)> = plan
            .plays
            .iter()
            .filter(|p| p.hosts.contains(index))
            .map(|target| (outline.plays[target.play].sets.as_slice(), docs.get(target.play)))
            .collect();
        if contexts.is_empty() {
            contexts.push((&[], None));
        }
        for (sets, doc) in contexts {
            let var = |name: &str| -> Option<super::sources::Def> {
                resolver.as_ref().and_then(|r| r.defs(&host, sets, name).pop())
            };
            // The connection.
            let from_var = var("ansible_connection");
            let is_local = match &from_var {
                Some(def) => match def.val.json.as_ref().and_then(text_of) {
                    Some(text) => matches!(text.as_str(), "local" | "ansible.builtin.local"),
                    None => false,
                },
                None => match doc.and_then(|d| playbook::key(d, "connection")).and_then(|(n, _)| n.as_str()) {
                    Some(text) => matches!(text, "local" | "ansible.builtin.local"),
                    None => false,
                },
            };
            if is_local {
                continue;
            }
            local_all = false;
            // The user.
            let place = |file: &RelPath, line: u32| Place { file: file.clone(), line };
            let found: Option<Result<(String, Place), Place>> = if let Some(def) = var("ansible_user") {
                let at = place(&def.file, def.line);
                if def.val.template {
                    Some(Err(at))
                } else {
                    def.val.json.as_ref().and_then(text_of).map(|t| Ok((t, at)))
                }
            } else if let Some((node, line)) = doc.and_then(|d| playbook::key(d, "remote_user")) {
                let at = place(&outline.playbook, line);
                match node.as_str() {
                    Some(t) if !super::value::has_marker(t) => Some(Ok((t.to_string(), at))),
                    Some(_) => Some(Err(at)),
                    None => None,
                }
            } else if let Some(row) = cfg_user {
                RelPath::parse("ansible.cfg", 4).ok().map(|f| {
                    let at = place(&f, row.line);
                    if super::value::has_marker(&row.value) { Err(at) } else { Ok((row.value.clone(), at)) }
                })
            } else {
                None
            };
            match found {
                Some(Ok((user, at))) => {
                    if !users.iter().any(|(u, _)| *u == user) {
                        users.push((user, at));
                    }
                }
                Some(Err(at)) => template = template.or(Some(at)),
                None => {}
            }
            if port.is_none() {
                port = var("ansible_port")
                    .and_then(|d| d.val.json.as_ref().and_then(text_of))
                    .and_then(|t| t.trim().parse().ok());
            }
        }
        let connection = if local_all { Connection::Local } else { Connection::Ssh };
        let user = match (users.len(), template) {
            (0 | 1, Some(at)) => UserResult::Template(at),
            (0, None) => UserResult::Missing,
            (1, None) => {
                let (user, source) = users.remove(0);
                UserResult::One { user, source }
            }
            _ => UserResult::Conflict(users),
        };
        out.push(HostConnection { host, connection, user, port: port.or(cfg_port).unwrap_or(22) });
    }
    out
}
