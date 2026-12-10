// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rule set of each phase of the sandbox and the file `sandbox.json` (4.20, 4.22).
//!
//! The runner builds the rules of the four phases from its settings and the folders of a run,
//! then writes them in the canonical form of 2.4. The commands of the sandbox read the file with a
//! closed schema: an unknown member or a missing member is an error. This module does no system
//! call: it is pure, so a test checks the tables of the specification without a kernel.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use pupitre_core::json::{self, Json, Members, ReadLimits};

use crate::child::RunFolders;
use crate::settings::{HelperSettings, SandboxMode, Settings};

/// The version of the form of the file `sandbox.json`.
pub const FORMAT_VERSION: u64 = 1;

/// The largest `sandbox.json` that a command reads, in bytes.
pub const MAX_RULES_BYTES: usize = 1 << 20;

/// The phases of the sandbox (4.20, 4.22). The runner and the helper of the plan use `Main` and
/// `Plan` through `sandbox-exec`. The commands `ssh-broker` and `ssh-signer` use `Ssh` and `Signer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SandboxPhase {
    /// The main phase of Ansible.
    Main,
    /// The helper of the plan (10.4).
    Plan,
    /// The SSH broker (4.22).
    Ssh,
    /// The SSH signer (4.22).
    Signer,
}

impl SandboxPhase {
    /// The four phases, in the order of the specification.
    pub const ALL: [SandboxPhase; 4] =
        [SandboxPhase::Main, SandboxPhase::Plan, SandboxPhase::Ssh, SandboxPhase::Signer];

    /// The name of the phase in `sandbox.json`.
    pub fn name(self) -> &'static str {
        match self {
            SandboxPhase::Main => "main",
            SandboxPhase::Plan => "plan",
            SandboxPhase::Ssh => "ssh",
            SandboxPhase::Signer => "signer",
        }
    }

    /// The phase of a name, or `None`.
    pub fn from_name(name: &str) -> Option<SandboxPhase> {
        SandboxPhase::ALL.into_iter().find(|p| p.name() == name)
    }
}

/// The class of a path rule: the table "Rights of Landlock" of 4.20.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Access {
    /// `READ_FILE`, `READ_DIR`, `EXECUTE`
    ReadExecute,
    /// `READ_FILE`, `READ_DIR`
    Read,
    /// `READ_FILE`, `READ_DIR`, `WRITE_FILE`, `TRUNCATE`, `MAKE_REG`, `MAKE_DIR`, `REMOVE_FILE`, `REMOVE_DIR`
    ReadWrite,
    /// `WRITE_FILE` only
    Append,
    /// `READ_FILE`, `WRITE_FILE`, `TRUNCATE`, `MAKE_REG`, `REMOVE_FILE`, and no `READ_DIR`
    NoList,
    /// The class `ReadWrite` and `MAKE_SOCK`. Only the folder of the broker gets it (4.22).
    ReadWriteSocket,
}

impl Access {
    /// The name of the class in `sandbox.json`.
    pub fn name(self) -> &'static str {
        match self {
            Access::ReadExecute => "read_execute",
            Access::Read => "read",
            Access::ReadWrite => "read_write",
            Access::Append => "append",
            Access::NoList => "no_list",
            Access::ReadWriteSocket => "read_write_socket",
        }
    }

    /// The class of a name, or `None`.
    pub fn from_name(name: &str) -> Option<Access> {
        [Access::ReadExecute, Access::Read, Access::ReadWrite, Access::Append, Access::NoList, Access::ReadWriteSocket]
            .into_iter()
            .find(|a| a.name() == name)
    }
}

/// One path rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsRule {
    /// The class of the rights.
    pub access: Access,
    /// The absolute path of a file or of a folder. The rule covers the folder and each path below it.
    pub path: PathBuf,
    /// A rule that only gives a right can skip a path that does not exist: the system folders
    /// that a machine can lack, and the folders that a run makes only when it needs them. A path
    /// that is not optional and does not exist stops the sandbox.
    pub optional: bool,
}

/// The families of sockets that the seccomp filter permits (4.20, the list of `socket`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SocketPolicy {
    /// `AF_UNIX`: only the main phase and the phase `ssh`.
    pub unix: bool,
    /// `AF_INET` and `AF_INET6` (UDP and TCP with the protocol 0 or the protocol of the type), and
    /// `AF_NETLINK` with `NETLINK_ROUTE`.
    pub inet: bool,
    /// The call `listen`: only the phase `ssh`, which listens on its Unix sockets (4.20). Landlock of ABI 6
    /// does not control `listen`, and a `listen` with no `bind` takes a free TCP port. Elsewhere the filter
    /// gives `EPERM`.
    pub listen: bool,
}

