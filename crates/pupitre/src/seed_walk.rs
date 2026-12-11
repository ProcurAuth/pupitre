// SPDX-License-Identifier: MIT OR Apache-2.0
//! The folder reader of `serve` (the seed), `check-files` and `import-volume` (2.29, 6.33).
//!
//! The reader opens the root with `O_DIRECTORY | O_NOFOLLOW`. Then it opens each sub-folder and each file from the
//! descriptor of its parent, with `O_NOFOLLOW`, so a link that replaces an entry during the walk is an error and the
//! reader never reads through it. The owner, the mode and the link count come from the descriptor that the read used.
//! The reader reads each file one time. The caller writes the bytes that the reader checked.
//!
//! A name that starts with `.` and each path of `storage.volume.excluded_dirs` are not files of the folder (2.2): the
//! reader never lists, reads or counts them. A name that breaks 2.1 is read here and refused by the model check of the
//! caller, because the model gives the rule id.
//!
//! The reader has two modes. With `collect`, it goes on with the next entry after a fault, and it ends at a fault of a
//! limit of the folder (`check-files`, 6.33). Without it, it stops at the first fault (the seed and the import).

use std::fs::File;
use std::io::Read;
use std::path::Path;

use pupitre_core::folder::model::{FolderLimits, Layout, MAX_PATH_BYTES};
use rustix::fd::OwnedFd;
use rustix::fs::{self, AtFlags, FileType, Mode, OFlags};
use rustix::io::Errno;

/// What the reader needs: the layout keys, the limits, and the rules of the mode.
#[derive(Debug, Clone, Copy)]
pub struct Rules<'a> {
    /// The layout keys of the block `storage.volume`.
    pub layout: &'a Layout,
    /// The limits of 2.30.
    pub limits: &'a FolderLimits,
    /// Apply the owner rule and the mode rule of 2.29 to each folder and each file. The user of the process takes the
    /// place of the user of the command.
    pub check_owner: bool,
    /// Count each entry (a folder, a file and a refused entry) against `limits.max_volume_files`, as the profile
    /// `volume` does (2.30). Else count the regular files only, as the import does.
    pub count_folders: bool,
    /// Go on after a fault of one entry.
    pub collect: bool,
}

/// One fault of the folder: the path (relative to the folder, or the folder itself) and the cause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    /// The path of the entry, relative to the folder. The path of the folder itself for a fault of the folder.
    pub path: String,
    /// The cause, with the rule id of 9.3 when the fault is a refused file.
    pub cause: String,
    /// True for a fault of a limit of the folder. The read ends there, and the fault is the last of the list.
    pub ends_read: bool,
}

/// The most faults that a read keeps: `check-files` writes this many fault lines (6.33). The reader keeps the faults
/// that come first in the byte order of the paths, and it counts the others.
pub const FAULTS_KEPT: usize = 100;

/// The faults of one read, bounded. It keeps the [`FAULTS_KEPT`] faults of the smallest paths and the fault of a limit,
/// and it counts the faults that it dropped, so the memory of a read does not grow with the count of the faults.
#[derive(Debug, Default)]
pub struct FaultSink {
    items: Vec<Fault>,
    dropped: u64,
}

impl FaultSink {
    /// A sink that starts with faults that a read already made, and the count of the faults that it dropped.
    pub fn from_parts(items: Vec<Fault>, dropped: u64) -> FaultSink {
        FaultSink { items, dropped }
    }

    /// Add a fault. The sink prunes itself when it holds twice the bound, so the cost of a fault stays small.
    pub fn push(&mut self, fault: Fault) {
        self.items.push(fault);
        if self.items.len() > 2 * FAULTS_KEPT + 1 {
            self.prune();
        }
    }

    fn prune(&mut self) {
        sort_faults(&mut self.items);
        let others = self.items.len() - self.items.iter().filter(|f| f.ends_read).count();
        if others > FAULTS_KEPT {
            self.dropped += (others - FAULTS_KEPT) as u64;
            self.items.drain(FAULTS_KEPT..others);
        }
    }

