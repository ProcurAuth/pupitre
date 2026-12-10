// SPDX-License-Identifier: MIT OR Apache-2.0
//! The command `ssh-broker` (6.26): apply the sandbox of the phase `ssh`, and serve the sockets of the hosts of the run with
//! the SSH connections of the run (4.22). Only the runner uses it.
//!
//! The work is in `pupitre_runner::broker`.
//! Exit codes: 0 when the child of the run ends or the run reaches `runner.run_timeout`; 125 when a
//! step of 4.20 fails (the reason `sandbox_failed`); 1 for another failure. A plain line on the
//! standard error gives the cause, with no secret. The runner node reads this standard error: it writes the JSON
//! lines `run.ssh` to its own standard error, and it keeps the first plain line for the failure of the start (6.29).

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

use super::{UsageError, need_path, parse_options};

const COMMAND: &str = "ssh-broker";

/// The options of the command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Args {
    /// `--rules`
    pub rules: PathBuf,
    /// `--run`
    pub run: PathBuf,
}

/// Read the options of the command.
pub(super) fn parse(rest: &[OsString]) -> Result<Args, UsageError> {
    let mut o = parse_options(COMMAND, rest, &["--rules", "--run"])?;
    Ok(Args { rules: need_path(COMMAND, &mut o, "--rules")?, run: need_path(COMMAND, &mut o, "--run")? })
}

/// Run the command. The answer is the exit code.
pub(super) fn run(args: &Args) -> u8 {
    match pupitre_runner::broker::run_command(&args.rules, &args.run) {
        Ok(()) => super::EXIT_OK,
        Err(e) => {
            let kind = if e.code == pupitre_runner::broker::EXIT_SANDBOX { "sandbox_failed: " } else { "" };
            let _ = writeln!(std::io::stderr().lock(), "ssh-broker: {kind}{}", e.message);
            e.code
        }
    }
}