/// The rules of one phase. The scopes of Landlock are the same in each phase: the signals and the
/// abstract Unix sockets stay inside the sandbox (4.20). `socketpair` is always permitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhaseRules {
    /// The path rules.
    pub fs: Vec<FsRule>,
    /// The ports of `connect` for TCP.
    pub tcp_connect: Vec<u16>,
    /// The ports of `bind` for TCP. Each phase has none (4.20).
    pub tcp_bind: Vec<u16>,
    /// The sockets that the seccomp filter permits.
    pub sockets: SocketPolicy,
}

/// The content of `sandbox.json`: the mode and the rules of the four phases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    /// `runner.sandbox`. With `none`, a process does the steps 1 to 4 of 4.20 only.
    pub mode: SandboxMode,
    /// The rules of each phase. The reader and `for_run` give the four phases.
    pub phases: BTreeMap<SandboxPhase, PhaseRules>,
}

/// An error of the reader of `sandbox.json`: the text names the member and the problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesError(pub String);

impl fmt::Display for RulesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RulesError {}

/// The files of `/etc` in reach and the folder `ssl` (4.20). No other file of `/etc` is in reach.
pub const ETC_FILES: [&str; 8] = [
    "/etc/passwd",
    "/etc/group",
    "/etc/nsswitch.conf",
    "/etc/hosts",
    "/etc/resolv.conf",
    "/etc/gai.conf",
    "/etc/localtime",
    "/etc/ld.so.cache",
];

/// The folder of `/etc` in reach (4.20).
pub const ETC_FOLDER: &str = "/etc/ssl";

/// The system folders with the right to execute (4.20). A machine can lack some of them.
const SYSTEM_FOLDERS: [&str; 6] = ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64"];

/// The devices that a child can read (4.20).
const READ_DEVICES: [&str; 3] = ["/dev/zero", "/dev/random", "/dev/urandom"];

/// The fixed paths of the sandbox (4.20, 4.22): the paths that a phase reads, from the same constants as the rules
/// of the phases. The start check of C6 keeps the configuration file, the secrets, the store and the runs outside
/// each of them (6.16). The list holds the system folders, the files of `/etc` of 4.20, `/etc/ssl`, `/proc`,
/// `/dev/null`, the devices that a child reads and `/dev/shm`.
pub fn fixed_paths() -> Vec<&'static str> {
    let mut paths: Vec<&'static str> = SYSTEM_FOLDERS.to_vec();
    paths.extend(ETC_FILES);
    paths.push(ETC_FOLDER);
    paths.push("/proc");
    paths.push("/dev/null");
    paths.extend(READ_DEVICES);
    paths.push(SHM_FOLDER);
    paths
}

/// The folder of the queues of Ansible (4.20).
const SHM_FOLDER: &str = "/dev/shm";

fn rule(access: Access, path: impl Into<PathBuf>, optional: bool) -> FsRule {
    FsRule { access, path: path.into(), optional }
}

/// The files of `/etc` in reach, as optional read rules: a machine can lack `gai.conf` or `ssl`.
fn etc_rules() -> Vec<FsRule> {
    let mut rules: Vec<FsRule> = ETC_FILES.iter().map(|p| rule(Access::Read, *p, true)).collect();
    rules.push(rule(Access::Read, ETC_FOLDER, true));
    rules
}

/// The rules of the program of Ansible, the main phase (4.20). The files `vars.json` and
/// `vault-pass` can be absent (4.14, 4.15), so their rules are optional. The run makes `pupitre.json`
/// and the folder `render` in each run, so their rules are not.
fn ansible_rules(settings: &Settings, folders: &RunFolders) -> PhaseRules {
    let mut fs: Vec<FsRule> = SYSTEM_FOLDERS.iter().map(|p| rule(Access::ReadExecute, *p, true)).collect();
    fs.extend(settings.sandbox_read_paths.iter().map(|p| rule(Access::ReadExecute, p, false)));
    fs.extend(settings.collections_paths.iter().map(|p| rule(Access::ReadExecute, p, false)));
    fs.extend(etc_rules());
    fs.push(rule(Access::Read, "/proc", false));
    fs.extend(READ_DEVICES.iter().map(|p| rule(Access::Read, *p, true)));
    fs.push(rule(Access::Read, folders.copy(), false));
    fs.push(rule(Access::Read, folders.callback_plugins(), false));
    fs.push(rule(Access::Read, folders.empty(), false));
    fs.push(rule(Access::Read, folders.vars_file(), true));
    fs.push(rule(Access::Read, folders.pupitre_file(), false));
    fs.push(rule(Access::Read, folders.vault_pass(), true));
    fs.push(rule(Access::ReadWrite, "/dev/null", false));
    fs.push(rule(Access::ReadWrite, folders.home(), false));
    fs.push(rule(Access::ReadWrite, folders.tmp(), false));
    fs.push(rule(Access::ReadWrite, folders.render(), false));
    fs.push(rule(Access::Append, folders.events_file(), false));
    // The queues of Ansible need `/dev/shm`, with no right to list it (4.20).
    fs.push(rule(Access::NoList, SHM_FOLDER, false));
    PhaseRules {
        fs,
        tcp_connect: Vec::new(),
        tcp_bind: Vec::new(),
        sockets: SocketPolicy { unix: true, inet: true, listen: false },
    }
}

