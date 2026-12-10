// SPDX-License-Identifier: MIT OR Apache-2.0
//! The folder side of `import-volume` and `export-volume` (2.29).
//!
//! Each function opens the root of its folder with `O_DIRECTORY | O_NOFOLLOW`. Then it opens each sub-folder
//! and each file from the descriptor of its parent, with `O_NOFOLLOW`. A link that replaces an entry between
//! the listing and the open is an error, and the walk never reads through it. A file is read with a bound of
//! `limits.max_file_bytes` plus 1 byte, and its link count comes from the descriptor that the read uses. The import
//! walk also reads the owner and the mode of each folder and of each file from its descriptor, and it never lists
//! more than `limits.max_volume_files` entries of one folder. The export applies the rule of the folders to its
//! target.

use std::path::Path;

use pupitre_core::etag::Etag;
use pupitre_core::folder::model::{FolderLimits, Layout, MAX_PATH_BYTES};

use super::is_excluded;
use crate::faults::Faults;
use crate::fsio::{Dir, FType, FileStat, FsErr, Modes};
use crate::postgres::files::RawFile;

/// The mode of a file that the export writes (2.29).
const EXPORT_FILE_MODE: u32 = 0o644;

/// The mode of a folder that the export writes (2.29).
const EXPORT_FOLDER_MODE: u32 = 0o755;

/// The text of a file layer error for the message of a command: the path and the cause.
fn show(e: &FsErr) -> String {
    format!("{}: {}", e.path, std::io::Error::from(e.errno))
}

/// The folder rule of 2.29: an account other than the user of the command or root owns the folder, or the group or
/// the other users can write it. Such an account could change the folder during the walk. The check reads the
/// descriptor that the walk uses, so no change of a name can fool it. The import applies it to each folder that it
/// walks, and the export applies it to its target.
fn check_folder_owner(dir: &Dir) -> Result<(), String> {
    let (owner, mode) = dir.owner_and_mode().map_err(|e| show(&e))?;
    if rule_broken(owner, mode, rustix::process::geteuid().as_raw()) {
        return Err(format!(
            "{}: expected a folder that only the user of the command or root owns and that the group and the other \
             users cannot write, found the owner {owner} and the mode {mode:04o}",
            dir.label()
        ));
    }
    Ok(())
}

/// The file rule of 2.29: the same rule as for a folder. An account other than the user of the command or root owns
/// the file, or the group or the other users can write it. That account can change the bytes at any time, so the
/// volume would get bytes that the operator did not write. The owner and the mode come from the descriptor that the
/// read used.
fn check_file_owner(path: &str, stat: &FileStat) -> Result<(), String> {
    if rule_broken(stat.uid, stat.mode, rustix::process::geteuid().as_raw()) {
        return Err(format!(
            "{path}: expected a file that only the user of the command or root owns and that the group and the other \
             users cannot write, found the owner {} and the mode {:04o}",
            stat.uid, stat.mode
        ));
    }
    Ok(())
}

/// True when an entry of this owner and this mode breaks the rule of 2.29: another owner than `user` or root, or a
/// mode that the group or the other users can write.
fn rule_broken(owner: u32, mode: u32, user: u32) -> bool {
    (owner != user && owner != 0) || mode & 0o022 != 0
}

struct Walk<'a> {
    layout: &'a Layout,
    limits: &'a FolderLimits,
    files: Vec<RawFile>,
    bytes: u64,
}

