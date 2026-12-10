// SPDX-License-Identifier: MIT OR Apache-2.0
//! The start of a run (4.8): the steps in their order. A step that fails ends the run with the
//! reason that the step names (4.28), and no later step runs.
//!
//! | Step | What | Reason of a fault |
//! | --- | --- | --- |
//! | 0 | Claim the run: write the member `node` | a refused write ends this start with no other step |
//! | 1 | Check the MAC of the record | `record_not_authentic` |
//! | 2 | Take the sealed inputs from the store, then open them | `sealed_unreadable`, `inputs_expired`, `secret_too_short` |
//! | 3, 4 | Read the files, analyse them, write the run copy with the effective `ansible.cfg`, then the manifest | `file_refused` (the folder `ansible.cfg`), `snapshot_failed` |
//! | 5 | Write `sandbox.json` and `cgroup.json`, run the helper on the run copy, keep the run plan, check the refused files | `spawn_failed`, `file_refused`; a failed plan does not stop the run |
//! | 6 | Check the Run variables again | `invalid_values` |
//! | 7 | Check the pinned host key of each SSH host | `host_key_missing` |
//! | 8, 9 | Write the files of the child, start the signer and the broker, then the child | `spawn_failed`, `sandbox_failed` |
//!
//! The run hash is final after step 4: the manifest holds the effective `ansible.cfg` and is written
//! one time (4.17). The sealed inputs leave the store at step 2, before the plan helper (step 5) and
//! before the child (step 9). The vault password goes to the disk at step 8 only, after the plan
//! helper ended, so no secret is on the disk while the helper runs.

use std::time::Duration;

use pupitre_core::log_event::LogEvent;
use pupitre_core::run::RunReason;
use pupitre_store::store::RunStore;
use pupitre_store::types::StoreError;

use super::parts::{Failure, RunCtx, RunParts};
use super::pidfile;
use super::shared::MetricEvent;
use super::supervise::{Ending, Outcome, Supervisor, cgroup_step};
use crate::cgroup;
use crate::process::{Child, ProcessControl};
use crate::seal::SealError;
use crate::vault::VaultPassword;

/// The bound of the claim of a run in the profile `volume` (4.8 step 1). The profile `postgres` has `runner.input_ttl`.
const CLAIM_BOUND_VOLUME: Duration = Duration::from_secs(120);

/// What the start gives to the follow of the run.
pub(crate) struct Ready<C, H> {
    pub child: C,
    pub helpers: Option<H>,
    pub vault: Option<VaultPassword>,
    /// The length of the output that the store holds before the child: the line of a failed plan.
    pub stored_output: u64,
}

/// The status of a plan that the helper made (10.8): `partial` when the outline says so, else `complete`.
fn plan_status(bytes: &[u8]) -> &'static str {
    use pupitre_core::json::{self, ReadLimits};
    let Ok(value) = json::parse(bytes, ReadLimits::bytes(bytes.len())) else { return "complete" };
    match value.as_object().and_then(|m| m.get("status")).and_then(|s| s.as_str()) {
        Some("partial") => "partial",
        _ => "complete",
    }
}

fn fail(reason: RunReason, line: impl Into<String>) -> Ending {
    Ending::Finished(Outcome::of_failure(Failure::new(reason, line)))
}

/// Remove the ASCII white space at both ends of a password: space, tab, line feed, vertical tab, form feed and carriage
/// return. ansible-core does it when it reads the vault password file (4.9 step 5).
pub(crate) fn strip_ascii_space(bytes: &[u8]) -> Vec<u8> {
    const SPACE: [u8; 6] = [b' ', b'\t', b'\n', 0x0b, 0x0c, b'\r'];
    let start = bytes.iter().position(|b| !SPACE.contains(b)).unwrap_or(bytes.len());
    let end = bytes.iter().rposition(|b| !SPACE.contains(b)).map_or(start, |i| i + 1);
    bytes[start..end].to_vec()
}

