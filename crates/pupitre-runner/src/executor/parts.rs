// SPDX-License-Identifier: MIT OR Apache-2.0
//! The steps of a run that other parts of the runner own (4.8). The loop of the runner node calls
//! them through the trait [`RunParts`]. The trait is the seam between the loop and these parts:
//!
//! | Method | Step of 4.8 | Owner of the real body |
//! | --- | --- | --- |
//! | `new_seal_key`, `open_inputs` | 2 | the seal (4.9, 11.11) |
//! | `write_copy` | 3, 4 | the run copy (4.10, 4.17), the analysis (part 9) and the effective `ansible.cfg` (4.12) |
//! | `plan` | 5 | the helper of the plan (10.20) |
//! | `check_refused` | 5 | the refused files (2.7) |
//! | `check_values` | 6 | the rules of 10.12 |
//! | `prepare_child` | 8, 9 | the files and the command of the child (4.14, 4.15, 4.16, 4.19, 4.21, 4.25) |
//! | `start_helpers` | 9 | the signer and the broker (4.22, 4.23) |
//!
//! The loop owns the order of the steps, the writes to the store, the end reasons and the process
//! control. A test gives a fake `RunParts`. [`SystemParts`] is the real one: `start_helpers` starts the
//! signer and the broker (`broker.rs`, 4.22).

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use pupitre_core::run::{KexMethod, RunReason, RunRecord};
use pupitre_store::store::{AnyFileStore, AnyRunStore, FileStore};
use pupitre_store::types::{Fence, SealKey, SealedInput};

use super::broker::SshHelpers;
use super::copy;
use super::log::LogSink;
use super::shared::Options;
use crate::PlanFailure;
use crate::child::RunFolders;
use crate::plan::RunPlan;
use crate::process::{ProcessIdentity, SpawnSpec, SystemProcess};
use crate::seal::{SealError, SealKeyPair, Sealed};
use crate::settings::Settings;
use crate::vault::VaultPassword;

pub use super::copy::Copied;

/// What a step of 4.8 reads: the settings, the options, the record, the folders of the run, the
/// file store and the run store.
#[derive(Debug, Clone, Copy)]
pub struct RunCtx<'a> {
    /// The runner settings.
    pub settings: &'a Settings,
    /// The record of the run, after the claim (4.8 step 0).
    pub record: &'a RunRecord,
    /// The folders of the run (4.11).
    pub folders: &'a RunFolders,
    /// The files of the volume (2.11).
    pub files: &'a AnyFileStore,
    /// The run state: the relay of the signer lives in it (2.25, 4.24).
    pub runs: &'a Arc<AnyRunStore>,
    /// The lease term of the claim: the writes of the relay are fenced with it (2.21).
    pub fence: &'a Fence,
    /// Where the log events of the helpers go (6.30).
    pub log: &'a LogSink,
    /// The options of the loop: the program of the child is `options.own_binary` (4.34).
    pub options: &'a Options,
}

/// A step that fails: the end reason of 4.28 and the lines that the runner adds to the output of the
/// run. A line never holds a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// The reason.
    pub reason: RunReason,
    /// The lines of text for the output of the run, with no line end.
    pub lines: Vec<String>,
}

impl Failure {
    /// A failure with one line of text.
    pub fn new(reason: RunReason, line: impl Into<String>) -> Failure {
        Failure { reason, lines: vec![line.into()] }
    }
}

/// The signer and the broker of a run that the loop follows (4.22 to 4.24).
pub trait Helpers: Send + Sync + 'static {
    /// Give the broker the pid and the start time of the child (4.22 step 7).
    fn attach(&mut self, child: &ProcessIdentity) -> Result<(), String>;

    /// Finish when the relay stayed `detached` for `runner.signer_lost_grace` (4.24). The loop then
    /// stops the run with `canceled` and `signer_lost`. It never finishes for a run of the profile
    /// without a page channel. The future holds no state that its drop loses: the loop makes it again
    /// at each turn.
    fn signer_lost(&mut self) -> impl Future<Output = ()> + Send;

    /// The methods of the key exchanges since the last call, one entry for each host that changed, by
    /// host name. The rule of 4.22 is applied (the first method of a host, and a classical method after
    /// a post-quantum one). The loop merges them into its record (4.35) and writes it at most one time
    /// each second and at the end.
    fn take_kex(&mut self) -> BTreeMap<String, KexMethod> {
        BTreeMap::new()
    }
}

/// The helpers of a run that has no SSH host: there is nothing to attach and nothing is lost.
#[derive(Debug, Default)]
pub struct NoHelpers;

impl Helpers for NoHelpers {
    fn attach(&mut self, _child: &ProcessIdentity) -> Result<(), String> {
        Ok(())
    }

