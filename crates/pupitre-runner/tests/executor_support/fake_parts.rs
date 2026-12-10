// SPDX-License-Identifier: MIT OR Apache-2.0
//! Fake parts of a run (the seam `RunParts`): the copy, the plan and the child are
//! replaced by small bodies that a test can change.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use pupitre_core::folder::model::{FileMap, FolderModel, Layout, RelPath};
use pupitre_core::manifest::RunHash;
use pupitre_core::run::{KexMethod, RunReason, RunRecord};
use pupitre_runner::PlanFailure;
use pupitre_runner::executor::{Copied, Failure, Helpers, RunCtx, RunParts};
use pupitre_runner::process::{ProcessIdentity, SpawnSpec};
use pupitre_runner::seal::SealError;
use pupitre_runner::vault::VaultPassword;
use pupitre_store::store::{AnyRunStore, RunStore};
use pupitre_store::types::{SealKey, SealedInput};
use tokio::sync::Notify;

/// The password in the sealed inputs of a test: the blob itself. This blob makes `Unreadable`.
pub const UNREADABLE: &[u8] = b"unreadable-blob";

/// What the plan step saw, to prove the order of 4.8.
#[derive(Debug, Clone, Default)]
pub struct PlanSaw {
    /// The sealed inputs were still in the store (`Some`) or already taken (`None`).
    pub inputs_in_store: Option<bool>,
    /// A file of the private folder or of the run folder held the vault password.
    pub secret_on_disk: bool,
    /// `<run>/sandbox.json` existed when the helper started (4.8 step 5).
    pub rules_written: bool,
    /// `<run>/cgroup.json` existed when the helper started (4.8 step 5).
    pub cgroup_written: bool,
}

#[derive(Default)]
pub struct Config {
    pub write_copy: Option<Failure>,
    pub plan: Option<PlanFailure>,
    /// The bytes that `plan` gives when it does not fail. The default is a plan with no status.
    pub plan_bytes: Option<Vec<u8>>,
    pub check_refused: Option<Failure>,
    pub check_values: Option<String>,
    pub prepare: Option<Failure>,
    pub start_helpers: Option<Failure>,
    pub plan_saw: PlanSaw,
    /// The password that the last `prepare_child` got.
    pub vault_seen: Option<Vec<u8>>,
    pub keys: u64,
    pub env: Vec<(String, String)>,
    /// A wait before `write_copy` ends, for a test that stops a run during the start.
    pub copy_delay: Option<std::time::Duration>,
    /// Make `<run>/sandbox.json` a folder, so the write of the rules fails.
    pub block_rules: bool,
}

/// Fake helpers: the page is lost when the test wakes the notify.
pub struct FakeHelpers {
    pub lost: Arc<Notify>,
    pub attached: Arc<Mutex<Vec<u32>>>,
    /// The methods that the next `take_kex` gives (4.22).
    pub kex: Arc<Mutex<BTreeMap<String, KexMethod>>>,
}

impl Helpers for FakeHelpers {
    fn attach(&mut self, identity: &ProcessIdentity) -> Result<(), String> {
        self.attached.lock().unwrap().push(identity.pid);
        Ok(())
    }

    async fn signer_lost(&mut self) {
        self.lost.notified().await;
    }

    fn take_kex(&mut self) -> BTreeMap<String, KexMethod> {
        std::mem::take(&mut *self.kex.lock().unwrap())
    }
}

#[derive(Clone)]
pub struct FakeParts {
    pub config: Arc<Mutex<Config>>,
    pub steps: Arc<Mutex<Vec<String>>>,
    pub lost: Arc<Notify>,
    pub attached: Arc<Mutex<Vec<u32>>>,
    /// The methods of the key exchanges that the helpers give at their next `take_kex`.
    pub kex: Arc<Mutex<BTreeMap<String, KexMethod>>>,
    pub own_binary: std::path::PathBuf,
    /// The program that `prepare_child` puts in the spec.
    pub program: Arc<Mutex<std::path::PathBuf>>,
    /// The run store, for the plan step.
    pub runs: Arc<Mutex<Option<Arc<AnyRunStore>>>>,
}

impl FakeParts {
    pub fn new(steps: Arc<Mutex<Vec<String>>>, own_binary: std::path::PathBuf) -> FakeParts {
        FakeParts {
            config: Arc::default(),
            steps,
            lost: Arc::new(Notify::new()),
            attached: Arc::default(),
            kex: Arc::default(),
            program: Arc::new(Mutex::new(own_binary.clone())),
            own_binary,
            runs: Arc::default(),
        }
    }

    fn step(&self, name: &str) {
        self.steps.lock().unwrap().push(name.to_string());
    }

    pub fn set(&self, f: impl FnOnce(&mut Config)) {
        f(&mut self.config.lock().unwrap());
    }
}

fn holds_secret(dir: &std::path::Path, secret: &[u8]) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    entries.filter_map(Result::ok).any(|e| {
        let path = e.path();
        if path.is_dir() {
            holds_secret(&path, secret)
        } else {
            std::fs::read(&path).is_ok_and(|b| !secret.is_empty() && b.windows(secret.len()).any(|w| w == secret))
        }
    })
}

impl RunParts for FakeParts {
    type Helpers = FakeHelpers;

