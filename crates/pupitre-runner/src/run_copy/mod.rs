// SPDX-License-Identifier: MIT OR Apache-2.0
//! The run copy and its manifest (4.10, 4.11, 4.17).
//!
//! The runner node makes one copy of the files that a run can read, in `<run>/copy`. It writes the
//! files with the mode 0400 and the folders with the mode 0500. Then it writes `<run>/manifest.json`
//! one time and gives the run hash. The run never reads the live volume.
//!
//! | Function | Role |
//! | --- | --- |
//! | [`write_copy`] | Write a given list of files with the effective `ansible.cfg`, then the manifest (4.8 step 4) |
//! | [`is_other_inventory`], [`select`] | Choose the files of the run: each file except the files of the other inventories (4.10). The first one uses the layout |
//! | [`write_from_store`] | Read the files from the store, choose them with [`select`], and call `write_copy` with no `ansible.cfg` |
//! | [`remove_run_folder`] | Remove a run folder, also when the copy is read only (4.33) |
//!
//! The `ansible.cfg` of the folder is an input of the effective file (4.12). It is never a file of
//! the copy by itself, so [`write_copy`] skips it. The caller gives the effective file, so the
//! manifest and the run hash are final after one call (4.17).

use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use pupitre_core::etag::sha256_hex;
use pupitre_core::folder::model::{InventoryName, RelPath};
use pupitre_core::manifest::{self, Manifest, ManifestFile, RunHash};
use pupitre_core::run::RunRecord;
use pupitre_store::store::{AnyFileStore, FileStore};
use pupitre_store::types::StoredFile;

use crate::RunCopyError;
use crate::disk;

/// The name of the folder of the copy in the run folder (4.11).
pub const COPY_DIR: &str = "copy";

/// The name of the manifest in the run folder (4.17).
pub const MANIFEST_FILE: &str = "manifest.json";

/// The path of the effective `ansible.cfg` in the copy (4.12).
pub const CONFIG_PATH: &str = "ansible.cfg";

/// One file of the copy: its path in the volume and its bytes.
#[derive(Debug, Clone, Copy)]
pub struct CopyFile<'a> {
    /// The path in the volume. The copy keeps it.
    pub path: &'a RelPath,
    /// The bytes.
    pub bytes: &'a [u8],
}

/// What a write of the copy gives: the run hash and the bytes of the manifest. The store keeps the
/// manifest in `run_manifests` (2.20).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCopy {
    /// The run hash (4.17).
    pub hash: RunHash,
    /// The canonical bytes of `<run>/manifest.json`.
    pub manifest: Vec<u8>,
}

fn fail(what: &str, error: impl std::fmt::Display) -> RunCopyError {
    RunCopyError(format!("{what}: {error}"))
}

/// Write a file that does not exist yet, with the mode 0600. The mode is set again, because the
/// umask cuts the mode of `open`.
fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    file.write_all(bytes)
}

/// Make the folders of `path` below `base` with the mode 0700. A folder that exists stays.
fn make_parents(base: &Path, path: &Path) -> io::Result<()> {
    let Some(parent) = path.parent() else { return Ok(()) };
    if parent == base {
        return Ok(());
    }
    DirBuilder::new().recursive(true).mode(0o700).create(parent)
}

fn manifest_entry(bytes: &[u8]) -> ManifestFile {
    ManifestFile { size: bytes.len() as u64, sha256: sha256_hex(bytes) }
}

/// Write the manifest of `files` into `<dir>/manifest.json` and give the run copy (4.17). The file
/// has the mode 0600 and the folder `dir` has no other rule.
fn write_manifest(dir: &Path, files: BTreeMap<RelPath, ManifestFile>) -> Result<RunCopy, RunCopyError> {
    let manifest = Manifest { files };
    let bytes = manifest::canonical_bytes(&manifest);
    let hash = manifest::hash(&manifest);
    // The manifest is written one time: `create_new` fails when the file exists.
    write_new(&dir.join(MANIFEST_FILE), &bytes).map_err(|e| fail("write the manifest", e))?;
    Ok(RunCopy { hash, manifest: bytes })
}

