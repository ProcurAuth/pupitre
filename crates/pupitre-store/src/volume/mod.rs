// SPDX-License-Identifier: MIT OR Apache-2.0
//! The `FileStore` of the profile `volume`: the folder on disk (2.11 to 2.17).
//!
//! The files are the files of the folder `storage.volume.path`. A write replaces a whole file
//! (2.12) and keeps the old bytes as a version in `.history/` (2.15). A rescan finds the changes
//! that a person makes outside Pupitre (2.17). The process holds an exclusive `flock` on the
//! folder and on `<storage.sqlite.path>.lock` until it ends (2.16).
//!
//! Each call runs on the blocking pool of the runtime. One mutex of the process orders the calls
//! that write or scan: a write holds it from the read of the precondition to the end of the
//! write (2.12 step 2, 2.13 step 1).
//!
//! | File | Content |
//! | --- | --- |
//! | `scan.rs` | The walk of the folder: the signatures, the reads and the refused files (2.7, 2.17) |
//! | `view.rs` | `load`, `poll` and `get` |
//! | `write.rs` | `put`, `edit` and `create_files` (2.12 to 2.14) |
//! | `history.rs` | The versions in `.history/` (2.15) |
//! | `mounts.rs` | The check that the volume is a folder mount (2.16) |
//! | `refused.rs` | The refused files as entries of the model (2.7) |
//! | `transfer.rs` | The folder side of `import-volume` and `export-volume` (2.29) |

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use pupitre_core::edit::EditRequest;
use pupitre_core::etag::Etag;
use pupitre_core::folder::model::{FolderLimits, Layout, RelPath};
use rustix::fd::OwnedFd;

use crate::faults::Faults;
use crate::fsio::{Dir, FType, Modes};
use crate::store::FileStore;
use crate::types::{
    Changes, EditResult, FileSig, ImportReport, Loaded, Marks, NewFileBytes, Precondition, SeedOutcome, SeedReport,
    StoreError, StoredFile, StoredVersion, VersionInfo, Written,
};

mod history;
mod mounts;
mod refused;
mod scan;
mod transfer;
mod view;
mod write;

#[cfg(test)]
mod tests;

pub use refused::{merge_rejected, refused_files};
pub use transfer::{check_export_target, check_exported, export_files, import_walk, set_export_root_mode};

/// The most versions that `storage.volume.history_keep` can name (6.10).
const HISTORY_KEEP_MAX: u32 = 10_000;

/// The settings of the store of the profile `volume`: the keys of the block `storage.volume` (6.10), the
/// path of the SQLite file (6.10) and the limits of 6.14. The configuration reader checks the ranges. The
/// store checks the folder.
#[derive(Debug, Clone)]
pub struct VolumeSettings {
    /// `storage.volume.path`: the folder of the volume (2.16).
    pub path: PathBuf,
    /// `storage.sqlite.path`: the store takes the lock `<path>.lock` for it (2.16).
    pub sqlite_path: PathBuf,
    /// `storage.volume.inventories_dir`, `playbooks_dir` and `excluded_dirs` (2.2).
    pub layout: Layout,
    /// The limits of 2.30.
    pub limits: FolderLimits,
    /// `storage.volume.history_keep`: the versions kept for each file (2.15). With `read_only = true` the store
    /// never reads this value: the key is forbidden then (6.10), and the caller gives any value.
    pub history_keep: u32,
    /// `storage.read_only` (2.32). With `true` the store makes no probe and no clean-up at the open, never makes
    /// `.history/`, and gives `ReadOnly` to each write of a file.
    pub read_only: bool,
}

/// What the store knows about one current file.
#[derive(Debug, Clone)]
pub(super) struct Known {
    /// The etag of the bytes.
    pub etag: Etag,
    /// The signature when the store read the file.
    pub sig: FileSig,
    /// The bytes of the file.
    pub len: u64,
    /// The time of the read, in nanoseconds since the epoch.
    pub read_ns: i128,
}

/// The state that the mutex orders.
#[derive(Debug, Default)]
pub(super) struct State {
    /// The files that the last scan or write saw.
    pub known: BTreeMap<RelPath, Known>,
    /// The revision of the volume (2.17). It grows at each change.
    pub revision: u64,
    /// True when the last scan found the folder above a limit of 2.30.
    pub over_limit: bool,
    /// True when a scan filled `known`. A write that comes before the first load scans first.
    pub scanned: bool,
}

