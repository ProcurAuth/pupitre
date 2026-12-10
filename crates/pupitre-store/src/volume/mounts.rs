// SPDX-License-Identifier: MIT OR Apache-2.0
//! The check that the volume is a folder mount (2.16, 6.15). `rename` cannot replace a file that is
//! a single-file bind mount, so a write to it would fail. The store reads the mount table of the
//! process and refuses a mount point inside the volume that is not a folder.

use std::path::{Path, PathBuf};

use crate::types::StoreError;

/// The mount table of the process.
const MOUNTINFO: &str = "/proc/self/mountinfo";

/// Check that no mount point in the volume is a file. The path is the configured path of the volume.
pub(super) fn check_folder_mount(volume: &Path) -> Result<(), StoreError> {
    let real = std::fs::canonicalize(volume)
        .map_err(|e| StoreError::Unavailable(format!("storage.volume.path: {}: {e}", volume.display())))?;
    let table = std::fs::read_to_string(MOUNTINFO)
        .map_err(|e| StoreError::Unavailable(format!("storage.volume.path: cannot read {MOUNTINFO}: {e}")))?;
    let found = file_mounts(&table, &real, |p| std::fs::metadata(p).ok().map(|m| m.is_dir()));
    match found.first() {
        Some(point) => Err(StoreError::Unavailable(format!(
            "storage.volume.path: expected a folder mount, found a single-file bind mount at {}",
            point.display()
        ))),
        None => Ok(()),
    }
}

/// Undo the octal escapes of a field of the mount table: `\040` is a space, `\011` a tab, `\012` a line
/// end and `\134` a backslash.
fn unescape(field: &str) -> Vec<u8> {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() && bytes[i + 1..i + 4].iter().all(|b| (b'0'..=b'7').contains(b)) {
            let value = (u32::from(bytes[i + 1] - b'0') << 6)
                | (u32::from(bytes[i + 2] - b'0') << 3)
                | u32::from(bytes[i + 3] - b'0');
            out.push(u8::try_from(value & 0xff).unwrap_or(b'?'));
            i += 4;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

/// The mount points at or inside `volume` that `is_dir` does not report as a folder. `is_dir` gives
/// `None` when it cannot tell: that counts as a refusal, so the check fails closed.
pub(super) fn file_mounts(table: &str, volume: &Path, is_dir: impl Fn(&Path) -> Option<bool>) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut found = Vec::new();
    for line in table.lines() {
        // The fields: id, parent id, device, root, mount point, options, and more.
        let Some(field) = line.split(' ').nth(4) else { continue };
        let point = PathBuf::from(std::ffi::OsStr::from_bytes(&unescape(field)));
        if (point == volume || point.starts_with(volume)) && is_dir(&point) != Some(true) {
            found.push(point);
        }
    }
    found
}
