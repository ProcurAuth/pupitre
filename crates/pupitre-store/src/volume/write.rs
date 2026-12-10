// SPDX-License-Identifier: MIT OR Apache-2.0
//! The writes of the volume: `put` (2.12), `edit` (2.13) and `create_files` (2.14).
//!
//! Each write takes the mutex of the store, reads the current file from the disk, checks its
//! precondition, stores the versions and writes the file. The order of the steps is the order of
//! 2.12: the external version when the head version is not the file, then the new version, then
//! the file.

use std::collections::BTreeSet;

use pupitre_core::edit::{self, EditError, EditOutcome, EditRequest, NewFile, NewFileKind, edit_value_at};
use pupitre_core::etag::Etag;
use pupitre_core::folder;
use pupitre_core::folder::model::{FileClass, FileEntry, FileMap, FolderError, RelPath};
use pupitre_core::time::UtcMillis;
use pupitre_core::yaml::text;
use rustix::io::Errno;

use super::view::{ensure_scanned, now_ns};
use super::{Inner, Known, State, history};
use crate::faults::FaultPoint;
use crate::fsio::{Dir, FType};
use crate::types::{EditResult, NewFileBytes, Precondition, StoreError, VersionKind, Written};

/// The mode of a new file (2.12).
const NEW_FILE_MODE: u32 = 0o640;

/// The file that a write replaces.
#[derive(Debug)]
struct Current {
    bytes: Vec<u8>,
    etag: Etag,
    mode: u32,
}

/// Step 1 of 2.12 for the path: it is not in an excluded folder, and it has no more segments than the limit.
fn check_path(inner: &Inner, path: &RelPath) -> Result<(), StoreError> {
    if inner.excluded(path.as_str()) {
        return Err(StoreError::NotFound);
    }
    if path.depth() as u64 > u64::from(inner.limits.max_file_depth) {
        return Err(StoreError::LimitExceeded {
            limit: "limits.max_file_depth",
            max: u64::from(inner.limits.max_file_depth),
        });
    }
    Ok(())
}

/// Step 1 of 2.12 for the bytes: the size limit and the text rules of 2.4.
fn check_bytes(inner: &Inner, bytes: &[u8]) -> Result<(), StoreError> {
    if bytes.len() as u64 > inner.limits.max_file_bytes {
        return Err(StoreError::LimitExceeded { limit: "limits.max_file_bytes", max: inner.limits.max_file_bytes });
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|e| StoreError::InvalidFile(format!("the file is not valid UTF-8 (byte {})", e.valid_up_to())))?;
    text::check(text).map_err(|problem| StoreError::InvalidFile(problem.to_string()))
}

/// Read the file that a write replaces. A file with a link count above 1 is refused: `rename` would leave
/// its other name with the old bytes (2.12).
fn read_current(inner: &Inner, path: &RelPath) -> Result<Option<Current>, StoreError> {
    let segments: Vec<&str> = path.segments().collect();
    let Some((name, parents)) = segments.split_last() else { return Ok(None) };
    // A parent that is a file means that no file can be at the path: the path is absent.
    let Some(dir) = open_parents(inner, parents)? else { return Ok(None) };
    let cap = usize::try_from(inner.limits.max_file_bytes).unwrap_or(usize::MAX);
    let read = match dir.read_file_opt(name, cap) {
        Ok(read) => read,
        // The entry exists and is not a regular file, for example a folder: the path is taken.
        Err(e) if e.errno == Errno::NOTDIR => return Err(StoreError::AlreadyExists),
        Err(e) => return Err(e.into()),
    };
    let Some((bytes, stat)) = read else { return Ok(None) };
    if stat.ftype != FType::File || stat.nlink > 1 {
        return Err(StoreError::Corrupt(format!(
            "{}: a file with more than one link, which 2.7 refuses",
            path.as_str()
        )));
    }
    if bytes.len() as u64 > inner.limits.max_file_bytes {
        return Err(StoreError::LimitExceeded { limit: "limits.max_file_bytes", max: inner.limits.max_file_bytes });
    }
    Ok(Some(Current { etag: Etag::of(&bytes), bytes, mode: stat.mode }))
}

