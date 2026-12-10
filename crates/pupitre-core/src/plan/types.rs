// SPDX-License-Identifier: MIT OR Apache-2.0
//! The types of the plan (10.8, 10.9, 10.12 to 10.14): the outline that the helper
//! writes, the step key, the sources of a value, the Run variables, the matrix and the write
//! target. The members are the members of the JSON forms of 5.10 to 5.12.

use std::collections::BTreeMap;
use std::fmt;

use crate::edit::{EditTarget, PathStep};
use crate::folder::model::{GroupName, HostName, InventoryName, RelPath};
use crate::json::Json;
use crate::run::RunStatus;

/// The step key (10.9): the SHA-256 of a text that the helper and the callback plugin make, as
/// 64 lower-case hexadecimal characters.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StepKey(String);

impl StepKey {
    /// Read the text form. Another form is `None`.
    pub fn parse(text: &str) -> Option<StepKey> {
        crate::etag::parse_hex32(text).map(|_| StepKey(text.to_string()))
    }

    /// The text form.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for StepKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

macro_rules! plan_enum {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident => $text:expr,)+ }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $name {
            $($(#[$vdoc])* $variant,)+
        }

        impl $name {
            /// The closed list, in the order of the specification.
            pub const ALL: &'static [$name] = &[$($name::$variant,)+];

            /// The name, as the specification writes it.
            pub fn name(self) -> &'static str {
                match self {
                    $($name::$variant => $text,)+
                }
            }

            /// The value of a name, or `None`.
            pub fn from_name(name: &str) -> Option<$name> {
                $name::ALL.iter().copied().find(|v| v.name() == name)
            }
        }
    };
}

plan_enum!(
    /// The reason that a fact is unknown (10.7).
    UnknownReason {
        /// `hostvars`, `vars` or `lookup("vars")` with a name that is not a constant.
        Indirect => "indirect",
        /// A lookup other than `vars`.
        Lookup => "lookup",
        /// The `hosts` of a play is a pattern that the helper cannot read (10.10).
        HostsPattern => "hosts_pattern",
        /// A `set_fact` whose names come from a template.
        TemplatedFact => "templated_fact",
        /// A value or a file of Ansible Vault.
        Encrypted => "encrypted",
        /// A step above `runner.plan.max_uses_per_step`.
        TooManyUses => "too_many_uses",
        /// The loader of Ansible refused a part of the code.
        LoadError => "load_error",
    }
);

plan_enum!(
    /// The value of `facts` of a play (10.8).
    FactsMode {
        /// The play gathers facts.
        Yes => "yes",
        /// The play gathers no fact.
        No => "no",
        /// The plan cannot tell.
        Unknown => "unknown",
    }
);

plan_enum!(
    /// A flag of a step (10.8), in byte order.
    StepFlag {
        /// The step runs in a mode that can change a host in a Check.
        CheckModeOff => "check_mode_off",
        /// The step has `check_mode: true`.
        CheckModeOn => "check_mode_on",
        /// The step comes from a dynamic include.
        Dynamic => "dynamic",
        /// The step reads facts.
        Facts => "facts",
        /// The step is a handler.
        Handler => "handler",
        /// The step has `ignore_errors`.
        IgnoreErrors => "ignore_errors",
        /// The step has a loop.
        Loop => "loop",
        /// The step has the tag `never`.
        Never => "never",
        /// The step has `no_log`.
        NoLog => "no_log",
        /// The step notifies a handler.
        Notify => "notify",
        /// The step has `run_once`.
        RunOnce => "run_once",
        /// The step has a `when`.
        When => "when",
    }
);

plan_enum!(
    /// How a step defines a name (10.8).
    DefineHow {
        /// `register`.
        Register => "register",
        /// `set_fact`.
        SetFact => "set_fact",
        /// A `loop_var`.
        LoopVar => "loop_var",
    }
);

plan_enum!(
    /// The source of a set of variables (10.8).
    SetSource {
        /// `vars:` of a play.
        PlayVars => "play_vars",
        /// A file of `vars_files`.
        VarsFile => "vars_file",
        /// A file that an `include_vars` step loads.
        IncludeVars => "include_vars",
        /// `defaults` of a role.
        RoleDefault => "role_default",
        /// `vars` of a role.
        RoleVars => "role_vars",
        /// `vars:` of a block.
        BlockVars => "block_vars",
        /// `vars:` of a task.
        TaskVars => "task_vars",
        /// A parameter of a `roles` entry.
        RoleParam => "role_param",
        /// `vars:` of `include_role` or `include_tasks`.
        IncludeParam => "include_param",
    }
);

