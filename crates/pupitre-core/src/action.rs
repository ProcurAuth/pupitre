// SPDX-License-Identifier: MIT OR Apache-2.0
//! The six actions of 3.9, the four types of the resource tree (3.7) and the ceiling of 3.11.

/// The name of the one ceiling (3.11).
pub const MAX_HOSTS: &str = "max_hosts";

/// The type of a node of the resource tree (3.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NodeType {
    /// The service.
    Service,
    /// The volume: the one Ansible folder of the instance.
    Volume,
    /// One inventory of the volume.
    Inventory,
    /// One playbook under one inventory: a pair (1.6).
    Playbook,
}

impl NodeType {
    /// The name of the type, as the action document writes it (3.12).
    pub fn name(self) -> &'static str {
        match self {
            NodeType::Service => "service",
            NodeType::Volume => "volume",
            NodeType::Inventory => "inventory",
            NodeType::Playbook => "playbook",
        }
    }

    /// The type of a name, or `None`.
    pub fn from_name(name: &str) -> Option<NodeType> {
        [NodeType::Service, NodeType::Volume, NodeType::Inventory, NodeType::Playbook]
            .into_iter()
            .find(|t| t.name() == name)
    }
}

/// An action of 3.9.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    /// `file.read`
    FileRead,
    /// `file.write`
    FileWrite,
    /// `run.check`
    RunCheck,
    /// `run.apply`
    RunApply,
    /// `key.read`
    KeyRead,
    /// `key.write`
    KeyWrite,
}

impl Action {
    /// The six actions, in the order of 3.9 and of the action document (3.12).
    pub const ALL: [Action; 6] =
        [Action::FileRead, Action::FileWrite, Action::RunCheck, Action::RunApply, Action::KeyRead, Action::KeyWrite];

    /// The name of the action.
    pub fn name(self) -> &'static str {
        match self {
            Action::FileRead => "file.read",
            Action::FileWrite => "file.write",
            Action::RunCheck => "run.check",
            Action::RunApply => "run.apply",
            Action::KeyRead => "key.read",
            Action::KeyWrite => "key.write",
        }
    }

    /// The action of a name, or `None`.
    pub fn from_name(name: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|a| a.name() == name)
    }

    /// The `resource_types` of the action: the type of its node and the types above it (3.9).
    pub fn resource_types(self) -> &'static [NodeType] {
        match self {
            Action::FileRead | Action::FileWrite => &[NodeType::Service, NodeType::Volume, NodeType::Inventory],
            Action::RunCheck | Action::RunApply => {
                &[NodeType::Service, NodeType::Volume, NodeType::Inventory, NodeType::Playbook]
            }
            Action::KeyRead | Action::KeyWrite => &[NodeType::Service],
        }
    }

    /// The ceilings that the action lists (3.11).
    pub fn ceilings(self) -> &'static [&'static str] {
        match self {
            Action::RunCheck | Action::RunApply => &[MAX_HOSTS],
            _ => &[],
        }
    }

    /// True for the actions that exist only with `runner.enabled = true` (3.3).
    pub fn needs_runner(self) -> bool {
        !matches!(self, Action::FileRead | Action::FileWrite)
    }

    /// True for the actions that exist only with `runner.server_key_store = true` (3.3).
    pub fn needs_key_store(self) -> bool {
        matches!(self, Action::KeyRead | Action::KeyWrite)
    }

    /// The description of the action in the action document (3.12).
    pub fn description(self) -> &'static str {
        match self {
            Action::FileRead => "Read the files, the plans, the options and the runs. Never a secret value.",
            Action::FileWrite => "Write, edit and create files.",
            Action::RunCheck => "Start a Check of a pair. Stop a Check.",
            Action::RunApply => "Start an Apply of a pair. Stop an Apply.",
            Action::KeyRead => "List the stored keys of the server. Read one encrypted blob.",
            Action::KeyWrite => "Store a key on the server. Delete a stored key.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p3_9_the_six_actions_have_their_names_and_types() {
        let names: Vec<&str> = Action::ALL.iter().map(|a| a.name()).collect();
        assert_eq!(names, ["file.read", "file.write", "run.check", "run.apply", "key.read", "key.write"]);
        for a in Action::ALL {
            assert_eq!(Action::from_name(a.name()), Some(a));
        }
        assert_eq!(Action::from_name("run.read"), None);
        let types = |a: Action| a.resource_types().iter().map(|t| t.name()).collect::<Vec<_>>();
        assert_eq!(types(Action::FileRead), ["service", "volume", "inventory"]);
        assert_eq!(types(Action::RunApply), ["service", "volume", "inventory", "playbook"]);
        assert_eq!(types(Action::KeyWrite), ["service"]);
    }

    #[test]
    fn p3_11_only_the_run_actions_list_the_ceiling() {
        for a in Action::ALL {
            let has = !a.ceilings().is_empty();
            assert_eq!(has, matches!(a, Action::RunCheck | Action::RunApply), "{}", a.name());
        }
        assert_eq!(Action::RunCheck.ceilings(), [MAX_HOSTS]);
    }

    #[test]
    fn p3_3_the_publication_rules_follow_the_configuration() {
        assert!(!Action::FileWrite.needs_runner());
        assert!(Action::RunCheck.needs_runner());
        assert!(Action::KeyRead.needs_runner() && Action::KeyRead.needs_key_store());
        assert!(!Action::RunApply.needs_key_store());
        assert_eq!(NodeType::from_name("playbook"), Some(NodeType::Playbook));
        assert_eq!(NodeType::from_name("unit"), None);
    }
}
