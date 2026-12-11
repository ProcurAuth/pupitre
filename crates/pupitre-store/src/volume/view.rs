// SPDX-License-Identifier: MIT OR Apache-2.0
//! `load`, `poll` and `get` (2.11, 2.16, 2.17).

use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use pupitre_core::etag::Etag;
use pupitre_core::folder::model::RelPath;

use super::scan::{Scan, scan};
use super::{Inner, Known, State, history};
use crate::fsio::FType;
use crate::types::{Changes, FileSig, Loaded, Marks, StoreError, StoredFile};

/// A file whose last change is less than this time before the read of its signature can change again
/// with the same signature: the clock of a file system has a coarse step. A poll reads such a file again.
const RACY_NS: i128 = 2_000_000_000;

/// The time of the system clock in nanoseconds since the epoch.
pub(super) fn now_ns() -> i128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i128::try_from(d.as_nanos()).unwrap_or(i128::MAX))
}

fn latest_change(sig: &FileSig) -> i128 {
    sig.mtime_ns.max(sig.ctime_ns)
}

fn known_of(bytes: &[u8], sig: FileSig, read_ns: i128) -> Known {
    Known { etag: Etag::of(bytes), sig, len: bytes.len() as u64, read_ns }
}

/// Record the result of a scan that hit a limit: a write gives `store_over_limit` until a scan passes (2.30).
fn note_scan_error(state: &mut State, error: &StoreError) {
    if matches!(error, StoreError::LimitExceeded { .. }) {
        state.over_limit = true;
    }
}

fn marks_of(seen: impl Iterator<Item = (RelPath, FileSig)>) -> Marks {
    Marks::Volume(seen.collect())
}

/// Fill the model of the store when no scan did it yet, so the limits of a write count the files that the folder
/// holds. A folder above a limit makes the next write give `store_over_limit` (2.30).
pub(super) fn ensure_scanned(inner: &Inner, state: &mut State) -> Result<(), StoreError> {
    if state.scanned {
        return Ok(());
    }
    let found = match scan(&inner.root, &inner.layout, &inner.limits, |_, _| true) {
        Ok(found) => found,
        Err(error) => {
            note_scan_error(state, &error);
            return if state.over_limit { Ok(()) } else { Err(error) };
        }
    };
    let at = now_ns();
    for item in found.seen {
        if let Some(bytes) = &item.bytes {
            state.known.insert(item.path.clone(), known_of(bytes, item.sig, at));
        }
    }
    state.over_limit = false;
    state.scanned = true;
    Ok(())
}

/// `load`: read each current file (2.11).
pub(super) fn load(inner: &Inner) -> Result<Loaded, StoreError> {
    let mut state = inner.lock();
    let found = match scan(&inner.root, &inner.layout, &inner.limits, |_, _| true) {
        Ok(found) => found,
        Err(error) => {
            note_scan_error(&mut state, &error);
            return Err(error);
        }
    };
    let Scan { seen, rejected } = found;
    let at = now_ns();
    let mut known = BTreeMap::new();
    let mut files = Vec::with_capacity(seen.len());
    let mut marks = BTreeMap::new();
    for item in seen {
        let Some(bytes) = item.bytes else { continue };
        let etag = Etag::of(&bytes);
        let version = history::head_number(&inner.root, &item.path)?.unwrap_or(0);
        known.insert(item.path.clone(), known_of(&bytes, item.sig, at));
        marks.insert(item.path.clone(), item.sig);
        files.push(StoredFile { path: item.path, bytes, etag, version });
    }
    state.over_limit = false;
    state.scanned = true;
    if !same_files(&state.known, &known) {
        state.revision += 1;
    }
    state.known = known;
    Ok(Loaded { files, rejected, marks: Marks::Volume(marks), revision: state.revision })
}

/// True when the folder holds no file of the model and no refused entry (2.32). A folder above a limit of 2.30 is
/// not empty. The walk reads no bytes and changes no state.
pub(super) fn holds_no_file(inner: &Inner) -> Result<bool, StoreError> {
    match scan(&inner.root, &inner.layout, &inner.limits, |_, _| false) {
        Ok(found) => Ok(found.seen.is_empty() && found.rejected.is_empty()),
        Err(StoreError::LimitExceeded { .. }) => Ok(false),
        Err(error) => Err(error),
    }
}