impl Walk<'_> {
    /// Walk one folder in the order of the names. A name that starts with `.` and a path of `excluded_dirs` are
    /// not files of the volume (2.2).
    fn folder(&mut self, dir: &Dir, prefix: &str) -> Result<(), String> {
        check_folder_owner(dir)?;
        let max = usize::try_from(self.limits.max_volume_files).unwrap_or(usize::MAX);
        let Some(mut items) = dir.list_up_to(max, true).map_err(|e| show(&e))? else {
            return Err(format!(
                "{}: the folder has more than {} entries (limits.max_volume_files)",
                dir.label(),
                self.limits.max_volume_files
            ));
        };
        items.sort_by(|a, b| a.name.cmp(&b.name));
        for item in items {
            if item.name.starts_with('.') {
                continue;
            }
            let path = if prefix.is_empty() { item.name.clone() } else { format!("{prefix}/{}", item.name) };
            if !item.name_ok {
                return Err(format!("{}/{}: the name is not valid UTF-8", dir.label(), item.name));
            }
            if is_excluded(self.layout, &path) {
                continue;
            }
            if path.len() > MAX_PATH_BYTES {
                return Err(format!("{path}: a path has {MAX_PATH_BYTES} bytes at most"));
            }
            match item.ftype {
                FType::Dir => {
                    let child = dir.open_dir(&item.name).map_err(|e| show(&e))?;
                    self.folder(&child, &path)?;
                }
                FType::File => self.file(dir, &item.name, path)?,
                FType::Symlink | FType::Other => {
                    return Err(format!("{path}: expected a regular file, found {}", dir.describe(&item.name)));
                }
            }
        }
        Ok(())
    }

    fn file(&mut self, dir: &Dir, name: &str, path: String) -> Result<(), String> {
        let max_file = self.limits.max_file_bytes;
        if self.files.len() as u64 >= u64::from(self.limits.max_volume_files) {
            return Err(format!(
                "{path}: the folder has more than {} files (limits.max_volume_files)",
                self.limits.max_volume_files
            ));
        }
        let cap = usize::try_from(max_file).unwrap_or(usize::MAX);
        // The read stops at the limit plus 1 byte. The size of the descriptor tells the true size.
        let (bytes, stat) = dir.read_file(name, cap).map_err(|e| show(&e))?;
        if bytes.len() as u64 > max_file {
            return Err(format!(
                "{path}: {} bytes, expected at most {max_file} (limits.max_file_bytes)",
                stat.sig.size.max(bytes.len() as u64)
            ));
        }
        if stat.nlink > 1 {
            return Err(format!(
                "{path}: expected a regular file with one link, found a file with {} links (2.7)",
                stat.nlink
            ));
        }
        check_file_owner(&path, &stat)?;
        self.bytes = self.bytes.saturating_add(bytes.len() as u64);
        if self.bytes > self.limits.max_volume_bytes {
            return Err(format!(
                "{path}: the folder has more than {} bytes (limits.max_volume_bytes)",
                self.limits.max_volume_bytes
            ));
        }
        self.files.push(RawFile { path, bytes });
        Ok(())
    }
}

/// Read a folder with the rules of 2.2 to 2.7 and the layout keys (2.29). The folder is not changed. A name that
/// breaks 2.1 is read, because the store keeps such a file as a refused file. A rule that stops the command gives
/// an error with the path: a file that is not a regular file, a regular file with a link count above 1, a file
/// above `limits.max_file_bytes`, a path of more than 1024 bytes, more files or bytes than 2.30 allows, a file or a
/// folder that an account other than the user of the command or root owns, and a file or a folder that the group or
/// the other users can write. The walk opens each folder and each file from the descriptor of its parent and never
/// follows a link.
pub fn import_walk(root: &Path, layout: &Layout, limits: &FolderLimits) -> Result<Vec<RawFile>, String> {
    let dir = Dir::open_root(root, Faults::new(), Modes::RUNS).map_err(|e| show(&e))?;
    let mut walk = Walk { layout, limits, files: Vec::new(), bytes: 0 };
    walk.folder(&dir, "")?;
    Ok(walk.files)
}

