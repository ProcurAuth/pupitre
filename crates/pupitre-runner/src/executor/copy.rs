// SPDX-License-Identifier: MIT OR Apache-2.0
//! Steps 3 and 4 of 4.8, and the check of the refused files at the end of step 5.
//!
//! Step 3 reads the files of the volume, keeps the files of the run (4.10), and analyses them in
//! memory (part 9). The refused files make the set R (2.7). Step 3 stops no run, because a refused
//! file that no pair uses does not block the other pairs. Step 4 writes the run copy without the
//! files of R, with the effective `ansible.cfg` (4.12), and the manifest (4.17). So the run hash is
//! final after step 4.
//!
//! Step 5 ends with [`check_refused`]. With a run plan, a refused file that is a used file (10.11) or
//! an inventory file of the run ends the run `file_refused`. Without a run plan, each file of R ends
//! it. A failed plan stops no run by itself.

use std::collections::BTreeSet;
use std::fmt::Display;

use pupitre_core::folder::model::{FileEntry, FileMap, FolderModel, RefusedFile, RelPath};
use pupitre_core::manifest::RunHash;
use pupitre_core::plan::outline::{OutlineBounds, parse_outline};
use pupitre_core::plan::types::Outline;
use pupitre_core::plan::used_files::used_files;
use pupitre_core::run::{RunReason, RunRecord};
use pupitre_store::types::Loaded;

use super::parts::{Failure, Policy};
use crate::child::RunFolders;
use crate::run_copy::{self, CopyFile};
use crate::settings::Settings;

/// What steps 3 and 4 of 4.8 give to the later steps.
#[derive(Debug)]
pub struct Copied {
    /// The run hash. It is final (4.17): the record, `put_manifest` and the adoption keep it.
    pub hash: RunHash,
    /// The files of the run that step 3 read (4.10): each file of the volume except the files of the
    /// other inventories. It holds the refused files too, so the plan finds a refused file by its
    /// path (10.11). The run copy lacks them.
    pub files: FileMap,
    /// The model of `files`, with the refused set R in `refused` (2.7).
    pub model: FolderModel,
}

impl Copied {
    /// The paths that the run copy lacks: the refused set R (2.7).
    pub fn refused_paths(&self) -> BTreeSet<String> {
        self.model.refused.iter().map(|r| r.path.clone()).collect()
    }
}

fn snapshot(what: &str, error: impl Display) -> Failure {
    Failure::new(RunReason::SnapshotFailed, format!("{what}: {error}"))
}

/// The lines of a failure for refused files: at most 10, one for each problem. A line names the
/// file, the line, the rule and its title, and never a value.
fn lines_of(refused: &[RefusedFile]) -> Vec<String> {
    refused
        .iter()
        .flat_map(|r| {
            if r.problems.is_empty() {
                vec![format!("the file {} is refused", r.path)]
            } else {
                r.problems
                    .iter()
                    .map(|p| format!("the file {} line {} breaks the rule {}: {}", p.file, p.line, p.rule, p.title))
                    .collect()
            }
        })
        .take(10)
        .collect()
}

fn refused_failure(refused: &[RefusedFile]) -> Failure {
    Failure { reason: RunReason::FileRefused, lines: lines_of(refused) }
}