/// Open the folder of a path with no create. A folder that is absent, or a segment that is a file, gives `None`:
/// no file can be below a file. A link gives `Corrupt`.
pub(super) fn open_parents(inner: &Inner, parents: &[&str]) -> Result<Option<Dir>, StoreError> {
    match inner.root.open_path(parents, false) {
        Ok(dir) => Ok(dir),
        Err(e) if e.errno == Errno::NOTDIR => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// The counts of 2.30 that a write can change.
struct Counts {
    files: u64,
    bytes: u64,
    inventories: BTreeSet<String>,
    playbooks: u64,
}

impl Counts {
    fn add_place(&mut self, inner: &Inner, path: &RelPath) {
        let base = inner.layout.inventories_dir.depth();
        if path.is_under(&inner.layout.inventories_dir)
            && let Some(name) = path.segments().nth(base)
            && path.depth() >= base + 2
        {
            self.inventories.insert(name.to_string());
        }
        let file = path.file_name();
        if path.is_under(&inner.layout.playbooks_dir)
            && path != &inner.layout.playbooks_dir
            && (file.ends_with(".yml") || file.ends_with(".yaml"))
        {
            self.playbooks += 1;
        }
    }
}

/// Check the counts of 2.30 for a list of writes: each path with the new size of its bytes. A path that the
/// store does not know adds a file.
fn check_counts(inner: &Inner, state: &State, planned: &[(&RelPath, u64)]) -> Result<(), StoreError> {
    let mut c = Counts { files: 0, bytes: 0, inventories: BTreeSet::new(), playbooks: 0 };
    for (path, known) in &state.known {
        c.files += 1;
        c.bytes += known.len;
        c.add_place(inner, path);
    }
    for (path, len) in planned {
        match state.known.get(*path) {
            Some(known) => c.bytes = c.bytes.saturating_sub(known.len).saturating_add(*len),
            None => {
                c.files += 1;
                c.bytes = c.bytes.saturating_add(*len);
                c.add_place(inner, path);
            }
        }
    }
    let limits = &inner.limits;
    let over = |limit: &'static str, max: u64| Err(StoreError::LimitExceeded { limit, max });
    if c.files > u64::from(limits.max_volume_files) {
        return over("limits.max_volume_files", u64::from(limits.max_volume_files));
    }
    if c.bytes > limits.max_volume_bytes {
        return over("limits.max_volume_bytes", limits.max_volume_bytes);
    }
    if c.inventories.len() as u64 > u64::from(limits.max_inventories) {
        return over("limits.max_inventories", u64::from(limits.max_inventories));
    }
    if c.playbooks > u64::from(limits.max_playbooks) {
        return over("limits.max_playbooks", u64::from(limits.max_playbooks));
    }
    Ok(())
}

/// A hosts file with more hosts than `limits.max_hosts_per_inventory` gives `limit_exceeded` (2.30). The
/// check reads the one file with the reader of the folder model.
fn check_hosts(inner: &Inner, path: &RelPath, bytes: &[u8]) -> Result<(), StoreError> {
    let class = folder::classify(path, bytes, &inner.layout);
    if class != FileClass::Inventory {
        return Ok(());
    }
    let mut map = FileMap::new(inner.layout.clone());
    map.insert(FileEntry::new(path.clone(), bytes.to_vec(), class));
    if let Err(FolderError::OverLimit { limit, max, .. }) = folder::read(&map, &inner.limits) {
        return Err(StoreError::LimitExceeded { limit, max });
    }
    Ok(())
}

/// Steps 4 to 6 of 2.12: the external version, the new version and the file. Then the store removes the
/// versions above `history_keep` and updates its model (2.17). A failure after the versions leaves them: the
/// head version is then not the file, and the next write stores the `external` version (2.15).
fn commit(
    inner: &Inner,
    state: &mut State,
    path: &RelPath,
    current: Option<&Current>,
    bytes: &[u8],
    kind: VersionKind,
) -> Result<Written, StoreError> {
    // A segment of the parents that is a file stops the write before it stores a version: the path is taken.
    {
        let segments: Vec<&str> = path.segments().collect();
        let parents = segments.split_last().map_or(&[][..], |(_, p)| p);
        if inner.root.open_path(parents, false).is_err_and(|e| e.errno == Errno::NOTDIR) {
            return Err(StoreError::AlreadyExists);
        }
    }
    let Some(hist) = history::dir_of(&inner.root, path, true)? else {
        return Err(StoreError::Unavailable(format!(".history/{}: the folder was not made", path.as_str())));
    };
    let head = history::head(Some(&hist), path)?;
    let mut next = head.as_ref().map_or(1, |h| h.version + 1);
    let now = UtcMillis::now();
    if let Some(cur) = current
        && head.as_ref().and_then(|h| h.etag) != Some(cur.etag)
    {
        history::write_version(&hist, next, VersionKind::External, &cur.bytes, &cur.etag, now)?;
        next += 1;
    }
    let etag = Etag::of(bytes);
    history::write_version(&hist, next, kind, bytes, &etag, now)?;
    hist.fault(FaultPoint::AfterHistory)?;
    let segments: Vec<&str> = path.segments().collect();
    let Some((name, parents)) = segments.split_last() else {
        return Err(StoreError::Unavailable("a path with no segment".to_string()));
    };
    let Some(dir) = inner.root.open_path(parents, true)? else {
        return Err(StoreError::Unavailable(format!("{}: the folder was not made", path.as_str())));
    };
    let mode = current.map_or(NEW_FILE_MODE, |c| c.mode);
    let (stat, sync_error) = dir.write_atomic_renamed(&dir, name, bytes, mode)?;
    history::prune(&hist, inner.history_keep);
    // The rename is done, so the file has the new bytes. The model follows the disk before an error of the
    // `fsync` goes back, else the next write reads a file that the model does not know.
    state.known.insert(path.clone(), Known { etag, sig: stat.sig, len: bytes.len() as u64, read_ns: now_ns() });
    state.revision += 1;
    if let Some(e) = sync_error {
        return Err(StoreError::Unavailable(format!(
            "{}: the file has the new bytes (etag {etag}) but the fsync of its folder failed: {}",
            path.as_str(),
            std::io::Error::from(e.errno)
        )));
    }
    Ok(Written { path: path.clone(), version: next, etag })
}

/// `put`: replace the bytes of one file with one precondition (2.12).
pub(super) fn put(
    inner: &Inner,
    path: &RelPath,
    bytes: &[u8],
    precondition: &Precondition,
) -> Result<Written, StoreError> {
    check_path(inner, path)?;
    check_bytes(inner, bytes)?;
    let mut state = inner.lock();
    ensure_scanned(inner, &mut state)?;
    if state.over_limit {
        return Err(StoreError::StoreOverLimit);
    }
    let current = read_current(inner, path)?;
    match (precondition, &current) {
        (Precondition::Create, Some(_)) => return Err(StoreError::AlreadyExists),
        (Precondition::Etag(want), Some(cur)) if *want != cur.etag => {
            return Err(StoreError::Conflict { current: Some(cur.etag) });
        }
        (Precondition::Etag(_), None) => return Err(StoreError::Conflict { current: None }),
        _ => {}
    }
    check_counts(inner, &state, &[(path, bytes.len() as u64)])?;
    check_hosts(inner, path, bytes)?;
    let kind = if current.is_some() { VersionKind::Save } else { VersionKind::Create };
    commit(inner, &mut state, path, current.as_ref(), bytes, kind)
}

/// `edit`: change one value of a file (2.13). The splice and its verification are `edit_value_at`. The name of the file gives the format of a hosts file.
pub(super) fn edit(inner: &Inner, path: &RelPath, request: &EditRequest) -> Result<EditResult, StoreError> {
    check_path(inner, path)?;
    let mut state = inner.lock();
    ensure_scanned(inner, &mut state)?;
    if state.over_limit {
        return Err(StoreError::StoreOverLimit);
    }
    let current = read_current(inner, path)?;
    let class = folder::classify(path, current.as_ref().map_or(&[][..], |c| c.bytes.as_slice()), &inner.layout);
    let outcome = edit_value_at(
        path,
        current.as_ref().map(|c| c.bytes.as_slice()),
        current.as_ref().map(|c| &c.etag),
        class,
        request,
        &inner.limits,
    )?;
    match outcome {
        EditOutcome::Unchanged => match current {
            Some(cur) => Ok(EditResult::Unchanged { etag: cur.etag }),
            None => Err(StoreError::Edit(EditError::Unsupported {
                reason: "the edit reported no change for a file that does not exist".to_string(),
            })),
        },
        EditOutcome::Written { bytes, value } => {
            check_bytes(inner, &bytes)?;
            check_counts(inner, &state, &[(path, bytes.len() as u64)])?;
            check_hosts(inner, path, &bytes)?;
            let written = commit(inner, &mut state, path, current.as_ref(), &bytes, VersionKind::Edit)?;
            Ok(EditResult::Written { written, value })
        }
    }
}

/// Remove the files that a failed create made (2.14). The removal never hides the first error.
fn roll_back(inner: &Inner, state: &mut State, made: &[RelPath]) {
    for path in made {
        let segments: Vec<&str> = path.segments().collect();
        if let Some((name, parents)) = segments.split_last()
            && let Ok(Some(dir)) = inner.root.open_path(parents, false)
        {
            let _ = dir.unlink_opt(name);
        }
        state.known.remove(path);
    }
}

/// `create_files`: create 1 or more files, all or none (2.14). The volume writes them one by one (2.12).
pub(super) fn create_files(inner: &Inner, files: &[NewFileBytes]) -> Result<Vec<Written>, StoreError> {
    let mut names = BTreeSet::new();
    for file in files {
        check_path(inner, &file.path)?;
        check_bytes(inner, &file.bytes)?;
        if !names.insert(file.path.clone()) {
            return Err(StoreError::InvalidFile(format!("the request names the path {} two times", file.path)));
        }
    }
    let mut state = inner.lock();
    ensure_scanned(inner, &mut state)?;
    if state.over_limit {
        return Err(StoreError::StoreOverLimit);
    }
    for file in files {
        if exists(inner, &file.path)? {
            return Err(StoreError::AlreadyExists);
        }
    }
    check_new_files(inner, &state, files)?;
    let planned: Vec<(&RelPath, u64)> = files.iter().map(|f| (&f.path, f.bytes.len() as u64)).collect();
    check_counts(inner, &state, &planned)?;
    for file in files {
        check_hosts(inner, &file.path, &file.bytes)?;
    }
    let mut written = Vec::with_capacity(files.len());
    let mut made = Vec::with_capacity(files.len());
    for file in files {
        match commit(inner, &mut state, &file.path, None, &file.bytes, VersionKind::Create) {
            Ok(w) => {
                made.push(file.path.clone());
                written.push(w);
            }
            Err(error) => {
                // A failed `fsync` of the folder leaves the file that the rename made: remove it too.
                if state.known.contains_key(&file.path) {
                    made.push(file.path.clone());
                }
                roll_back(inner, &mut state, &made);
                return Err(error);
            }
        }
    }
    Ok(written)
}

/// True when the path names an entry of any type, or when a segment of its parents is a file: the path is taken.
fn exists(inner: &Inner, path: &RelPath) -> Result<bool, StoreError> {
    let segments: Vec<&str> = path.segments().collect();
    let Some((name, parents)) = segments.split_last() else { return Ok(false) };
    match inner.root.open_path(parents, false) {
        Ok(Some(dir)) => Ok(dir.stat_opt(name)?.is_some()),
        Ok(None) => Ok(false),
        Err(e) if e.errno == Errno::NOTDIR => Ok(true),
        Err(e) => Err(e.into()),
    }
}

/// The checks of 2.14 for a request, before the first version is stored: a path that is a file and a folder in
/// one request, and a path that clashes with a file that the store knows. The paths and the texts were checked
/// before. The files that the store knows are the existing files of the check.
fn check_new_files(inner: &Inner, state: &State, files: &[NewFileBytes]) -> Result<(), StoreError> {
    if files.is_empty() {
        return Ok(());
    }
    let mut existing = FileMap::new(inner.layout.clone());
    for path in state.known.keys() {
        existing.insert(FileEntry::new(path.clone(), Vec::new(), folder::classify(path, b"", &inner.layout)));
    }
    let mut requests = Vec::with_capacity(files.len());
    for file in files {
        let text = String::from_utf8(file.bytes.clone()).map_err(|e| {
            StoreError::InvalidFile(format!("the file is not valid UTF-8 (byte {})", e.utf8_error().valid_up_to()))
        })?;
        requests.push(NewFile { path: file.path.clone(), kind: NewFileKind::Upload, text: Some(text) });
    }
    edit::new_files(&requests, &existing, &inner.limits).map(|_| ()).map_err(StoreError::Edit)
}
