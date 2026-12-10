// SPDX-License-Identifier: MIT OR Apache-2.0
//! The sandbox of the processes of a run (4.19, 4.20, 4.21): the prefix `sandbox-exec` of the
//! command lines, and the file `sandbox.json` with the four phases `main`, `plan`, `ssh` and
//! `signer`.
//!
//! | File | Content |
//! | --- | --- |
//! | `sandbox/rules.rs` | The rules of each phase, built from the settings and the folders of a run, and the file `sandbox.json` |
//! | `sandbox/seccomp.rs` | The seccomp filter of 4.20 as a classic BPF program, with a reference evaluator for the tests |
//! | `sandbox/apply.rs` | The six steps of 4.20 in the current process, the start of the program, and the start test |
//!
//! How a caller uses it:
//!
//! 1. The runner writes `<run>/sandbox.json` with [`write_rules`]. The file holds the mode and the
//!    four phases.
//! 2. The process first calls `cgroup::enter(<run folder>)` (4.19), where the run folder is the parent
//!    of the rules file. Then it does the steps of 4.20. The runner starts `pupitre sandbox-exec --rules <run>/sandbox.json -- <program> <argument>...`
//!    (the function [`sandbox_exec_command`]). The process reads the phase from
//!    the environment of 4.19: the child has `PUPITRE_EVENTS_FILE`, so its phase is `main`. The helper of the
//!    plan has no such variable, so its phase is `plan`.
//! 3. The commands `ssh-broker` and `ssh-signer` call [`apply_steps`]
//!    with their own phase before they do any work.

mod apply;
mod rules;
pub mod seccomp;

use std::path::Path;

pub use apply::{ExecError, LANDLOCK_ABI, ProbeError, StepError, apply_steps, landlock_abi, probe, sandbox_exec};
pub use rules::{
    Access, ETC_FILES, ETC_FOLDER, FORMAT_VERSION, FsRule, MAX_RULES_BYTES, PhaseRules, Rules, RulesError,
    SandboxPhase, SocketPolicy, fixed_paths,
};

use crate::child::RunFolders;
use crate::settings::{HelperSettings, Settings};

/// The command line that starts a program in the sandbox of 4.20: the runner starts its own
/// binary `exe` with the command `sandbox-exec` (4.21, 6.26). The process applies the steps to
/// itself, then it replaces itself with `program` and `args`. The pid stays the same. The result
/// is the program and its arguments for `SpawnSpec`. The arguments hold paths and flags only.
pub fn sandbox_exec_command(
    exe: &Path,
    rules: &Path,
    program: &Path,
    args: &[String],
) -> (std::path::PathBuf, Vec<String>) {
    let p = |path: &Path| path.to_string_lossy().into_owned();
    let mut all = vec!["sandbox-exec".to_string(), "--rules".to_string(), p(rules), "--".to_string(), p(program)];
    all.extend(args.iter().cloned());
    (exe.to_path_buf(), all)
}

/// The name of a variable that no process of a run has (4.19). `sandbox-exec` refuses an
/// environment that has it.
pub const PHASE_VARIABLE: &str = "PUPITRE_EVENTS_PHASE";

/// The name of the other variable of the events. The helper of the plan has neither (4.19).
pub const EVENTS_FILE_VARIABLE: &str = "PUPITRE_EVENTS_FILE";

/// The exit code of `sandbox-exec` when a step of 4.20 fails. No code of the program started.
/// The runner maps it to the reason `sandbox_failed`. The value is the one that `env` and `timeout`
/// use for a failure of the wrapper. No exit code of `ansible-playbook` is 125.
pub const EXIT_STEP_FAILED: u8 = 125;

/// The exit code of `sandbox-exec` when the program does not start after the steps: 127 for a
/// program that does not exist, 126 for another cause, as a shell does.
pub fn exit_code_of_start_error(error: &std::io::Error) -> u8 {
    if error.kind() == std::io::ErrorKind::NotFound { 127 } else { 126 }
}

/// The phase of a process that `sandbox-exec` starts, from its environment (4.19, 4.20). The child
/// of Ansible has the variable `PUPITRE_EVENTS_FILE`, so its phase is `main`. The helper of the plan
/// has no variable of the events, so its phase is `plan`. The variable `PUPITRE_EVENTS_PHASE` is in
/// no environment of 4.19. Any state with that variable is an error: the process never guesses.
/// The arguments are the value of that variable and whether `PUPITRE_EVENTS_FILE` is set.
pub fn phase_of_environment(phase_variable: Option<&str>, has_events_file: bool) -> Result<SandboxPhase, String> {
    match (phase_variable, has_events_file) {
        (Some(_), _) => Err(format!("{PHASE_VARIABLE} is set: no process of a run has it (4.19)")),
        (None, true) => Ok(SandboxPhase::Main),
        (None, false) => Ok(SandboxPhase::Plan),
    }
}

/// Write `<run>/sandbox.json` with the rules of the four phases (4.11, 4.20). The mode of the
/// file is 0600.
pub fn write_rules(settings: &Settings, folders: &RunFolders) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let path = folders.run.join("sandbox.json");
    let bytes = Rules::for_run(settings, folders).to_canonical();
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    file.write_all(&bytes)
}

/// Write `<plan>/sandbox.json` for a plan on demand (10.3, 4.20): the rules of the phase `plan`. The mode of the
/// file is 0600.
pub fn write_plan_rules(settings: &HelperSettings, folders: &RunFolders) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let path = folders.run.join("sandbox.json");
    let bytes = Rules::for_plan(settings, folders).to_canonical();
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    file.write_all(&bytes)
}

/// Read a file `sandbox.json`.
pub fn read_rules(path: &Path) -> Result<Rules, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Rules::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests;
