// SPDX-License-Identifier: MIT OR Apache-2.0
//! The command `sandbox-exec` (6.26): apply the sandbox of 4.20 to the process, then start the
//! program in its place, so the pid stays the same (4.21). Only the runner uses it.
//!
//! The phase is not an option of the command (6.26). The process reads it from the environment
//! that the runner gives (4.19): the child of Ansible has `PUPITRE_EVENTS_FILE`, so its phase is
//! `main`, and the helper of the plan has no variable of the events, so its phase is `plan`. Exit
//! codes: 125 for a step that fails (the reason `sandbox_failed`, 4.20), 126 and 127 for a program
//! that does not start, 2 for a command line that is not valid. Any other code is the code of the
//! program.

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

use pupitre_runner::ExecutorError;
use pupitre_runner::child::sandbox;
use pupitre_runner::executor::checks;

use super::{UsageError, need_path, parse_options, usage};

const COMMAND: &str = "sandbox-exec";

/// The options of the command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Args {
    /// `--rules`: the file `sandbox.json` of the run.
    pub rules: PathBuf,
    /// The program after `--`.
    pub program: OsString,
    /// The arguments of the program.
    pub args: Vec<OsString>,
}

/// Read `--rules <path> -- <program> [<argument>]...`.
pub(super) fn parse(rest: &[OsString]) -> Result<Args, UsageError> {
    let Some(split) = rest.iter().position(|a| a == "--") else {
        return usage("sandbox-exec: the program goes after --");
    };
    let mut o = parse_options(COMMAND, &rest[..split], &["--rules"])?;
    let rules = need_path(COMMAND, &mut o, "--rules")?;
    let Some((program, args)) = rest[split + 1..].split_first() else {
        return usage("sandbox-exec: the program after -- is necessary");
    };
    Ok(Args { rules, program: program.clone(), args: args.to_vec() })
}

/// Run the command. The answer is the exit code. The function returns only when it fails: a step
/// of 4.20 that fails gives `EXIT_STEP_FAILED`, and a program that does not start gives 126 or 127.
/// On success the process becomes the program.
pub(super) fn run(args: &Args) -> u8 {
    run_with(args, &|| checks::check_user_manager_of_process(), &mut std::io::stderr().lock())
}

/// [`run`] with the check of the user manager and the stream of the messages as arguments, so a test can call the
/// whole command (4.18a). The first step is the check, before the function reads the rules.
fn run_with(args: &Args, check: &dyn Fn() -> Result<(), ExecutorError>, err: &mut dyn Write) -> u8 {
    if let Err(e) = user_manager_step(check) {
        return step_failed(err, e);
    }
    let rules = match sandbox::read_rules(&args.rules) {
        Ok(rules) => rules,
        Err(e) => return step_failed(err, format!("the rules are not valid: {e}")),
    };
    let env = match initial_environment() {
        Ok(env) => env,
        Err(e) => return step_failed(err, format!("the environment cannot be read: {e}")),
    };
    let phase_name = env.iter().find(|(k, _)| k == sandbox::PHASE_VARIABLE).and_then(|(_, v)| v.to_str());
    let has_events_file = env.iter().any(|(k, _)| k == sandbox::EVENTS_FILE_VARIABLE);
    let phase = match sandbox::phase_of_environment(phase_name, has_events_file) {
        Ok(phase) => phase,
        Err(e) => return step_failed(err, format!("the phase is not known: {e}")),
    };
    // The run folder is the folder of `sandbox.json` (4.10): it holds `cgroup.json` (4.19).
    let Some(run_dir) = args.rules.parent() else {
        return step_failed(err, "the rules file has no folder");
    };
    match sandbox::sandbox_exec(&rules, run_dir, phase, &args.program, &args.args, &env) {
        sandbox::ExecError::Start(e) => {
            let code = sandbox::exit_code_of_start_error(&e);
            let _ = writeln!(err, "sandbox-exec: the program cannot start: {e}");
            code
        }
        other => step_failed(err, other),
    }
}

/// 4.18a: a socket of a user manager of systemd for this user, in `/run/user/<uid>`, gives the child a way out of the
/// sandbox (7.2 rule 11): a `systemd-run --user` call starts a unit that the sandbox does not hold. The start of the node
/// checks the path one time, and the manager can start after it. This step checks it again at each child, before the
/// sandbox. The argument is the check, so a test can give a folder.
fn user_manager_step(check: &dyn Fn() -> Result<(), ExecutorError>) -> Result<(), String> {
    check().map_err(|e| format!("a user manager of systemd is present: {e}"))
}

