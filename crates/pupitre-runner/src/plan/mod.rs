// SPDX-License-Identifier: MIT OR Apache-2.0
//! The helper of the plan on the server side (10.3, 10.4, 10.20): write the plan folder, start the
//! helper in the phase `plan` of the sandbox, and read its outline with the strict reader of 2.10.
//!
//! The server calls [`plan_outline`](crate::plan_outline). It reads the outline cache first (2.26,
//! `pupitre_core::plan::input::cache_key`). This module runs the helper when the cache has no
//! outline. The runner node runs it for a run too, in the run folder ([`run_helper_in_run`], 4.8
//! step 5).
//!
//! Both cases write `<plan>/../cgroup.json` before the helper starts (4.21), so the helper enters a
//! leaf cgroup as every other process of a run does. A plan on demand has its own leaf,
//! `run-plan-<name>`, with the bounds of a run. The leaf goes away when the helper ends.
//!
//! | File | Content |
//! | --- | --- |
//! | `pupitre_plan.py` | The helper. The build puts the step key in it (`build.rs`). |
//! | `step_key.py` | The function of the step key (10.9). The helper and the plugin share it. |

use std::collections::BTreeSet;
use std::fs::{DirBuilder, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use pupitre_core::folder::model::{FileClass, FileEntry, FileMap, InventoryName, RelPath};
use pupitre_core::ids::RunId;
use pupitre_core::log_event::LogEvent;
use pupitre_core::plan::input::HelperInput;
use pupitre_core::plan::outline::{Limit, OutlineBounds, OutlineError, check_copy_with, parse_outline};
use pupitre_core::plan::types::Outline;

use crate::cgroup;
use crate::child::RunFolders;
use crate::child::plan::{PlanFolder, helper_ansible_cfg, helper_command, helper_environment, helper_input};
use crate::child::sandbox::{EXIT_STEP_FAILED, write_plan_rules};
use crate::process::{Child, Exit, ProcessControl, SpawnSpec, StopSignal, SystemProcess};
use crate::settings::{HelperSettings, Settings};
use crate::{PlanFailReason, PlanFailure};

/// The helper `pupitre_plan.py`, with the step key in place of its marker line (10.3, 10.9).
pub const HELPER: &str = include_str!(concat!(env!("OUT_DIR"), "/pupitre_plan.py"));

/// The callback plugin `pupitre_events.py`, with the step key in place of its marker line (4.25,
/// 10.9). The runner writes it into `<run>/callback_plugins`.
pub const EVENTS_PLUGIN: &str = include_str!(concat!(env!("OUT_DIR"), "/pupitre_events.py"));

/// The name of the file that the helper writes in `out` (10.4).
pub const OUTPUT_NAME: &str = "plan.json";

/// How long the server waits for the end of the helper after the `SIGKILL` of the timeout.
const REAP_WAIT: Duration = Duration::from_secs(10);

/// The exit codes of the helper (10.4).
mod exit {
    pub(super) const MEMORY: u8 = 3;
    pub(super) const MAX_BYTES: u8 = 4;
    pub(super) const MAX_FILES: u8 = 5;
    pub(super) const MAX_STEPS: u8 = 6;
    pub(super) const UNSUPPORTED_ANSIBLE: u8 = 7;
    /// `sandbox-exec`: the program does not exist, or it did not start.
    pub(super) const NOT_FOUND: u8 = 127;
    pub(super) const NOT_STARTED: u8 = 126;
}

fn fail(reason: PlanFailReason) -> PlanFailure {
    PlanFailure { reason, limit: None }
}

/// The log event of a failed plan (6.30, 10.20) for the run that started it. The key of the limit
/// is the full key of the configuration, for example `runner.plan.max_files`.
pub fn plan_failed_event(run: RunId, failure: &PlanFailure) -> LogEvent {
    LogEvent::PlanFailed {
        run: Some(run),
        reason: failure.reason.name().to_string(),
        limit: failure.limit.map(str::to_string),
    }
}

/// The bounds that the reader applies to the output (10.4, 10.23). The depth of a path is the depth
/// of the deepest file of the copy.
pub fn bounds_of(settings: &HelperSettings, files: &FileMap) -> OutlineBounds {
    let depth = files.iter().map(|e| e.path.depth()).max().unwrap_or(1).max(1);
    OutlineBounds {
        max_bytes: settings.plan.max_bytes,
        max_files: settings.plan.max_files,
        max_steps: settings.plan.max_steps,
        max_uses_per_step: settings.plan.max_uses_per_step,
        max_file_depth: depth,
    }
}

/// Remove each plan folder that a stop of the process left in `<runner.work_dir>/plans` (10.3). The
/// runner node calls it at start, before it serves.
pub fn remove_stale_plans(settings: &Settings) -> std::io::Result<()> {
    let parent = PlanFolder::parent(&settings.helper());
    let entries = match std::fs::read_dir(&parent) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let path = entry?.path();
        // `remove_dir_all` never follows a link.
        if std::fs::symlink_metadata(&path)?.is_dir() {
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
    }
    Ok(())
}

/// A folder that goes away with this value, whatever the result (10.3). For a plan on demand it is
/// the whole plan folder, and the guard also ends the leaf cgroup of the plan (4.21). For a run it is
/// the folder `<run>/plan`, and the leaf of the run stays: the run ends it.
struct Guard {
    path: PathBuf,
    leaf: Option<(HelperSettings, String)>,
}

impl Guard {
    fn folder(path: PathBuf) -> Guard {
        Guard { path, leaf: None }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        // The leaf first: it kills each process that is left, so the removal of the folder is safe. A
        // failure of the removal leaves a folder that `remove_stale_plans` removes at the next start.
        if let Some((settings, id)) = &self.leaf {
            let _ = cgroup::finish(settings, id);
        }
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// The name of the leaf cgroup of a plan on demand: `plan-<name>`. The module `cgroup` adds the
/// prefix `run-` (4.21).
fn plan_leaf_id(folder: &PlanFolder) -> String {
    let name = folder.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    format!("plan-{name}")
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A name that no other plan of this process or of an earlier process has. No random source is
/// needed: `create_dir` fails when the name exists, and the caller tries again.
fn fresh_name() -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("{:x}-{:x}-{:x}", std::process::id(), nanos, COUNTER.fetch_add(1, Ordering::Relaxed))
}

fn private_dir(path: &Path) -> std::io::Result<()> {
    DirBuilder::new().mode(0o700).create(path)
}

fn private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    file.write_all(bytes)
}

fn is_excluded(files: &FileMap, path: &RelPath) -> bool {
    files.layout().excluded_dirs.iter().any(|dir| path.is_under(dir))
}

/// The hosts file of an inventory: the file of the class `inventory` below the folder of the
/// inventory (2.3).
fn inventory_file(files: &FileMap, inventory: &InventoryName) -> Option<RelPath> {
    let dir = RelPath::parse(&format!("{}/{}", files.layout().inventories_dir, inventory), usize::MAX).ok()?;
    files.iter().find(|e| e.class == FileClass::Inventory && e.path.is_under(&dir)).map(|e| e.path.clone())
}

/// Make the plan folder of a plan on demand and write everything that the helper needs. Each fault is
/// the reason `spawn_failed` (10.20): it is a failure before the start. The last step writes
/// `<plan>/cgroup.json` and makes the leaf cgroup of the plan (4.21).
fn prepare(
    settings: &HelperSettings,
    files: &FileMap,
    inventory: &InventoryName,
    playbook: &RelPath,
    hosts: &[String],
) -> Result<(PlanFolder, Guard, String), PlanFailure> {
    let spawn = |_: std::io::Error| fail(PlanFailReason::SpawnFailed);
    let inventory_path = inventory_file(files, inventory).ok_or_else(|| fail(PlanFailReason::SpawnFailed))?;
    if files.get(playbook).is_none() {
        return Err(fail(PlanFailReason::SpawnFailed));
    }
    let parent = PlanFolder::parent(settings);
    std::fs::create_dir_all(&parent).map_err(spawn)?;
    let mut tries = 0;
    let folder = loop {
        let folder = PlanFolder::of(settings, &fresh_name());
        match private_dir(&folder.root) {
            Ok(()) => break folder,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && tries < 8 => tries += 1,
            Err(e) => return Err(spawn(e)),
        }
    };
    let leaf = plan_leaf_id(&folder);
    let mut guard = Guard::folder(folder.root.clone());
    for dir in [folder.copy(), folder.empty(), folder.folder(), folder.home(), folder.tmp(), folder.out()] {
        private_dir(&dir).map_err(spawn)?;
    }
    for entry in files.iter().filter(|e| !is_excluded(files, &e.path)) {
        let target = folder.copy().join(entry.path.as_str());
        if let Some(parent) = target.parent() {
            create_below(&folder.copy(), parent).map_err(spawn)?;
        }
        private_file(&target, &entry.bytes).map_err(spawn)?;
    }
    write_helper_files(settings, &folder, files, &inventory_path, playbook, hosts)?;
    write_plan_rules(settings, &folder.run_folders()).map_err(spawn)?;
    // The leaf of the plan: the guard ends it, also when the next step fails.
    guard.leaf = Some((settings.clone(), leaf.clone()));
    cgroup::begin(settings, &leaf, &folder.root).map_err(|_| fail(PlanFailReason::SpawnFailed))?;
    Ok((folder, guard, leaf))
}

/// Write the files of the folder `<plan>/plan`: the helper, its input and its `ansible.cfg` (10.3,
/// 10.4). The folders `plan`, `home`, `tmp` and `out` exist already. `inventory_path` is the hosts
/// file in the copy.
fn write_helper_files(
    settings: &HelperSettings,
    folder: &PlanFolder,
    files: &FileMap,
    inventory_path: &RelPath,
    playbook: &RelPath,
    hosts: &[String],
) -> Result<(), PlanFailure> {
    let spawn = |_: std::io::Error| fail(PlanFailReason::SpawnFailed);
    private_file(&folder.helper(), HELPER.as_bytes()).map_err(spawn)?;
    let input: HelperInput = helper_input(settings, inventory_path, playbook, hosts);
    private_file(&folder.input(), &input.canonical_bytes()).map_err(spawn)?;
    // The file `ansible.cfg` is at the root of the volume (2.3). Its folder is never an excluded one.
    let folder_cfg: Option<&FileEntry> = RelPath::parse("ansible.cfg", 1).ok().and_then(|p| files.get(&p));
    let cfg = helper_ansible_cfg(settings, folder, folder_cfg, inventory_path.as_str());
    private_file(&folder.ansible_cfg(), cfg.as_bytes()).map_err(spawn)?;
    Ok(())
}

/// Make the folder `<run>/plan` of a run (10.3). The run folder holds the copy, `empty/`,
/// `sandbox.json` and `cgroup.json` already (4.8 steps 3 to 5), so the helper uses the run folder as
/// its plan folder. The guard removes `<run>/plan` only.
fn prepare_in_run(
    settings: &HelperSettings,
    folders: &RunFolders,
    files: &FileMap,
    inventory_path: &RelPath,
    playbook: &RelPath,
    hosts: &[String],
) -> Result<(PlanFolder, Guard), PlanFailure> {
    let spawn = |_: std::io::Error| fail(PlanFailReason::SpawnFailed);
    let folder = PlanFolder { root: folders.run.clone() };
    let guard = Guard::folder(folder.folder());
    for dir in [folder.folder(), folder.home(), folder.tmp(), folder.out()] {
        private_dir(&dir).map_err(spawn)?;
    }
    write_helper_files(settings, &folder, files, inventory_path, playbook, hosts)?;
    Ok((folder, guard))
}

/// Make the folders of `parent` below `base`, each with the mode 0700.
fn create_below(base: &Path, parent: &Path) -> std::io::Result<()> {
    let relative = parent.strip_prefix(base).map_err(|_| std::io::Error::other("a path outside the copy"))?;
    let mut here = base.to_path_buf();
    for part in relative.components() {
        here.push(part);
        match private_dir(&here) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Read `out/plan.json` (10.4): the folder holds this file and no other entry, the file is a regular
/// file that the open does not reach through a link, and it has `runner.plan.max_bytes` bytes or less.
fn read_output(folder: &PlanFolder, max_bytes: u64) -> Result<Vec<u8>, PlanFailure> {
    let invalid = || fail(PlanFailReason::InvalidOutput);
    let mut names = std::fs::read_dir(folder.out()).map_err(|_| invalid())?.map(|e| e.map(|e| e.file_name()));
    let only = names.next().ok_or_else(invalid)?.map_err(|_| invalid())?;
    if names.next().is_some() || only != OUTPUT_NAME {
        return Err(invalid());
    }
    // `O_NOFOLLOW` refuses a link. `O_NONBLOCK` keeps the open of a named pipe from waiting.
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(folder.outline())
        .map_err(|_| invalid())?;
    let meta = file.metadata().map_err(|_| invalid())?;
    if !meta.is_file() {
        return Err(invalid());
    }
    if meta.len() > max_bytes {
        return Err(PlanFailure { reason: PlanFailReason::Limit, limit: Some(Limit::MaxBytes.key()) });
    }
    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1)).read_to_end(&mut bytes).map_err(|_| invalid())?;
    if u64::try_from(bytes.len()).map_or(true, |n| n > max_bytes) {
        return Err(PlanFailure { reason: PlanFailReason::Limit, limit: Some(Limit::MaxBytes.key()) });
    }
    Ok(bytes)
}

/// The failure that an exit code of the helper gives (10.4, 10.20), or `None` for the code 0.
fn failure_of_exit(exit: Exit) -> Option<PlanFailure> {
    let limit = |l: Limit| PlanFailure { reason: PlanFailReason::Limit, limit: Some(l.key()) };
    match exit {
        Exit::Code(0) => None,
        Exit::Code(exit::MEMORY) => Some(fail(PlanFailReason::Memory)),
        Exit::Code(exit::MAX_BYTES) => Some(limit(Limit::MaxBytes)),
        Exit::Code(exit::MAX_FILES) => Some(limit(Limit::MaxFiles)),
        Exit::Code(exit::MAX_STEPS) => Some(limit(Limit::MaxSteps)),
        Exit::Code(exit::UNSUPPORTED_ANSIBLE) => Some(fail(PlanFailReason::UnsupportedAnsible)),
        Exit::Code(EXIT_STEP_FAILED) => Some(fail(PlanFailReason::SandboxFailed)),
        Exit::Code(exit::NOT_FOUND | exit::NOT_STARTED) => Some(fail(PlanFailReason::SpawnFailed)),
        Exit::Code(_) | Exit::Signal(_) => Some(fail(PlanFailReason::HelperError)),
    }
}

/// Run the helper for a pair on demand and read its outline (10.20): the steps of 10.3 and the checks
/// of 10.4. The plan folder has its own leaf cgroup (4.21).
///
/// `exe` is the binary that runs the command `sandbox-exec`. `process` starts it.
pub async fn run_helper<P: ProcessControl>(
    process: &P,
    exe: &Path,
    settings: &HelperSettings,
    files: &FileMap,
    inventory: &InventoryName,
    playbook: &RelPath,
    hosts: &[String],
) -> Result<Outline, PlanFailure> {
    let (folder, _guard, leaf) = prepare(settings, files, inventory, playbook, hosts)?;
    execute(process, exe, settings, &folder, &leaf, files, &BTreeSet::new()).await
}

/// What the helper of a run needs (4.8 step 5).
#[derive(Debug, Clone, Copy)]
pub struct RunPlan<'a> {
    /// The binary that runs the command `sandbox-exec`.
    pub exe: &'a Path,
    /// The keys of the helper (the runner node gives them from its own keys).
    pub settings: &'a HelperSettings,
    /// The folders of the run. The run folder is the plan folder (10.3).
    pub folders: &'a RunFolders,
    /// The run id. It names the leaf cgroup of the run (4.21).
    pub run_id: &'a str,
    /// The files that step 3 read.
    pub files: &'a FileMap,
    /// The paths that the run copy lacks (2.7). The outline MUST NOT name one of them.
    pub refused: &'a BTreeSet<String>,
    /// The hosts file of the inventory, in the copy.
    pub inventory_path: &'a RelPath,
    /// The playbook, in the copy.
    pub playbook: &'a RelPath,
    /// The selected hosts of the run (10.4).
    pub hosts: &'a [String],
}

/// Run the helper for a run, in the run folder, and read its outline (4.8 step 5, 10.3, 10.20). The
/// run folder holds the run copy, `sandbox.json` and `cgroup.json`, so the helper reads the copy of
/// the run and joins the leaf of the run. The function removes `<run>/plan` when the helper ends.
pub async fn run_helper_in_run<P: ProcessControl>(process: &P, run: &RunPlan<'_>) -> Result<Outline, PlanFailure> {
    let (folder, _guard) =
        prepare_in_run(run.settings, run.folders, run.files, run.inventory_path, run.playbook, run.hosts)?;
    execute(process, run.exe, run.settings, &folder, run.run_id, run.files, run.refused).await
}

/// Start the helper in a prepared plan folder, wait for it and read its outline. `leaf` names the
/// cgroup that the timeout kills. `refused` are the paths that the copy lacks.
async fn execute<P: ProcessControl>(
    process: &P,
    exe: &Path,
    settings: &HelperSettings,
    folder: &PlanFolder,
    leaf: &str,
    files: &FileMap,
    refused: &BTreeSet<String>,
) -> Result<Outline, PlanFailure> {
    let (program, args) = helper_command(exe, settings, folder);
    let spec = SpawnSpec {
        program,
        args,
        env: helper_environment(settings, folder),
        cwd: folder.folder(),
        output: folder.log(),
        // `sandbox-exec` starts the session of the helper (4.20 step 1).
        own_session: true,
    };
    let mut child = process.spawn(&spec).map_err(|_| fail(PlanFailReason::SpawnFailed))?;
    let exit = match tokio::time::timeout(settings.plan.timeout, child.wait()).await {
        Ok(Ok(exit)) => exit,
        Ok(Err(_)) => return Err(fail(PlanFailReason::HelperError)),
        Err(_) => {
            // The timeout: `SIGKILL` to the process group, the stop of the leaf, then a bounded wait.
            let _ = process.signal(child.identity(), StopSignal::Kill);
            let _ = cgroup::stop(settings, leaf, child.identity());
            let _ = tokio::time::timeout(REAP_WAIT, child.wait()).await;
            return Err(fail(PlanFailReason::Timeout));
        }
    };
    if let Some(failure) = failure_of_exit(exit) {
        return Err(failure);
    }
    let bytes = read_output(folder, settings.plan.max_bytes)?;
    let bounds = bounds_of(settings, files);
    let outline = parse_outline(&bytes, &bounds).map_err(|e| match e {
        OutlineError::Limit(l) => PlanFailure { reason: PlanFailReason::Limit, limit: Some(l.key()) },
        _ => fail(PlanFailReason::InvalidOutput),
    })?;
    check_copy_with(&outline, |path| {
        files
            .get(path)
            .filter(|_| !is_excluded(files, path) && !refused.contains(path.as_str()))
            .map(|entry| entry.etag.to_hex())
    })
    .map_err(|_| fail(PlanFailReason::InvalidOutput))?;
    Ok(outline)
}

/// The body of `plan_outline` (10.20): the helper for the pair, with no selected host and no typed
/// value. The server keeps the outline in the cache (2.26).
pub(crate) async fn outline_of(
    settings: &HelperSettings,
    files: &FileMap,
    inventory: &InventoryName,
    playbook: &RelPath,
) -> Result<Outline, PlanFailure> {
    let exe = std::env::current_exe().map_err(|_| fail(PlanFailReason::SpawnFailed))?;
    run_helper(&SystemProcess, &exe, settings, files, inventory, playbook, &[]).await
}

#[cfg(test)]
mod tests;
