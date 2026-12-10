// SPDX-License-Identifier: MIT OR Apache-2.0
//! The lock keys of the hosts of a run (4.5).
//!
//! One function serves the route of the pair (5.10, `held_by`) and the creation of a run (4.4 step 11), so
//! the two always agree. The function resolves the address and the port from the outline and from the
//! files. With an outline that has no play, it resolves them from the inventory layers only.

use super::connection::{self, HostConnection};
use super::sources::Resolver;
use super::targets::TargetPlan;
use super::types::{Connection, Outline, StepFlag};
use crate::folder::model::{FileMap, FolderModel, HostName, InventoryName};
use crate::json::Json;

/// One host of a run, with the address and the port that its lock keys use (4.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostAddress {
    /// The inventory host name.
    pub host: HostName,
    /// The connection of the host (10.16).
    pub connection: Connection,
    /// The value of `ansible_host`, or the host name when the inventory sets no `ansible_host`. Lower case.
    pub address: String,
    /// The port of the host as 10.16 resolves it: 22 when no source gives one.
    pub port: u16,
}

/// The address and the port of each host in `hosts` (indexes in `plan.view.hosts`). The result follows
/// the order of `hosts`. A host with a name that 2.1 refuses is left out.
pub fn host_addresses(
    outline: &Outline,
    model: &FolderModel,
    files: &FileMap,
    inventory: &InventoryName,
    plan: &TargetPlan,
    hosts: &[usize],
) -> Vec<HostAddress> {
    let resolver = Resolver::new(outline, model, files, inventory);
    let found: Vec<HostConnection> = connection::resolve(outline, model, files, inventory, plan, hosts);
    let mut out = Vec::with_capacity(found.len());
    for connection in found {
        // The sets of the first play that targets the host give the plays layers (10.13).
        let play = plan
            .view
            .hosts
            .iter()
            .position(|name| name == connection.host.as_str())
            .and_then(|index| plan.plays.iter().find(|p| p.hosts.contains(&index)));
        let sets = play.and_then(|p| outline.plays.get(p.play)).map(|p| p.sets.as_slice()).unwrap_or_default();
        let from_inventory = resolver
            .as_ref()
            .and_then(|r| r.defs(&connection.host, sets, "ansible_host").pop())
            .filter(|def| !def.val.template)
            .and_then(|def| match def.val.json {
                Some(Json::Str(text)) => Some(text),
                _ => None,
            });
        let address = from_inventory.unwrap_or_else(|| connection.host.as_str().to_string()).to_lowercase();
        out.push(HostAddress {
            host: connection.host,
            connection: connection.connection,
            address,
            port: connection.port,
        });
    }
    out
}

/// The lock keys of each host in `hosts` (indexes in `plan.view.hosts`), in the order of `hosts` (4.5). An SSH
/// host has `name:<host>` and `addr:<address>:<port>`. A host with the connection `local` has none.
pub fn lock_keys(
    outline: &Outline,
    model: &FolderModel,
    files: &FileMap,
    inventory: &InventoryName,
    plan: &TargetPlan,
    hosts: &[usize],
) -> Vec<(HostName, Option<[String; 2]>)> {
    host_addresses(outline, model, files, inventory, plan, hosts)
        .into_iter()
        .map(|h| {
            let keys = (h.connection == Connection::Ssh)
                .then(|| [format!("name:{}", h.host), format!("addr:{}:{}", h.address, h.port)]);
            (h.host, keys)
        })
        .collect()
}

/// True when a Check of the outline holds its hosts (4.5): a play or a step with `check_mode: false`.
pub fn check_holds(outline: &Outline) -> bool {
    outline.plays.iter().any(|p| {
        p.check_mode_off || p.steps.iter().chain(&p.handlers).any(|s| s.flags.contains(&StepFlag::CheckModeOff))
    })
}
