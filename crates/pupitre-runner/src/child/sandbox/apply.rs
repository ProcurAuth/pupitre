// SPDX-License-Identifier: MIT OR Apache-2.0
//! The steps of 4.20 in the current process: `setsid`, no core file, `no_new_privs`, the
//! inherited descriptors, the rule set of Landlock, the seccomp filter, and the start of the
//! program in the place of the process (4.21).
//!
//! The workspace forbids unsafe code. The system calls go through `rustix` and through the
//! crates `landlock`, `seccompiler` and `close_fds` (8.9). Landlock and seccomp apply to the
//! calling thread, so a process calls these functions before it starts a thread.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::os::unix::process::CommandExt;
use std::path::Path;

use landlock::{
    ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, NetPort, PathBeneath, PathFd, Ruleset, RulesetAttr,
    RulesetCreatedAttr, RulesetStatus, Scope,
};

use super::rules::{Access as Class, FsRule, PhaseRules, Rules, SandboxPhase};
use super::seccomp::{self, Arch};
use crate::settings::SandboxMode;

/// The version of Landlock that the sandbox needs (4.20).
pub const LANDLOCK_ABI: u32 = 6;

/// A step of 4.20 that failed. The text names the step and the cause, and never a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepError {
    /// The number of the step in 4.20, from 1 to 6. The step 0 is the entry into the run identity (4.21).
    pub step: u8,
    /// What the step does.
    pub name: &'static str,
    /// The cause.
    pub message: String,
}

impl fmt::Display for StepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "step {} ({}): {}", self.step, self.name, self.message)
    }
}

impl std::error::Error for StepError {}

fn step(step: u8, name: &'static str, message: impl fmt::Display) -> StepError {
    StepError { step, name, message: message.to_string() }
}

/// Step 1: start a new session, so the process and its children have a session of their own.
/// A process that is a group leader cannot do this. So the caller MUST NOT make the process a
/// group leader before it starts the command (4.21).
fn start_session() -> Result<(), StepError> {
    match rustix::process::setsid() {
        Ok(_) => Ok(()),
        // The process already is the leader of its session: the result is the same.
        Err(rustix::io::Errno::PERM) if rustix::process::getsid(None).ok() == Some(rustix::process::getpid()) => Ok(()),
        Err(e) => Err(step(1, "setsid", e)),
    }
}

/// Step 2: the resource limit of the core files is 0, so a crash writes no core file with a secret.
fn no_core_file() -> Result<(), StepError> {
    use rustix::process::{Resource, Rlimit, setrlimit};
    setrlimit(Resource::Core, Rlimit { current: Some(0), maximum: Some(0) }).map_err(|e| step(2, "no core file", e))
}

/// Step 3: `no_new_privs`, so a program with the set-user-id bit gets no new right.
fn no_new_privs() -> Result<(), StepError> {
    rustix::thread::set_no_new_privs(true).map_err(|e| step(3, "no_new_privs", e))?;
    match rustix::thread::no_new_privs() {
        Ok(true) => Ok(()),
        Ok(false) => Err(step(3, "no_new_privs", "the flag is not set")),
        Err(e) => Err(step(3, "no_new_privs", e)),
    }
}

/// Step 4: each inherited descriptor above 2 is closed at the start of the program. The crate
/// sets `FD_CLOEXEC` with `close_range`. A process that does not start a program keeps these
/// descriptors open: closing a raw descriptor needs unsafe code (8.9).
fn inherited_descriptors() -> Result<(), StepError> {
    close_fds::set_fds_cloexec(3, &[]);
    Ok(())
}

fn landlock_error(what: &str, e: impl fmt::Display) -> StepError {
    step(5, "Landlock", format!("{what}: {e}"))
}

/// The Landlock rights of a class, for a folder or for a file (4.20, the table of the rights).
fn rights(class: Class, is_dir: bool) -> landlock::BitFlags<AccessFs> {
    let r = match class {
        Class::ReadExecute => AccessFs::ReadFile | AccessFs::ReadDir | AccessFs::Execute,
        Class::Read => AccessFs::ReadFile | AccessFs::ReadDir,
        Class::ReadWrite => {
            AccessFs::ReadFile
                | AccessFs::ReadDir
                | AccessFs::WriteFile
                | AccessFs::Truncate
                | AccessFs::MakeReg
                | AccessFs::MakeDir
                | AccessFs::RemoveFile
                | AccessFs::RemoveDir
        }
        Class::Append => landlock::BitFlags::from(AccessFs::WriteFile),
        Class::NoList => {
            AccessFs::ReadFile | AccessFs::WriteFile | AccessFs::Truncate | AccessFs::MakeReg | AccessFs::RemoveFile
        }
        Class::ReadWriteSocket => {
            AccessFs::ReadFile
                | AccessFs::ReadDir
                | AccessFs::WriteFile
                | AccessFs::Truncate
                | AccessFs::MakeReg
                | AccessFs::MakeDir
                | AccessFs::RemoveFile
                | AccessFs::RemoveDir
                | AccessFs::MakeSock
        }
    };
    // Landlock refuses the rights of a folder on a file.
    if is_dir { r } else { r & AccessFs::from_file(ABI::V6) }
}