impl<P, X> Supervisor<P, X>
where
    P: ProcessControl + 'static,
    P::Child: 'static,
    X: RunParts,
{
    /// The store refused a fenced write with `Lost`: the term of the lease is over (4.7).
    fn gone(&self) -> Ending {
        super::lease::lose(&self.sh, self.active.fence.generation);
        Ending::Gone
    }

    /// A Stop request ends a run that has not started its child (4.29).
    fn stopped(&self) -> Result<(), Ending> {
        if self.sh.is_stopping() {
            return Err(Ending::Detached);
        }
        if self.active.is_canceled() {
            return Err(Ending::Finished(Outcome::new(pupitre_core::run::RunStatus::Canceled, None)));
        }
        if self.active.is_lost() {
            return Err(Ending::Gone);
        }
        Ok(())
    }

    /// Step 0: claim the run (4.8). The write carries the holder and the generation of the lease. A
    /// refused write ends this start with no other step.
    async fn claim(&mut self) -> Result<(), Ending> {
        let sh = self.sh.clone();
        let mut claimed = self.run.clone();
        claimed.node = Some(sh.node_id.clone());
        match sh.runs().update_run(self.status, &claimed, Some(&self.active.fence)).await {
            Ok(record) => {
                self.status = record.status;
                self.run = record;
                Ok(())
            }
            Err(StoreError::Lost) => Err(self.gone()),
            Err(e) => {
                // A Stop or another node changed the run, or the store did not answer: the loop reads
                // the run again at its next step.
                if !matches!(e, StoreError::Conflict { .. } | StoreError::BadTransition { .. } | StoreError::NotFound) {
                    sh.log().store_error("claim the run", &e);
                }
                Err(Ending::Gone)
            }
        }
    }

    /// Step 1 of 4.8: a record that is older than the bound of the claim ends the run `inputs_expired`.
    async fn check_claim_age(&self) -> Result<(), Ending> {
        let sh = &self.sh;
        let bound = sh.settings.input_ttl.unwrap_or(CLAIM_BOUND_VOLUME);
        let now = match sh.call("now", || sh.runs().now()).await {
            Some(Ok(now)) => now,
            None => return Err(Ending::Gone),
            Some(Err(e)) => {
                sh.log().store_error("now", &e);
                return Err(Ending::Gone);
            }
        };
        let age = Duration::from_millis(now.since(self.run.created_at));
        if age > bound {
            sh.log().emit(LogEvent::RunInputsExpired { run: self.run.id });
            return Err(fail(
                RunReason::InputsExpired,
                format!(
                    "the record of the run is {} s old, and the bound of the claim is {} s",
                    age.as_secs(),
                    bound.as_secs()
                ),
            ));
        }
        Ok(())
    }

    /// Step 2: take the sealed inputs, then open them (4.9). The store deletes the row when it gives it.
    async fn open_inputs(&mut self) -> Result<Option<VaultPassword>, Ending> {
        let sh = self.sh.clone();
        let id = self.run.id;
        let fence = self.active.fence.clone();
        self.inputs_pending = true;
        let taken = match sh.call("take_inputs", || sh.runs().take_inputs(&id, Some(&fence))).await {
            Some(Ok(taken)) => taken,
            Some(Err(StoreError::Lost)) => return Err(self.gone()),
            None => return Err(Ending::Gone),
            Some(Err(e)) => {
                sh.log().store_error("take_inputs", &e);
                return Err(Ending::Gone);
            }
        };
        self.inputs_pending = false;
        if !self.run.vault {
            // A blob for a run with no vault password is not valid (4.9).
            return match taken {
                None => Ok(None),
                Some(_) => Err(fail(RunReason::SealedUnreadable, "the run has sealed inputs but no vault password")),
            };
        }
        let Some(input) = taken else {
            sh.log().emit(LogEvent::RunInputsExpired { run: id });
            return Err(fail(RunReason::InputsExpired, "the sealed inputs of the run are absent or expired"));
        };
        match sh.parts.open_inputs(&self.run, &input) {
            Ok(password) => {
                sh.log().emit(LogEvent::RunInputsOpened { run: id });
                // Step 5 of 4.9: ansible-core strips the ASCII white space at both ends of the password file, so the
                // value that applies is the stripped one. The rule of 8 bytes applies to it.
                // The first value is overwritten when it goes out of scope.
                let stripped = VaultPassword::from(strip_ascii_space(password.as_bytes()));
                if stripped.as_bytes().len() < crate::seal::MIN_SECRET_BYTES {
                    return Err(fail(RunReason::SecretTooShort, "the vault password has fewer than 8 bytes"));
                }
                Ok(Some(stripped))
            }
            Err(SealError::Unreadable) => {
                Err(fail(RunReason::SealedUnreadable, "the runner node cannot open the sealed inputs of the run"))
            }
            Err(SealError::TooShort) => {
                Err(fail(RunReason::SecretTooShort, "the vault password has fewer than 8 bytes"))
            }
        }
    }

    /// Step 7: each SSH host of the run has a pinned host key, found by its name (4.22).
    async fn check_pinned_keys(&self) -> Result<(), Ending> {
        if self.run.users.is_empty() {
            return Ok(());
        }
        let path = &self.sh.settings.known_hosts_file;
        let size = tokio::fs::metadata(path).await.map(|m| m.len()).unwrap_or(u64::MAX);
        let text =
            if size <= crate::broker::known_hosts::MAX_FILE_BYTES { tokio::fs::read(path).await.ok() } else { None };
        let Some(text) = text else {
            return Err(fail(RunReason::HostKeyMissing, "the known hosts file cannot be read"));
        };
        for host in self.run.users.keys() {
            if crate::broker::known_hosts::pinned_keys(&text, host).is_empty() {
                return Err(fail(RunReason::HostKeyMissing, format!("the host {host} has no pinned host key")));
            }
        }
        Ok(())
    }

    /// The start of step 5 (4.8, 4.21): write `<run>/sandbox.json`, then make the leaf cgroup of the run
    /// and write `<run>/cgroup.json`. The helper of the plan runs in the phase `plan` of the sandbox
    /// and enters the leaf, so both come before it. A fault ends the run `spawn_failed`. The step 9
    /// calls `cgroup::begin` again: the call is idempotent.
    async fn prepare_helper_places(&self) -> Result<(), Ending> {
        let (settings, folders) = (self.sh.settings.clone(), self.folders.clone());
        let written = tokio::task::spawn_blocking(move || crate::child::sandbox::write_rules(&settings, &folders))
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())));
        if let Err(e) = written {
            return Err(fail(RunReason::SpawnFailed, format!("write the rules of the sandbox: {e}")));
        }
        let (run_dir, id_text) = (self.folders.run.clone(), self.run.id.to_string());
        if let Err(e) = cgroup_step(&self.sh.settings, &id_text, move |s, i| cgroup::begin(s, i, &run_dir)).await {
            return Err(fail(RunReason::SpawnFailed, format!("make the cgroup of the run: {e}")));
        }
        Ok(())
    }

    /// The steps 0 to 9 of 4.8. A fault gives the ending of the run.
    pub(crate) async fn start_steps(&mut self) -> Result<Ready<P::Child, X::Helpers>, Ending> {
        let sh = self.sh.clone();
        let id = self.run.id;
        let fence = self.active.fence.clone();
        // The sealed inputs wait in the store until step 2 takes them (4.29).
        self.inputs_pending = true;
        self.claim().await?;
        self.stopped()?;
        // Step 1.
        if !sh.keys().is_authentic(&self.run) {
            sh.log().emit(LogEvent::StoreMacInvalid { run: id.to_string(), result: "mac".to_string() });
            return Err(fail(RunReason::RecordNotAuthentic, "the record of the run has no valid MAC"));
        }
        // 4.8 step 1, 7.13 item 33: the MAC does not tell the age of a record. A copy of an old `starting` record runs only
        // within the bound of the claim: `runner.input_ttl` in the profile `postgres`, 2 minutes in the profile `volume`.
        // The time is the one of the store: the clock of the database in the profile `postgres`.
        self.check_claim_age().await?;
        // Step 2.
        let vault = self.open_inputs().await?;
        self.stopped()?;
        // Steps 3 and 4.
        let folders = self.folders.clone();
        let run = self.run.clone();
        let ctx = RunCtx {
            settings: &sh.settings,
            record: &run,
            folders: &folders,
            files: &sh.stores.files,
            runs: &sh.stores.runs,
            fence: &fence,
            log: sh.log(),
            options: &sh.options,
        };
        let copied = match sh.parts.write_copy(&ctx).await {
            Ok(copied) => copied,
            Err(failure) => return Err(Ending::Finished(Outcome::of_failure(failure))),
        };
        let hash = copied.hash.clone();
        let manifest = match tokio::fs::read(folders.run.join("manifest.json")).await {
            Ok(bytes) => bytes,
            Err(e) => return Err(fail(RunReason::SnapshotFailed, format!("read the manifest: {e}"))),
        };
        match sh.runs().put_manifest(&id, &manifest, Some(&fence)).await {
            Ok(()) => {}
            Err(StoreError::Lost) => return Err(self.gone()),
            Err(e) => return Err(fail(RunReason::SnapshotFailed, format!("store the manifest: {e}"))),
        }
        self.stopped()?;
        // Step 5. The runner starts nothing while its last good renew is old (4.7).
        if !sh.lease_fresh() {
            return Err(Ending::Gone);
        }
        // The rules of the sandbox and the cgroup of the run come before the helper, so the helper of the
        // plan has the rules and the leaf (4.8 step 5, 4.21).
        self.prepare_helper_places().await?;
        let mut plan_lines = Vec::new();
        let mut plan_bytes = None;
        let plan_started = std::time::Instant::now();
        let planned = sh.parts.plan(&ctx, &copied).await;
        // 6.31: the time from the start of the helper to the end of the resolution.
        sh.options.metrics.emit(MetricEvent::Plan {
            status: match &planned {
                Ok(bytes) => plan_status(bytes),
                Err(_) => "failed",
            },
            elapsed: plan_started.elapsed(),
        });
        match planned {
            Ok(bytes) => {
                match sh.runs().put_plan(&id, &bytes, Some(&fence)).await {
                    Ok(()) | Err(StoreError::Conflict { .. }) => {}
                    Err(StoreError::Lost) => return Err(self.gone()),
                    Err(e) => sh.log().store_error("put_plan", &e),
                }
                plan_bytes = Some(bytes);
            }
            Err(failure) => {
                sh.log().emit(crate::plan::plan_failed_event(id, &failure));
                plan_lines.push(format!("the plan of the run failed: {}", failure.reason.name()));
                // The run keeps the failed plan (10.20, 2.26). `plan_bytes` stays empty: the run has no plan.
                let stored = pupitre_core::plan::outline::failed_plan_bytes(failure.reason.name(), failure.limit);
                match sh.runs().put_plan(&id, &stored, Some(&fence)).await {
                    Ok(()) | Err(StoreError::Conflict { .. }) => {}
                    Err(StoreError::Lost) => return Err(self.gone()),
                    Err(e) => sh.log().store_error("put_plan", &e),
                }
            }
        }
        let stored_output = self.append_lines(&plan_lines).await.map_err(|_| Ending::Gone)?;
        // The end of step 5: the refused files of step 3 (2.7).
        if let Err(failure) = sh.parts.check_refused(&ctx, &copied, plan_bytes.as_deref()) {
            return Err(Ending::Finished(Outcome::of_failure(failure)));
        }
        // Step 6.
        if let Err(text) = sh.parts.check_values(&ctx, &copied, plan_bytes.as_deref()) {
            return Err(fail(RunReason::InvalidValues, text));
        }
        drop(copied);
        // Step 7.
        self.check_pinned_keys().await?;
        self.stopped()?;
        // Steps 8 and 9.
        if !sh.lease_fresh() {
            return Err(Ending::Gone);
        }
        let spec = match sh.parts.prepare_child(&ctx, vault.as_ref().map(VaultPassword::as_bytes)).await {
            Ok(spec) => spec,
            Err(failure) => return Err(Ending::Finished(Outcome::of_failure(failure))),
        };
        // 4.34: the runner starts only its own binary.
        if spec.program != sh.options.own_binary {
            return Err(fail(RunReason::SpawnFailed, "the program of the child is not the binary of the runner node"));
        }
        let (run_dir, id_text) = (folders.run.clone(), id.to_string());
        if let Err(e) = cgroup_step(&sh.settings, &id_text, move |s, i| cgroup::begin(s, i, &run_dir)).await {
            return Err(fail(RunReason::SpawnFailed, format!("make the cgroup of the run: {e}")));
        }
        let mut helpers = if run.users.is_empty() {
            None
        } else {
            match sh.parts.start_helpers(&ctx).await {
                Ok(helpers) => Some(helpers),
                Err(failure) => return Err(Ending::Finished(Outcome::of_failure(failure))),
            }
        };
        let child = match sh.process.spawn(&spec) {
            Ok(child) => child,
            Err(e) => return Err(fail(RunReason::SpawnFailed, format!("start the child: {e}"))),
        };
        let identity = child.identity().clone();
        // From here a stop of the run ends this child: `end` finds it in the active run.
        self.active.set_identity(Some(identity.clone()));
        let pid = identity.pid;
        if let Err(e) = cgroup_step(&sh.settings, &id_text, move |s, i| cgroup::place(s, i, pid)).await {
            return Err(fail(RunReason::SpawnFailed, format!("place the child in the cgroup: {e}")));
        }
        if let Err(e) = pidfile::write(&folders.run.join("pid"), &identity, pidfile::PHASE_MAIN) {
            return Err(fail(RunReason::SpawnFailed, format!("write the pid file: {e}")));
        }
        if let Some(h) = helpers.as_mut() {
            use super::parts::Helpers;
            if let Err(e) = h.attach(&identity) {
                return Err(fail(RunReason::SpawnFailed, format!("give the pid of the child to the broker: {e}")));
            }
        }
        if self.mark_running(Some(hash)).await.is_err() {
            return Err(Ending::Gone);
        }
        self.deadline = tokio::time::Instant::now() + sh.settings.run_timeout;
        Ok(Ready { child, helpers, vault, stored_output })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4.9 step 5: the six bytes of ASCII white space go at both ends, and nothing inside.
    #[test]
    fn p4_9_the_password_loses_the_ascii_white_space_at_both_ends() {
        assert_eq!(strip_ascii_space(b"   abcdefgh  "), b"abcdefgh".to_vec());
        assert_eq!(strip_ascii_space(b"\t\n\x0b\x0c\r abc d\x0b\x0c\r\n\t "), b"abc d".to_vec());
        assert_eq!(strip_ascii_space(b"a b"), b"a b".to_vec());
        assert_eq!(strip_ascii_space(b"  \t "), Vec::<u8>::new());
        assert_eq!(strip_ascii_space(b""), Vec::<u8>::new());
        // Another white space (a non-breaking space) stays: ansible-core strips the bytes of `bytes.strip()`.
        assert_eq!(strip_ascii_space("\u{a0}abcdefgh".as_bytes()), "\u{a0}abcdefgh".as_bytes().to_vec());
    }
}