plan_enum!(
    /// The kind of a value in a set of variables (10.8).
    ValueKind {
        /// A text.
        Text => "text",
        /// An integer.
        Integer => "integer",
        /// A float.
        Float => "float",
        /// A boolean.
        Boolean => "boolean",
        /// `null`.
        Null => "null",
        /// A text with a template marker.
        Template => "template",
        /// A mapping.
        Object => "object",
        /// A sequence.
        List => "list",
        /// A value of Ansible Vault.
        Encrypted => "encrypted",
    }
);

plan_enum!(
    /// The status of an outline (10.8).
    OutlineStatus {
        /// No member `unknown` has an entry.
        Complete => "complete",
        /// A member `unknown` has an entry.
        Partial => "partial",
    }
);

/// A segment of the access path of a use or a value: a text or an integer (10.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathSeg {
    /// An attribute or a constant text subscript.
    Name(String),
    /// A constant integer subscript.
    Index(u32),
}

/// One read of a variable by a step (10.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Use {
    /// The name of the variable.
    pub name: String,
    /// The access path after the name.
    pub path: Vec<PathSeg>,
    /// The fields of the task that read it.
    pub fields: Vec<String>,
    /// True when a subscript that is not a constant ended the path.
    pub open: bool,
    /// True when a default or a test of `is defined` guards the use.
    pub guarded: bool,
    /// The host of `hostvars["<host>"]`. `None` for the host of the step.
    pub host: Option<String>,
}

/// An entry of a member `unknown` (10.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unknown {
    /// The reason.
    pub reason: UnknownReason,
    /// The class of a `load_error`.
    pub class: Option<String>,
    /// The file, when Ansible gives it.
    pub file: Option<String>,
    /// The line, when Ansible gives it.
    pub line: Option<u32>,
    /// The plugin of a `lookup`.
    pub plugin: Option<String>,
}

/// A name that a step defines (10.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Define {
    /// How the step defines it.
    pub how: DefineHow,
    /// The name.
    pub name: String,
}

/// The import or the include of a step (10.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Include {
    /// The kind, for example `include_tasks`.
    pub kind: String,
    /// The constant target.
    pub target: String,
}

/// One task or handler of a play (10.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// The step key (10.9).
    pub key: StepKey,
    /// The name of the task, or the name of its action.
    pub name: String,
    /// The full name of the module or the action.
    pub action: String,
    /// The file of the task.
    pub file: String,
    /// The line of the task.
    pub line: u32,
    /// The role of the task, when it is in a role.
    pub role: Option<String>,
    /// The flags, in byte order.
    pub flags: Vec<StepFlag>,
    /// The ids of the sets of variables that the step sees.
    pub sets: Vec<u32>,
    /// The uses. `None` when the answer has no host (5.11).
    pub uses: Option<Vec<Use>>,
    /// The names that the step defines.
    pub defines: Vec<Define>,
    /// The import or include of the step.
    pub include: Option<Include>,
    /// The reasons that apply to the step.
    pub unknown: Vec<Unknown>,
}

/// One play (10.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Play {
    /// The number of the play, from 1.
    pub play: u32,
    /// The name of the play.
    pub name: String,
    /// The `hosts` pattern, as text.
    pub hosts: String,
    /// The `facts` value.
    pub facts: FactsMode,
    /// The ids of the sets of variables of the play.
    pub sets: Vec<u32>,
    /// The steps, in the order of the run.
    pub steps: Vec<Step>,
    /// The handlers, in the order of the play.
    pub handlers: Vec<Step>,
    /// The reasons that apply to the play.
    pub unknown: Vec<Unknown>,
    /// True when the play has `connection: local` (9.7).
    pub controller: bool,
    /// True when a step of the play has `check_mode` false or a template (4.5).
    pub check_mode_off: bool,
}