/// The rules of the helper of the plan (4.20, 10.3). The helper reads the whole run copy: it loads
/// the inventory and its `group_vars` too.
fn plan_rules(settings: &HelperSettings, folders: &RunFolders) -> PhaseRules {
    let plan = folders.run.join("plan");
    let mut fs: Vec<FsRule> = SYSTEM_FOLDERS.iter().map(|p| rule(Access::ReadExecute, *p, true)).collect();
    fs.extend(settings.sandbox_read_paths.iter().map(|p| rule(Access::ReadExecute, p, false)));
    fs.extend(settings.collections_paths.iter().map(|p| rule(Access::ReadExecute, p, false)));
    fs.extend(etc_rules());
    fs.push(rule(Access::Read, "/proc", false));
    fs.extend(READ_DEVICES.iter().map(|p| rule(Access::Read, *p, true)));
    fs.push(rule(Access::Read, folders.copy(), false));
    fs.push(rule(Access::Read, folders.empty(), false));
    for file in ["input.json", "pupitre_plan.py", "ansible.cfg"] {
        fs.push(rule(Access::Read, plan.join(file), false));
    }
    fs.push(rule(Access::ReadWrite, "/dev/null", false));
    for folder in ["home", "tmp", "out"] {
        fs.push(rule(Access::ReadWrite, plan.join(folder), false));
    }
    PhaseRules {
        fs,
        tcp_connect: Vec::new(),
        tcp_bind: Vec::new(),
        sockets: SocketPolicy { unix: false, inet: true, listen: false },
    }
}

/// The rules of `ssh-broker` (4.22).
fn ssh_rules(settings: &Settings, folders: &RunFolders) -> PhaseRules {
    let mut fs = etc_rules();
    fs.push(rule(Access::Read, "/proc", false));
    fs.push(rule(Access::Read, "/dev/urandom", false));
    fs.push(rule(Access::Read, &settings.known_hosts_file, false));
    fs.push(rule(Access::Read, folders.run.join("ssh.json"), false));
    fs.push(rule(Access::ReadWriteSocket, folders.secrets.join("ssh"), false));
    let mut ports = settings.ssh_ports.clone();
    ports.sort_unstable();
    ports.dedup();
    PhaseRules {
        fs,
        tcp_connect: ports,
        tcp_bind: Vec::new(),
        sockets: SocketPolicy { unix: true, inet: true, listen: true },
    }
}

/// The rules of `ssh-signer` (4.22): no path, no network and no socket. The signer uses its
/// socket pair only.
fn signer_rules() -> PhaseRules {
    PhaseRules::closed()
}

impl PhaseRules {
    /// A phase with no path, no network and no socket.
    fn closed() -> PhaseRules {
        PhaseRules {
            fs: Vec::new(),
            tcp_connect: Vec::new(),
            tcp_bind: Vec::new(),
            sockets: SocketPolicy { unix: false, inet: false, listen: false },
        }
    }
}

impl Rules {
    /// The rules of the four phases of one run (4.20, 4.22).
    pub fn for_run(settings: &Settings, folders: &RunFolders) -> Rules {
        let mut phases = BTreeMap::new();
        phases.insert(SandboxPhase::Main, ansible_rules(settings, folders));
        phases.insert(SandboxPhase::Plan, plan_rules(&settings.helper(), folders));
        phases.insert(SandboxPhase::Ssh, ssh_rules(settings, folders));
        phases.insert(SandboxPhase::Signer, signer_rules());
        Rules { mode: settings.sandbox, phases }
    }

