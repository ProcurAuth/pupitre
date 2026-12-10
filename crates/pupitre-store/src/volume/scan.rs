// SPDX-License-Identifier: MIT OR Apache-2.0
//! The walk of the folder (2.7, 2.17). It opens each folder with `openat` and `O_NOFOLLOW`, reads
//! the signature of each file, and reads the bytes of a file only when the caller asks for them.
//! A file or a folder that breaks a rule of 2.7 is a rejected entry. A name that starts with `.`
//! and a path of `excluded_dirs` are never listed (2.2).

use pupitre_core::folder::model::{FolderLimits, Layout, RelPath};
use rustix::io::Errno;

use super::is_excluded;
use crate::fsio::{Dir, FType, FsErr};
use crate::types::{FileSig, RejectReason, Rejected, StoreError};

/// One regular file that the walk accepted.
#[derive(Debug)]
pub(super) struct Seen {
    /// The path.
    pub path: RelPath,
    /// The signature. When the walk read the bytes, it is the signature of the file that it read.
    pub sig: FileSig,
    /// The bytes, when the caller asked for them.
    pub bytes: Option<Vec<u8>>,
}

/// The result of a walk.
#[derive(Debug, Default)]
pub(super) struct Scan {
    /// The accepted files, in the byte order of their paths.
    pub seen: Vec<Seen>,
    /// The rejected entries, in the byte order of their paths.
    pub rejected: Vec<Rejected>,
}

struct Walker<'a, F> {
    layout: &'a Layout,
    limits: &'a FolderLimits,
    max_depth: usize,
    need_read: F,
    out: Scan,
    files: u64,
    others: u64,
    bytes: u64,
}

fn over_files(limits: &FolderLimits) -> StoreError {
    StoreError::LimitExceeded { limit: "limits.max_volume_files", max: u64::from(limits.max_volume_files) }
}

impl<F: FnMut(&RelPath, &FileSig) -> bool> Walker<'_, F> {
    fn reject(&mut self, path: &str, reason: RejectReason) -> Result<(), StoreError> {
        self.others += 1;
        if self.others > u64::from(self.limits.max_volume_files) {
            return Err(over_files(self.limits));
        }
        self.out.rejected.push(Rejected { path: path.to_string(), reason });
        Ok(())
    }

    fn add_bytes(&mut self, len: u64) -> Result<(), StoreError> {
        self.bytes = self.bytes.saturating_add(len);
        if self.bytes > self.limits.max_volume_bytes {
            return Err(StoreError::LimitExceeded {
                limit: "limits.max_volume_bytes",
                max: self.limits.max_volume_bytes,
            });
        }
        Ok(())
    }

    /// Walk one folder. `depth` is the number of segments of a path in this folder.
    fn walk(&mut self, dir: &Dir, prefix: &str, depth: usize) -> Result<(), StoreError> {
        let mut items = dir.list()?;
        items.retain(|i| !i.name.starts_with('.'));
        items.sort_by(|a, b| a.name.cmp(&b.name));
        if depth > self.max_depth {
            // A path below this folder has too many segments (2.7). One entry names the folder.
            if !items.is_empty() {
                self.reject(prefix.trim_end_matches('/'), RejectReason::TooDeep)?;
            }
            return Ok(());
        }
        for item in items {
            let text = format!("{prefix}{}", item.name);
            if is_excluded(self.layout, &text) {
                continue;
            }
            let Ok(path) = RelPath::parse(&text, usize::MAX) else {
                self.reject(&text, RejectReason::BadName)?;
                continue;
            };
            if !item.name_ok {
                self.reject(&text, RejectReason::BadName)?;
                continue;
            }
            match item.ftype {
                FType::Dir => self.folder(dir, &item.name, &text, depth)?,
                FType::File => self.file(dir, &item.name, path)?,
                FType::Symlink | FType::Other => self.reject(&text, RejectReason::NotRegular)?,
            }
        }
        Ok(())
    }

    fn folder(&mut self, dir: &Dir, name: &str, text: &str, depth: usize) -> Result<(), StoreError> {
        self.others += 1;
        if self.others > u64::from(self.limits.max_volume_files) {
            return Err(over_files(self.limits));
        }
        match dir.open_dir_opt(name) {
            Ok(Some(child)) => self.walk(&child, &format!("{text}/"), depth + 1),
            // The folder went away during the walk.
            Ok(None) => Ok(()),
            // A link replaced the folder during the walk.
            Err(e) if is_link_error(&e) => self.reject(text, RejectReason::NotRegular),
            Err(e) => Err(e.into()),
        }
    }

    fn file(&mut self, dir: &Dir, name: &str, path: RelPath) -> Result<(), StoreError> {
        let Some(stat) = dir.stat_opt(name)? else { return Ok(()) };
        if stat.ftype != FType::File {
            return self.reject(path.as_str(), RejectReason::NotRegular);
        }
        if stat.nlink > 1 {
            return self.reject(path.as_str(), RejectReason::LinkCount);
        }
        if stat.sig.size > self.limits.max_file_bytes {
            return self.reject(path.as_str(), RejectReason::TooLarge);
        }
        self.files += 1;
        if self.files > u64::from(self.limits.max_volume_files) {
            return Err(over_files(self.limits));
        }
        if !(self.need_read)(&path, &stat.sig) {
            self.add_bytes(stat.sig.size)?;
            self.out.seen.push(Seen { path, sig: stat.sig, bytes: None });
            return Ok(());
        }
        let cap = usize::try_from(self.limits.max_file_bytes).unwrap_or(usize::MAX);
        match dir.read_file(name, cap) {
            Ok((bytes, st)) => {
                if st.nlink > 1 {
                    self.files -= 1;
                    return self.reject(path.as_str(), RejectReason::LinkCount);
                }
                if bytes.len() as u64 > self.limits.max_file_bytes {
                    self.files -= 1;
                    return self.reject(path.as_str(), RejectReason::TooLarge);
                }
                self.add_bytes(bytes.len() as u64)?;
                self.out.seen.push(Seen { path, sig: st.sig, bytes: Some(bytes) });
                Ok(())
            }
            // The file went away during the walk.
            Err(e) if e.not_found() => {
                self.files -= 1;
                Ok(())
            }
            // A link or another file replaced the file during the walk.
            Err(e) if is_link_error(&e) => {
                self.files -= 1;
                self.reject(path.as_str(), RejectReason::NotRegular)
            }
            Err(e) => Err(e.into()),
        }
    }
}

/// True when the error says that the entry is a link, or not what the call expected.
fn is_link_error(error: &FsErr) -> bool {
    matches!(error.errno, Errno::LOOP | Errno::NOTDIR)
}

/// Walk the folder. `need_read` tells for each regular file, from its path and its signature, if
/// the walk reads the bytes. A count or a size above a limit of 2.30 gives `LimitExceeded`.
pub(super) fn scan(
    root: &Dir,
    layout: &Layout,
    limits: &FolderLimits,
    need_read: impl FnMut(&RelPath, &FileSig) -> bool,
) -> Result<Scan, StoreError> {
    let max_depth = usize::try_from(limits.max_file_depth).unwrap_or(usize::MAX);
    let mut walker =
        Walker { layout, limits, max_depth, need_read, out: Scan::default(), files: 0, others: 0, bytes: 0 };
    walker.walk(root, "", 1)?;
    let mut out = walker.out;
    out.seen.sort_by(|a, b| a.path.cmp(&b.path));
    out.rejected.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}