/// The value of a variable in a set (10.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetValue {
    /// The kind.
    pub kind: ValueKind,
    /// The scalar as YAML writes it, when it has 256 bytes or less. For a template, the text.
    pub text: Option<String>,
    /// The uses of a template.
    pub uses: Vec<Use>,
    /// The paths inside an object or a list, names only, to a depth of 8.
    pub paths: Vec<Vec<PathSeg>>,
}

/// One variable of a set (10.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetVar {
    /// The name.
    pub name: String,
    /// The line.
    pub line: u32,
    /// The value.
    pub value: SetValue,
}

/// A set of variables that the code defines (10.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarSet {
    /// The id of the set.
    pub id: u32,
    /// The source.
    pub source: SetSource,
    /// The file.
    pub file: String,
    /// The role, when the set belongs to one.
    pub role: Option<String>,
    /// The variables, in the order of the text.
    pub variables: Vec<SetVar>,
}

/// The outline of a playbook (10.8). It is the canonical object that the helper writes and the
/// store keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outline {
    /// The version of ansible-core, as `ansible-playbook --version` gives it.
    pub ansible: String,
    /// Each file that the helper read, with its SHA-256 (64 lower-case hexadecimal characters).
    pub files: BTreeMap<RelPath, String>,
    /// The path of the playbook.
    pub playbook: RelPath,
    /// The plays, in the order of the run.
    pub plays: Vec<Play>,
    /// The names that ansible-core reserves.
    pub reserved: Vec<String>,
    /// The sets of variables.
    pub sets: Vec<VarSet>,
    /// `complete`, or `partial` when a member `unknown` has an entry.
    pub status: OutlineStatus,
}

plan_enum!(
    /// A layer of 10.13, weakest first.
    Layer {
        /// `defaults` of a role.
        RoleDefaults => "role_defaults",
        /// `vars:` of a group in the hosts file.
        InventoryGroupVars => "inventory_group_vars",
        /// `group_vars/all`.
        GroupVarsAll => "group_vars_all",
        /// `group_vars/<group>`.
        GroupVars => "group_vars",
        /// A host entry in the hosts file.
        InventoryHostVars => "inventory_host_vars",
        /// `host_vars/<host>`.
        HostVars => "host_vars",
        /// `vars` and `vars_prompt` of a play.
        PlayVars => "play_vars",
        /// `vars_files` of a play.
        PlayVarsFiles => "play_vars_files",
        /// `vars` of a role, or `vars:` of a `roles` entry.
        RoleVars => "role_vars",
        /// `vars:` of a block or a task.
        BlockTaskVars => "block_task_vars",
        /// A file that an `include_vars` step loads.
        IncludeVars => "include_vars",
        /// The keys of a `roles` entry that are not keywords.
        RoleParams => "role_params",
        /// `vars:` of `include_role` and `include_tasks`.
        IncludeParams => "include_params",
        /// The Run variables of the run (`-e`): the strongest layer.
        ExtraVars => "extra_vars",
    }
);

/// Where the value of a variable on a host comes from (10.13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// A layer of the table of 10.13.
    Layer(Layer),
    /// A fact: no value in the plan.
    Fact,
    /// A registered value: no value in the plan.
    Registered,
    /// A loop variable: no value in the plan.
    Loop,
    /// A name that Ansible reserves.
    Ansible,
    /// A name with no layer.
    Undefined,
    /// A name with a reason of 10.7.
    Unknown,
}

/// One item of the chain of a use on a host (10.13). The winner is first.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainItem {
    /// The layer.
    pub layer: Layer,
    /// The file.
    pub file: RelPath,
    /// The line.
    pub line: u32,
    /// The value. `None` is `hidden` for a vault value.
    pub value: Option<Json>,
}

plan_enum!(
    /// The type of a Run variable (10.12).
    VarType {
        /// `text`.
        Text => "text",
        /// `integer`.
        Integer => "integer",
        /// `float`.
        Float => "float",
        /// `boolean`.
        Boolean => "boolean",
        /// `list`.
        List => "list",
        /// `object`.
        Object => "object",
    }
);

plan_enum!(
    /// The kind of a Run variable (10.12).
    RunVarKind {
        /// A variable of `vars:` of the first play.
        Play => "play",
        /// An entry of `vars_prompt`.
        Prompt => "prompt",
        /// A required argument of `argument_specs`.
        Spec => "spec",
    }
);