    /// The kept faults in the byte order of their paths, the fault of a limit last, and the count of the faults that
    /// the sink dropped.
    pub fn finish(mut self) -> (Vec<Fault>, u64) {
        self.prune();
        sort_faults(&mut self.items);
        (self.items, self.dropped)
    }
}

/// One file that the reader read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadFile {
    /// The path, relative to the folder, with `/` between the segments.
    pub path: String,
    /// The bytes that the reader read.
    pub bytes: Vec<u8>,
}

/// What the reader gives.
#[derive(Debug, Default)]
pub struct Reading {
    /// The files that passed the checks of the reader, in the byte order of their paths.
    pub files: Vec<ReadFile>,
    /// The count of regular files that the reader met, with the files that gave a fault.
    pub regular_seen: u64,
    /// The faults, in the byte order of their paths. A fault of a limit is the last one. With `collect`, the list holds
    /// at most [`FAULTS_KEPT`] faults and the fault of a limit.
    pub faults: Vec<Fault>,
    /// The count of the faults that the reader met and did not keep.
    pub faults_dropped: u64,
}

/// The rule of 2.29 for a folder and for a file: an account other than the user or root owns it, or the group or the
/// other users can write it.
fn rule_broken(owner: u32, mode: u32, user: u32) -> bool {
    (owner != user && owner != 0) || mode & 0o022 != 0
}

/// The bound of the entries that the walk meets: `limits.max_volume_files` times `limits.max_file_depth`.
fn total_bound(limits: &FolderLimits) -> u64 {
    u64::from(limits.max_volume_files).saturating_mul(u64::from(limits.max_file_depth))
}

fn dir_flags() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

fn errno_text(errno: Errno) -> String {
    std::io::Error::from(errno).to_string()
}

/// The type of an entry as words, with no follow of a link.
fn describe_mode(mode: u32) -> &'static str {
    match FileType::from_raw_mode(mode) {
        FileType::Symlink => "a symbolic link",
        FileType::Fifo => "a named pipe",
        FileType::Socket => "a socket",
        FileType::BlockDevice | FileType::CharacterDevice => "a device",
        FileType::Directory => "a folder",
        _ => "an entry that is not a regular file",
    }
}

fn is_excluded(layout: &Layout, path: &str) -> bool {
    layout.excluded_dirs.iter().any(|dir| {
        let dir = dir.as_str();
        path == dir || path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'))
    })
}

struct Walk<'a> {
    rules: Rules<'a>,
    user: u32,
    out: Reading,
    faults: FaultSink,
    entries: u64,
    /// The entries that the walk met: a file, a folder and an entry that the reader refuses. A name that starts with
    /// `.` and an excluded folder never count.
    met: u64,
    bytes: u64,
    ended: bool,
}