fn step_failed(err: &mut dyn Write, message: impl std::fmt::Display) -> u8 {
    let _ = writeln!(err, "sandbox-exec: sandbox_failed: {message}");
    sandbox::EXIT_STEP_FAILED
}

/// The environment that the runner gave to this process (4.19). `main` removes the variables from
/// the process before a command runs (6.23), and the program of the sandbox needs them. The kernel
/// keeps the first environment in `/proc/self/environ`, and a removal does not change it. This
/// function gives it to the program as it is. It never reads a value for its own use.
fn initial_environment() -> std::io::Result<Vec<(OsString, OsString)>> {
    let bytes = std::fs::read("/proc/self/environ")?;
    Ok(parse_environ(&bytes))
}

/// The variables of the bytes of `/proc/<pid>/environ`: entries `NAME=VALUE` that end with a NUL.
/// An entry with no `=` is not a variable and the function skips it.
fn parse_environ(bytes: &[u8]) -> Vec<(OsString, OsString)> {
    use std::os::unix::ffi::OsStringExt;
    bytes
        .split(|b| *b == 0)
        .filter_map(|entry| {
            let eq = entry.iter().position(|b| *b == b'=')?;
            if eq == 0 {
                return None;
            }
            Some((OsString::from_vec(entry[..eq].to_vec()), OsString::from_vec(entry[eq + 1..].to_vec())))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4.18a: a path of a user manager of systemd that exists stops the command, and the command ends with the code 125
    /// (`sandbox_failed`). Before the sandbox, the step does not read the rules.
    #[test]
    fn p4_18a_a_user_manager_stops_the_command_with_the_code_125() {
        let root = tempfile::tempdir().unwrap();
        let uid = 4242;
        let check = || checks::check_user_manager(root.path(), uid);
        user_manager_step(&check).unwrap();
        std::fs::create_dir_all(root.path().join("4242/systemd")).unwrap();
        std::fs::write(root.path().join("4242/systemd/private"), b"").unwrap();
        let text = user_manager_step(&check).unwrap_err();
        assert!(
            text.contains("user manager") && text.contains("runner.sandbox") && text.contains("4242/systemd/private"),
            "{text}"
        );
        assert_eq!(sandbox::EXIT_STEP_FAILED, 125);
    }

    /// 4.18a: the whole command `run` ends with the code 125 when a user manager is present, before it reads the
    /// rules. The file of the rules does not exist: without the step, the message would be about the rules. A call of
    /// `run` with no step fails this test.
    #[test]
    fn p4_18a_run_ends_with_125_for_a_user_manager_before_it_reads_the_rules() {
        let dir = tempfile::tempdir().unwrap();
        let args = Args {
            rules: dir.path().join("no-such-sandbox.json"),
            program: OsString::from("/bin/true"),
            args: Vec::new(),
        };
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("4242")).unwrap();
        std::fs::write(root.path().join("4242/bus"), b"").unwrap();
        let mut err = Vec::new();
        let code = run_with(&args, &|| checks::check_user_manager(root.path(), 4242), &mut err);
        let text = String::from_utf8(err).unwrap();
        assert_eq!(code, 125, "{text}");
        assert!(text.contains("a user manager of systemd is present") && text.contains("4242/bus"), "{text}");
        assert!(!text.contains("rules are not valid"), "the step comes before the read of the rules: {text}");
        // With no manager the command goes on to the rules, which do not exist: the code is 125 for another reason.
        let mut err = Vec::new();
        let code = run_with(&args, &|| checks::check_user_manager(root.path(), 4343), &mut err);
        let text = String::from_utf8(err).unwrap();
        assert_eq!(code, 125, "{text}");
        assert!(text.contains("rules are not valid"), "{text}");
    }

    #[test]
    fn the_environment_is_read_as_the_runner_gave_it() {
        let env = parse_environ(b"PATH=/usr/bin\0HOME=/run/x\0EMPTY=\0A=b=c\0");
        let pairs: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.to_str().unwrap(), v.to_str().unwrap())).collect();
        assert_eq!(pairs, vec![("PATH", "/usr/bin"), ("HOME", "/run/x"), ("EMPTY", ""), ("A", "b=c")]);
        assert!(parse_environ(b"").is_empty());
        assert!(parse_environ(b"=x\0NOEQUALS\0").is_empty());
    }
}
