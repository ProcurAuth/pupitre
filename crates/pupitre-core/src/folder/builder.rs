// SPDX-License-Identifier: MIT OR Apache-2.0
//! The accumulator that the two readers of a hosts file share (2.2). It keeps the hosts and the
//! groups in the order of the file, merges a host or a group that the file names two times, and
//! gives the implicit parts that Ansible adds: the groups `all` and `ungrouped`.
//!
//! The merge follows `ansible-inventory` (`tests/ci/inventory-parity.sh`):
//!
//! - Each host is a member of `all`. So `all` lists each host, and the host lists no `all`.
//! - A host with no group other than `all` is in `ungrouped`.
//! - Each group with no parent is a child of `all`. `ungrouped` is the first child of `all`.
//! - A variable that the file sets two times for one host or one group keeps the last value
//!   and the line of the last place, as Ansible keeps the last value.

use std::collections::HashMap;

use super::model::{GroupModel, GroupName, HostModel, HostName, VarModel};
use super::refuse::Refusal;

struct GroupAcc {
    name: GroupName,
    line: u32,
    declared: bool,
    hosts: Vec<HostName>,
    children: Vec<usize>,
    vars: Vec<VarModel>,
}

struct HostAcc {
    name: HostName,
    line: u32,
    groups: Vec<usize>,
    vars: Vec<VarModel>,
}

/// The accumulator.
pub(crate) struct Builder {
    groups: Vec<GroupAcc>,
    group_index: HashMap<String, usize>,
    hosts: Vec<HostAcc>,
    host_index: HashMap<String, usize>,
}

/// The result of a reader: the hosts and the groups of the model.
pub(crate) struct Parsed {
    pub hosts: Vec<HostModel>,
    pub groups: Vec<GroupModel>,
}

fn upsert(vars: &mut Vec<VarModel>, var: VarModel) {
    match vars.iter_mut().find(|v| v.name == var.name) {
        Some(slot) => *slot = var,
        None => vars.push(var),
    }
}

/// True when the name ends in `.yml`, `.yaml` or `.json`. ansible-core then reads another vars file for it (2.1).
fn ends_in_vars_extension(name: &str) -> bool {
    matches!(super::classify::extension(name), ".yml" | ".yaml" | ".json")
}

impl Builder {
    pub(crate) fn new() -> Builder {
        let mut builder =
            Builder { groups: Vec::new(), group_index: HashMap::new(), hosts: Vec::new(), host_index: HashMap::new() };
        // Ansible has these two groups before it reads the file.
        for name in ["all", "ungrouped"] {
            let index = builder.groups.len();
            builder.groups.push(GroupAcc {
                name: GroupName::parse(name).expect("the names all and ungrouped follow the rule of 2.1"),
                line: 0,
                declared: true,
                hosts: Vec::new(),
                children: Vec::new(),
                vars: Vec::new(),
            });
            builder.group_index.insert(name.to_string(), index);
        }
        builder
    }

    /// The index of a group. A new group is added at the end. A name outside 2.1 is a refusal.
    pub(crate) fn group(&mut self, name: &str, line: u32) -> Result<usize, Refusal> {
        if let Some(index) = self.group_index.get(name) {
            return Ok(*index);
        }
        let parsed = GroupName::parse(name).map_err(|_| Refusal::new(line, "A group name breaks the rule of 2.1."))?;
        if ends_in_vars_extension(name) {
            return Err(Refusal::new(line, "A group name ends in .yml, .yaml or .json (2.1)."));
        }
        let index = self.groups.len();
        self.groups.push(GroupAcc {
            name: parsed,
            line: 0,
            declared: false,
            hosts: Vec::new(),
            children: Vec::new(),
            vars: Vec::new(),
        });
        self.group_index.insert(name.to_string(), index);
        Ok(index)
    }

    /// Mark a group as declared. Give it the line of the first header that declares it.
    pub(crate) fn declare(&mut self, group: usize, line: u32) {
        let acc = &mut self.groups[group];
        acc.declared = true;
        if acc.line == 0 {
            acc.line = line;
        }
    }

    /// Give a group that is `all` or `ungrouped` its line, when the file names it.
    pub(crate) fn name_builtin(&mut self, group: usize, line: u32) {
        let acc = &mut self.groups[group];
        if acc.line == 0 {
            acc.line = line;
        }
    }

    /// True when the group has been declared.
    pub(crate) fn is_declared(&self, group: usize) -> bool {
        self.groups[group].declared
    }

