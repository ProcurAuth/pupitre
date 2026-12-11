// SPDX-License-Identifier: MIT OR Apache-2.0
//! The file layer of the profile `volume` (2.12, 2.16). Each access is relative to an open folder
//! and uses `O_NOFOLLOW`, so a symbolic link is an error. A write makes a temporary file in a folder,
//! calls `fsync` on it, renames it, and calls `fsync` on the target folder.
//! This module is the only place that makes, writes, renames or removes files and folders.

use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use rustix::fd::OwnedFd;
use rustix::fs::{self, AtFlags, FileType, FlockOperation, Mode, OFlags, Stat};
use rustix::io::Errno;

use crate::faults::{FaultPoint, Faults};
use crate::types::{FileSig, StoreError};

/// The modes of the files and folders that a store makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Modes {
    /// The mode of a file.
    pub file: u32,
    /// The mode of a folder.
    pub dir: u32,
}

impl Modes {
    /// 0600 and 0700: the lock file of the SQLite file (2.16).
    pub(crate) const SECRETS: Modes = Modes { file: 0o600, dir: 0o700 };
    /// 0640 and 0750: the files and folders of the volume and of `.history/` (2.12, 2.16).
    pub(crate) const RUNS: Modes = Modes { file: 0o640, dir: 0o750 };
}

/// An error of the file layer: the error number and the path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FsErr {
    pub(crate) errno: Errno,
    pub(crate) path: String,
}

impl FsErr {
    pub(crate) fn not_found(&self) -> bool {
        self.errno == Errno::NOENT
    }
}

impl From<FsErr> for StoreError {
    fn from(e: FsErr) -> StoreError {
        match e.errno {
            Errno::LOOP | Errno::NOTDIR => {
                StoreError::Corrupt(format!("{}: a symbolic link, or a file in place of a folder", e.path))
            }
            other => StoreError::Unavailable(format!("{}: {}", e.path, std::io::Error::from(other))),
        }
    }
}

/// The type of a folder entry, read without a follow of links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FType {
    Dir,
    File,
    Symlink,
    Other,
}

impl FType {
    fn of_mode(mode: u32) -> FType {
        match FileType::from_raw_mode(mode) {
            FileType::RegularFile => FType::File,
            FileType::Directory => FType::Dir,
            FileType::Symlink => FType::Symlink,
            _ => FType::Other,
        }
    }
}

/// One entry of a folder listing.
#[derive(Debug, Clone)]
pub(crate) struct DirItem {
    /// The name. A name that is not UTF-8 is converted with loss, and `name_ok` is false.
    pub(crate) name: String,
    pub(crate) name_ok: bool,
    pub(crate) ftype: FType,
}

/// The attributes of one entry.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FileStat {
    pub(crate) sig: FileSig,
    pub(crate) mode: u32,
    pub(crate) ftype: FType,
    /// The link count. A regular file with a count above 1 is a refused file (2.7).
    pub(crate) nlink: u64,
    /// The user id of the owner.
    pub(crate) uid: u32,
}

fn to_u64<T: TryInto<u64>>(v: T) -> u64 {
    v.try_into().unwrap_or(0)
}

impl FileStat {
    pub(crate) fn of(st: &Stat) -> FileStat {
        let mtime_ns = i128::from(st.st_mtime) * 1_000_000_000 + i128::from(st.st_mtime_nsec);
        let ctime_ns = i128::from(st.st_ctime) * 1_000_000_000 + i128::from(st.st_ctime_nsec);
        FileStat {
            sig: FileSig {
                dev: to_u64(st.st_dev),
                ino: to_u64(st.st_ino),
                size: to_u64(st.st_size),
                mtime_ns,
                ctime_ns,
            },
            mode: st.st_mode & 0o7777,
            ftype: FType::of_mode(st.st_mode),
            nlink: to_u64(st.st_nlink),
            uid: st.st_uid,
        }
    }
}

/// An open folder. A clone shares the descriptor.
#[derive(Debug, Clone)]
pub(crate) struct Dir {
    fd: Arc<OwnedFd>,
    label: Arc<str>,
    faults: Faults,
    modes: Modes,
}

