// SPDX-License-Identifier: MIT OR Apache-2.0
//! The cleanup of the runner node (4.33): old runs, the folders of the runs, the private folders
//! and the shared memory.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pupitre_core::ids::RunId;
use pupitre_store::store::RunStore;
use pupitre_store::types::StoreError;

use super::parts::RunParts;
use super::shared::Shared;
use crate::disk;
use crate::process::ProcessControl;

/// The folders of `dir` that have a run id as name.
fn run_folders(dir: &Path) -> Vec<(RunId, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let id = RunId::parse(e.file_name().to_str()?).ok()?;
            Some((id, e.path()))
        })
        .collect()
}

async fn remove<P: ProcessControl, X: RunParts>(sh: &Shared<P, X>, path: PathBuf) {
    let shown = path.display().to_string();
    match tokio::task::spawn_blocking(move || disk::remove_tree(&path)).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => sh.log().store_error(&format!("remove the folder {shown}"), &e),
        Err(e) => sh.log().store_error("remove a folder", &e),
    }
}

/// The time that the change time of an entry can be behind the clock of the runner: the kernel
/// writes the times of a file with a coarse clock.
const CHANGE_TIME_MARGIN: Duration = Duration::from_secs(2);

/// Remove the entries of the user of this process in the folder of the shared memory that no active
/// run made or changed (4.33). The phases of a run can write in `/dev/shm` with no right to list it
/// (4.20). An entry that a run leaves there would stay after the run.
///
/// A process of an active run makes or changes a file only after the start of that run, and a
/// process cannot set the change time (`ctime`) of a file back. So an entry whose change time is
/// before the start of each active run belongs to no active run, and it goes. With no active run,
/// each entry goes. An entry of the time when two runs overlap stays until each run of that time
/// ended.
pub(crate) async fn shared_memory<P: ProcessControl, X: RunParts>(sh: &Shared<P, X>) {
    let oldest = sh.active_runs().iter().map(|(_, a)| a.since).min();
    let keep_from: Option<SystemTime> = oldest.map(|t| t.checked_sub(CHANGE_TIME_MARGIN).unwrap_or(UNIX_EPOCH));
    let dir = sh.options.shm_dir.clone();
    let errors = tokio::task::spawn_blocking(move || {
        use std::os::unix::fs::MetadataExt;
        let mut errors = Vec::new();
        // The owner of `/proc/self` is the user of this process.
        let Ok(me) = fs::metadata("/proc/self") else { return errors };
        let uid = me.uid();
        let Ok(entries) = fs::read_dir(&dir) else { return errors };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            if meta.uid() != uid {
                continue;
            }
            if let Some(keep_from) = keep_from {
                let changed = u64::try_from(meta.ctime())
                    .ok()
                    .map(|s| UNIX_EPOCH + Duration::new(s, u32::try_from(meta.ctime_nsec()).unwrap_or(0)));
                // A change time that does not read counts as new: the entry stays.
                if changed.is_none_or(|t| t >= keep_from) {
                    continue;
                }
            }
            let removed = if meta.is_dir() { disk::remove_tree(&path) } else { fs::remove_file(&path) };
            if let Err(e) = removed {
                errors.push(format!("remove {}: {e}", path.display()));
            }
        }
        errors
    })
    .await
    .unwrap_or_else(|e| vec![e.to_string()]);
    for e in errors {
        sh.log().store_error("clean the shared memory", &e);
    }
}

/// Remove the folder of each run that the store no longer holds. A run of the store, also a run with
/// the status `starting` or `running`, keeps its folder (4.33).
async fn forget_unknown_runs<P: ProcessControl, X: RunParts>(sh: &Shared<P, X>, adopted: &BTreeSet<RunId>) {
    let active: BTreeSet<RunId> = sh.active_runs().into_iter().map(|(id, _)| id).collect();
    for (id, path) in run_folders(&sh.settings.work_dir.join("runs")) {
        if active.contains(&id) || adopted.contains(&id) {
            continue;
        }
        match sh.runs().get_run(&id).await {
            // The store does not give the run, or its row does not read: nobody adopts it. Stop what the folder holds
            // (4.31), then remove the folder.
            Err(StoreError::NotFound | StoreError::Corrupt(_)) => {
                super::adopt::stop_orphan(sh, &id).await;
                remove(sh, path).await;
            }
            Ok(_) => {}
            Err(e) => sh.log().store_error("get_run", &e),
        }
    }
}

/// After the end of each run (4.33): delete the oldest final runs beyond `runner.runs_keep`, then
/// remove the run folder of each run that the store no longer holds, and the entries of the shared
/// memory that no active run made or changed.
pub(crate) async fn after_run<P: ProcessControl, X: RunParts>(sh: &Shared<P, X>) {
    shared_memory(sh).await;
    if let Err(e) = sh.runs().prune_runs(sh.settings.runs_keep).await {
        sh.log().store_error("prune_runs", &e);
        return;
    }
    forget_unknown_runs(sh, &BTreeSet::new()).await;
}

/// At start (4.33): remove each private folder that is not the folder of an adopted run, the folder
/// `plan` of each run folder (10.3), and the entries of the shared memory of no active run.
pub(crate) async fn at_start<P: ProcessControl, X: RunParts>(sh: &Shared<P, X>, adopted: &BTreeSet<RunId>) {
    shared_memory(sh).await;
    for (id, path) in run_folders(&sh.settings.secrets_dir) {
        if !adopted.contains(&id) {
            remove(sh, path).await;
        }
    }
    forget_unknown_runs(sh, adopted).await;
}
