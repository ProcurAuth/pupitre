// SPDX-License-Identifier: MIT OR Apache-2.0
//! The runner of Pupitre (section 4): the sandbox of the child process, the SSH broker, the
//! host keys and the messages of the signer, the relay, the seal, the process control and the
//! scrubber. This file holds the items of 4.37.
//!
//! | Module | Paragraphs |
//! | --- | --- |
//! | [`child`] | 4.11, 4.14, 4.15, 4.18 to 4.21: the child, its sandbox and its files |
//! | [`run_copy`] | 4.10, 4.17: the run copy and its manifest |
//! | [`events`] | 4.25, 4.27: the lines of the callback plugin and their reader |
//! | [`broker`] | 4.22: the SSH broker of a run |
//! | [`signer`] | 4.23, 4.24: the host keys and the messages of the signer |
//! | [`relay`] | 4.24: the relay between the signer and the page |
//! | [`seal`] | 4.9, 11.11: the sealed inputs |
//! | [`plan`] | 10.3, 10.4, 10.20: the helper of the plan |
//! | [`cgroup`] | 4.21 |
//! | [`disk`] | 4.10, 4.11 |
//! | [`process`] | 4.21, 4.29 |
//! | [`scrub`] | 4.26 |
//! | [`settings`] | 6.12 |
#![forbid(unsafe_code)]
#![allow(clippy::unimplemented, unused_variables)]

pub mod broker;
pub mod cgroup;
pub mod child;
pub mod disk;
pub mod events;
pub mod executor;
pub mod plan;
pub mod process;
pub mod relay;
pub mod run_copy;
pub mod scrub;
pub mod seal;
pub mod settings;
pub mod signer;
pub mod vault;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use pupitre_core::folder::model::{FileMap, InventoryName, RelPath};
use pupitre_core::manifest::RunHash;
use pupitre_core::plan::types::Outline;
use pupitre_core::run::RunRecord;
use pupitre_store::store::{AnyFileStore, AnyRunStore};
use tokio::sync::Notify;

pub use broker::BrokerError;
pub use child::sandbox::sandbox_exec;
pub use process::{ProcessControl, SystemProcess};
pub use relay::Relay;
pub use settings::{HelperSettings, Settings};

/// The two stores that the runner node reads and writes (2.11): the files of the volume and the
/// run state.
#[derive(Debug, Clone)]
pub struct Stores {
    /// The files: the runner node reads the used files at the start of a run (4.8 step 3).
    pub files: Arc<AnyFileStore>,
    /// The run state.
    pub runs: Arc<AnyRunStore>,
}

/// The signal to the loop of the runner node (4.7): a run is `starting`, or a Stop waits. The
/// server keeps a copy. A copy shares the signal.
#[derive(Debug, Clone, Default)]
pub struct Wake(Arc<Notify>);

impl Wake {
    /// Make a signal.
    pub fn new() -> Wake {
        Wake::default()
    }

    /// Tell the loop to run its steps now. A wake before the loop waits is kept for the next wait.
    pub fn wake(&self) {
        self.0.notify_one();
    }

    /// Wait until a wake. The loop of the runner node calls it.
    pub async fn woken(&self) {
        self.0.notified().await;
    }
}

/// Why `start_executor` did not start the loop: a check of 7.8 failed, or the store did not
/// answer. The text names the check, never a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutorError(pub String);

impl std::fmt::Display for ExecutorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ExecutorError {}

pub use executor::{RunnerHandle, start_executor, start_executor_configured};

/// A fault of `write_run_copy`: the reason `snapshot_failed` (4.8 step 4, 4.28).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCopyError(pub String);

impl std::fmt::Display for RunCopyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RunCopyError {}

/// Write the run copy and the manifest of a run into `dir`, the run folder, and give the run hash
/// (4.10, 4.17). The copy holds each file of the volume except the files of the other inventories
/// (`run_copy::select`). It holds no `ansible.cfg` and the function drops no refused file: it is the
/// plain copy. The runner node does not call it. `SystemParts::write_copy` drops the refused files
/// (2.7) and writes the effective `ansible.cfg` with `run_copy::write_copy`, so the run hash is final
/// at step 4 of 4.8.
pub async fn write_run_copy(files: &AnyFileStore, record: &RunRecord, dir: &Path) -> Result<RunHash, RunCopyError> {
    run_copy::write_from_store(files, record, dir).await.map(|copy| copy.hash)
}

