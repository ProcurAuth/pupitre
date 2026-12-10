// SPDX-License-Identifier: MIT OR Apache-2.0
//! The versions of a file in `.history/` (2.15, 2.16).
//!
//! ```text
//! .history/<path>/<n>.bin          the bytes of the version
//! .history/<path>/<n>.meta.json    the metadata, in the canonical form (2.9)
//! ```
//!
//! `<n>` has 10 digits with zeros at the start. A write makes the bytes first and the metadata
//! second. So a file `.bin` with no `.meta.json` is the rest of a crash: the store ignores it, and
//! the next version with this number replaces it. A name of another form is ignored (2.16).

use pupitre_core::etag::Etag;
use pupitre_core::folder::model::RelPath;
use pupitre_core::json::{self, Json, Members, ReadLimits};
use pupitre_core::time::UtcMillis;

use super::Inner;
use crate::faults::FaultPoint;
use crate::fsio::{Dir, FsErr};
use crate::types::{StoreError, StoredVersion, VersionInfo, VersionKind};

/// The number of digits of `<n>` (2.16).
const DIGITS: usize = 10;
/// The largest number that `<n>` can hold.
const MAX_NUMBER: u64 = 9_999_999_999;
/// The most bytes of a metadata file. A valid file has 130 bytes or less.
const META_MAX_BYTES: usize = 1024;

fn bin_name(n: u64) -> String {
    format!("{n:0DIGITS$}.bin")
}

fn meta_name(n: u64) -> String {
    format!("{n:0DIGITS$}.meta.json")
}