/// Write the files into an empty folder with the modes of 2.29 (0644 for a file, 0755 for a folder). The call
/// opens the target with `O_NOFOLLOW`, and it makes each folder and each file from the descriptor of its parent.
/// A file is made with `O_EXCL | O_NOFOLLOW`, so a name that exists is an error. A target that is not empty is
/// an error, and so is a target that another account owns or that the group or the other users can write (the rule of
/// the import for a folder, 2.29). The paths are checked by the store: no `..`, no empty segment, no `.` and no
/// absolute path.
pub fn export_files(target: &Path, files: &[RawFile]) -> Result<(), String> {
    let root = Dir::open_root(target, Faults::new(), Modes { file: EXPORT_FILE_MODE, dir: EXPORT_FOLDER_MODE })
        .map_err(|e| show(&e))?;
    check_folder_owner(&root)?;
    if root.list_up_to(0, false).map_err(|e| show(&e))?.is_none() {
        return Err(format!("{}: expected an empty folder, found a folder that holds files", target.display()));
    }
    // The files come in the order of their paths, but the code does not need it. The chain holds the folders of
    // the path of the last file, so the code holds as many descriptors as the path has folders, not one for
    // each folder of the volume.
    let mut chain: Vec<(&str, Dir)> = Vec::new();
    for file in files {
        let segments: Vec<&str> = file.path.split('/').collect();
        let Some((name, parents)) = segments.split_last() else { continue };
        let keep = chain.iter().zip(parents).take_while(|((known, _), parent)| known == *parent).count();
        chain.truncate(keep);
        for segment in &parents[keep..] {
            let made = chain.last().map_or(&root, |(_, dir)| dir).open_dir_create(segment).map_err(|e| show(&e))?;
            chain.push((*segment, made));
        }
        chain
            .last()
            .map_or(&root, |(_, dir)| dir)
            .create_file_excl(name, &file.bytes, EXPORT_FILE_MODE)
            .map_err(|e| show(&e))?;
    }
    Ok(())
}

/// Check the target of an export with the rule of the import for a folder (2.29): the user of the command or root
/// owns it, and the group and the other users cannot write it. The call opens the folder with
/// `O_DIRECTORY | O_NOFOLLOW` and reads the owner and the mode from that descriptor. The command calls it before it
/// opens the store, so a target that breaks the rule stops the command with no connection. `export_files` checks the
/// target again on its own descriptor.
pub fn check_export_target(target: &Path) -> Result<(), String> {
    let root = Dir::open_root(target, Faults::new(), Modes { file: EXPORT_FILE_MODE, dir: EXPORT_FOLDER_MODE })
        .map_err(|e| show(&e))?;
    check_folder_owner(&root)
}

/// Set the mode of a folder that the export command just made (2.29: 0755). The call opens the folder with
/// `O_DIRECTORY | O_NOFOLLOW` and calls `fchmod` on that descriptor, so a link that a person put in place of the
/// folder is an error and its target keeps its mode.
pub fn set_export_root_mode(target: &Path) -> Result<(), String> {
    let root = Dir::open_root(target, Faults::new(), Modes { file: EXPORT_FILE_MODE, dir: EXPORT_FOLDER_MODE })
        .map_err(|e| show(&e))?;
    root.set_mode(EXPORT_FOLDER_MODE).map_err(|e| show(&e))
}