    async fn signer_lost(&mut self) {
        std::future::pending::<()>().await;
    }
}

/// The steps of 4.8 that other parts own. See the module text.
pub trait RunParts: Send + Sync + 'static {
    /// The signer and the broker of a run.
    type Helpers: Helpers;

    /// Make a new seal key pair, keep it in memory, and give its public part (4.7). The runner node
    /// calls it when it takes the lease and at start.
    fn new_seal_key(&self) -> SealKey;

    /// Open the sealed blob of a run with the current seal key (4.8 step 2, 4.9). The blob is
    /// already out of the store. The answer is the vault password.
    fn open_inputs(&self, record: &RunRecord, input: &SealedInput) -> Result<VaultPassword, SealError>;

    /// Read the files of the volume, keep the files of the run (4.10), analyse them in memory, write the
    /// run copy with the effective `ansible.cfg`, then the manifest (4.8 steps 3 and 4). The run hash
    /// is final after this step (4.17). The step stops no run for a refused file: the refused files
    /// are in [`Copied`], and `check_refused` checks them at the end of step 5. A fault of the folder
    /// `ansible.cfg` gives `file_refused`. A write fault gives `snapshot_failed`.
    fn write_copy(&self, ctx: &RunCtx<'_>) -> impl Future<Output = Result<Copied, Failure>> + Send;

    /// Run the helper on the run copy and give the canonical bytes of the run plan (4.8 step 5). The
    /// loop wrote `sandbox.json` and `cgroup.json` before. A failed plan does not stop the run.
    fn plan(&self, ctx: &RunCtx<'_>, copied: &Copied) -> impl Future<Output = Result<Vec<u8>, PlanFailure>> + Send;

    /// Check the refused files of step 3 (4.8 step 5, 2.7). With a run plan, a refused file that is a
    /// used file or an inventory file of the run gives `file_refused`. With no plan, each refused file
    /// gives it.
    fn check_refused(&self, ctx: &RunCtx<'_>, copied: &Copied, plan: Option<&[u8]>) -> Result<(), Failure>;

    /// Check the Run variables of the record again with the rules of 10.12 (4.8 step 6). The fault
    /// text names the variable and never holds a value.
    fn check_values(&self, ctx: &RunCtx<'_>, copied: &Copied, plan: Option<&[u8]>) -> Result<(), String>;

    /// Write the variables files, the vault password file and the callback plugin (4.8 step 8), then
    /// give the command of the child (4.21). The effective `ansible.cfg` is in the copy already
    /// (step 4). `vault` is the password of the run, when it has one. A fault gives `spawn_failed`.
    fn prepare_child(
        &self,
        ctx: &RunCtx<'_>,
        vault: Option<&[u8]>,
    ) -> impl Future<Output = Result<SpawnSpec, Failure>> + Send;

    /// Start the signer and the broker of a run that has an SSH host (4.8 step 9, 4.22). A program
    /// that cannot start gives `spawn_failed`.
    fn start_helpers(&self, ctx: &RunCtx<'_>) -> impl Future<Output = Result<Self::Helpers, Failure>> + Send;
}

/// The policy that the analysis of 4.8 step 3 and the signer need. It comes from the blocks `playbooks` and
/// `limits` and from `storage.volume` (6.10, 6.13, 6.14). The type `Settings` has none of them.
#[derive(Debug, Clone)]
pub struct Policy {
    /// The configuration of the analysis (part 9).
    pub analysis: pupitre_core::analysis::AnalysisConfig,
    /// The limits of the folder (2.30).
    pub limits: pupitre_core::folder::model::FolderLimits,
    /// The layout of the volume (2.2).
    pub layout: pupitre_core::folder::model::Layout,
    /// `limits.max_signatures_per_host` (6.14): the cap of the signer of each run (4.23).
    pub max_signatures_per_host: u32,
}

/// The real [`RunParts`]. It calls the items of the runner modules. Where a module has no item, it fails
/// closed with a line that says so, so a run ends instead of running with a missing step.
#[derive(Debug)]
pub struct SystemParts {
    policy: Option<Policy>,
    seal: Mutex<Option<SealKeyPair>>,
    max_signatures_per_host: u32,
}

impl SystemParts {
    /// Real parts with no policy: each run ends `file_refused` at 4.8 step 3. The cap is
    /// `limits.max_signatures_per_host` (6.14): no constructor has a default for it (4.23).
    pub fn new(max_signatures_per_host: u32) -> SystemParts {
        SystemParts { policy: None, seal: Mutex::new(None), max_signatures_per_host }
    }

    /// Real parts with the policy of the analysis. The cap of the signer is the one of the policy.
    pub fn with_policy(policy: Policy) -> SystemParts {
        let cap = policy.max_signatures_per_host;
        SystemParts { policy: Some(policy), seal: Mutex::new(None), max_signatures_per_host: cap }
    }

    /// The cap of signatures of one host in one run that the signer of each run gets (4.23).
    pub fn max_signatures_per_host(&self) -> u32 {
        self.max_signatures_per_host
    }
}

/// The parts of a stored blob: the `epk` of 32 bytes, the nonce of 12 bytes and the ciphertext with
/// its tag.
fn split_blob(input: &SealedInput) -> Option<Sealed> {
    let bytes = &input.sealed;
    if bytes.len() < 32 + 12 + 16 {
        return None;
    }
    let mut epk = [0u8; 32];
    epk.copy_from_slice(&bytes[..32]);
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&bytes[32..44]);
    Some(Sealed { key_id: input.key_id.clone(), epk, nonce, ciphertext: bytes[44..].to_vec() })
}

impl RunParts for SystemParts {
    type Helpers = SshHelpers;

    fn new_seal_key(&self) -> SealKey {
        let pair = SealKeyPair::generate();
        let public = pair.public();
        if let Ok(mut slot) = self.seal.lock() {
            *slot = Some(pair);
        }
        public
    }

    fn open_inputs(&self, record: &RunRecord, input: &SealedInput) -> Result<VaultPassword, SealError> {
        let sealed = split_blob(input).ok_or(SealError::Unreadable)?;
        let mut slot = self.seal.lock().map_err(|_| SealError::Unreadable)?;
        slot.as_mut().ok_or(SealError::Unreadable)?.open(&sealed, record)
    }

    async fn write_copy(&self, ctx: &RunCtx<'_>) -> Result<Copied, Failure> {
        let Some(policy) = &self.policy else {
            return Err(Failure::new(
                RunReason::FileRefused,
                "the runner node has no policy for the analysis of part 9",
            ));
        };
        let loaded = ctx
            .files
            .load()
            .await
            .map_err(|e| Failure::new(RunReason::SnapshotFailed, format!("read the files of the volume: {e}")))?;
        let (settings, record, folders, policy) =
            (ctx.settings.clone(), ctx.record.clone(), ctx.folders.clone(), policy.clone());
        tokio::task::spawn_blocking(move || copy::make_copy(&settings, &record, &folders, &policy, loaded))
            .await
            .map_err(|e| Failure::new(RunReason::SnapshotFailed, format!("write the run copy: {e}")))?
    }

    async fn plan(&self, ctx: &RunCtx<'_>, copied: &Copied) -> Result<Vec<u8>, PlanFailure> {
        let run_id = ctx.record.id.to_string();
        let helper = ctx.settings.helper();
        let refused = copied.refused_paths();
        let hosts: Vec<String> = ctx.record.hosts.iter().map(|h| h.as_str().to_string()).collect();
        let run = RunPlan {
            exe: &ctx.options.own_binary,
            settings: &helper,
            folders: ctx.folders,
            run_id: &run_id,
            files: &copied.files,
            refused: &refused,
            inventory_path: &ctx.record.inventory_path,
            playbook: &ctx.record.playbook,
            hosts: &hosts,
        };
        let outline = crate::plan::run_helper_in_run(&SystemProcess, &run).await?;
        Ok(pupitre_core::plan::outline::outline_bytes(&outline))
    }

    fn check_refused(&self, ctx: &RunCtx<'_>, copied: &Copied, plan: Option<&[u8]>) -> Result<(), Failure> {
        copy::check_refused(ctx.settings, ctx.record, copied, plan)
    }

    fn check_values(&self, ctx: &RunCtx<'_>, copied: &Copied, plan: Option<&[u8]>) -> Result<(), String> {
        super::values::check_values(ctx.record, copied, plan)
    }

    async fn prepare_child(&self, ctx: &RunCtx<'_>, vault: Option<&[u8]>) -> Result<SpawnSpec, Failure> {
        let spawn = |what: &str, e: std::io::Error| Failure::new(RunReason::SpawnFailed, format!("{what}: {e}"));
        // The private folder and the folders of the run exist after step 3 (a folder that exists stays).
        crate::child::run::make_folders(ctx.folders).map_err(|e| spawn("make the folders of the run", e))?;
        crate::child::run::write_private_files(ctx.folders, ctx.record, vault)
            .map_err(|e| spawn("write the private files of the run", e))?;
        crate::child::run::write_plugin(ctx.folders).map_err(|e| spawn("write the callback plugin", e))?;
        Ok(crate::child::run::spawn_spec(&ctx.options.own_binary, ctx.settings, ctx.record, ctx.folders))
    }

    async fn start_helpers(&self, ctx: &RunCtx<'_>) -> Result<SshHelpers, Failure> {
        SshHelpers::start(ctx, self.max_signatures_per_host()).await
    }
}