    /// The rules of a plan on demand (4.20, 10.3). The helper runs in the phase `plan` only, so the other phases
    /// have no path, no network and no socket. A plan on demand has no SSH broker and no signer, and an instance
    /// with `runner.execute = false` has no keys for them.
    pub fn for_plan(settings: &HelperSettings, folders: &RunFolders) -> Rules {
        let mut phases = BTreeMap::new();
        phases.insert(SandboxPhase::Main, PhaseRules::closed());
        phases.insert(SandboxPhase::Plan, plan_rules(settings, folders));
        phases.insert(SandboxPhase::Ssh, PhaseRules::closed());
        phases.insert(SandboxPhase::Signer, signer_rules());
        Rules { mode: settings.sandbox, phases }
    }

    /// The rules of a phase.
    pub fn phase(&self, phase: SandboxPhase) -> Option<&PhaseRules> {
        self.phases.get(&phase)
    }

    /// The canonical text of `sandbox.json` (2.4).
    pub fn to_canonical(&self) -> Vec<u8> {
        let phases = self.phases.iter().map(|(phase, rules)| (phase.name(), rules.to_json()));
        let value = Json::object([
            ("mode", Json::str(self.mode.name())),
            ("phases", Json::object(phases)),
            ("version", Json::Int(i64::try_from(FORMAT_VERSION).unwrap_or(i64::MAX))),
        ]);
        json::to_canonical(&value)
    }

    /// Read `sandbox.json`. The schema is closed: an unknown member, a missing member, a wrong
    /// type, a path that is not absolute and a port outside 1 to 65535 give an error.
    pub fn parse(text: &[u8]) -> Result<Rules, RulesError> {
        let value = json::parse(text, ReadLimits::bytes(MAX_RULES_BYTES))
            .map_err(|e| RulesError(format!("sandbox.json: {e}")))?;
        let mut top = Members::of(&value).map_err(|e| RulesError(format!("sandbox.json: {e}")))?;
        let version = take_int(&mut top, "version", "sandbox.json")?;
        if version != FORMAT_VERSION {
            return Err(RulesError(format!("sandbox.json: version: expected {FORMAT_VERSION}, found {version}")));
        }
        let mode_text = take_str(&mut top, "mode", "sandbox.json")?;
        let mode = SandboxMode::from_name(&mode_text).ok_or_else(|| {
            RulesError(format!("sandbox.json: mode: expected \"landlock\" or \"none\", found {mode_text:?}"))
        })?;
        let phases_value = top.take("phases").ok_or_else(|| RulesError("sandbox.json: phases: missing".to_string()))?;
        reject_rest(top, "sandbox.json")?;
        let mut phases_members =
            Members::of(&phases_value).map_err(|e| RulesError(format!("sandbox.json: phases: {e}")))?;
        let mut phases = BTreeMap::new();
        for phase in SandboxPhase::ALL {
            let value = phases_members
                .take(phase.name())
                .ok_or_else(|| RulesError(format!("sandbox.json: phases.{}: missing", phase.name())))?;
            phases.insert(phase, PhaseRules::from_json(&value, phase.name())?);
        }
        reject_rest(phases_members, "sandbox.json: phases")?;
        Ok(Rules { mode, phases })
    }
}

fn reject_rest(members: Members, place: &str) -> Result<(), RulesError> {
    match members.finish().first() {
        Some(name) => Err(RulesError(format!("{place}: unknown member {name:?}"))),
        None => Ok(()),
    }
}

fn take_str(members: &mut Members, name: &str, place: &str) -> Result<String, RulesError> {
    match members.take(name) {
        Some(Json::Str(s)) => Ok(s),
        Some(other) => Err(RulesError(format!("{place}: {name}: expected a string, found {}", other.type_name()))),
        None => Err(RulesError(format!("{place}: {name}: missing"))),
    }
}

fn take_int(members: &mut Members, name: &str, place: &str) -> Result<u64, RulesError> {
    match members.take(name) {
        Some(Json::Int(n)) if n >= 0 => Ok(n.unsigned_abs()),
        Some(other) => Err(RulesError(format!("{place}: {name}: expected an integer, found {}", other.type_name()))),
        None => Err(RulesError(format!("{place}: {name}: missing"))),
    }
}

fn take_bool(members: &mut Members, name: &str, place: &str) -> Result<bool, RulesError> {
    match members.take(name) {
        Some(Json::Bool(b)) => Ok(b),
        Some(other) => Err(RulesError(format!("{place}: {name}: expected a boolean, found {}", other.type_name()))),
        None => Err(RulesError(format!("{place}: {name}: missing"))),
    }
}

