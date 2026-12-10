// SPDX-License-Identifier: MIT OR Apache-2.0
//! The targeted hosts (10.10): the hosts of the inventory that the `hosts:` patterns of the plays
//! match.
//!
//! The outline holds no value and no selection. So this module puts the typed values of
//! the request in the template of each pattern, and matches the result with the rules of Ansible
//! (`pattern.rs`). A pattern with an absent value, or with a template other than `{{ name }}`, is
//! unreadable. The plan never guesses a target.

use std::collections::{BTreeMap, BTreeSet};

use super::pattern::{self, InvView};
use super::types::{Connection, Outline, TargetedHost, UnknownReason};
use super::{Targets, connection};
use crate::folder::model::{FileMap, FolderModel, HostName, InventoryModel, InventoryName};
use crate::json::Json;

/// The hosts of one play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayTargets {
    /// The index of the play in the outline.
    pub play: usize,
    /// The pattern with the values in place of the names, or the pattern as it is.
    pub pattern: String,
    /// The indexes of the targeted hosts in `InvView::hosts`, in the order of the play.
    pub hosts: Vec<usize>,
    /// True when the pattern cannot be read.
    pub unreadable: bool,
}

/// The targets of all the plays of a pair.
#[derive(Debug, Clone)]
pub struct TargetPlan {
    /// The inventory as the patterns see it.
    pub view: InvView,
    /// One entry for each play of the outline.
    pub plays: Vec<PlayTargets>,
    /// The names of the Run variables that feed a pattern, in byte order.
    pub hosts_vars: Vec<String>,
    /// True when a pattern cannot be read.
    pub unreadable: bool,
}

/// The names in the `{{ name }}` forms of a pattern, and the text with the values put in place.
/// `Err` when the pattern holds another template form, or a value is absent or is no scalar.
fn substitute(text: &str, values: &BTreeMap<&str, &Json>, names: &mut BTreeSet<String>) -> Result<String, ()> {
    let mut out = String::new();
    let mut rest = text;
    let mut bad = false;
    while let Some(at) = rest.find(['{']) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        if let Some(inner) = tail.strip_prefix("{{") {
            let Some(end) = inner.find("}}") else { return Err(()) };
            let name = inner[..end].trim();
            let ok = !name.is_empty()
                && name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
            if !ok {
                return Err(());
            }
            names.insert(name.to_string());
            match values.get(name) {
                Some(Json::Str(s)) => out.push_str(s),
                Some(Json::Int(i)) => out.push_str(&i.to_string()),
                Some(Json::Bool(true)) => out.push_str("True"),
                Some(Json::Bool(false)) => out.push_str("False"),
                _ => bad = true,
            }
            rest = &inner[end + 2..];
        } else if tail.starts_with("{%") || tail.starts_with("{#") {
            return Err(());
        } else {
            out.push('{');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    if bad || super::value::has_marker(&out) { Err(()) } else { Ok(out) }
}

/// Compute the hosts of each play. `values` are the typed values of the names that feed a
/// pattern (10.10).
pub fn plan(outline: &Outline, inventory: &InventoryModel, values: &[(String, Json)]) -> TargetPlan {
    plan_with(outline, InvView::of(inventory), values)
}

/// Compute the hosts of each play on a view that the caller made (see [`InvView::with_all`]).
pub fn plan_with(outline: &Outline, view: InvView, values: &[(String, Json)]) -> TargetPlan {
    let by_name: BTreeMap<&str, &Json> = values.iter().map(|(n, v)| (n.as_str(), v)).collect();
    let mut names = BTreeSet::new();
    let mut plays = Vec::new();
    let mut unreadable = false;
    for (index, play) in outline.plays.iter().enumerate() {
        let from_helper = play.unknown.iter().any(|u| u.reason == UnknownReason::HostsPattern);
        let mut play_names = BTreeSet::new();
        let resolved = substitute(&play.hosts, &by_name, &mut play_names);
        names.extend(play_names);
        let outcome = match (&resolved, from_helper) {
            (Ok(text), false) => pattern::evaluate(&view, text).ok().map(|h| (text.clone(), h)),
            _ => None,
        };
        let entry = match outcome {
            Some((pattern, hosts)) => PlayTargets { play: index, pattern, hosts, unreadable: false },
            None => {
                unreadable = true;
                PlayTargets { play: index, pattern: play.hosts.clone(), hosts: Vec::new(), unreadable: true }
            }
        };
        plays.push(entry);
    }
    TargetPlan { view, plays, hosts_vars: names.into_iter().collect(), unreadable }
}

/// The union of the hosts of the plays, in the order of the inventory.
pub fn union(plan: &TargetPlan) -> Vec<usize> {
    let set: BTreeSet<usize> = plan.plays.iter().flat_map(|p| p.hosts.iter().copied()).collect();
    set.into_iter().collect()
}

/// The targeted hosts of a pair, with the connection and the SSH user of each (10.10, 10.16).
/// `files` is the copy of the volume: the function reads the `remote_user` and the `connection:` of
/// each play from the playbook file (10.15, 10.16). The public form is `plan::targets`.
pub(super) fn targets(
    outline: &Outline,
    model: &FolderModel,
    files: &FileMap,
    inventory: &InventoryName,
    values: &[(String, Json)],
) -> Targets {
    let Some(inv) = model.inventories.iter().find(|i| &i.name == inventory) else {
        return Targets { hosts: Vec::new(), hosts_vars: Vec::new(), unreadable: true };
    };
    let tp = plan(outline, inv, values);
    let hosts: Vec<usize> = union(&tp);
    let resolved = connection::resolve(outline, model, files, inventory, &tp, &hosts);
    let targeted = hosts
        .iter()
        .zip(resolved)
        .map(|(index, found)| {
            let host = &inv.hosts[*index];
            let (user, user_source) = match found.user {
                connection::UserResult::One { user, source } => (Some(user), Some(source)),
                _ => (None, None),
            };
            TargetedHost {
                host: host.name.clone(),
                groups: host.groups.clone(),
                connection: found.connection,
                user: if found.connection == Connection::Local { None } else { user },
                user_source: if found.connection == Connection::Local { None } else { user_source },
                state: None,
                held_by: None,
                last_failed: false,
            }
        })
        .collect();
    Targets { hosts: targeted, hosts_vars: tp.hosts_vars, unreadable: tp.unreadable }
}

/// The names of the targeted hosts of the plan, for a caller that needs the names only.
pub fn host_names(tp: &TargetPlan, play: usize) -> Vec<HostName> {
    tp.plays
        .get(play)
        .map(|p| p.hosts.iter().filter_map(|i| HostName::parse(&tp.view.hosts[*i]).ok()).collect())
        .unwrap_or_default()
}
