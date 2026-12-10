// SPDX-License-Identifier: MIT OR Apache-2.0
//! The command `ssh-signer` (6.26): apply the sandbox of the phase `signer`, read the public key of the run and the pinned
//! host keys from the first frame of the standard input, and check the sign requests of the broker (4.23). The signer holds no
//! private key: the page signs (4.24). Only the runner uses it.
//!
//! The work is in `pupitre_runner::signer`.
//! The process sets `PR_SET_DUMPABLE` to 0 and applies the sandbox of the phase `signer` before it
//! reads its standard input. Exit codes: 0 when the broker closes its socket; 125 when a step of
//! 4.20 fails (the reason `sandbox_failed`); 1 for another failure. A line on the standard error
//! gives the cause, with no secret. The runner node gives the signer no standard error (6.29): the signer writes
//! no log line, and a plain line must not reach the log.

use std::io::Write;
use std::path::PathBuf;

/// The options of the command. The parser is in `mod.rs`: the command has the option `--rules` only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Args {
    /// `--rules`
    pub rules: PathBuf,
}

/// Run the command. The answer is the exit code.
pub(super) fn run(args: &Args) -> u8 {
    match pupitre_runner::Signer::new(args.rules.clone()).run() {
        Ok(()) => super::EXIT_OK,
        Err(e) => {
            let kind = if e.code == pupitre_runner::child::sandbox::EXIT_STEP_FAILED { "sandbox_failed: " } else { "" };
            let _ = writeln!(std::io::stderr().lock(), "ssh-signer: {kind}{}", e.message);
            e.code
        }
    }
}