fn dir_flags() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

fn temp_name() -> Result<String, Errno> {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).map_err(|_| Errno::IO)?;
    // The name starts with a dot, so a rescan ignores it (2.2).
    Ok(format!(".{:016x}.tmp", u64::from_be_bytes(b)))
}

impl Dir {
    /// Open the root of a folder with `O_DIRECTORY | O_NOFOLLOW`.
    pub(crate) fn open_root(path: &Path, faults: Faults, modes: Modes) -> Result<Dir, FsErr> {
        let label = path.display().to_string();
        let fd = fs::open(path, dir_flags(), Mode::empty()).map_err(|errno| FsErr { errno, path: label.clone() })?;
        Ok(Dir { fd: Arc::new(fd), label: label.into(), faults, modes })
    }

    /// The text of the path for a message.
    pub(crate) fn label(&self) -> &str {
        &self.label
    }

    /// Pass a fault point.
    pub(crate) fn fault(&self, point: FaultPoint) -> Result<(), FsErr> {
        self.faults.check(point).map_err(|e| self.err("", e))
    }

    fn err(&self, name: &str, errno: Errno) -> FsErr {
        let path = if name.is_empty() { self.label.to_string() } else { format!("{}/{name}", self.label) };
        FsErr { errno, path }
    }

    fn child(&self, name: &str, fd: OwnedFd) -> Dir {
        Dir {
            fd: Arc::new(fd),
            label: format!("{}/{name}", self.label).into(),
            faults: self.faults.clone(),
            modes: self.modes,
        }
    }

    /// Open a sub-folder. A link gives an error.
    pub(crate) fn open_dir(&self, name: &str) -> Result<Dir, FsErr> {
        let fd = fs::openat(&*self.fd, name, dir_flags(), Mode::empty()).map_err(|e| self.err(name, e))?;
        Ok(self.child(name, fd))
    }

    /// Open a sub-folder, or give `None` when it does not exist.
    pub(crate) fn open_dir_opt(&self, name: &str) -> Result<Option<Dir>, FsErr> {
        match self.open_dir(name) {
            Ok(d) => Ok(Some(d)),
            Err(e) if e.not_found() => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Open a sub-folder, or make it with the mode of the folder.
    pub(crate) fn open_dir_create(&self, name: &str) -> Result<Dir, FsErr> {
        match self.open_dir(name) {
            Err(e) if e.not_found() => {}
            other => return other,
        }
        match fs::mkdirat(&*self.fd, name, Mode::from_raw_mode(0o700)) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(e) => return Err(self.err(name, e)),
        }
        let dir = self.open_dir(name)?;
        fs::fchmod(&*dir.fd, Mode::from_raw_mode(self.modes.dir)).map_err(|e| self.err(name, e))?;
        self.fsync()?;
        Ok(dir)
    }

    /// Open the folder at a relative path. With `create`, make each missing folder. Without
    /// it, a missing folder gives `None`.
    pub(crate) fn open_path(&self, segments: &[&str], create: bool) -> Result<Option<Dir>, FsErr> {
        let mut dir = self.clone();
        for segment in segments {
            dir = if create {
                dir.open_dir_create(segment)?
            } else {
                match dir.open_dir(segment) {
                    Ok(d) => d,
                    Err(e) if e.not_found() => return Ok(None),
                    Err(e) => return Err(e),
                }
            };
        }
        Ok(Some(dir))
    }

    /// The attributes of an entry, with no follow of a link.
    pub(crate) fn stat(&self, name: &str) -> Result<FileStat, FsErr> {
        fs::statat(&*self.fd, name, AtFlags::SYMLINK_NOFOLLOW)
            .map(|st| FileStat::of(&st))
            .map_err(|e| self.err(name, e))
    }

    /// The type of an entry as words for a message, with no follow of a link. An entry that is gone, or that
    /// the call cannot read, gets the general words.
    pub(crate) fn describe(&self, name: &str) -> &'static str {
        match fs::statat(&*self.fd, name, AtFlags::SYMLINK_NOFOLLOW).map(|st| FileType::from_raw_mode(st.st_mode)) {
            Ok(FileType::Symlink) => "a symbolic link",
            Ok(FileType::Fifo) => "a named pipe",
            Ok(FileType::Socket) => "a socket",
            Ok(FileType::BlockDevice | FileType::CharacterDevice) => "a device",
            _ => "an entry that is not a regular file",
        }
    }