/// Steps 3 and 4 of 4.8: keep the files of the run, analyse them, write the run copy and the manifest.
/// The function blocks: the caller runs it off the threads of the loop.
///
/// The run folder is new: a run that starts again after a restart finds the folders of its first
/// start (4.7), and the function removes them first. It then makes the folders that the plan helper
/// needs (4.11).
pub(super) fn make_copy(
    settings: &Settings,
    record: &RunRecord,
    folders: &RunFolders,
    policy: &Policy,
    loaded: Loaded,
) -> Result<Copied, Failure> {
    let layout = &policy.layout;
    let other = |path: &str| run_copy::is_other_inventory(&layout.inventories_dir, &record.inventory, path);
    // The files of the run (4.10).
    let mut files = FileMap::new(layout.clone());
    for file in loaded.files {
        if other(file.path.as_str()) {
            continue;
        }
        let class = pupitre_core::folder::classify(&file.path, &file.bytes, layout);
        files.insert(FileEntry { path: file.path, bytes: file.bytes, etag: file.etag, class });
    }
    // Step 3: the model and the analysis, in memory. The refused set R is `model.refused`.
    let mut model =
        pupitre_core::folder::read(&files, &policy.limits).map_err(|e| snapshot("read the files of the volume", e))?;
    let verdict = pupitre_core::analysis::analyse(&files, &policy.analysis, &policy.limits);
    for (path, problems) in verdict.problems {
        match model.refused.iter_mut().find(|r| r.path == path.as_str()) {
            Some(existing) => {
                for problem in problems {
                    if !existing.problems.contains(&problem) {
                        existing.problems.push(problem);
                    }
                }
            }
            None => model.refused.push(RefusedFile { path: path.as_str().to_string(), problems, stale: false }),
        }
    }
    let rejected: Vec<_> = loaded.rejected.into_iter().filter(|r| !other(&r.path)).collect();
    pupitre_store::volume::merge_rejected(&mut model, &rejected);
    for refused in &mut model.refused {
        refused.problems.sort_by_key(|p| p.line);
    }
    model.refused.sort_by(|a, b| a.path.cmp(&b.path));

    // Step 4: the effective `ansible.cfg` first. A fault of the folder file ends the run `file_refused`
    // (4.12). The file is a used file of each pair (10.11), so a refusal of its own stops the run here.
    if let Some(cfg) = model.refused.iter().find(|r| r.path == run_copy::CONFIG_PATH) {
        return Err(refused_failure(std::slice::from_ref(cfg)));
    }
    let folder_cfg =
        RelPath::parse(run_copy::CONFIG_PATH, 1).ok().and_then(|p| files.get(&p)).map(|e| e.bytes.as_slice());
    let config = crate::child::run::effective_config(settings, record, folders, folder_cfg)
        .map_err(|e| Failure::new(RunReason::FileRefused, format!("the file ansible.cfg is refused: {e}")))?;

    // The folders of the run, new.
    run_copy::remove_run_folder(&folders.run).map_err(|e| snapshot("remove the run folder of an earlier start", e))?;
    crate::disk::remove_tree(&folders.secrets)
        .map_err(|e| snapshot("remove the private folder of an earlier start", e))?;
    crate::child::run::make_folders(folders).map_err(|e| snapshot("make the folders of the run", e))?;

    let refused: BTreeSet<&str> = model.refused.iter().map(|r| r.path.as_str()).collect();
    let list: Vec<CopyFile<'_>> = files
        .iter()
        .filter(|e| !refused.contains(e.path.as_str()))
        .map(|e| CopyFile { path: &e.path, bytes: &e.bytes })
        .collect();
    let copy =
        run_copy::write_copy(&folders.run, &list, Some(&config)).map_err(|e| snapshot("write the run copy", e))?;
    drop(list);
    Ok(Copied { hash: copy.hash, files, model })
}

/// The bounds for an outline that the runner wrote itself. The helper step checked the real limits
/// before the runner stored the bytes, so only the size of these bytes and a generous depth apply.
fn trusted_bounds(bytes: &[u8]) -> OutlineBounds {
    OutlineBounds {
        max_bytes: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        max_files: u32::MAX,
        max_steps: u32::MAX,
        max_uses_per_step: u32::MAX,
        max_file_depth: 255,
    }
}

/// Read the bytes of a run plan again. The runner wrote them, so no limit of the helper applies.
pub(super) fn read_plan(bytes: &[u8]) -> Option<Outline> {
    parse_outline(bytes, &trusted_bounds(bytes)).ok()
}

/// The end of step 5 (4.8, 2.7): check the refused files of step 3.
///
/// - With a run plan: a refused file that is a used file (10.11) or an inventory file of the run ends
///   the run `file_refused`. Another refused file does not.
/// - Without a run plan, or when the used files are above `runner.plan.max_files`: each file of R
///   ends the run `file_refused`.
pub(super) fn check_refused(
    settings: &Settings,
    record: &RunRecord,
    copied: &Copied,
    plan: Option<&[u8]>,
) -> Result<(), Failure> {
    let refused = &copied.model.refused;
    if refused.is_empty() {
        return Ok(());
    }
    let used = plan.and_then(read_plan).and_then(|outline| {
        let max = usize::try_from(settings.plan.max_files).unwrap_or(usize::MAX);
        used_files(&outline, &copied.model, &copied.files, &record.inventory, &record.hosts, max).ok()
    });
    let blocking: Vec<RefusedFile> = match used {
        Some(used) => {
            let paths: BTreeSet<&str> = used.refused.iter().map(|r| r.path.as_str()).collect();
            refused.iter().filter(|r| paths.contains(r.path.as_str())).cloned().collect()
        }
        None => refused.clone(),
    };
    if blocking.is_empty() { Ok(()) } else { Err(refused_failure(&blocking)) }
}