fn take_ports(members: &mut Members, name: &str, place: &str) -> Result<Vec<u16>, RulesError> {
    let value = members.take(name).ok_or_else(|| RulesError(format!("{place}: {name}: missing")))?;
    let Some(items) = value.as_array() else {
        return Err(RulesError(format!("{place}: {name}: expected an array, found {}", value.type_name())));
    };
    items
        .iter()
        .map(|item| match item {
            Json::Int(n) => u16::try_from(*n)
                .ok()
                .filter(|p| *p != 0)
                .ok_or_else(|| RulesError(format!("{place}: {name}: expected a port from 1 to 65535, found {n}"))),
            other => Err(RulesError(format!("{place}: {name}: expected an integer, found {}", other.type_name()))),
        })
        .collect()
}

impl FsRule {
    fn to_json(&self) -> Json {
        Json::object([
            ("access", Json::str(self.access.name())),
            ("optional", Json::Bool(self.optional)),
            ("path", Json::str(self.path.to_string_lossy().into_owned())),
        ])
    }

    fn from_json(value: &Json, place: &str) -> Result<FsRule, RulesError> {
        let mut m = Members::of(value).map_err(|e| RulesError(format!("{place}: {e}")))?;
        let access_text = take_str(&mut m, "access", place)?;
        let access = Access::from_name(&access_text)
            .ok_or_else(|| RulesError(format!("{place}: access: unknown class {access_text:?}")))?;
        let optional = take_bool(&mut m, "optional", place)?;
        let path = take_str(&mut m, "path", place)?;
        reject_rest(m, place)?;
        if !path.starts_with('/') || path.contains('\0') {
            return Err(RulesError(format!("{place}: path: expected an absolute path, found {path:?}")));
        }
        Ok(FsRule { access, path: PathBuf::from(path), optional })
    }
}

impl PhaseRules {
    fn to_json(&self) -> Json {
        Json::object([
            ("fs", Json::Arr(self.fs.iter().map(FsRule::to_json).collect())),
            (
                "sockets",
                Json::object([
                    ("inet", Json::Bool(self.sockets.inet)),
                    ("listen", Json::Bool(self.sockets.listen)),
                    ("unix", Json::Bool(self.sockets.unix)),
                ]),
            ),
            ("tcp_bind", Json::Arr(self.tcp_bind.iter().map(|p| Json::Int(i64::from(*p))).collect())),
            ("tcp_connect", Json::Arr(self.tcp_connect.iter().map(|p| Json::Int(i64::from(*p))).collect())),
        ])
    }

    fn from_json(value: &Json, name: &str) -> Result<PhaseRules, RulesError> {
        let place = format!("sandbox.json: phases.{name}");
        let mut m = Members::of(value).map_err(|e| RulesError(format!("{place}: {e}")))?;
        let fs_value = m.take("fs").ok_or_else(|| RulesError(format!("{place}.fs: missing")))?;
        let Some(items) = fs_value.as_array() else {
            return Err(RulesError(format!("{place}.fs: expected an array, found {}", fs_value.type_name())));
        };
        let fs = items
            .iter()
            .enumerate()
            .map(|(i, item)| FsRule::from_json(item, &format!("{place}.fs[{i}]")))
            .collect::<Result<Vec<_>, _>>()?;
        let sockets_value = m.take("sockets").ok_or_else(|| RulesError(format!("{place}.sockets: missing")))?;
        let sockets_place = format!("{place}.sockets");
        let mut s = Members::of(&sockets_value).map_err(|e| RulesError(format!("{sockets_place}: {e}")))?;
        let inet = take_bool(&mut s, "inet", &sockets_place)?;
        let listen = take_bool(&mut s, "listen", &sockets_place)?;
        let unix = take_bool(&mut s, "unix", &sockets_place)?;
        reject_rest(s, &sockets_place)?;
        let tcp_bind = take_ports(&mut m, "tcp_bind", &place)?;
        let tcp_connect = take_ports(&mut m, "tcp_connect", &place)?;
        reject_rest(m, &place)?;
        Ok(PhaseRules { fs, tcp_connect, tcp_bind, sockets: SocketPolicy { unix, inet, listen } })
    }

    /// The paths of the rules, in the order of the rules.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.fs.iter().map(|r| r.path.as_path())
    }

    /// The paths of the rules of one class.
    pub fn paths_of(&self, access: Access) -> Vec<&Path> {
        self.fs.iter().filter(|r| r.access == access).map(|r| r.path.as_path()).collect()
    }
}
