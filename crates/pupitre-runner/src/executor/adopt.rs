// SPDX-License-Identifier: MIT OR Apache-2.0
//! The adoption of the runs after a restart (4.31) and the runs of another node (4.32).

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use pupitre_core::ids::RunId;
use pupitre_core::log_event::LogEvent;
use pupitre_core::run::{RunReason, RunRecord, RunStatus};
use pupitre_core::time::UtcMillis;
use pupitre_store::store::RunStore;
use pupitre_store::types::{Fence, RunFilter, StoreError};

use super::parts::RunParts;
use super::pidfile;
use super::pump::Progress;
use super::shared::{ActiveRun, Shared};
use super::supervise::{Adopted, Start, cgroup_step, spawn_supervisor, stop_recorded, stop_unfollowed_child};
use crate::cgroup;
use crate::child::RunFolders;
use crate::process::{Probe, ProcessControl};
use crate::vault::VaultPassword;

/// The most runs that one page of the store gives.
const PAGE: u32 = 500;

/// Read all runs with a status, the oldest run first.
pub(crate) async fn list_with_status<P: ProcessControl, X: RunParts>(
    sh: &Shared<P, X>,
    status: RunStatus,
) -> Option<Vec<RunRecord>> {
    let mut all: Vec<RunRecord> = Vec::new();
    let mut before = None;
    loop {
        let filter = RunFilter { status: Some(status), before, limit: PAGE, ..RunFilter::default() };
        let page = match sh.call("list_runs", || sh.runs().list_runs(&filter)).await? {
            Ok(page) => page,
            Err(e) => {
                sh.log().store_error("list_runs", &e);
                return None;
            }
        };
        let Some(last) = page.last() else { break };
        before = Some(last.id);
        let full = page.len() >= PAGE as usize;
        all.extend(page);
        if !full {
            break;
        }
    }
    all.sort_by_key(|r| r.id);
    Some(all)
}

/// Write the end of a run that no supervisor follows: the status, the reason and the time. The
/// write carries the fence of the lease term. A refusal of the store is logged: the record stays as
/// it is.
pub(crate) async fn finish_unfollowed<P: ProcessControl, X: RunParts>(
    sh: &Shared<P, X>,
    fence: &Fence,
    run: &RunRecord,
    status: RunStatus,
    reason: RunReason,
    line: Option<&str>,
) {
    if let Some(line) = line {
        let text = format!("pupitre: {line}\n");
        let written = async {
            let length = sh.runs().read_output(&run.id, 0, 0).await?.length;
            sh.runs().append_output(&run.id, length, text.as_bytes(), Some(fence)).await
        }
        .await;
        if let Err(e) = written {
            sh.log().store_error("append_output", &e);
        }
    }
    let mut record = run.clone();
    record.status = status;
    record.reason = Some(reason);
    record.finished_at = Some(UtcMillis::now());
    match sh.runs().update_run(run.status, &record, Some(fence)).await {
        Ok(saved) => sh.run_finished(&saved),
        Err(StoreError::Conflict { .. } | StoreError::NotFound | StoreError::BadTransition { .. }) => {}
        Err(e) => sh.log().store_error("update_run", &e),
    }
}

/// Stop the broker and the signer of a run that the node does not adopt, when their start times
/// match, and end the cgroup of the run. A run of another node has no pid files on this machine.
async fn stop_leftovers<P: ProcessControl, X: RunParts>(sh: &Shared<P, X>, run: &RunId, folders: &RunFolders) {
    stop_recorded(&sh.process, folders, Duration::ZERO).await;
    if let Err(e) = cgroup_step(&sh.settings, &run.to_string(), cgroup::finish).await {
        sh.log().store_error("end the cgroup of the run", &e);
    }
}

/// A folder below `<runner.work_dir>/runs` whose run the store does not give (4.31): stop the child of its pid file when
/// it lives, then the broker, the signer and the cgroup. The caller removes the folder (4.33).
pub(crate) async fn stop_orphan<P: ProcessControl, X: RunParts>(sh: &Shared<P, X>, id: &RunId) {
    let folders = RunFolders::of(&sh.settings, &id.to_string());
    if let Some(identity) = pidfile::read(&folders.run.join("pid"))
        && sh.process.probe(&identity) == Probe::Alive
    {
        stop_unfollowed_child(sh, id, &identity).await;
    }
    stop_leftovers(sh, id, &folders).await;
}

/// A record with no valid MAC (2.22): adopt nothing. Stop the child of the pid file when it lives,
/// then the broker, the signer and the cgroup. The run ends `failed` with `record_not_authentic`.
async fn refuse<P: ProcessControl, X: RunParts>(sh: &Shared<P, X>, fence: &Fence, run: &RunRecord) {
    let folders = RunFolders::of(&sh.settings, &run.id.to_string());
    if let Some(identity) = pidfile::read(&folders.run.join("pid"))
        && sh.process.probe(&identity) == Probe::Alive
    {
        stop_unfollowed_child(sh, &run.id, &identity).await;
    }
    stop_leftovers(sh, &run.id, &folders).await;
    finish_unfollowed(
        sh,
        fence,
        run,
        RunStatus::Failed,
        RunReason::RecordNotAuthentic,
        Some("the record of the run has no valid MAC"),
    )
    .await;
}