/// The first selected host whose layer also defines a Run variable (10.13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostMark {
    /// The host.
    pub host: HostName,
    /// The file of the host layer.
    pub file: RelPath,
    /// The line.
    pub line: u32,
}

/// A Run variable (10.12, 5.10).
#[derive(Debug, Clone, PartialEq)]
pub struct RunVar {
    /// The name.
    pub name: String,
    /// The type.
    pub var_type: VarType,
    /// The value in the file. `None` when the variable has no value.
    pub value: Option<Json>,
    /// The default of the entry or of the argument.
    pub default: Option<Json>,
    /// True when a value is necessary.
    pub required: bool,
    /// True when the Run tab cannot edit the value.
    pub read_only: bool,
    /// True for a vault value.
    pub hidden: bool,
    /// The kind.
    pub kind: RunVarKind,
    /// The role of a variable of kind `spec`.
    pub role: Option<String>,
    /// The description.
    pub description: Option<String>,
    /// The file that defines the variable.
    pub file: Option<RelPath>,
    /// The line in that file.
    pub line: Option<u32>,
    /// The key path of the value in `file`, in the form `yaml` of 5.16 (5.10). `None` when
    /// `read_only` is true.
    pub path: Option<Vec<PathStep>>,
    /// The first selected host whose layer also defines the name.
    pub host_mark: Option<HostMark>,
}

plan_enum!(
    /// The kind of a section of the matrix (5.12).
    SectionKind {
        /// A variable that a host layer defines.
        Host => "host",
        /// A variable that a group layer defines.
        Group => "group",
        /// A variable that a role defines.
        Role => "role",
    }
);

/// One cell of the matrix (5.12): the winner for one host and one variable.
#[derive(Debug, Clone, PartialEq)]
pub struct MatrixCell {
    /// The value. `None` for a hidden row.
    pub value: Option<Json>,
    /// The layer of the winner.
    pub layer: Layer,
    /// The file of the winner.
    pub file: RelPath,
    /// The line of the winner.
    pub line: u32,
    /// True when a host layer wins and the layer `role_defaults` also defines the name.
    pub overrides: bool,
    /// True when the layer `play_vars`, `play_vars_files` or `role_vars` also defines the name.
    /// A task of the play then sees the value of the play (10.13).
    pub play_wins: bool,
}

/// One row of the matrix (5.12).
#[derive(Debug, Clone, PartialEq)]
pub struct MatrixRow {
    /// The name of the variable.
    pub name: String,
    /// The type.
    pub var_type: VarType,
    /// The description.
    pub description: Option<String>,
    /// True for a vault value.
    pub hidden: bool,
    /// One cell for each host that defines the variable.
    pub cells: BTreeMap<HostName, MatrixCell>,
}

/// One section of the matrix (5.12).
#[derive(Debug, Clone, PartialEq)]
pub struct MatrixSection {
    /// The kind.
    pub kind: SectionKind,
    /// The label, for example `host_vars`.
    pub label: String,
    /// The folder of the definitions.
    pub path: String,
    /// The rows.
    pub rows: Vec<MatrixRow>,
}

/// The matrix of the host variables of the selected hosts (5.12).
#[derive(Debug, Clone, PartialEq)]
pub struct Matrix {
    /// The selected hosts, in the order of the request.
    pub hosts: Vec<HostName>,
    /// The sections.
    pub sections: Vec<MatrixSection>,
}

/// The write target of a value (10.14): the file and the closed edit form of 2.13.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteTarget {
    /// The file that the edit writes.
    pub file: RelPath,
    /// The edit form.
    pub target: EditTarget,
}

/// The place of a value: a file and a line (5.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The file.
    pub file: RelPath,
    /// The line.
    pub line: u32,
}

plan_enum!(
    /// The connection of a host (10.16).
    Connection {
        /// The host uses SSH.
        Ssh => "ssh",
        /// The host uses `connection: local`.
        Local => "local",
    }
);

/// One targeted host in the answer of 5.10.
#[derive(Debug, Clone, PartialEq)]
pub struct TargetedHost {
    /// The host.
    pub host: HostName,
    /// The groups of the host.
    pub groups: Vec<GroupName>,
    /// The connection.
    pub connection: Connection,
    /// The SSH user. `None` for a local host or when no user is found.
    pub user: Option<String>,
    /// The file and the line of the user.
    pub user_source: Option<Place>,
    /// The state of the host in the newest run that has it (4.27). `None` when no run has it.
    pub state: Option<String>,
    /// The id of the live run that holds the host (4.5).
    pub held_by: Option<String>,
    /// True when the newest run with the host failed on it.
    pub last_failed: bool,
}