/// The parts of the open store.
#[derive(Debug)]
pub(super) struct Inner {
    pub root: Dir,
    pub layout: Layout,
    pub limits: FolderLimits,
    pub history_keep: u32,
    pub read_only: bool,
    pub state: Mutex<State>,
    /// The folder where the removal of leftover temporary files reached its bound at the open, if it did. The
    /// server takes it once, for the log event `volume.cleanup_cut` (6.30).
    cleanup_cut: Mutex<Option<String>>,
    /// The lock of `<storage.sqlite.path>.lock`. The descriptor keeps the lock until the store drops.
    _sqlite_lock: OwnedFd,
}

impl Inner {
    /// Take the mutex. A call that panicked while it held the mutex leaves the state as it was before the
    /// call: each call reads the disk again, so the state is a cache and the next call goes on.
    pub(super) fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// True when the path is a path of `storage.volume.excluded_dirs`, or is below one (2.2).
    pub(super) fn excluded(&self, path: &str) -> bool {
        is_excluded(&self.layout, path)
    }
}

/// True when a path as a text is a path of `excluded_dirs`, or is below one.
pub(super) fn is_excluded(layout: &Layout, path: &str) -> bool {
    layout
        .excluded_dirs
        .iter()
        .any(|d| path == d.as_str() || path.strip_prefix(d.as_str()).is_some_and(|rest| rest.starts_with('/')))
}

/// The files of the profile `volume`: the folder on disk (2.16).
#[derive(Debug, Clone)]
pub struct VolumeFileStore {
    inner: Arc<Inner>,
}

impl VolumeFileStore {
    /// Open the store. These checks stop the open (2.16, 6.15): the folder exists; the folders of the
    /// inventories and of the playbooks exist in it; no other process holds the `flock` of the folder or
    /// of `<storage.sqlite.path>.lock`; the file system has `flock`; and no single-file bind mount is below
    /// the volume. The call blocks, so the start of the program calls it before the server runs.
    ///
    /// With `read_only = false`, the open then makes the write probe (2.16) and removes the leftover temporary
    /// files. With `read_only = true`, it does neither. It writes nothing and makes no `.history/` (2.32).
    pub fn open(settings: &VolumeSettings) -> Result<VolumeFileStore, StoreError> {
        VolumeFileStore::open_with(settings, Faults::new())
    }

    pub(crate) fn open_with(settings: &VolumeSettings, faults: Faults) -> Result<VolumeFileStore, StoreError> {
        if !settings.read_only && (settings.history_keep == 0 || settings.history_keep > HISTORY_KEEP_MAX) {
            return Err(StoreError::Unavailable(format!(
                "storage.volume.history_keep: expected 1 to {HISTORY_KEEP_MAX}, found {}",
                settings.history_keep
            )));
        }
        let root = Dir::open_root(&settings.path, faults.clone(), Modes::RUNS)?;
        if !root.lock_self()? {
            return Err(StoreError::Locked { path: settings.path.display().to_string() });
        }
        let sqlite_lock = take_sqlite_lock(&settings.sqlite_path, &faults)?;
        mounts::check_folder_mount(&settings.path)?;
        // The two locks come first, then the probe, then the clean-up (2.16). A read-only store does neither: it
        // writes nothing.
        let cleanup_cut = if settings.read_only {
            None
        } else {
            root.write_probe().map_err(|e| {
                StoreError::Unavailable(format!(
                    "storage.volume.path: the folder is not writable ({}: {})",
                    e.path,
                    std::io::Error::from(e.errno)
                ))
            })?;
            // The `flock` is ours, so no write runs: a temporary file that a crash left is garbage (2.12).
            remove_leftover_temps(&root, &settings.layout, &settings.limits, settings.history_keep)?
        };
        for (key, dir) in
            [("inventories_dir", &settings.layout.inventories_dir), ("playbooks_dir", &settings.layout.playbooks_dir)]
        {
            let segments: Vec<&str> = dir.segments().collect();
            if root.open_path(&segments, false)?.is_none() {
                return Err(StoreError::Unavailable(format!(
                    "storage.volume.{key}: expected a folder in the volume, found {} with no folder",
                    dir.as_str()
                )));
            }
        }
        Ok(VolumeFileStore {
            inner: Arc::new(Inner {
                root,
                layout: settings.layout.clone(),
                limits: settings.limits,
                history_keep: settings.history_keep,
                read_only: settings.read_only,
                state: Mutex::new(State::default()),
                cleanup_cut: Mutex::new(cleanup_cut),
                _sqlite_lock: sqlite_lock,
            }),
        })
    }