/// The values for the scrubber from the private folder (4.26). A run with no vault has no file and no value.
/// `None` when the file of a run with a vault is not readable: without it the output is not safe to store.
///
/// The file holds the password after the strip of 4.9 step 5, so the read removes the white space at both ends with the same
/// function as the start does. A password of fewer than 8 bytes also gives `None` (4.31 step 2): the start never writes
/// such a file, so the file is damaged or a local writer changed it, and the output must not go to the store with no value
/// for the scrubber.
fn read_vault_password(folders: &RunFolders, vault: bool) -> Option<Vec<VaultPassword>> {
    if !vault {
        return Some(Vec::new());
    }
    let bytes = zeroize::Zeroizing::new(std::fs::read(folders.secrets.join("vault-pass")).ok()?);
    let value = VaultPassword::from(super::start::strip_ascii_space(&bytes));
    (value.as_bytes().len() >= crate::seal::MIN_SECRET_BYTES).then(|| vec![value])
}

/// 4.31 for one run: adopt it when its child lives, else end it `lost`. The answer is true when the run is adopted.
pub(crate) async fn adopt_one<P, X>(sh: &Arc<Shared<P, X>>, fence: &Fence, run: RunRecord) -> bool
where
    P: ProcessControl + 'static,
    P::Child: 'static,
    X: RunParts,
{
    if sh.active_run(&run.id).is_some() {
        return false;
    }
    let folders = RunFolders::of(&sh.settings, &run.id.to_string());
    let pid_path = folders.run.join("pid");
    let mine = run.node.as_deref() == Some(sh.node_id.as_str());
    // A run of another node waits for 4.32. A `starting` run with no pid file is a new run for 4.7.
    if !mine || (run.status == RunStatus::Starting && !pid_path.exists()) {
        return false;
    }
    // Before each other step: the MAC (2.22).
    if !sh.keys().is_authentic(&run) {
        sh.log().emit(LogEvent::StoreMacInvalid { run: run.id.to_string(), result: "mac".to_string() });
        refuse(sh, fence, &run).await;
        return false;
    }
    let Some(identity) = pidfile::read(&pid_path).filter(|i| sh.process.probe(i) == Probe::Alive) else {
        stop_leftovers(sh, &run.id, &folders).await;
        finish_unfollowed(
            sh,
            fence,
            &run,
            RunStatus::Lost,
            RunReason::ProcessGone,
            Some("the child of the run is gone after a restart"),
        )
        .await;
        return false;
    };
    let Some(scrub_values) = read_vault_password(&folders, run.vault) else {
        // Without the values the output is not safe to store: stop the child.
        stop_unfollowed_child(sh, &run.id, &identity).await;
        stop_leftovers(sh, &run.id, &folders).await;
        finish_unfollowed(
            sh,
            fence,
            &run,
            RunStatus::Lost,
            RunReason::ProcessGone,
            Some("the private folder of the run is not readable after a restart"),
        )
        .await;
        return false;
    };
    let since = run.started_at.map_or_else(std::time::SystemTime::now, |t| UNIX_EPOCH + Duration::from_millis(t.0));
    let active = Arc::new(ActiveRun::since(fence.clone(), since));
    if let Ok(mut map) = sh.active.lock() {
        map.insert(run.id, active.clone());
    }
    sh.log().emit(LogEvent::RunAdopted { run: run.id });
    let progress = Progress::read(&folders.run.join("progress.json"));
    let start = Start::Adopted(Adopted { identity, progress, scrub_values });
    spawn_supervisor(sh.clone(), active, run, start);
    true
}

/// 4.31: after the take of the lease, read each run of this node with the status `running`, or with
/// the status `starting` and a file `<run>/pid`. Adopt the run when its child lives, else end it
/// `lost`. The answer names the adopted runs.
pub(crate) async fn adopt_runs<P, X>(sh: &Arc<Shared<P, X>>, fence: &Fence) -> BTreeSet<RunId>
where
    P: ProcessControl + 'static,
    P::Child: 'static,
    X: RunParts,
{
    let mut adopted = BTreeSet::new();
    let mut candidates = Vec::new();
    for status in [RunStatus::Running, RunStatus::Starting] {
        match list_with_status(sh, status).await {
            Some(list) => candidates.extend(list),
            None => return adopted,
        }
    }
    for run in candidates {
        let id = run.id;
        if adopt_one(sh, fence, run).await {
            adopted.insert(id);
        }
    }
    adopted
}

/// 4.32: `runner.lease_ttl` plus `runner.cancel_grace` after the take of the lease, a run of another
/// node with the status `starting` or `running` ends `lost` with `node_changed`. Its processes are on
/// another machine, or the old node stops them (4.7).
pub(crate) async fn sweep_other_nodes<P: ProcessControl, X: RunParts>(sh: &Shared<P, X>, fence: &Fence) -> bool {
    for status in [RunStatus::Starting, RunStatus::Running] {
        let Some(list) = list_with_status(sh, status).await else { return false };
        for run in list {
            let other = run.node.as_deref().is_some_and(|n| n != sh.node_id);
            if !other || sh.active_run(&run.id).is_some() {
                continue;
            }
            if !sh.keys().is_authentic(&run) {
                sh.log().emit(LogEvent::StoreMacInvalid { run: run.id.to_string(), result: "mac".to_string() });
                finish_unfollowed(sh, fence, &run, RunStatus::Failed, RunReason::RecordNotAuthentic, None).await;
                continue;
            }
            finish_unfollowed(sh, fence, &run, RunStatus::Lost, RunReason::NodeChanged, None).await;
        }
    }
    true
}