/// Read each file of the target again and compare its etag with the etag of the store (2.29). The read opens each
/// folder and each file from the descriptor of its parent and never follows a link.
pub fn check_exported(target: &Path, files: &[RawFile]) -> Result<(), String> {
    let root = Dir::open_root(target, Faults::new(), Modes::RUNS).map_err(|e| show(&e))?;
    for file in files {
        let segments: Vec<&str> = file.path.split('/').collect();
        let Some((name, parents)) = segments.split_last() else { continue };
        let dir = root
            .open_path(parents, false)
            .map_err(|e| show(&e))?
            .ok_or_else(|| format!("{}: the folder is not in the target", file.path))?;
        let (found, _) = dir.read_file(name, file.bytes.len()).map_err(|e| show(&e))?;
        let (found, want) = (Etag::of(&found), Etag::of(&file.bytes));
        if found != want {
            return Err(format!("{}: the etag in the folder is {found}, expected {want}", file.path));
        }
    }
    Ok(())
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

    /// 2.29: the walk reads the files in the order of the names. It skips a name that starts with `.` and an
    /// excluded folder.
    #[test]
    fn p2_29_the_walk_reads_the_files_in_the_order_of_the_names_and_skips_dot_names_and_excluded_folders() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        std::fs::create_dir_all(r.join("inventories/prod")).unwrap();
        std::fs::create_dir_all(r.join("secrets")).unwrap();
        std::fs::create_dir_all(r.join(".git")).unwrap();
        std::fs::write(r.join("inventories/prod/hosts.yml"), b"a: 1\n").unwrap();
        std::fs::write(r.join("b.yml"), b"b: 1\n").unwrap();
        std::fs::write(r.join("secrets/s"), b"s").unwrap();
        std::fs::write(r.join(".git/x"), b"x").unwrap();
        std::fs::write(r.join(".hidden"), b"x").unwrap();
        let files = import_walk(r, &layout(), &limits()).unwrap();
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["b.yml", "inventories/prod/hosts.yml"]);
    }

    /// 2.29: a regular file with a link count above 1 stops the import. The message names the path.
    #[test]
    fn p2_29_a_file_with_a_link_count_above_1_stops_the_import() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("a.yml"), b"a: 1\n").unwrap();
        std::fs::hard_link(t.path().join("a.yml"), t.path().join("b.yml")).unwrap();
        let error = import_walk(t.path(), &layout(), &limits()).unwrap_err();
        assert!(error.starts_with("a.yml: ") || error.starts_with("b.yml: "), "{error}");
        assert!(error.contains("2 links"), "{error}");
    }

    /// 2.29: a link, in place of a file or of a folder, stops the import and the walk never reads through it.
    #[test]
    fn p2_29_a_symbolic_link_stops_the_import() {
        let t = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret"), b"top secret\n").unwrap();
        symlink(outside.path().join("secret"), t.path().join("f.yml")).unwrap();
        let error = import_walk(t.path(), &layout(), &limits()).unwrap_err();
        assert!(error.starts_with("f.yml: expected a regular file, found a symbolic link"), "{error}");
        std::fs::remove_file(t.path().join("f.yml")).unwrap();
        symlink(outside.path(), t.path().join("d")).unwrap();
        let error = import_walk(t.path(), &layout(), &limits()).unwrap_err();
        assert!(error.starts_with("d: expected a regular file, found a symbolic link"), "{error}");
    }

    /// 2.29: the root is opened with `O_NOFOLLOW`, so a link to a folder is no folder.
    #[test]
    fn p2_29_a_root_that_is_a_link_is_refused() {
        let t = tempfile::tempdir().unwrap();
        let real = tempfile::tempdir().unwrap();
        std::fs::write(real.path().join("a.yml"), b"a: 1\n").unwrap();
        let link = t.path().join("root");
        symlink(real.path(), &link).unwrap();
        assert!(import_walk(&link, &layout(), &limits()).is_err());
    }

    /// 2.29: the size limit stops the import. The read stops at the limit plus 1 byte, so a very large file is
    /// not read in full. A file at the limit is read.
    #[test]
    fn p2_29_a_file_above_the_size_limit_stops_the_import_and_a_file_at_the_limit_does_not() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("ok.yml"), vec![b'a'; 64]).unwrap();
        assert_eq!(import_walk(t.path(), &layout(), &limits()).unwrap().len(), 1);
        std::fs::write(t.path().join("big.yml"), vec![b'a'; 65]).unwrap();
        let error = import_walk(t.path(), &layout(), &limits()).unwrap_err();
        assert!(error.starts_with("big.yml: 65 bytes, expected at most 64"), "{error}");
    }

    /// 2.29: the count of files and the count of bytes stop the import.
    #[test]
    fn p2_29_the_counts_of_the_folder_stop_the_import() {
        let t = tempfile::tempdir().unwrap();
        for n in 0..3 {
            std::fs::write(t.path().join(format!("f{n}.yml")), b"x: 1\n").unwrap();
        }
        let mut few = limits();
        few.max_volume_files = 2;
        let error = import_walk(t.path(), &layout(), &few).unwrap_err();
        assert!(error.contains("limits.max_volume_files"), "{error}");
        let mut small = limits();
        small.max_volume_bytes = 10;
        let error = import_walk(t.path(), &layout(), &small).unwrap_err();
        assert!(error.contains("limits.max_volume_bytes"), "{error}");
    }

    /// 2.29: a name that breaks 2.1 is read, so the store keeps it as a refused file.
    #[test]
    fn p2_29_a_name_that_breaks_the_name_rule_is_read() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("a b.yml"), b"a: 1\n").unwrap();
        let files = import_walk(t.path(), &layout(), &limits()).unwrap();
        assert_eq!(files[0].path, "a b.yml");
    }

    /// 2.29: a named pipe is no regular file. The walk stops before it opens the pipe, so it does not block.
    #[test]
    fn p2_29_a_named_pipe_stops_the_import_with_no_block() {
        let t = tempfile::tempdir().unwrap();
        let pipe = t.path().join("p");
        rustix::fs::mknodat(
            rustix::fs::CWD,
            &pipe,
            rustix::fs::FileType::Fifo,
            rustix::fs::Mode::from_raw_mode(0o600),
            0,
        )
        .unwrap();
        let error = import_walk(t.path(), &layout(), &limits()).unwrap_err();
        assert!(error.starts_with("p: expected a regular file"), "{error}");
    }

    /// 2.29: a folder that the group or the other users can write stops the import, at the root and below it. The
    /// message names the folder and the mode. A folder with the mode 0755 or 0700 does not stop it.
    #[test]
    fn p2_29_a_folder_that_the_group_or_the_other_users_can_write_stops_the_import() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join("d")).unwrap();
        std::fs::write(t.path().join("d/a.yml"), b"a: 1\n").unwrap();
        let set =
            |path: &Path, mode: u32| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        set(&t.path().join("d"), 0o755);
        assert_eq!(import_walk(t.path(), &layout(), &limits()).unwrap().len(), 1);
        set(&t.path().join("d"), 0o777);
        let error = import_walk(t.path(), &layout(), &limits()).unwrap_err();
        assert!(error.contains("/d: expected a folder that only the user of the command or root owns"), "{error}");
        assert!(error.contains("the mode 0777"), "{error}");
        set(&t.path().join("d"), 0o775);
        assert!(import_walk(t.path(), &layout(), &limits()).is_err(), "the group can write");
        set(&t.path().join("d"), 0o757);
        assert!(import_walk(t.path(), &layout(), &limits()).is_err(), "the other users can write");
        set(&t.path().join("d"), 0o755);
        set(t.path(), 0o777);
        let error = import_walk(t.path(), &layout(), &limits()).unwrap_err();
        assert!(error.contains("the mode 0777"), "the root is checked too: {error}");
        set(t.path(), 0o700);
        assert_eq!(import_walk(t.path(), &layout(), &limits()).unwrap().len(), 1);
    }

    /// 2.29: the rule of the folder owner: the user of the command and root may own a folder. Another account may
    /// not. The mode bits of the group and of the other users for writing never pass.
    #[test]
    fn p2_29_the_rule_of_the_folder_owner_and_mode() {
        assert!(!rule_broken(1000, 0o755, 1000));
        assert!(!rule_broken(0, 0o755, 1000));
        assert!(!rule_broken(1000, 0o2755, 1000));
        assert!(rule_broken(1001, 0o755, 1000), "another account");
        assert!(rule_broken(1000, 0o775, 1000), "the group writes");
        assert!(rule_broken(1000, 0o757, 1000), "the other users write");
        assert!(rule_broken(0, 0o777, 0), "root owns it, and all can write");
    }

    /// 2.29: a file that the group or the other users can write stops the import, in the root and below it. The
    /// message names the file and the mode. A file with the mode 0644, 0600 or 0755 does not stop it.
    #[test]
    fn p2_29_a_file_that_the_group_or_the_other_users_can_write_stops_the_import() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join("d")).unwrap();
        std::fs::write(t.path().join("d/a.yml"), b"a: 1\n").unwrap();
        std::fs::write(t.path().join("b.yml"), b"b: 1\n").unwrap();
        let set =
            |path: &Path, mode: u32| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        for mode in [0o644, 0o600, 0o755] {
            set(&t.path().join("d/a.yml"), mode);
            assert_eq!(import_walk(t.path(), &layout(), &limits()).unwrap().len(), 2, "{mode:04o}");
        }
        for mode in [0o666, 0o664, 0o646, 0o620] {
            set(&t.path().join("d/a.yml"), mode);
            let error = import_walk(t.path(), &layout(), &limits()).unwrap_err();
            assert!(
                error.starts_with("d/a.yml: expected a file that only the user of the command or root owns"),
                "{error}"
            );
            assert!(error.contains(&format!("the mode {mode:04o}")), "{error}");
        }
        set(&t.path().join("d/a.yml"), 0o644);
        set(&t.path().join("b.yml"), 0o666);
        let error = import_walk(t.path(), &layout(), &limits()).unwrap_err();
        assert!(error.starts_with("b.yml: expected a file that only the user of the command or root owns"), "{error}");
    }

    /// 2.29: a file of an account other than the user of the command or root stops the import. The test gives the check
    /// a status with another owner, because only root can make such a file.
    #[test]
    fn p2_29_a_file_of_another_account_stops_the_import() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("a.yml"), b"a: 1\n").unwrap();
        let dir = Dir::open_root(t.path(), Faults::new(), Modes::RUNS).unwrap();
        let mut stat = dir.stat("a.yml").unwrap();
        assert_eq!(check_file_owner("a.yml", &stat), Ok(()));
        let me = rustix::process::geteuid().as_raw();
        stat.uid = if me == 1_000_000 { 1_000_001 } else { 1_000_000 };
        let error = check_file_owner("a.yml", &stat).unwrap_err();
        assert!(error.starts_with("a.yml: expected a file that only the user of the command or root owns"), "{error}");
        stat.uid = 0;
        assert_eq!(check_file_owner("a.yml", &stat), Ok(()), "root may own the file");
    }

    /// 2.29: the target of an export follows the rule of the import for a folder. A target that the group or the other
    /// users can write stops the export before it writes a file. A target with the mode 0755 or 0700 does not.
    #[test]
    fn p2_29_the_target_of_an_export_follows_the_rule_of_the_folders() {
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("out");
        std::fs::create_dir(&target).unwrap();
        let set = |mode: u32| std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode)).unwrap();
        let files = vec![RawFile { path: "a.yml".to_string(), bytes: b"a: 1\n".to_vec() }];
        for mode in [0o777, 0o775, 0o757] {
            set(mode);
            let error = check_export_target(&target).unwrap_err();
            assert!(error.contains("expected a folder that only the user of the command or root owns"), "{error}");
            assert!(error.contains(&format!("the mode {mode:04o}")), "{error}");
            let error = export_files(&target, &files).unwrap_err();
            assert!(error.contains("expected a folder that only the user of the command or root owns"), "{error}");
            assert!(std::fs::read_dir(&target).unwrap().next().is_none(), "{mode:04o}: nothing was written");
        }
        for mode in [0o755, 0o700] {
            set(mode);
            check_export_target(&target).unwrap();
        }
        set(0o755);
        export_files(&target, &files).unwrap();
        check_exported(&target, &files).unwrap();
    }

    /// 2.29: the walk lists at most `limits.max_volume_files` entries of a folder. A name that starts with a dot is
    /// not an entry of the volume, so it does not count.
    #[test]
    fn p2_29_a_folder_with_more_entries_than_the_limit_stops_the_import() {
        let t = tempfile::tempdir().unwrap();
        let mut few = limits();
        few.max_volume_files = 2;
        for n in 0..5 {
            std::fs::write(t.path().join(format!(".dot{n}")), b"x").unwrap();
        }
        std::fs::write(t.path().join("a.yml"), b"a: 1\n").unwrap();
        std::fs::write(t.path().join("b.yml"), b"b: 1\n").unwrap();
        assert_eq!(import_walk(t.path(), &layout(), &few).unwrap().len(), 2, "the dot names do not count");
        std::fs::create_dir(t.path().join("sub")).unwrap();
        let error = import_walk(t.path(), &layout(), &few).unwrap_err();
        assert!(error.contains("the folder has more than 2 entries (limits.max_volume_files)"), "{error}");
    }

    /// 2.29: the export sets the mode of a folder that it made with `fchmod` on the descriptor of the folder. A link
    /// in place of the folder is an error, and the target of the link keeps its mode.
    #[test]
    fn p2_29_the_mode_of_the_export_root_is_set_on_the_descriptor_and_never_through_a_link() {
        let t = tempfile::tempdir().unwrap();
        let folder = t.path().join("out");
        std::fs::create_dir(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
        set_export_root_mode(&folder).unwrap();
        assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o7777, 0o755);
        let secret = t.path().join("secret.key");
        std::fs::write(&secret, b"top secret\n").unwrap();
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = t.path().join("link");
        symlink(&secret, &link).unwrap();
        assert!(set_export_root_mode(&link).is_err(), "a link is no folder");
        assert_eq!(
            std::fs::metadata(&secret).unwrap().permissions().mode() & 0o7777,
            0o600,
            "the target keeps its mode"
        );
    }

    /// 2.29: the export does not need the files in the order of their paths, and a file that comes after the folders
    /// of an earlier path finds its folder again.
    #[test]
    fn p2_29_the_export_writes_files_in_any_order() {
        let t = tempfile::tempdir().unwrap();
        let file = |path: &str| RawFile { path: path.to_string(), bytes: path.as_bytes().to_vec() };
        let files = vec![file("d/e/a.yml"), file("f/b.yml"), file("d/c.yml"), file("d/e/g/h.yml"), file("d/e/z.yml")];
        export_files(t.path(), &files).unwrap();
        check_exported(t.path(), &files).unwrap();
    }

    /// 2.29: the export writes files with the mode 0644 and folders with the mode 0755, and the check reads them
    /// again.
    #[test]
    fn p2_29_the_export_writes_the_modes_and_the_check_reads_the_files_again() {
        let t = tempfile::tempdir().unwrap();
        let files = vec![
            RawFile { path: "a.yml".to_string(), bytes: b"a: 1\n".to_vec() },
            RawFile { path: "d/e/b.yml".to_string(), bytes: b"b: 1\n".to_vec() },
            RawFile { path: "d/c.yml".to_string(), bytes: b"c: 1\n".to_vec() },
        ];
        export_files(t.path(), &files).unwrap();
        let mode = |p: &str| std::fs::metadata(t.path().join(p)).unwrap().permissions().mode() & 0o7777;
        assert_eq!((mode("a.yml"), mode("d"), mode("d/e"), mode("d/e/b.yml")), (0o644, 0o755, 0o755, 0o644));
        check_exported(t.path(), &files).unwrap();
        std::fs::write(t.path().join("a.yml"), b"changed\n").unwrap();
        assert!(check_exported(t.path(), &files).unwrap_err().starts_with("a.yml: the etag in the folder is"));
    }

    /// 2.29: the export stops when the target is not empty, and it never writes through a link that a person put
    /// in the target.
    #[test]
    fn p2_29_the_export_refuses_a_full_target_and_a_link() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("x"), b"x").unwrap();
        let files = vec![RawFile { path: "a.yml".to_string(), bytes: b"a: 1\n".to_vec() }];
        assert!(export_files(t.path(), &files).unwrap_err().contains("expected an empty folder"));
        let outside = tempfile::tempdir().unwrap();
        let link = t.path().join("link");
        symlink(outside.path(), &link).unwrap();
        assert!(export_files(&link, &files).is_err());
        assert!(std::fs::read_dir(outside.path()).unwrap().next().is_none(), "nothing went through the link");
    }
}