/// The number of a metadata file name, or `None` for a name of another form.
fn number_of(name: &str) -> Option<u64> {
    let digits = name.strip_suffix(".meta.json")?;
    if digits.len() != DIGITS || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The folder of the versions of a path. With `create`, make the folders that are missing.
pub(super) fn dir_of(root: &Dir, path: &RelPath, create: bool) -> Result<Option<Dir>, FsErr> {
    let mut segments = vec![".history"];
    segments.extend(path.segments());
    root.open_path(&segments, create)
}

/// The numbers of the versions in a folder, oldest first.
pub(super) fn numbers(dir: &Dir) -> Result<Vec<u64>, StoreError> {
    let mut found: Vec<u64> = dir.list()?.iter().filter_map(|item| number_of(&item.name)).collect();
    found.sort_unstable();
    Ok(found)
}

/// The number of the head version of a path, or `None` when the path has no version.
pub(super) fn head_number(root: &Dir, path: &RelPath) -> Result<Option<u64>, StoreError> {
    match dir_of(root, path, false)? {
        Some(dir) => Ok(numbers(&dir)?.last().copied()),
        None => Ok(None),
    }
}

fn corrupt(path: &RelPath, n: u64, why: &str) -> StoreError {
    StoreError::Corrupt(format!(".history/{}/{}: {why}", path.as_str(), meta_name(n)))
}

/// Read the metadata of version `n`.
fn read_meta(dir: &Dir, path: &RelPath, n: u64) -> Result<VersionInfo, StoreError> {
    let (bytes, _) = dir.read_file(&meta_name(n), META_MAX_BYTES)?;
    let value = json::parse(&bytes, ReadLimits::bytes(META_MAX_BYTES))
        .map_err(|e| corrupt(path, n, &format!("not valid JSON: {e}")))?;
    let mut members = Members::of(&value).map_err(|e| corrupt(path, n, &e))?;
    let kind = members
        .take("kind")
        .as_ref()
        .and_then(Json::as_str)
        .and_then(VersionKind::from_name)
        .ok_or_else(|| corrupt(path, n, "the member kind is not a kind of 2.15"))?;
    let saved_at = members
        .take("saved_at")
        .as_ref()
        .and_then(Json::as_str)
        .and_then(UtcMillis::parse)
        .ok_or_else(|| corrupt(path, n, "the member saved_at is not a time"))?;
    let etag = match members.take("etag") {
        None => None,
        Some(value) => Some(
            value
                .as_str()
                .and_then(|text| Etag::parse_hex(text).ok())
                .ok_or_else(|| corrupt(path, n, "the member etag is not an etag"))?,
        ),
    };
    if let Some(extra) = members.finish().first() {
        return Err(corrupt(path, n, &format!("the member {extra} is not a member of 2.15")));
    }
    if (kind == VersionKind::Delete) != etag.is_none() {
        return Err(corrupt(path, n, "only a version of kind delete has no etag"));
    }
    Ok(VersionInfo { version: n, kind, etag, saved_at })
}

/// The metadata of the head version, or `None` when the path has no version.
pub(super) fn head(dir: Option<&Dir>, path: &RelPath) -> Result<Option<VersionInfo>, StoreError> {
    let Some(dir) = dir else { return Ok(None) };
    match numbers(dir)?.last() {
        Some(n) => read_meta(dir, path, *n).map(Some),
        None => Ok(None),
    }
}

/// Store one version: the bytes first, the metadata second (2.15). The fault point
/// `AfterHistoryBytes` is between the two files.
pub(super) fn write_version(
    dir: &Dir,
    n: u64,
    kind: VersionKind,
    bytes: &[u8],
    etag: &Etag,
    saved_at: UtcMillis,
) -> Result<(), StoreError> {
    if n > MAX_NUMBER {
        return Err(StoreError::Unavailable("the versions of this path reached the largest number".to_string()));
    }
    dir.write_atomic_mode(dir, &bin_name(n), bytes, 0o640)?;
    dir.fault(FaultPoint::AfterHistoryBytes)?;
    let meta = Json::object([
        ("etag", Json::str(etag.to_hex())),
        ("kind", Json::str(kind.name())),
        ("saved_at", Json::str(saved_at.to_string())),
    ]);
    dir.write_atomic_mode(dir, &meta_name(n), &json::to_canonical(&meta), 0o640)?;
    Ok(())
}

/// Remove the versions with a number below the newest `keep`. A failure leaves the extra versions
/// for the next write: the write that called this function has ended already.
pub(super) fn prune(dir: &Dir, keep: u32) {
    let Ok(all) = numbers(dir) else { return };
    let keep = usize::try_from(keep).unwrap_or(usize::MAX);
    if all.len() <= keep {
        return;
    }
    for n in &all[..all.len() - keep] {
        // The metadata goes first: a `.bin` with no metadata is not a version.
        if dir.unlink_opt(&meta_name(*n)).is_err() || dir.unlink_opt(&bin_name(*n)).is_err() {
            return;
        }
    }
}

/// `history`: the versions of a path, oldest first (2.15).
pub(super) fn list(inner: &Inner, path: &RelPath) -> Result<Vec<VersionInfo>, StoreError> {
    if inner.excluded(path.as_str()) {
        return Err(StoreError::NotFound);
    }
    let Some(dir) = dir_of(&inner.root, path, false)? else { return Ok(Vec::new()) };
    numbers(&dir)?.into_iter().map(|n| read_meta(&dir, path, n)).collect()
}

/// `version`: one version of a path with its bytes (2.15).
pub(super) fn read(inner: &Inner, path: &RelPath, version: u64) -> Result<StoredVersion, StoreError> {
    if inner.excluded(path.as_str()) {
        return Err(StoreError::NotFound);
    }
    let Some(dir) = dir_of(&inner.root, path, false)? else { return Err(StoreError::NotFound) };
    if version == 0 || version > MAX_NUMBER || !numbers(&dir)?.contains(&version) {
        return Err(StoreError::NotFound);
    }
    let info = read_meta(&dir, path, version)?;
    if info.kind == VersionKind::Delete {
        return Ok(StoredVersion { info, bytes: None });
    }
    let cap = usize::try_from(inner.limits.max_file_bytes).unwrap_or(usize::MAX);
    let (bytes, _) = dir.read_file(&bin_name(version), cap).map_err(|e| {
        if e.not_found() {
            corrupt(path, version, "the file with the bytes of the version is missing")
        } else {
            e.into()
        }
    })?;
    if info.etag != Some(Etag::of(&bytes)) {
        return Err(corrupt(path, version, "the bytes of the version do not match its etag"));
    }
    Ok(StoredVersion { info, bytes: Some(bytes) })
}