    /// The index of a host. A new host is added at the end. A name outside 2.1 is a refusal.
    pub(crate) fn host(&mut self, name: &str, line: u32) -> Result<usize, Refusal> {
        if let Some(index) = self.host_index.get(name) {
            return Ok(*index);
        }
        let parsed = HostName::parse(name).map_err(|_| Refusal::new(line, "A host name breaks the rule of 2.1."))?;
        if ends_in_vars_extension(name) {
            return Err(Refusal::new(line, "A host name ends in .yml, .yaml or .json (2.1)."));
        }
        let index = self.hosts.len();
        self.hosts.push(HostAcc { name: parsed, line, groups: Vec::new(), vars: Vec::new() });
        self.host_index.insert(name.to_string(), index);
        Ok(index)
    }

    /// Add a host to a group. The group `all` has each host, so it keeps no list here.
    pub(crate) fn add_host_to_group(&mut self, host: usize, group: usize) {
        if self.groups[group].name.as_str() == "all" {
            return;
        }
        let name = self.hosts[host].name.clone();
        if !self.groups[group].hosts.contains(&name) {
            self.groups[group].hosts.push(name);
        }
        if !self.hosts[host].groups.contains(&group) {
            self.hosts[host].groups.push(group);
        }
    }

    /// Make `child` a child of `parent`. A group that is its own child, and a loop, are refused.
    pub(crate) fn add_child(&mut self, parent: usize, child: usize, line: u32) -> Result<(), Refusal> {
        if parent == child {
            return Err(Refusal::new(line, "A group is a child of itself."));
        }
        if self.groups[parent].children.contains(&child) {
            return Ok(());
        }
        // A loop exists when `parent` is below `child`.
        let mut stack = vec![child];
        let mut seen = vec![false; self.groups.len()];
        while let Some(at) = stack.pop() {
            if at == parent {
                return Err(Refusal::new(line, "The children of the groups make a loop."));
            }
            if std::mem::replace(&mut seen[at], true) {
                continue;
            }
            stack.extend(self.groups[at].children.iter().copied());
        }
        self.groups[parent].children.push(child);
        Ok(())
    }

    pub(crate) fn set_group_var(&mut self, group: usize, var: VarModel) {
        upsert(&mut self.groups[group].vars, var);
    }

    pub(crate) fn set_host_var(&mut self, host: usize, var: VarModel) {
        upsert(&mut self.hosts[host].vars, var);
    }

    /// Give the hosts and the groups, with the implicit parts.
    pub(crate) fn finish(self) -> Parsed {
        let all = 0usize;
        let ungrouped = 1usize;
        let mut has_parent = vec![false; self.groups.len()];
        for group in &self.groups {
            for child in &group.children {
                has_parent[*child] = true;
            }
        }
        // The children of `all`: `ungrouped`, the explicit children, then each group with no parent.
        let mut all_children: Vec<usize> = vec![ungrouped];
        for child in &self.groups[all].children {
            if !all_children.contains(child) {
                all_children.push(*child);
            }
        }
        for (index, parent) in has_parent.iter().enumerate() {
            if index != all && !parent && !all_children.contains(&index) {
                all_children.push(index);
            }
        }
        let names: Vec<GroupName> = self.groups.iter().map(|g| g.name.clone()).collect();
        let mut hosts = Vec::with_capacity(self.hosts.len());
        let mut ungrouped_hosts: Vec<HostName> = self.groups[ungrouped].hosts.clone();
        for host in &self.hosts {
            let mut groups: Vec<GroupName> = host.groups.iter().map(|g| names[*g].clone()).collect();
            if groups.is_empty() {
                groups.push(names[ungrouped].clone());
                ungrouped_hosts.push(host.name.clone());
            }
            hosts.push(HostModel { name: host.name.clone(), line: host.line, groups, vars: host.vars.clone() });
        }
        let all_hosts: Vec<HostName> = self.hosts.iter().map(|h| h.name.clone()).collect();
        let mut groups = Vec::with_capacity(self.groups.len());
        for (index, group) in self.groups.iter().enumerate() {
            let (members, children): (Vec<HostName>, Vec<GroupName>) = if index == all {
                (all_hosts.clone(), all_children.iter().map(|c| names[*c].clone()).collect())
            } else if index == ungrouped {
                (ungrouped_hosts.clone(), group.children.iter().map(|c| names[*c].clone()).collect())
            } else {
                (group.hosts.clone(), group.children.iter().map(|c| names[*c].clone()).collect())
            };
            groups.push(GroupModel {
                name: group.name.clone(),
                line: group.line,
                hosts: members,
                children,
                vars: group.vars.clone(),
            });
        }
        Parsed { hosts, groups }
    }
}