    /// The folder of the volume, as a label for a message.
    pub fn label(&self) -> &str {
        self.inner.root.label()
    }

    /// The folder where the removal of leftover temporary files stopped at the open because it reached its bound
    /// (2.12), as a path below the root of the volume (`.` for the root). The call gives the folder one time and
    /// then `None`. The server writes the log event `volume.cleanup_cut` for it (6.30).
    pub fn take_cleanup_cut(&self) -> Option<String> {
        self.inner.cleanup_cut.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
    }

    /// The check that comes first in each method that writes a file (2.32): no I/O, no lock.
    fn deny_write(&self) -> Result<(), StoreError> {
        if self.inner.read_only { Err(StoreError::ReadOnly) } else { Ok(()) }
    }

    async fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Inner) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, StoreError> {
        let inner = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || f(&inner))
            .await
            .map_err(|_| StoreError::Unavailable("a call of the store did not finish".to_string()))?
    }
}

/// The deepest folder that the removal of leftover temporary files enters. A path has 1024 bytes at most (2.1),
/// so no folder that the store made is deeper.
const TEMP_WALK_DEPTH: usize = 512;

/// The name of the folder of the versions (2.15). It is the only folder that starts with a dot and that the removal of
/// leftover temporary files enters.
const HISTORY_DIR: &str = ".history";