/// Write the run copy and the manifest of a run into `dir`, the run folder (4.10, 4.17).
///
/// `files` are the files of the run, in any order. A file of the path `ansible.cfg` is skipped: it
/// is an input of the effective file. `config` is the effective `ansible.cfg` (4.12). The runner node
/// gives `Some` at step 4 of 4.8, so the manifest and the run hash are final. With `None`, the copy
/// has no `ansible.cfg`. The folder `<dir>/copy` MUST NOT exist. A path that appears two times is
/// an error.
///
/// The result is the run hash and the manifest bytes.
pub fn write_copy(dir: &Path, files: &[CopyFile<'_>], config: Option<&[u8]>) -> Result<RunCopy, RunCopyError> {
    let copy = dir.join(COPY_DIR);
    DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(|e| fail("make the run folder", e))?;
    // `create` fails when the folder exists: a copy is never written over another copy.
    DirBuilder::new().mode(0o700).create(&copy).map_err(|e| fail("make the folder of the copy", e))?;
    let mut manifest: BTreeMap<RelPath, ManifestFile> = BTreeMap::new();
    for file in files.iter().filter(|f| f.path.as_str() != CONFIG_PATH) {
        if manifest.contains_key(file.path) {
            return Err(RunCopyError(format!("the path {} is two times in the copy", file.path)));
        }
        let target = copy.join(file.path.as_str());
        make_parents(&copy, &target).map_err(|e| fail(&format!("make the folder of {}", file.path), e))?;
        write_new(&target, file.bytes).map_err(|e| fail(&format!("write {}", file.path), e))?;
        manifest.insert(file.path.clone(), manifest_entry(file.bytes));
    }
    if let Some(bytes) = config {
        let path = RelPath::parse(CONFIG_PATH, 1).map_err(|e| fail("the path of ansible.cfg", e))?;
        write_new(&copy.join(CONFIG_PATH), bytes).map_err(|e| fail("write ansible.cfg", e))?;
        manifest.insert(path, manifest_entry(bytes));
    }
    disk::make_read_only(&copy).map_err(|e| fail("make the copy read only", e))?;
    write_manifest(dir, manifest)
}

/// True when a path is a file of another inventory (4.10, 2.2): it is below `<inventories_dir>/` and
/// not below `<inventories_dir>/<inventory>/`. A file directly in `<inventories_dir>` is below it
/// too, so it is a file of no inventory and the copy leaves it out.
pub fn is_other_inventory(inventories_dir: &RelPath, inventory: &InventoryName, path: &str) -> bool {
    let all = format!("{inventories_dir}/");
    let own = format!("{inventories_dir}/{inventory}/");
    path.starts_with(&all) && !path.starts_with(&own)
}

/// The files of a run (4.10) among the files of the volume, for a caller that has no layout.
///
/// A run copy holds each file of the volume except the files of the other inventories. This function
/// finds the folder of the inventory from `inventory_path`: it is the folder of the hosts file. The
/// executor does not use it: `SystemParts::write_copy` has the layout and uses [`is_other_inventory`],
/// which also covers a hosts file below a subfolder. The store lists no hidden file and no file of an
/// excluded folder (2.2). The refused files are not known here (2.7).
pub fn select<'a>(record: &RunRecord, files: &'a [StoredFile]) -> Vec<&'a StoredFile> {
    let own = record.inventory_path.as_str().rsplit_once('/').map(|(folder, _)| folder);
    let all = own.and_then(|folder| folder.rsplit_once('/')).map(|(parent, _)| parent);
    files
        .iter()
        .filter(|f| match (all, own) {
            (Some(all), Some(own)) => {
                let path = f.path.as_str();
                let in_all = path.strip_prefix(all).is_some_and(|rest| rest.starts_with('/'));
                let in_own = path.strip_prefix(own).is_some_and(|rest| rest.starts_with('/'));
                !in_all || in_own
            }
            _ => true,
        })
        .collect()
}

/// Read the files from the store, choose the files of the run with [`select`] and write the copy
/// into `dir` with no `ansible.cfg`. The reading is `FileStore::load`. The function drops no refused
/// file and writes no effective `ansible.cfg`: it is the plain copy.
pub async fn write_from_store(files: &AnyFileStore, record: &RunRecord, dir: &Path) -> Result<RunCopy, RunCopyError> {
    let loaded = files.load().await.map_err(|e| fail("read the files", format!("{e:?}")))?;
    let chosen: Vec<StoredFile> = select(record, &loaded.files).into_iter().cloned().collect();
    let dir: PathBuf = dir.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let list: Vec<CopyFile<'_>> = chosen.iter().map(|f| CopyFile { path: &f.path, bytes: &f.bytes }).collect();
        write_copy(&dir, &list, None)
    })
    .await
    .map_err(|e| fail("write the copy", e))?
}

/// Remove a run folder, also when its copy is read only (4.33). A folder that does not exist is not
/// an error. The function never follows a symbolic link.
pub fn remove_run_folder(dir: &Path) -> io::Result<()> {
    disk::remove_tree(dir)
}