impl Walk<'_> {
    fn fault(&mut self, path: impl Into<String>, cause: impl Into<String>) {
        self.faults.push(Fault { path: path.into(), cause: cause.into(), ends_read: false });
        if !self.rules.collect {
            self.ended = true;
        }
    }

    fn limit_fault(&mut self, path: impl Into<String>, cause: impl Into<String>) {
        self.faults.push(Fault { path: path.into(), cause: cause.into(), ends_read: true });
        self.ended = true;
    }

    /// Count one entry against `limits.max_volume_files`. False when the entry is the one above the limit.
    fn count(&mut self, path: &str) -> bool {
        self.entries += 1;
        let max = u64::from(self.rules.limits.max_volume_files);
        if self.entries > max {
            self.limit_fault(path, format!("the folder has more than {max} files (limits.max_volume_files)"));
            return false;
        }
        true
    }

    /// Count one entry that the walk meets against `limits.max_volume_files` times `limits.max_file_depth`: the most
    /// entries that a tree of the most files can need, with the folders above each file. False when the entry is
    /// the one above the bound. This bound stops a folder with many empty folders or refused entries.
    fn meet(&mut self, path: &str) -> bool {
        self.met += 1;
        if self.met > total_bound(self.rules.limits) {
            let max = total_bound(self.rules.limits);
            self.limit_fault(
                path,
                format!("the folder has more than {max} entries (limits.max_volume_files times limits.max_file_depth)"),
            );
            return false;
        }
        true
    }

    fn folder(&mut self, fd: &OwnedFd, rel: &str, label: &str) {
        if self.rules.check_owner {
            match fs::fstat(fd) {
                Ok(st) => {
                    let mode = st.st_mode & 0o7777;
                    if rule_broken(st.st_uid, mode, self.user) {
                        self.fault(
                            label,
                            format!(
                                "expected a folder that only the user of the command or root owns and that the group \
                                 and the other users cannot write, found the owner {} and the mode {mode:04o}",
                                st.st_uid
                            ),
                        );
                    }
                }
                Err(e) => self.fault(label, errno_text(e)),
            }
            if self.ended {
                return;
            }
        }
        let max = usize::try_from(self.rules.limits.max_volume_files).unwrap_or(usize::MAX);
        let items = match list(fd, max) {
            Ok(Some(items)) => items,
            Ok(None) => {
                self.limit_fault(label, format!("the folder has more than {max} entries (limits.max_volume_files)"));
                return;
            }
            Err(e) => {
                self.fault(label, errno_text(e));
                return;
            }
        };
        for item in items {
            if self.ended {
                return;
            }
            let path = if rel.is_empty() { item.name.clone() } else { format!("{rel}/{}", item.name) };
            if !item.name_ok {
                if !self.meet(&path) {
                    return;
                }
                self.fault(path, "the name is not valid UTF-8 (F4)");
                continue;
            }
            if is_excluded(self.rules.layout, &path) {
                continue;
            }
            if !self.meet(&path) {
                return;
            }
            if path.len() > MAX_PATH_BYTES {
                self.fault(path, format!("a path has {MAX_PATH_BYTES} bytes at most (F4)"));
                continue;
            }
            match item.kind {
                Kind::Dir => {
                    if self.rules.count_folders && !self.count(&path) {
                        return;
                    }
                    match fs::openat(fd, item.name.as_str(), dir_flags(), Mode::empty()) {
                        Ok(child) => self.folder(&child, &path, &path),
                        Err(e) => self.fault(path, errno_text(e)),
                    }
                }
                Kind::File => self.file(fd, &item.name, path),
                Kind::Other(mode) => {
                    if self.rules.count_folders && !self.count(&path) {
                        return;
                    }
                    self.fault(path, format!("expected a regular file, found {} (F1)", describe_mode(mode)));
                }
            }
        }
    }

    fn file(&mut self, parent: &OwnedFd, name: &str, path: String) {
        self.out.regular_seen += 1;
        if !self.count(&path) {
            return;
        }
        let limits = *self.rules.limits;
        let cap = usize::try_from(limits.max_file_bytes).unwrap_or(usize::MAX);
        // The open never blocks on a pipe that replaced the file after the listing. The type comes from the descriptor.
        let fd = match fs::openat(
            parent,
            name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        ) {
            Ok(fd) => fd,
            Err(e) => {
                self.fault(path, errno_text(e));
                return;
            }
        };
        let st = match fs::fstat(&fd) {
            Ok(st) => st,
            Err(e) => {
                self.fault(path, errno_text(e));
                return;
            }
        };
        if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile {
            self.fault(path, format!("expected a regular file, found {} (F1)", describe_mode(st.st_mode)));
            return;
        }
        let mut bytes = Vec::new();
        let take = u64::try_from(cap).unwrap_or(u64::MAX).saturating_add(1);
        if let Err(e) = File::from(fd).take(take).read_to_end(&mut bytes) {
            self.fault(path, e.to_string());
            return;
        }
        let size = bytes.len() as u64;
        if size > limits.max_file_bytes {
            let true_size = u64::try_from(st.st_size).unwrap_or(0).max(size);
            self.fault(
                path,
                format!("{true_size} bytes, expected at most {} (limits.max_file_bytes) (F3)", limits.max_file_bytes),
            );
            return;
        }
        if st.st_nlink > 1 {
            self.fault(
                path,
                format!("expected a regular file with one link, found a file with {} links (F1)", st.st_nlink),
            );
            return;
        }
        if self.rules.check_owner {
            let mode = st.st_mode & 0o7777;
            if rule_broken(st.st_uid, mode, self.user) {
                self.fault(
                    path,
                    format!(
                        "expected a file that only the user of the command or root owns and that the group and the \
                         other users cannot write, found the owner {} and the mode {mode:04o}",
                        st.st_uid
                    ),
                );
                return;
            }
        }
        self.bytes = self.bytes.saturating_add(size);
        if self.bytes > limits.max_volume_bytes {
            self.limit_fault(
                path,
                format!("the folder has more than {} bytes (limits.max_volume_bytes)", limits.max_volume_bytes),
            );
            return;
        }
        self.out.files.push(ReadFile { path, bytes });
    }
}