fn add_path_rules(
    mut created: landlock::RulesetCreated,
    rules: &[FsRule],
) -> Result<landlock::RulesetCreated, StepError> {
    for rule in rules {
        let meta = match std::fs::metadata(&rule.path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && rule.optional => continue,
            Err(e) => return Err(landlock_error(&format!("the path {}", rule.path.display()), e)),
        };
        let access = rights(rule.access, meta.is_dir());
        if access.is_empty() {
            continue;
        }
        let fd =
            PathFd::new(&rule.path).map_err(|e| landlock_error(&format!("the path {}", rule.path.display()), e))?;
        created = created
            .add_rule(PathBeneath::new(fd, access))
            .map_err(|e| landlock_error(&format!("the rule of {}", rule.path.display()), e))?;
    }
    Ok(created)
}

/// Step 5: a Landlock rule set of ABI 6, fully enforced. The rule set handles each right of ABI 6,
/// the TCP connect and the TCP bind, and the two scopes. It grants only the rights of the rules.
fn landlock_rules(phase: &PhaseRules) -> Result<(), StepError> {
    let abi = ABI::V6;
    let created = Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::from_all(abi))
        .map_err(|e| landlock_error("the rights of the files", e))?
        .handle_access(AccessNet::ConnectTcp | AccessNet::BindTcp)
        .map_err(|e| landlock_error("the rights of TCP", e))?
        .scope(Scope::from_all(abi))
        .map_err(|e| landlock_error("the scopes", e))?
        .create()
        .map_err(|e| landlock_error("the rule set", e))?;
    let mut created = add_path_rules(created, &phase.fs)?;
    for port in &phase.tcp_connect {
        created = created
            .add_rule(NetPort::new(*port, AccessNet::ConnectTcp))
            .map_err(|e| landlock_error(&format!("the connect rule of the port {port}"), e))?;
    }
    for port in &phase.tcp_bind {
        created = created
            .add_rule(NetPort::new(*port, AccessNet::BindTcp))
            .map_err(|e| landlock_error(&format!("the bind rule of the port {port}"), e))?;
    }
    let status = created.restrict_self().map_err(|e| landlock_error("the restriction of the process", e))?;
    if status.ruleset != RulesetStatus::FullyEnforced {
        return Err(landlock_error("the rule set", format!("not fully enforced: {:?}", status.ruleset)));
    }
    if !status.no_new_privs {
        return Err(landlock_error("the rule set", "no_new_privs is not set"));
    }
    Ok(())
}

/// Step 6: the seccomp filter of 4.20 for the sockets of the phase.
fn seccomp_filter(phase: &PhaseRules) -> Result<(), StepError> {
    let arch =
        Arch::host().ok_or_else(|| step(6, "seccomp", "the architecture of the binary is not x86-64 or aarch64"))?;
    let program = seccomp::build(arch, phase.sockets).map_err(|e| step(6, "seccomp", e))?;
    let program: Vec<seccompiler::sock_filter> =
        program.iter().map(|i| seccompiler::sock_filter { code: i.code, jt: i.jt, jf: i.jf, k: i.k }).collect();
    seccompiler::apply_filter_all_threads(&program).map_err(|e| step(6, "seccomp", e))
}

/// Step 0 (4.21): the process joins the run identity before any other step. With
/// `delegated` it moves itself into the leaf cgroup of the run. With `none` it sets
/// `PR_SET_CHILD_SUBREAPER`. It MUST come before Landlock: the rules give no right on `/sys/fs/cgroup`.
/// The file `<run>/cgroup.json` is in no read rule: the process reads it here.
fn enter_run(run_dir: &Path) -> Result<(), StepError> {
    crate::cgroup::enter(run_dir).map_err(|e| step(0, "run identity", e))
}