    fn new_seal_key(&self) -> SealKey {
        let mut c = self.config.lock().unwrap();
        c.keys += 1;
        SealKey { key_id: format!("{:064x}", c.keys), public_key: [c.keys as u8; 32] }
    }

    fn open_inputs(&self, _record: &RunRecord, input: &SealedInput) -> Result<VaultPassword, SealError> {
        self.step("open_inputs");
        if input.sealed == UNREADABLE {
            return Err(SealError::Unreadable);
        }
        if input.sealed.len() < 8 {
            return Err(SealError::TooShort);
        }
        Ok(VaultPassword::from(input.sealed.clone()))
    }

    async fn write_copy(&self, ctx: &RunCtx<'_>) -> Result<Copied, Failure> {
        self.step("write_copy");
        let delay = self.config.lock().unwrap().copy_delay;
        if let Some(delay) = delay {
            tokio::time::sleep(delay).await;
        }
        let failure = self.config.lock().unwrap().write_copy.take();
        if let Some(f) = failure {
            return Err(f);
        }
        std::fs::create_dir_all(ctx.folders.run.join("copy"))
            .map_err(|e| Failure::new(RunReason::SnapshotFailed, e.to_string()))?;
        std::fs::write(ctx.folders.run.join("manifest.json"), b"{\"files\":[]}")
            .map_err(|e| Failure::new(RunReason::SnapshotFailed, e.to_string()))?;
        if self.config.lock().unwrap().block_rules {
            std::fs::create_dir_all(ctx.folders.run.join("sandbox.json"))
                .map_err(|e| Failure::new(RunReason::SnapshotFailed, e.to_string()))?;
        }
        let rel = |text: &str| RelPath::parse(text, 8).unwrap();
        let layout =
            Layout { inventories_dir: rel("inventories"), playbooks_dir: rel("playbooks"), excluded_dirs: Vec::new() };
        Ok(Copied {
            hash: RunHash::parse(&format!("sha256:{}", "ab".repeat(32))).unwrap(),
            files: FileMap::new(layout),
            model: FolderModel::default(),
        })
    }

    async fn plan(&self, ctx: &RunCtx<'_>, _copied: &Copied) -> Result<Vec<u8>, PlanFailure> {
        self.step("plan");
        // The sealed inputs are out of the store before the plan helper runs (4.8 step 2).
        let runs = self.runs.lock().unwrap().clone();
        let still = match runs {
            Some(store) => store.take_inputs(&ctx.record.id, None).await.ok().flatten().is_some(),
            None => false,
        };
        let on_disk =
            holds_secret(&ctx.folders.run, b"vault-password") || holds_secret(&ctx.folders.secrets, b"vault-password");
        self.config.lock().unwrap().plan_saw = PlanSaw {
            inputs_in_store: Some(still),
            secret_on_disk: on_disk,
            rules_written: ctx.folders.run.join("sandbox.json").is_file(),
            cgroup_written: ctx.folders.run.join("cgroup.json").is_file(),
        };
        let (failure, bytes) = {
            let mut c = self.config.lock().unwrap();
            (c.plan.take(), c.plan_bytes.clone())
        };
        match failure {
            Some(f) => Err(f),
            None => Ok(bytes.unwrap_or_else(|| b"{\"plan\":1}".to_vec())),
        }
    }

    fn check_refused(&self, _ctx: &RunCtx<'_>, _copied: &Copied, _plan: Option<&[u8]>) -> Result<(), Failure> {
        self.step("check_refused");
        match self.config.lock().unwrap().check_refused.take() {
            Some(failure) => Err(failure),
            None => Ok(()),
        }
    }

    fn check_values(&self, _ctx: &RunCtx<'_>, _copied: &Copied, _plan: Option<&[u8]>) -> Result<(), String> {
        self.step("check_values");
        match self.config.lock().unwrap().check_values.take() {
            Some(text) => Err(text),
            None => Ok(()),
        }
    }

    async fn prepare_child(&self, ctx: &RunCtx<'_>, vault: Option<&[u8]>) -> Result<SpawnSpec, Failure> {
        self.step("prepare_child");
        if let Some(f) = self.config.lock().unwrap().prepare.take() {
            return Err(f);
        }
        self.config.lock().unwrap().vault_seen = vault.map(<[u8]>::to_vec);
        std::fs::create_dir_all(&ctx.folders.secrets)
            .map_err(|e| Failure::new(RunReason::SpawnFailed, e.to_string()))?;
        if let Some(v) = vault {
            std::fs::write(ctx.folders.secrets.join("vault-pass"), v)
                .map_err(|e| Failure::new(RunReason::SpawnFailed, e.to_string()))?;
        }
        Ok(SpawnSpec {
            program: self.program.lock().unwrap().clone(),
            args: vec!["sandbox-exec".to_string()],
            env: self.config.lock().unwrap().env.clone(),
            cwd: ctx.folders.run.clone(),
            output: ctx.folders.run.join("output.log"),
            own_session: false,
        })
    }

    async fn start_helpers(&self, _ctx: &RunCtx<'_>) -> Result<FakeHelpers, Failure> {
        self.step("start_helpers");
        if let Some(f) = self.config.lock().unwrap().start_helpers.take() {
            return Err(f);
        }
        Ok(FakeHelpers { lost: self.lost.clone(), attached: self.attached.clone(), kex: self.kex.clone() })
    }
}