enum Kind {
    Dir,
    File,
    /// Another type, with its mode.
    Other(u32),
}

struct Item {
    name: String,
    name_ok: bool,
    kind: Kind,
}

/// List a folder, with no `.` and no `..` and no name that starts with a dot, in the order of the names. The call
/// gives `None` as soon as the folder holds more than `max` entries.
fn list(fd: &OwnedFd, max: usize) -> Result<Option<Vec<Item>>, Errno> {
    let mut dir = fs::Dir::read_from(fd)?;
    let mut out: Vec<Item> = Vec::new();
    while let Some(entry) = dir.read() {
        let entry = entry?;
        let raw = entry.file_name().to_bytes();
        if raw.first() == Some(&b'.') {
            continue;
        }
        let (name, name_ok) = match std::str::from_utf8(raw) {
            Ok(s) => (s.to_owned(), true),
            Err(_) => (String::from_utf8_lossy(raw).into_owned(), false),
        };
        let kind = match entry.file_type() {
            FileType::RegularFile => Kind::File,
            FileType::Directory => Kind::Dir,
            FileType::Unknown => match fs::statat(fd, name.as_str(), AtFlags::SYMLINK_NOFOLLOW) {
                Ok(st) => match FileType::from_raw_mode(st.st_mode) {
                    FileType::RegularFile => Kind::File,
                    FileType::Directory => Kind::Dir,
                    _ => Kind::Other(st.st_mode),
                },
                Err(Errno::NOENT) => continue,
                Err(e) => return Err(e),
            },
            other => Kind::Other(other.as_raw_mode()),
        };
        if out.len() >= max {
            return Ok(None);
        }
        out.push(Item { name, name_ok, kind });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Some(out))
}

/// The cause of a root that cannot be opened as a folder, with the words of the type that is there.
fn root_cause(root: &Path, errno: Errno) -> String {
    match std::fs::symlink_metadata(root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "expected a folder, found nothing".to_string(),
        Ok(meta) if meta.file_type().is_symlink() => "expected a folder, found a symbolic link".to_string(),
        Ok(meta) if meta.is_file() => "expected a folder, found a file".to_string(),
        Ok(_) => format!("expected a folder, found an entry that is not a folder ({})", errno_text(errno)),
        Err(e) => e.to_string(),
    }
}

/// Read a folder (see the module). The folder is not changed. A fault of the folder itself (absent, not a folder,
/// not readable) is the only fault of the result.
pub fn read(root: &Path, rules: Rules<'_>) -> Reading {
    let label = root.display().to_string();
    let mut walk = Walk {
        rules,
        user: rustix::process::geteuid().as_raw(),
        out: Reading::default(),
        faults: FaultSink::default(),
        entries: 0,
        met: 0,
        bytes: 0,
        ended: false,
    };
    match fs::open(root, dir_flags(), Mode::empty()) {
        Ok(fd) => walk.folder(&fd, "", &label),
        Err(errno) => walk.fault(label, root_cause(root, errno)),
    }
    let mut out = walk.out;
    out.files.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    (out.faults, out.faults_dropped) = walk.faults.finish();
    out
}