/// Do the steps of 4.20 to the current process, in order. With the mode `none` the steps 1 to 4
/// only. A step that fails stops the others. When `run_dir` is given, the process first joins the
/// run identity (`cgroup::enter`, 4.21). The commands that have no run folder pass `None`.
pub fn apply_steps(mode: SandboxMode, phase: &PhaseRules, run_dir: Option<&Path>) -> Result<(), StepError> {
    if let Some(run_dir) = run_dir {
        enter_run(run_dir)?;
    }
    start_session()?;
    no_core_file()?;
    no_new_privs()?;
    inherited_descriptors()?;
    if mode == SandboxMode::Landlock {
        landlock_rules(phase)?;
        seccomp_filter(phase)?;
    }
    Ok(())
}

/// The failure of `sandbox_exec`: a step of 4.20, or the start of the program.
#[derive(Debug)]
pub enum ExecError {
    /// A step failed. No code of the program started. The run ends with `sandbox_failed`.
    Step(StepError),
    /// The program did not start after the steps.
    Start(std::io::Error),
    /// The file of the rules has no rules for the phase.
    NoPhase(SandboxPhase),
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExecError::Step(e) => write!(f, "{e}"),
            ExecError::Start(e) => write!(f, "the program cannot start: {e}"),
            ExecError::NoPhase(p) => write!(f, "the rules have no phase {}", p.name()),
        }
    }
}

impl std::error::Error for ExecError {}

/// Do the steps of 4.20 for a phase, then replace the process with the program (4.21). The
/// process keeps its pid. `run_dir` is the folder of the run, which holds `cgroup.json`. The environment of the program is exactly `env`. The function returns
/// only when it fails.
pub fn sandbox_exec(
    rules: &Rules,
    run_dir: &Path,
    phase: SandboxPhase,
    program: &OsStr,
    args: &[OsString],
    env: &[(OsString, OsString)],
) -> ExecError {
    let Some(phase_rules) = rules.phase(phase) else {
        return ExecError::NoPhase(phase);
    };
    if let Err(e) = apply_steps(rules.mode, phase_rules, Some(run_dir)) {
        return ExecError::Step(e);
    }
    let error = std::process::Command::new(program).args(args).env_clear().envs(env.iter().map(|(k, v)| (k, v))).exec();
    ExecError::Start(error)
}

/// A kernel that cannot enforce the sandbox (6.13): the key, the ABI that the sandbox needs, and
/// the ABI that the kernel gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeError {
    /// The ABI of Landlock that the sandbox needs.
    pub expected_abi: u32,
    /// The ABI that the kernel gives: 0 when Landlock is off or absent.
    pub found_abi: i32,
    /// The cause.
    pub message: String,
}

impl fmt::Display for ProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "runner.sandbox: expected the Landlock ABI {} or later, found {}: {}",
            self.expected_abi, self.found_abi, self.message
        )
    }
}

impl std::error::Error for ProbeError {}

/// The highest Landlock ABI from 1 to 6 that the kernel accepts for a test rule set: 0 when Landlock
/// is off or absent. The crate keeps the version of the kernel private, so the function asks the
/// kernel for a rule set of each ABI in turn. A result of 6 means 6 or later. The log event
/// `runner.sandbox` writes this number (6.30). The process is not restricted: no rule set is applied.
pub fn landlock_abi() -> u32 {
    let mut found = 0;
    for (n, abi) in [ABI::V1, ABI::V2, ABI::V3, ABI::V4, ABI::V5, ABI::V6].into_iter().enumerate() {
        let accepted = Ruleset::default()
            .set_compatibility(CompatLevel::HardRequirement)
            .handle_access(AccessFs::from_all(abi))
            .and_then(|r| r.create())
            .is_ok();
        if !accepted {
            break;
        }
        found = n as u32 + 1;
    }
    found
}

/// The start test of 4.20: make a test rule set with the rights of ABI 6. The process is not
/// restricted: the rule set is not applied and it is closed at once. A kernel with Landlock off,
/// or with an ABI below 6, gives an error. The test does not load a seccomp filter, because a
/// filter cannot be removed.
pub fn probe() -> Result<(), ProbeError> {
    let found = i32::try_from(landlock_abi()).unwrap_or(i32::MAX);
    let fail = |message: String| ProbeError { expected_abi: LANDLOCK_ABI, found_abi: found, message };
    if found < LANDLOCK_ABI as i32 {
        return Err(fail("Landlock is off in the kernel, or the kernel is older than Linux 6.12".to_string()));
    }
    let abi = ABI::V6;
    Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::from_all(abi))
        .and_then(|r| r.handle_access(AccessNet::ConnectTcp | AccessNet::BindTcp))
        .and_then(|r| r.scope(Scope::from_all(abi)))
        .and_then(|r| r.create())
        .map(drop)
        .map_err(|e| fail(format!("the test rule set failed: {e}")))
}