    /// The attributes of an entry, or `None` when it does not exist.
    pub(crate) fn stat_opt(&self, name: &str) -> Result<Option<FileStat>, FsErr> {
        match self.stat(name) {
            Ok(st) => Ok(Some(st)),
            Err(e) if e.not_found() => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// List the entries, with no `.` and no `..`. The order is not defined.
    pub(crate) fn list(&self) -> Result<Vec<DirItem>, FsErr> {
        Ok(self.list_up_to(usize::MAX, false)?.unwrap_or_default())
    }

    /// List the entries as `list` does, but give `None` as soon as the folder holds more than `max` entries. The
    /// call never keeps more than `max` entries in memory. With `skip_dot_names`, an entry whose name starts with a
    /// dot is neither kept nor counted.
    pub(crate) fn list_up_to(&self, max: usize, skip_dot_names: bool) -> Result<Option<Vec<DirItem>>, FsErr> {
        let mut dir = fs::Dir::read_from(&*self.fd).map_err(|e| self.err("", e))?;
        let mut out = Vec::new();
        while let Some(entry) = dir.read() {
            let entry = entry.map_err(|e| self.err("", e))?;
            let raw = entry.file_name().to_bytes();
            if raw == b"." || raw == b".." || (skip_dot_names && raw.first() == Some(&b'.')) {
                continue;
            }
            let (name, name_ok) = match std::str::from_utf8(raw) {
                Ok(s) => (s.to_owned(), true),
                Err(_) => (String::from_utf8_lossy(raw).into_owned(), false),
            };
            let ftype = match entry.file_type() {
                FileType::RegularFile => FType::File,
                FileType::Directory => FType::Dir,
                FileType::Symlink => FType::Symlink,
                FileType::Unknown => match self.stat_opt(&name)? {
                    Some(st) => st.ftype,
                    None => continue,
                },
                _ => FType::Other,
            };
            if out.len() >= max {
                return Ok(None);
            }
            out.push(DirItem { name, name_ok, ftype });
        }
        Ok(Some(out))
    }

    /// The owner and the mode of the folder, read from its descriptor with `fstat`: the user id and the
    /// permission bits (with the special bits).
    pub(crate) fn owner_and_mode(&self) -> Result<(u32, u32), FsErr> {
        let st = fs::fstat(&*self.fd).map_err(|e| self.err("", e))?;
        Ok((st.st_uid, st.st_mode & 0o7777))
    }

    /// Set the mode of the folder with `fchmod` on its descriptor. The descriptor came from an open with
    /// `O_DIRECTORY | O_NOFOLLOW`, so a link that replaced the folder is never changed.
    pub(crate) fn set_mode(&self, mode: u32) -> Result<(), FsErr> {
        fs::fchmod(&*self.fd, Mode::from_raw_mode(mode)).map_err(|e| self.err("", e))
    }

    /// Read a regular file: at most `limit` plus 1 bytes. A link gives an error.
    pub(crate) fn read_file(&self, name: &str, limit: usize) -> Result<(Vec<u8>, FileStat), FsErr> {
        self.fault(FaultPoint::Read).map_err(|mut e| {
            e.path = format!("{}/{name}", self.label);
            e
        })?;
        let fd = fs::openat(
            &*self.fd,
            name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .map_err(|e| self.err(name, e))?;
        let st = fs::fstat(&fd).map(|st| FileStat::of(&st)).map_err(|e| self.err(name, e))?;
        if st.ftype != FType::File {
            return Err(self.err(name, Errno::NOTDIR));
        }
        let mut bytes = Vec::new();
        let cap = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
        File::from(fd)
            .take(cap)
            .read_to_end(&mut bytes)
            .map_err(|e| self.err(name, e.raw_os_error().map_or(Errno::IO, Errno::from_raw_os_error)))?;
        Ok((bytes, st))
    }

    /// Read a regular file, or `None` when it does not exist.
    pub(crate) fn read_file_opt(&self, name: &str, limit: usize) -> Result<Option<(Vec<u8>, FileStat)>, FsErr> {
        match self.read_file(name, limit) {
            Ok(r) => Ok(Some(r)),
            Err(e) if e.not_found() => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Call `fsync` on the folder.
    pub(crate) fn fsync(&self) -> Result<(), FsErr> {
        self.faults.check(FaultPoint::Fsync).map_err(|e| self.err("", e))?;
        fs::fsync(&*self.fd).map_err(|e| self.err("", e))
    }

    /// Remove a file.
    pub(crate) fn unlink(&self, name: &str) -> Result<(), FsErr> {
        fs::unlinkat(&*self.fd, name, AtFlags::empty()).map_err(|e| self.err(name, e))
    }

    /// Remove a file. A file that does not exist is not an error.
    pub(crate) fn unlink_opt(&self, name: &str) -> Result<(), FsErr> {
        match self.unlink(name) {
            Err(e) if e.not_found() => Ok(()),
            other => other,
        }
    }

    /// Take an exclusive `flock` on a lock file, with no wait. The file is made with the mode
    /// of the folder. `Ok(None)` means that another process holds the lock.
    pub(crate) fn lock(&self, name: &str) -> Result<Option<OwnedFd>, FsErr> {
        let fd = fs::openat(
            &*self.fd,
            name,
            OFlags::RDWR | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::from_raw_mode(self.modes.file),
        )
        .map_err(|e| self.err(name, e))?;
        fs::fchmod(&fd, Mode::from_raw_mode(self.modes.file)).map_err(|e| self.err(name, e))?;
        self.faults.check(FaultPoint::Flock).map_err(|e| self.err(name, e))?;
        match fs::flock(&fd, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => Ok(Some(fd)),
            Err(Errno::WOULDBLOCK) => Ok(None),
            Err(e) => Err(self.err(name, e)),
        }
    }

    /// Take an exclusive `flock` on this folder, with no wait. The lock stays while the folder is
    /// open, so the root folder of a store keeps it until the process ends. `false` means that
    /// another process holds the lock. A file system with no `flock` gives an error (2.16).
    pub(crate) fn lock_self(&self) -> Result<bool, FsErr> {
        self.faults.check(FaultPoint::Flock).map_err(|e| self.err("", e))?;
        match fs::flock(&*self.fd, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => Ok(true),
            Err(Errno::WOULDBLOCK) => Ok(false),
            Err(e) => Err(self.err("", e)),
        }
    }

    fn fill(&self, name: &str, fd: &OwnedFd, bytes: &[u8], mode: u32) -> Result<(), FsErr> {
        let mut off = 0;
        while off < bytes.len() {
            self.faults.check(FaultPoint::Write).map_err(|e| self.err(name, e))?;
            match rustix::io::write(fd, &bytes[off..]) {
                Ok(0) => return Err(self.err(name, Errno::IO)),
                Ok(n) => off += n,
                Err(Errno::INTR) => {}
                Err(e) => return Err(self.err(name, e)),
            }
        }
        fs::fchmod(fd, Mode::from_raw_mode(mode)).map_err(|e| self.err(name, e))?;
        self.faults.check(FaultPoint::Fsync).map_err(|e| self.err(name, e))?;
        fs::fsync(fd).map_err(|e| self.err(name, e))
    }

    /// Write a file in the steps of 2.12. A new file in `tmp` with `O_EXCL`, `fchmod` to `mode`, `fsync`
    /// on it, a rename to `name` in this folder, then `fsync` on this folder. Thus a reader never sees
    /// half a file. A file that exists is replaced. Give the attributes of the new file. A caller that
    /// passes `self` as `tmp` keeps the temporary file in the same folder as the target.
    pub(crate) fn write_atomic_mode(&self, tmp: &Dir, name: &str, bytes: &[u8], mode: u32) -> Result<FileStat, FsErr> {
        match self.write_atomic_renamed(tmp, name, bytes, mode)? {
            (stat, None) => Ok(stat),
            (_, Some(e)) => Err(e),
        }
    }

    /// The same as `write_atomic_mode`, but a failure of the last `fsync` does not hide that the rename is done.
    /// The answer is the attributes of the new file and the error of the `fsync` of the folder, when it
    /// failed. An error of an earlier step leaves the old file, and the answer is that error.
    pub(crate) fn write_atomic_renamed(
        &self,
        tmp: &Dir,
        name: &str,
        bytes: &[u8],
        mode: u32,
    ) -> Result<(FileStat, Option<FsErr>), FsErr> {
        let mut last = Errno::EXIST;
        for _ in 0..8 {
            let tmp_name = temp_name().map_err(|e| self.err(name, e))?;
            let fd = match fs::openat(
                &*tmp.fd,
                tmp_name.as_str(),
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::from_raw_mode(self.modes.file),
            ) {
                Ok(fd) => fd,
                Err(Errno::EXIST) => {
                    last = Errno::EXIST;
                    continue;
                }
                Err(e) => return Err(tmp.err(&tmp_name, e)),
            };
            let filled = self.fill(name, &fd, bytes, mode);
            drop(fd);
            if let Err(e) = filled {
                let _ = tmp.unlink_opt(&tmp_name);
                return Err(e);
            }
            if let Err(e) = fs::renameat(&*tmp.fd, tmp_name.as_str(), &*self.fd, name) {
                let _ = tmp.unlink_opt(&tmp_name);
                return Err(self.err(name, e));
            }
            // A rename changes the change time, so the attributes are read after it.
            let stat = self.stat(name)?;
            return Ok((stat, self.fsync().err()));
        }
        Err(self.err(name, last))
    }

    /// The write probe of the open (2.16): make the file `.<16 hex>.tmp` with `O_EXCL` and `O_NOFOLLOW` and the mode
    /// 0600, write 16 bytes, call `fsync` and remove the file. The probe file never stays after a fault that the
    /// probe itself caused.
    pub(crate) fn write_probe(&self) -> Result<(), FsErr> {
        let mut last = Errno::EXIST;
        for _ in 0..8 {
            let name = temp_name().map_err(|e| self.err("", e))?;
            match self.create_file_excl(&name, &[0u8; 16], 0o600) {
                Ok(()) => return self.unlink(&name),
                Err(e) if e.errno == Errno::EXIST => last = Errno::EXIST,
                Err(e) => {
                    let _ = self.unlink_opt(&name);
                    return Err(e);
                }
            }
        }
        Err(self.err("", last))
    }

    /// Make a new file in this folder with `O_EXCL` and `O_NOFOLLOW`, write the bytes, set the mode and call
    /// `fsync`. A name that exists, also a link, is an error. The file stays when a later step fails.
    pub(crate) fn create_file_excl(&self, name: &str, bytes: &[u8], mode: u32) -> Result<(), FsErr> {
        let fd = fs::openat(
            &*self.fd,
            name,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::from_raw_mode(mode),
        )
        .map_err(|e| self.err(name, e))?;
        self.fill(name, &fd, bytes, mode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(path: &Path) -> Dir {
        Dir::open_root(path, Faults::new(), Modes::RUNS).unwrap()
    }

    #[test]
    fn write_read_and_modes() {
        let t = tempfile::tempdir().unwrap();
        let root = root(t.path());
        let st = root.write_atomic_mode(&root, "a.json", b"hello", 0o640).unwrap();
        assert_eq!(st.mode, 0o640);
        assert_eq!(st.nlink, 1);
        let (bytes, st2) = root.read_file("a.json", 100).unwrap();
        assert_eq!(bytes, b"hello");
        assert_eq!(st2.sig, st.sig);
        assert!(root.read_file_opt("none", 10).unwrap().is_none());
        // The caller gives the mode of a replaced file.
        let st3 = root.write_atomic_mode(&root, "a.json", b"again", 0o600).unwrap();
        assert_eq!(st3.mode, 0o600);
        // A temporary file in the same folder has a name that starts with a dot, and it does not stay.
        let names: Vec<String> = root.list().unwrap().into_iter().map(|i| i.name).collect();
        assert_eq!(names, vec!["a.json".to_string()]);
    }

    #[test]
    fn a_new_folder_gets_the_mode_of_the_store() {
        let t = tempfile::tempdir().unwrap();
        let root = root(t.path());
        let sub = root.open_path(&["a", "b"], true).unwrap().unwrap();
        assert_eq!(root.stat("a").unwrap().mode, 0o750);
        assert_eq!(root.open_dir("a").unwrap().stat("b").unwrap().mode, 0o750);
        assert!(sub.list().unwrap().is_empty());
        assert!(root.open_path(&["a", "none"], false).unwrap().is_none());
    }

    #[test]
    fn a_read_stops_at_the_limit_plus_one() {
        let t = tempfile::tempdir().unwrap();
        let root = root(t.path());
        root.write_atomic_mode(&root, "a", &[b'x'; 50], 0o640).unwrap();
        assert_eq!(root.read_file("a", 10).unwrap().0.len(), 11);
    }

    #[test]
    fn a_link_is_an_error() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join("real")).unwrap();
        std::fs::write(t.path().join("real/file"), b"x").unwrap();
        std::os::unix::fs::symlink(t.path().join("real"), t.path().join("d")).unwrap();
        std::os::unix::fs::symlink(t.path().join("real/file"), t.path().join("f")).unwrap();
        let root = root(t.path());
        assert!(matches!(StoreError::from(root.open_dir("d").unwrap_err()), StoreError::Corrupt(_)));
        assert!(matches!(StoreError::from(root.read_file("f", 10).unwrap_err()), StoreError::Corrupt(_)));
        assert!(root.open_path(&["d", "x"], false).is_err());
        assert_eq!(root.stat("f").unwrap().ftype, FType::Symlink);
    }

    #[test]
    fn a_failed_rename_keeps_the_file_and_removes_the_temporary_file() {
        let t = tempfile::tempdir().unwrap();
        let root = root(t.path());
        std::fs::create_dir(t.path().join("target")).unwrap();
        std::fs::write(t.path().join("target/inner"), b"x").unwrap();
        // The name is a folder that holds a file, so `rename` fails.
        assert!(root.write_atomic_mode(&root, "target", b"data", 0o640).is_err());
        let mut names: Vec<String> = root.list().unwrap().into_iter().map(|i| i.name).collect();
        names.sort();
        assert_eq!(names, vec!["target".to_string()]);
        assert_eq!(std::fs::read(t.path().join("target/inner")).unwrap(), b"x");
    }

    #[test]
    fn a_new_file_with_o_excl_never_follows_a_link_and_never_replaces_a_file() {
        let t = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("target"), b"keep").unwrap();
        std::os::unix::fs::symlink(outside.path().join("target"), t.path().join("link")).unwrap();
        std::fs::write(t.path().join("file"), b"old").unwrap();
        let root = root(t.path());
        assert!(root.create_file_excl("link", b"new", 0o644).is_err());
        assert!(root.create_file_excl("file", b"new", 0o644).is_err());
        assert_eq!(std::fs::read(outside.path().join("target")).unwrap(), b"keep");
        assert_eq!(std::fs::read(t.path().join("file")).unwrap(), b"old");
        root.create_file_excl("fresh", b"data", 0o644).unwrap();
        assert_eq!(std::fs::read(t.path().join("fresh")).unwrap(), b"data");
    }

    #[test]
    fn a_second_lock_fails() {
        let t = tempfile::tempdir().unwrap();
        let root = root(t.path());
        let first = root.lock(".lock").unwrap();
        assert!(first.is_some());
        let other = Dir::open_root(t.path(), Faults::new(), Modes::RUNS).unwrap();
        assert!(other.lock(".lock").unwrap().is_none());
    }

    #[test]
    fn the_lock_of_a_folder_is_taken_one_time() {
        let t = tempfile::tempdir().unwrap();
        let first = root(t.path());
        assert!(first.lock_self().unwrap());
        let second = root(t.path());
        assert!(!second.lock_self().unwrap());
        drop(first);
        assert!(second.lock_self().unwrap());
    }
}