/// The rollout of one play in the answer of 5.10 (10.15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayView {
    /// The name of the play.
    pub name: String,
    /// The file of the play.
    pub file: RelPath,
    /// The line of the play.
    pub line: u32,
    /// The rollout keys as text (`serial`, `strategy`, `throttle`, `order`, ...).
    pub keys: BTreeMap<String, String>,
    /// The `hosts:` pattern.
    pub hosts_expr: String,
    /// The batches of the selected hosts, in the order of the run.
    pub batches: Vec<Vec<HostName>>,
    /// The value of `forks`.
    pub forks: u32,
    /// The source of `forks`: `file`, `pupitre` or `default`, with the place for `file`.
    pub forks_source: ForksSource,
}

/// The source of `forks` (10.17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForksSource {
    /// The source.
    pub source: crate::run::OptionSource,
    /// The file, when the source is `file`.
    pub file: Option<RelPath>,
    /// The line, when the source is `file`.
    pub line: Option<u32>,
}

/// One used file (10.11, 5.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedFile {
    /// The path.
    pub path: RelPath,
    /// True when the path depends on a variable.
    pub dynamic: bool,
    /// True when the file is refused (2.7).
    pub refused: bool,
}

/// One refused file of the used files with its rule ids (5.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedUse {
    /// The path.
    pub path: String,
    /// The ids of the rules that refuse it.
    pub rules: Vec<String>,
}

/// The answer of `POST /api/pair` (5.10): the view of one pair.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanAnswer {
    /// `idle` when the pair has no run, else the status of its newest run.
    pub state: Option<RunStatus>,
    /// The inventory of the pair.
    pub inventory: InventoryName,
    /// The targeted hosts, in inventory order.
    pub targeted: Vec<TargetedHost>,
    /// The names of the Run variables that feed a `hosts:` pattern.
    pub hosts_vars: Vec<String>,
    /// True when a pattern cannot be read (10.10).
    pub hosts_unreadable: bool,
    /// True when the pair needs a vault password (10.18).
    pub vault_needed: bool,
    /// True when a Check of the pair holds its hosts (4.5).
    pub holds_hosts: bool,
    /// The Run variables (10.12).
    pub variables: Vec<RunVar>,
    /// The plays.
    pub plays: Vec<PlayView>,
    /// The used files (10.11).
    pub used_files: Vec<UsedFile>,
    /// The refused files of the used files and of the inventory files.
    pub refused_files: Vec<RefusedUse>,
    /// The count of problems in these files.
    pub problems_count: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p10_9_a_step_key_has_64_lower_case_hexadecimal_characters() {
        let ok = "0123456789abcdef".repeat(4);
        assert_eq!(StepKey::parse(&ok).unwrap().as_str(), ok);
        assert!(StepKey::parse(&ok[1..]).is_none());
        assert!(StepKey::parse(&ok.to_uppercase()).is_none());
    }

    #[test]
    fn p10_7_the_unknown_reasons_are_the_closed_list() {
        let names: Vec<&str> = UnknownReason::ALL.iter().map(|r| r.name()).collect();
        assert_eq!(
            names,
            ["indirect", "lookup", "hosts_pattern", "templated_fact", "encrypted", "too_many_uses", "load_error"]
        );
        assert_eq!(UnknownReason::from_name("lookup"), Some(UnknownReason::Lookup));
    }

    #[test]
    fn p10_8_the_step_flags_are_in_byte_order() {
        let names: Vec<&str> = StepFlag::ALL.iter().map(|f| f.name()).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted);
        assert_eq!(names.len(), 12);
    }

    #[test]
    fn p10_13_the_layers_are_in_the_order_of_the_table() {
        assert_eq!(Layer::ALL.len(), 14);
        assert_eq!(Layer::ALL[0], Layer::RoleDefaults);
        assert_eq!(Layer::ALL[13], Layer::ExtraVars);
        assert!(Layer::ALL.windows(2).all(|w| w[0] < w[1]));
    }
}