/// True for the name of a temporary file of a write: a dot, 16 lower-case hexadecimal digits and `.tmp`.
fn is_temp_name(name: &str) -> bool {
    name.strip_prefix('.')
        .and_then(|rest| rest.strip_suffix(".tmp"))
        .is_some_and(|hex| hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// The most entries that the removal of leftover temporary files reads. Pupitre makes at most one entry for each
/// file or folder of the volume (`limits.max_volume_files`, 2.30), and two entries for each kept version (2.15).
fn temp_walk_bound(limits: &FolderLimits, history_keep: u32) -> u64 {
    u64::from(limits.max_volume_files).saturating_mul(2 * u64::from(history_keep) + 2)
}

/// The state of the removal of leftover temporary files.
struct TempWalk<'a> {
    layout: &'a Layout,
    /// The entries that the walk can still read.
    left: u64,
    /// The folder where the walk reached its bound. The walk stops there, and the open goes on.
    cut: Option<String>,
}

impl TempWalk<'_> {
    /// Remove the temporary files `.<16 hex>.tmp` of a write that a crash left, in the folders where Pupitre
    /// writes (2.12). `path` is the path of `dir` below the root. `in_history` is true inside `.history/`. A link, a
    /// folder and another type of entry are never removed. At the bound, the walk stops and keeps the folder in
    /// `cut`. A temporary file that the walk misses only uses disk, so the open goes on.
    fn run(&mut self, dir: &Dir, path: &str, in_history: bool, depth: usize) -> Result<(), StoreError> {
        if self.cut.is_some() {
            return Ok(());
        }
        let max = usize::try_from(self.left).unwrap_or(usize::MAX);
        let Some(items) = dir.list_up_to(max, false)? else {
            self.cut = Some(if path.is_empty() { ".".to_string() } else { path.to_string() });
            return Ok(());
        };
        self.left = self.left.saturating_sub(items.len() as u64);
        for item in items {
            match item.ftype {
                FType::File if item.name_ok && is_temp_name(&item.name) => dir.unlink_opt(&item.name)?,
                FType::Dir if depth < TEMP_WALK_DEPTH && item.name_ok => {
                    let child_path = if path.is_empty() { item.name.clone() } else { format!("{path}/{}", item.name) };
                    // A folder that starts with a dot is not a folder of the volume (2.2), except `.history/` at
                    // the root. A folder of `excluded_dirs` is not a folder where Pupitre writes.
                    let enter = in_history
                        || (path.is_empty() && item.name == HISTORY_DIR)
                        || (!item.name.starts_with('.') && !is_excluded(self.layout, &child_path));
                    if enter && let Some(child) = dir.open_dir_opt(&item.name)? {
                        self.run(&child, &child_path, in_history || item.name == HISTORY_DIR, depth + 1)?;
                        if self.cut.is_some() {
                            return Ok(());
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// Remove the temporary files that a crash left. The caller holds the `flock` of the folder, so no write of this
/// store runs. The answer is the folder where the walk reached its bound, or `None`.
fn remove_leftover_temps(
    root: &Dir,
    layout: &Layout,
    limits: &FolderLimits,
    history_keep: u32,
) -> Result<Option<String>, StoreError> {
    let mut walk = TempWalk { layout, left: temp_walk_bound(limits, history_keep), cut: None };
    walk.run(root, "", false, 0)?;
    Ok(walk.cut)
}

/// Take the lock `<storage.sqlite.path>.lock` (2.16). The folder of the SQLite file must exist.
fn take_sqlite_lock(sqlite_path: &Path, faults: &Faults) -> Result<OwnedFd, StoreError> {
    let (Some(parent), Some(name)) = (sqlite_path.parent(), sqlite_path.file_name().and_then(|n| n.to_str())) else {
        return Err(StoreError::Unavailable(format!(
            "storage.sqlite.path: expected a file path, found {}",
            sqlite_path.display()
        )));
    };
    let folder = Dir::open_root(parent, faults.clone(), Modes::SECRETS)?;
    let lock_name = format!("{name}.lock");
    match folder.lock(&lock_name)? {
        Some(fd) => Ok(fd),
        None => Err(StoreError::Locked { path: format!("{}.lock", sqlite_path.display()) }),
    }
}

impl FileStore for VolumeFileStore {
    async fn load(&self) -> Result<Loaded, StoreError> {
        self.run(view::load).await
    }

    async fn poll(&self, marks: &Marks) -> Result<Changes, StoreError> {
        let marks = marks.clone();
        self.run(move |inner| view::poll(inner, &marks)).await
    }

    async fn get(&self, path: &RelPath) -> Result<StoredFile, StoreError> {
        let path = path.clone();
        self.run(move |inner| view::get(inner, &path)).await
    }

    async fn put(&self, path: &RelPath, bytes: &[u8], precondition: &Precondition) -> Result<Written, StoreError> {
        self.deny_write()?;
        let (path, bytes, precondition) = (path.clone(), bytes.to_vec(), precondition.clone());
        self.run(move |inner| write::put(inner, &path, &bytes, &precondition)).await
    }

    async fn edit(&self, path: &RelPath, request: &EditRequest) -> Result<EditResult, StoreError> {
        self.deny_write()?;
        let (path, request) = (path.clone(), request.clone());
        self.run(move |inner| write::edit(inner, &path, &request)).await
    }

    async fn create_files(&self, files: &[NewFileBytes]) -> Result<Vec<Written>, StoreError> {
        self.deny_write()?;
        let files = files.to_vec();
        self.run(move |inner| write::create_files(inner, &files)).await
    }

    async fn history(&self, path: &RelPath) -> Result<Vec<VersionInfo>, StoreError> {
        let path = path.clone();
        self.run(move |inner| history::list(inner, &path)).await
    }

    async fn version(&self, path: &RelPath, version: u64) -> Result<StoredVersion, StoreError> {
        let path = path.clone();
        self.run(move |inner| history::read(inner, &path, version)).await
    }

    async fn import_volume(&self, files: &[NewFileBytes]) -> Result<ImportReport, StoreError> {
        let _ = files;
        self.deny_write()?;
        Err(StoreError::Unsupported("import-volume and export-volume work on the profile postgres only (2.29)"))
    }

    async fn export_volume(&self) -> Result<Vec<StoredFile>, StoreError> {
        Err(StoreError::Unsupported("import-volume and export-volume work on the profile postgres only (2.29)"))
    }

    async fn seed_file(&self, path: &RelPath, bytes: &[u8]) -> Result<SeedOutcome, StoreError> {
        let _ = (path, bytes);
        self.deny_write()?;
        Err(StoreError::Unsupported("the seed works on the profile postgres only (2.29)"))
    }

    async fn seed_files(&self, files: &[NewFileBytes]) -> Result<SeedReport, StoreError> {
        let _ = files;
        self.deny_write()?;
        Err(StoreError::Unsupported("the seed works on the profile postgres only (2.29)"))
    }

    async fn holds_no_file(&self) -> Result<bool, StoreError> {
        self.run(view::holds_no_file).await
    }
}