/// The SSH broker of one run (4.22): its sockets, its connections and their sessions. The command
/// `ssh-broker` runs it.
#[derive(Debug, Clone)]
pub struct Broker {
    rules: PathBuf,
    run_dir: PathBuf,
}

impl Broker {
    /// Name the rules file `sandbox.json` and the run folder (4.10).
    pub fn new(rules: PathBuf, run_dir: PathBuf) -> Broker {
        Broker { rules, run_dir }
    }

    /// Apply the sandbox of the phase `ssh` to the process and serve the sockets until the
    /// child of the run ends or `runner.run_timeout` passes (4.22).
    pub fn run(self) -> Result<(), BrokerError> {
        broker::run_command(&self.rules, &self.run_dir)
    }
}

/// A failure of the signer: the text names the cause, with no secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignerError {
    /// The exit code of the process.
    pub code: u8,
    /// The cause.
    pub message: String,
}

/// The signer of one run (4.23): the checks of each sign request and the link to the relay. The
/// command `ssh-signer` runs it.
#[derive(Debug, Clone)]
pub struct Signer {
    rules: PathBuf,
}

impl Signer {
    /// Name the rules file `sandbox.json` (4.10).
    pub fn new(rules: PathBuf) -> Signer {
        Signer { rules }
    }

    /// The rules file.
    pub fn rules(&self) -> &Path {
        &self.rules
    }

    /// Apply the sandbox of the phase `signer`, read the standard input (4.23) and serve the
    /// broker until it closes its socket pair.
    pub fn run(self) -> Result<(), SignerError> {
        signer::run_command(&self.rules)
    }
}

/// The reason of a plan that failed (10.20). A failed plan has one reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanFailReason {
    /// The interpreter cannot start, or the plan folder cannot be written.
    SpawnFailed,
    /// A step of the sandbox of the phase `plan` fails.
    SandboxFailed,
    /// The helper reached `runner.plan.timeout`.
    Timeout,
    /// The helper reached `runner.plan.max_memory`.
    Memory,
    /// The outline or the plan is above a limit of 10.23.
    Limit,
    /// The helper ended with another exit code, or a signal ended it.
    HelperError,
    /// The strict reader of 2.10 or the forms of 10.8 refuse the output.
    InvalidOutput,
    /// The version of ansible-core is not in the list of the helper (10.5).
    UnsupportedAnsible,
}

impl PlanFailReason {
    /// The name of the reason, as 10.20 writes it.
    pub fn name(self) -> &'static str {
        match self {
            PlanFailReason::SpawnFailed => "spawn_failed",
            PlanFailReason::SandboxFailed => "sandbox_failed",
            PlanFailReason::Timeout => "timeout",
            PlanFailReason::Memory => "memory",
            PlanFailReason::Limit => "limit",
            PlanFailReason::HelperError => "helper_error",
            PlanFailReason::InvalidOutput => "invalid_output",
            PlanFailReason::UnsupportedAnsible => "unsupported_ansible",
        }
    }
}

/// A plan that failed as a whole (10.20).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanFailure {
    /// The reason.
    pub reason: PlanFailReason,
    /// The key of the limit, for the reason `limit`: for example `runner.plan.max_files`.
    pub limit: Option<&'static str>,
}

/// The entry of the helper for the server (10.20): write the copy of the files that the playbook
/// of the pair reads, run the helper in the phase `plan` of the sandbox, and read its outline
/// with the strict reader of 2.10. The server reads the cache first (2.26).
pub async fn plan_outline(
    settings: &HelperSettings,
    files: &FileMap,
    inventory: &InventoryName,
    playbook: &RelPath,
) -> Result<Outline, PlanFailure> {
    plan::outline_of(settings, files, inventory, playbook).await
}