/// Put the faults in the byte order of their paths. A fault of a limit is the last one (6.33).
pub fn sort_faults(faults: &mut [Fault]) {
    faults.sort_by(|a, b| (a.ends_read, a.path.as_bytes()).cmp(&(b.ends_read, b.path.as_bytes())));
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use pupitre_core::folder::model::RelPath;

    use super::*;

    fn rp(text: &str) -> RelPath {
        RelPath::parse(text, 12).expect("a valid path")
    }

    fn layout() -> Layout {
        Layout {
            inventories_dir: rp("inventories"),
            playbooks_dir: rp("playbooks"),
            excluded_dirs: vec![rp("secrets")],
        }
    }

    fn limits() -> FolderLimits {
        FolderLimits {
            max_volume_files: 100,
            max_volume_bytes: 1_048_576,
            max_file_bytes: 64,
            max_file_depth: 6,
            max_inventories: 10,
            max_hosts_per_inventory: 100,
            max_playbooks: 50,
            max_yaml_depth: 32,
        }
    }

    fn run(root: &Path, collect: bool, check_owner: bool, limits: &FolderLimits) -> Reading {
        let layout = layout();
        read(root, Rules { layout: &layout, limits, check_owner, count_folders: false, collect })
    }

    fn paths(r: &Reading) -> Vec<&str> {
        r.files.iter().map(|f| f.path.as_str()).collect()
    }

    /// 2.29: the reader skips a name that starts with a dot and an excluded folder, and it reads each other file.
    #[test]
    fn p2_29_the_reader_skips_dot_names_and_excluded_folders() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        std::fs::create_dir_all(r.join("inventories/prod")).unwrap();
        std::fs::create_dir_all(r.join("secrets")).unwrap();
        std::fs::create_dir_all(r.join(".git")).unwrap();
        std::fs::write(r.join("inventories/prod/hosts.yml"), b"a: 1\n").unwrap();
        std::fs::write(r.join("a.yml"), b"b: 1\n").unwrap();
        std::fs::write(r.join("secrets/s"), b"s").unwrap();
        std::fs::write(r.join(".git/x"), b"x").unwrap();
        std::fs::write(r.join(".hidden"), b"x").unwrap();
        let read = run(r, false, true, &limits());
        assert!(read.faults.is_empty(), "{:?}", read.faults);
        assert_eq!(paths(&read), ["a.yml", "inventories/prod/hosts.yml"]);
    }

    /// 2.29, 6.33: with `collect`, the reader goes on after a fault and gives each fault in the byte order of the
    /// paths. Without it, the reader stops at the first fault.
    #[test]
    fn p6_33_the_reader_goes_on_after_a_fault_when_it_collects() {
        let t = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("x"), b"x").unwrap();
        symlink(outside.path().join("x"), t.path().join("b.yml")).unwrap();
        symlink(outside.path().join("x"), t.path().join("a.yml")).unwrap();
        std::fs::write(t.path().join("c.yml"), b"c: 1\n").unwrap();
        std::fs::write(t.path().join("d.yml"), vec![b'x'; 65]).unwrap();
        let all = run(t.path(), true, false, &limits());
        let faults: Vec<&str> = all.faults.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(faults, ["a.yml", "b.yml", "d.yml"]);
        assert!(all.faults[0].cause.starts_with("expected a regular file, found a symbolic link"), "{:?}", all.faults);
        assert!(all.faults[2].cause.contains("65 bytes, expected at most 64"), "{:?}", all.faults);
        assert_eq!(paths(&all), ["c.yml"]);
        assert_eq!(all.regular_seen, 2);
        let first = run(t.path(), false, false, &limits());
        assert_eq!(first.faults.len(), 1);
    }

    /// 2.29: a link in place of a folder is a fault, and the reader never reads through it.
    #[test]
    fn p2_29_a_link_to_a_folder_is_a_fault_and_is_not_read() {
        let t = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret"), b"top secret\n").unwrap();
        symlink(outside.path(), t.path().join("d")).unwrap();
        let read = run(t.path(), true, false, &limits());
        assert!(read.files.is_empty());
        assert_eq!(read.faults.len(), 1);
        assert_eq!(read.faults[0].path, "d");
    }

    /// 2.29: the root is opened with `O_NOFOLLOW`. A link, a file and an absent path are no folder.
    #[test]
    fn p2_29_a_root_that_is_no_folder_is_the_only_fault() {
        let t = tempfile::tempdir().unwrap();
        let real = tempfile::tempdir().unwrap();
        let link = t.path().join("link");
        symlink(real.path(), &link).unwrap();
        let file = t.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        let absent = t.path().join("absent");
        for (root, words) in [(&link, "found a symbolic link"), (&file, "found a file"), (&absent, "found nothing")] {
            let read = run(root, true, true, &limits());
            assert_eq!(read.faults.len(), 1, "{}", root.display());
            assert_eq!(read.faults[0].path, root.display().to_string());
            assert!(read.faults[0].cause.contains(words), "{:?}", read.faults);
        }
    }

    /// 2.29: a file with a link count above 1, a named pipe and an owner mode that the group can write are faults.
    #[test]
    fn p2_29_the_link_count_the_pipe_and_the_mode_are_faults() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("a.yml"), b"a: 1\n").unwrap();
        std::fs::hard_link(t.path().join("a.yml"), t.path().join("b.yml")).unwrap();
        rustix::fs::mknodat(rustix::fs::CWD, t.path().join("p"), FileType::Fifo, Mode::from_raw_mode(0o600), 0)
            .unwrap();
        std::fs::write(t.path().join("w.yml"), b"w: 1\n").unwrap();
        std::fs::set_permissions(t.path().join("w.yml"), std::fs::Permissions::from_mode(0o664)).unwrap();
        let read = run(t.path(), true, true, &limits());
        let by: std::collections::BTreeMap<&str, &str> =
            read.faults.iter().map(|f| (f.path.as_str(), f.cause.as_str())).collect();
        assert!(by["a.yml"].contains("2 links"), "{by:?}");
        assert!(by["b.yml"].contains("2 links"), "{by:?}");
        assert!(by["p"].contains("a named pipe"), "{by:?}");
        assert!(by["w.yml"].contains("the mode 0664"), "{by:?}");
        // Without the owner rule, the mode is no fault.
        let no_owner = run(t.path(), true, false, &limits());
        assert!(no_owner.faults.iter().all(|f| f.path != "w.yml"));
    }

    /// 2.29: a folder that the group or the other users can write is a fault, at the root and below it.
    #[test]
    fn p2_29_a_folder_that_others_can_write_is_a_fault() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join("d")).unwrap();
        std::fs::write(t.path().join("d/a.yml"), b"a: 1\n").unwrap();
        let set = |p: &Path, m: u32| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
        set(&t.path().join("d"), 0o757);
        let read = run(t.path(), true, true, &limits());
        assert_eq!(read.faults.len(), 1, "{:?}", read.faults);
        assert_eq!(read.faults[0].path, "d");
        assert!(read.faults[0].cause.contains("the mode 0757"), "{:?}", read.faults);
        set(&t.path().join("d"), 0o755);
        set(t.path(), 0o775);
        let read = run(t.path(), true, true, &limits());
        assert_eq!(read.faults[0].path, t.path().display().to_string());
        set(t.path(), 0o700);
        assert!(run(t.path(), true, true, &limits()).faults.is_empty());
    }

    /// 2.30, 6.33: the counts of the folder end the read, and the fault is the last one.
    #[test]
    fn p6_33_a_limit_of_the_folder_ends_the_read() {
        let t = tempfile::tempdir().unwrap();
        for n in 0..4 {
            std::fs::write(t.path().join(format!("f{n}.yml")), b"x: 1\n").unwrap();
        }
        std::fs::write(t.path().join("z.yml"), vec![b'x'; 65]).unwrap();
        let mut few = limits();
        few.max_volume_files = 3;
        let read = run(t.path(), true, false, &few);
        let last = read.faults.last().unwrap();
        assert!(last.ends_read && last.cause.contains("limits.max_volume_files"), "{:?}", read.faults);
        let mut small = limits();
        small.max_volume_bytes = 10;
        let read = run(t.path(), true, false, &small);
        let last = read.faults.last().unwrap();
        assert!(last.ends_read && last.cause.contains("limits.max_volume_bytes"), "{:?}", read.faults);
    }

    /// 2.29: a name that breaks 2.1 is read, and the model check refuses it.
    #[test]
    fn p2_29_a_name_that_breaks_the_name_rule_is_read() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("a b.yml"), b"a: 1\n").unwrap();
        let read = run(t.path(), true, true, &limits());
        assert_eq!(paths(&read), ["a b.yml"]);
    }

    #[test]
    fn p2_29_the_rule_of_the_owner_and_the_mode() {
        assert!(!rule_broken(1000, 0o755, 1000));
        assert!(!rule_broken(0, 0o755, 1000));
        assert!(rule_broken(1001, 0o755, 1000));
        assert!(rule_broken(1000, 0o775, 1000));
        assert!(rule_broken(1000, 0o757, 1000));
    }

    fn fault(path: &str, ends_read: bool) -> Fault {
        Fault { path: path.to_string(), cause: "x".to_string(), ends_read }
    }

    /// 6.33: the sink keeps the faults of the smallest paths and the fault of a limit, counts the others, and never
    /// holds more than twice the bound, whatever the order of the faults.
    #[test]
    fn p6_33_the_sink_keeps_the_smallest_faults_and_counts_the_others() {
        let mut sink = FaultSink::default();
        sink.push(fault("zz-limit", true));
        for i in (0..5000).rev() {
            sink.push(fault(&format!("f{i:05}"), false));
            assert!(sink.items.len() <= 2 * FAULTS_KEPT + 2, "{}", sink.items.len());
        }
        let (kept, dropped) = sink.finish();
        assert_eq!(kept.len(), FAULTS_KEPT + 1);
        assert_eq!(dropped, 5000 - FAULTS_KEPT as u64);
        assert_eq!(kept[0].path, "f00000");
        assert_eq!(kept[FAULTS_KEPT - 1].path, format!("f{:05}", FAULTS_KEPT - 1));
        assert!(kept[FAULTS_KEPT].ends_read, "the fault of a limit stays and is the last");
    }

    /// 6.33: with `collect`, the reader keeps the first faults of the byte order and the count of the others. It does
    /// not keep each fault of a folder with many of them.
    #[test]
    fn p6_33_a_collecting_read_keeps_at_most_the_bound_of_faults() {
        let t = tempfile::tempdir().unwrap();
        for i in 0..300 {
            let made = std::process::Command::new("mkfifo").arg(t.path().join(format!("p{i:03}"))).status().unwrap();
            assert!(made.success());
        }
        let wide = FolderLimits { max_volume_files: 1000, ..limits() };
        let all = run(t.path(), true, false, &wide);
        assert_eq!(all.faults.len(), FAULTS_KEPT, "{}", all.faults.len());
        assert_eq!(all.faults_dropped, 200);
        assert_eq!(all.faults[0].path, "p000");
        assert_eq!(all.faults[FAULTS_KEPT - 1].path, "p099");
        let first = run(t.path(), false, false, &wide);
        assert_eq!((first.faults.len(), first.faults_dropped), (1, 0));
    }
}