/// True when two states hold the same paths with the same etags.
fn same_files(a: &BTreeMap<RelPath, Known>, b: &BTreeMap<RelPath, Known>) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(|((pa, ka), (pb, kb))| pa == pb && ka.etag == kb.etag)
}

/// `poll`: the files that changed since the marks (2.11, 2.17).
pub(super) fn poll(inner: &Inner, marks: &Marks) -> Result<Changes, StoreError> {
    let Marks::Volume(marks) = marks else {
        return Err(StoreError::Unsupported("the marks of the profile postgres do not fit the profile volume"));
    };
    let mut state = inner.lock();
    let found = {
        let known = &state.known;
        scan(&inner.root, &inner.layout, &inner.limits, |path, sig| {
            // The bytes stay unread only when the caller and the store both know this exact state, and the
            // read of the signature is old enough that a write with the same signature cannot hide.
            match (marks.get(path), known.get(path)) {
                (Some(mark), Some(k)) => mark != sig || k.sig != *sig || k.read_ns - latest_change(sig) < RACY_NS,
                _ => true,
            }
        })
    };
    let found = match found {
        Ok(found) => found,
        Err(error) => {
            note_scan_error(&mut state, &error);
            return Err(error);
        }
    };
    let Scan { seen, rejected } = found;
    let at = now_ns();
    let rejected_paths: BTreeSet<&str> = rejected.iter().map(|r| r.path.as_str()).collect();
    let mut known = BTreeMap::new();
    let mut changed = Vec::new();
    let mut new_marks = BTreeMap::new();
    for item in seen {
        new_marks.insert(item.path.clone(), item.sig);
        match item.bytes {
            None => {
                if let Some(k) = state.known.get(&item.path) {
                    known.insert(item.path, k.clone());
                }
            }
            Some(bytes) => {
                let etag = Etag::of(&bytes);
                let reported = marks.get(&item.path) != Some(&item.sig)
                    || state.known.get(&item.path).map(|k| k.etag) != Some(etag);
                known.insert(item.path.clone(), known_of(&bytes, item.sig, at));
                if reported {
                    let version = history::head_number(&inner.root, &item.path)?.unwrap_or(0);
                    changed.push(StoredFile { path: item.path, bytes, etag, version });
                }
            }
        }
    }
    let removed: Vec<RelPath> =
        marks.keys().filter(|p| !new_marks.contains_key(*p) && !rejected_paths.contains(p.as_str())).cloned().collect();
    state.over_limit = false;
    state.scanned = true;
    if !same_files(&state.known, &known) {
        state.revision += 1;
    }
    state.known = known;
    Ok(Changes { changed, removed, rejected, marks: marks_of(new_marks.into_iter()), revision: state.revision })
}

/// `get`: read one current file (2.11).
pub(super) fn get(inner: &Inner, path: &RelPath) -> Result<StoredFile, StoreError> {
    if inner.excluded(path.as_str()) {
        return Err(StoreError::NotFound);
    }
    let segments: Vec<&str> = path.segments().collect();
    let Some((name, parents)) = segments.split_last() else { return Err(StoreError::NotFound) };
    // A parent that is a file, and an entry that is not a regular file, are no file at this path.
    let Some(dir) = super::write::open_parents(inner, parents)? else { return Err(StoreError::NotFound) };
    let cap = usize::try_from(inner.limits.max_file_bytes).unwrap_or(usize::MAX);
    let read = match dir.read_file_opt(name, cap) {
        Ok(read) => read,
        Err(e) if e.errno == rustix::io::Errno::NOTDIR => return Err(StoreError::NotFound),
        Err(e) => return Err(e.into()),
    };
    let Some((bytes, stat)) = read else { return Err(StoreError::NotFound) };
    if stat.ftype != FType::File || stat.nlink > 1 {
        return Err(StoreError::Corrupt(format!("{}: a file that 2.7 refuses", path.as_str())));
    }
    if bytes.len() as u64 > inner.limits.max_file_bytes {
        return Err(StoreError::LimitExceeded { limit: "limits.max_file_bytes", max: inner.limits.max_file_bytes });
    }
    let version = history::head_number(&inner.root, path)?.unwrap_or(0);
    Ok(StoredFile { path: path.clone(), etag: Etag::of(&bytes), bytes, version })
}
