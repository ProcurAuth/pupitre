// SPDX-License-Identifier: MIT OR Apache-2.0
//! The run identity and the process lifetime (4.19): one leaf cgroup for each run below the
//! delegated subtree, `pids.max`, `memory.max` and `cgroup.kill`; with `runner.cgroup = "none"`,
//! `PR_SET_CHILD_SUBREAPER` and a kill of each descendant; the start check of the delegation (C15).
//!
//! # The tree of cgroups
//!
//! The service manager gives Pupitre one cgroup that its user can write (`Delegate=yes` of
//! systemd). This module calls it the base. The base holds two kinds of children:
//!
//! - `main`: the leaf of the process of Pupitre. Cgroup v2 refuses a controller in the base
//!   while a process lives in the base, so the start check moves Pupitre into `main`.
//! - `run-<run id>`: the leaf of one run. It has `pids.max` and `memory.max`.
//!
//! A restart of Pupitre finds the base again: when the cgroup of the process is named `main`, the
//! base is its parent.
//!
//! # Who joins the leaf
//!
//! The spec says that each process of a run joins the leaf before its first `exec` (4.19). The
//! process that starts a program of the run calls [`enter`] as its first step. The runner also
//! calls [`place`] after the start of the child. `place` moves the child and its descendants
//! into the leaf, so a run is bounded also when no process calls `enter`. A process that
//! forks and leaves before `place` is the one gap of `place`: `enter` closes it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io::Write;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pupitre_core::json::{self, Json, ReadLimits};
use rustix::process::{Pid, PidfdFlags, Signal};

use crate::process::{ProcessIdentity, boot_id, read_stat};
use crate::settings::{CgroupMode, HelperSettings};

/// The mount point of cgroup v2 (4.19).
pub const MOUNT: &str = "/sys/fs/cgroup";

/// The name of the leaf of the process of Pupitre.
pub const MAIN_LEAF: &str = "main";

/// The start of the name of the leaf of a run.
pub const RUN_PREFIX: &str = "run-";

/// The name of the file `<run>/cgroup.json`: the run identity that each process of the run reads
/// with [`enter`].
pub const RUN_FILE: &str = "cgroup.json";

/// The controllers that a run needs (4.19).
const NEEDED: [&str; 2] = ["pids", "memory"];

/// The magic number of `statfs` for cgroup v2.
const CGROUP2_MAGIC: i128 = 0x6367_7270;

/// The time that the end of a leaf can take: the kernel removes a leaf only when no process
/// remains in it, also no zombie.
const REMOVE_WAIT: Duration = Duration::from_secs(10);

/// The most loops of the search for a descendant that forks while the search runs.
const TREE_LOOPS: usize = 64;

/// An error of a cgroup step. The text names the step and the cause, never a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CgroupError {
    /// The cause, in the form "expected ..., found ...".
    pub cause: String,
    /// The path that the step used.
    pub path: Option<PathBuf>,
}

impl CgroupError {
    fn new(cause: impl Into<String>, path: &Path) -> CgroupError {
        CgroupError { cause: cause.into(), path: Some(path.to_path_buf()) }
    }
}

impl fmt::Display for CgroupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.path {
            Some(p) => write!(f, "{} (path {})", self.cause, p.display()),
            None => f.write_str(&self.cause),
        }
    }
}

impl std::error::Error for CgroupError {}

fn io_fail(expected: &str, path: &Path, e: &std::io::Error) -> CgroupError {
    CgroupError::new(format!("{expected}, found: {e}"), path)
}

/// Write one control file with one `write` call, as the shell does with `echo`.
fn write_control(path: &Path, text: &str) -> Result<(), CgroupError> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .map_err(|e| io_fail("expected a control file that the user can write", path, &e))?;
    file.write_all(text.as_bytes()).map_err(|e| io_fail("expected a control file that accepts the value", path, &e))
}

fn read_control(path: &Path) -> Result<String, CgroupError> {
    fs::read_to_string(path).map_err(|e| io_fail("expected a control file that the user can read", path, &e))
}

/// The path of a process in the cgroup tree, from the text of `/proc/<pid>/cgroup`: the line of
/// the hierarchy 0, with no suffix ` (deleted)`.
pub fn parse_proc_cgroup(text: &str) -> Option<&str> {
    let line = text.lines().find_map(|l| l.strip_prefix("0::"))?;
    Some(line.strip_suffix(" (deleted)").unwrap_or(line))
}

/// The delegated subtree of this process (4.19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    mount: PathBuf,
    base: PathBuf,
    own: PathBuf,
}

impl Node {
    /// The subtree of this process, read from `/proc/self/cgroup`. The error tells that the
    /// machine has no cgroup v2 at [`MOUNT`], or that the cgroup of the process is not below it.
    pub fn system() -> Result<Node, CgroupError> {
        let mount = Path::new(MOUNT);
        match rustix::fs::statfs(mount) {
            Ok(stat) if i128::from(stat.f_type) == CGROUP2_MAGIC => {}
            Ok(_) => return Err(CgroupError::new("expected a file system of cgroup v2", mount)),
            Err(e) => return Err(io_fail("expected a mount of cgroup v2", mount, &std::io::Error::from(e))),
        }
        let proc_path = Path::new("/proc/self/cgroup");
        let text = fs::read_to_string(proc_path).map_err(|e| io_fail("expected a readable file", proc_path, &e))?;
        Node::from_proc(mount, &text)
    }

    /// The subtree of a process whose file `/proc/<pid>/cgroup` has this text. A test uses it with
    /// a folder in place of the mount point.
    pub fn from_proc(mount: &Path, proc_cgroup: &str) -> Result<Node, CgroupError> {
        let Some(relative) = parse_proc_cgroup(proc_cgroup) else {
            return Err(CgroupError::new("expected a line \"0::<path>\" of cgroup v2 in /proc/self/cgroup", mount));
        };
        let own = mount.join(relative.trim_start_matches('/'));
        if !own.is_dir() {
            return Err(CgroupError::new("expected the cgroup of the process below the mount of cgroup v2", &own));
        }
        let base = if own.file_name().is_some_and(|n| n == MAIN_LEAF) && own != *mount {
            own.parent().map_or_else(|| own.clone(), Path::to_path_buf)
        } else {
            own.clone()
        };
        Ok(Node { mount: mount.to_path_buf(), base, own })
    }

    /// The base: the cgroup that the service manager delegated.
    pub fn base(&self) -> &Path {
        &self.base
    }

    /// The leaf of a run. The run id has no `/`.
    pub fn leaf(&self, run_id: &str) -> Result<RunLeaf, CgroupError> {
        if run_id.is_empty() || run_id.contains(['/', '\0']) || run_id == "." || run_id == ".." {
            return Err(CgroupError::new(format!("expected a run id with no \"/\", found {run_id:?}"), &self.base));
        }
        Ok(RunLeaf { mount: self.mount.clone(), dir: self.base.join(format!("{RUN_PREFIX}{run_id}")) })
    }

    /// The start check of 6.13 and the set-up of the base. It does these steps, and each failure
    /// gives the cause and the path:
    ///
    /// 1. The base lists the controllers `pids` and `memory`.
    /// 2. The process leaves the base for the leaf `main`, when it is in the base.
    /// 3. The base turns the controllers on for its children.
    /// 4. The leaves of earlier runs that hold no process go.
    /// 5. A test leaf with `pids.max`, `memory.max` and `cgroup.kill` is made and removed.
    pub fn prepare(&self, pid: u32) -> Result<(), CgroupError> {
        let controllers_path = self.base.join("cgroup.controllers");
        let controllers = read_control(&controllers_path)?;
        let have: BTreeSet<&str> = controllers.split_whitespace().collect();
        let missing: Vec<&str> = NEEDED.iter().copied().filter(|c| !have.contains(c)).collect();
        if !missing.is_empty() {
            return Err(CgroupError::new(
                format!(
                    "expected the controllers pids and memory in cgroup.controllers, found \"{}\"",
                    controllers.trim_end()
                ),
                &controllers_path,
            ));
        }
        if self.own == self.base {
            let main = self.base.join(MAIN_LEAF);
            match fs::create_dir(&main) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => {
                    return Err(io_fail("expected a delegated subtree where the user can make a cgroup", &main, &e));
                }
            }
            write_control(&main.join("cgroup.procs"), &pid.to_string())?;
        }
        let control_path = self.base.join("cgroup.subtree_control");
        let active = read_control(&control_path)?;
        let on: BTreeSet<&str> = active.split_whitespace().collect();
        let ops: Vec<String> = NEEDED.iter().filter(|c| !on.contains(**c)).map(|c| format!("+{c}")).collect();
        if !ops.is_empty() {
            write_control(&control_path, &ops.join(" "))?;
        }
        self.remove_empty_leaves();
        self.trial_leaf(pid)
    }

    /// Remove each leaf of a run that holds no process. A leaf of a live run is never empty, except
    /// between two phases of its child. The next phase makes the leaf again, so no run loses its limits.
    fn remove_empty_leaves(&self) {
        let Ok(entries) = fs::read_dir(&self.base) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !name.to_string_lossy().starts_with(RUN_PREFIX) || !entry.path().is_dir() {
                continue;
            }
            let leaf = RunLeaf { mount: self.mount.clone(), dir: entry.path() };
            if !leaf.populated() {
                let _ = fs::remove_dir(&leaf.dir);
            }
        }
    }

    fn trial_leaf(&self, pid: u32) -> Result<(), CgroupError> {
        let dir = self.base.join(format!("check-{pid}"));
        let _ = fs::remove_dir(&dir);
        fs::create_dir(&dir)
            .map_err(|e| io_fail("expected a delegated subtree where the user can make a leaf", &dir, &e))?;
        let result = (|| {
            for name in ["cgroup.procs", "cgroup.kill", "pids.max", "memory.max"] {
                let file = dir.join(name);
                if !file.exists() {
                    return Err(CgroupError::new(
                        format!("expected the file {name} in a leaf with the controllers pids and memory, found none"),
                        &file,
                    ));
                }
            }
            write_control(&dir.join("pids.max"), "max")?;
            write_control(&dir.join("memory.max"), "max")
        })();
        let removed = fs::remove_dir(&dir);
        result?;
        removed.map_err(|e| io_fail("expected a leaf that the user can remove", &dir, &e))
    }
}

/// The leaf cgroup of one run (4.19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunLeaf {
    mount: PathBuf,
    dir: PathBuf,
}

impl RunLeaf {
    /// The folder of the leaf.
    pub fn path(&self) -> &Path {
        &self.dir
    }

    /// Make the leaf, when it is absent, and set its bounds: `pids.max` and `memory.max`.
    /// `memory.swap.max` is 0 when the kernel has it, so the memory bound also holds for the swap.
    /// A leaf that exists keeps its processes: the call sets the bounds again.
    pub fn create(&self, pids_max: u32, memory_max: u64) -> Result<(), CgroupError> {
        match fs::create_dir(&self.dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                return Err(io_fail("expected a delegated subtree where the user can make a leaf", &self.dir, &e));
            }
        }
        write_control(&self.dir.join("pids.max"), &pids_max.to_string())?;
        write_control(&self.dir.join("memory.max"), &memory_max.to_string())?;
        let swap = self.dir.join("memory.swap.max");
        if swap.exists() {
            write_control(&swap, "0")?;
        }
        Ok(())
    }

    /// Move a process into the leaf. A process that is gone gives no error.
    pub fn add(&self, pid: u32) -> Result<(), CgroupError> {
        let path = self.dir.join("cgroup.procs");
        let mut file = fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .map_err(|e| io_fail("expected a leaf that the user can write", &path, &e))?;
        match file.write_all(pid.to_string().as_bytes()) {
            Ok(()) => Ok(()),
            // `ESRCH`: the process ended between the search and the move.
            Err(e) if e.raw_os_error() == Some(rustix::io::Errno::SRCH.raw_os_error()) => Ok(()),
            Err(e) => Err(io_fail("expected a leaf that accepts the process", &path, &e)),
        }
    }

    /// True when the process is in this leaf.
    pub fn is_member(&self, pid: u32) -> bool {
        let Ok(text) = fs::read_to_string(format!("/proc/{pid}/cgroup")) else { return false };
        parse_proc_cgroup(&text).is_some_and(|p| self.mount.join(p.trim_start_matches('/')) == self.dir)
    }

    /// Move a process and each descendant of it into the leaf. A descendant that forks while the
    /// call runs is also moved, because the new process starts in the leaf of its parent.
    pub fn add_tree(&self, root: u32) -> Result<(), CgroupError> {
        self.add(root)?;
        for _ in 0..TREE_LOOPS {
            let table = process_table();
            let mut moved = false;
            for pid in descendants(&table, root) {
                if !self.is_member(pid) {
                    self.add(pid)?;
                    moved = true;
                }
            }
            if !moved {
                return Ok(());
            }
        }
        Ok(())
    }

    /// True when a process lives in the leaf, also a zombie, and in one of its children.
    pub fn populated(&self) -> bool {
        fs::read_to_string(self.dir.join("cgroup.events"))
            .map(|t| t.lines().any(|l| l.trim() == "populated 1"))
            .unwrap_or(false)
    }

    /// Write `cgroup.kill`: the kernel ends each process of the leaf at once, also a process that
    /// called `setsid` or forked two times, and it refuses a new fork in the leaf.
    pub fn kill(&self) -> Result<(), CgroupError> {
        write_control(&self.dir.join("cgroup.kill"), "1")
    }

    /// Kill each process of the leaf, wait for the end of the last one, and remove the leaf. A
    /// leaf that is absent gives no error.
    pub fn remove(&self, wait: Duration) -> Result<(), CgroupError> {
        if !self.dir.exists() {
            return Ok(());
        }
        self.kill()?;
        let end = Instant::now() + wait;
        loop {
            match fs::remove_dir(&self.dir) {
                Ok(()) => return Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(e) if Instant::now() >= end => {
                    return Err(io_fail("expected a leaf with no process after cgroup.kill", &self.dir, &e));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    }
}

// The run identity file: what each process of a run reads (4.19).

/// The run identity that the runner writes in `<run>/cgroup.json` (4.19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunIdentity {
    /// `delegated`: each process joins the leaf.
    Delegated {
        /// The folder of the leaf.
        leaf: PathBuf,
    },
    /// `none`: each process of `sandbox-exec` sets `PR_SET_CHILD_SUBREAPER`.
    NoCgroup,
}

impl RunIdentity {
    /// The text of the file, in the canonical form of 2.4.
    pub fn to_file(&self) -> Vec<u8> {
        let value = match self {
            RunIdentity::Delegated { leaf } => {
                Json::object([("leaf", Json::str(leaf.to_string_lossy())), ("mode", Json::str("delegated"))])
            }
            RunIdentity::NoCgroup => Json::object([("mode", Json::str("none"))]),
        };
        json::to_canonical(&value)
    }

    /// Read the text of the file. No other member is valid.
    pub fn from_file(bytes: &[u8]) -> Result<RunIdentity, String> {
        let value = json::parse(bytes, ReadLimits::bytes(8192)).map_err(|e| format!("not JSON: {e:?}"))?;
        let Some(object) = value.as_object() else { return Err("expected an object".into()) };
        let mode = object.get("mode").and_then(Json::as_str).ok_or("expected the member mode, a text")?;
        match (mode, object.len()) {
            ("none", 1) => Ok(RunIdentity::NoCgroup),
            ("delegated", 2) => {
                let leaf = object.get("leaf").and_then(Json::as_str).ok_or("expected the member leaf, a text")?;
                if !Path::new(leaf).is_absolute() {
                    return Err("expected an absolute path in the member leaf".into());
                }
                Ok(RunIdentity::Delegated { leaf: PathBuf::from(leaf) })
            }
            ("none" | "delegated", n) => Err(format!("expected no other member, found {n} members")),
            (other, _) => Err(format!("expected the mode delegated or none, found {other:?}")),
        }
    }
}

/// The first step of each process of a run that the runner starts (4.19): the child, the broker,
/// the signer, the helper, the fetch and the render. It reads `<run>/cgroup.json`. With
/// `delegated`, the process moves itself into the leaf. With `none`, it sets
/// `PR_SET_CHILD_SUBREAPER`. Both are before the first `exec` of the program of the run.
pub fn enter(run_dir: &Path) -> Result<(), CgroupError> {
    let file = run_dir.join(RUN_FILE);
    let bytes = fs::read(&file).map_err(|e| io_fail("expected a file that the process can read", &file, &e))?;
    match RunIdentity::from_file(&bytes).map_err(|e| CgroupError::new(e, &file))? {
        RunIdentity::Delegated { leaf } => {
            let mount = Path::new(MOUNT);
            RunLeaf { mount: mount.to_path_buf(), dir: leaf }.add(std::process::id())
        }
        RunIdentity::NoCgroup => set_child_subreaper(),
    }
}

/// Set `PR_SET_CHILD_SUBREAPER` on this process. An orphan of its descendants then has this
/// process as its parent, not `init`, so the runner finds it in `/proc` (4.19). The flag stays
/// after `execve`.
pub fn set_child_subreaper() -> Result<(), CgroupError> {
    rustix::process::set_child_subreaper(Some(rustix::process::getpid()))
        .map_err(|e| CgroupError { cause: format!("expected PR_SET_CHILD_SUBREAPER to work, found: {e}"), path: None })
}

// The tree of processes, for `none` and for `add_tree`.

/// One line of the table of processes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    /// The pid.
    pub pid: u32,
    /// The parent pid.
    pub ppid: u32,
    /// Field 22 of `/proc/<pid>/stat` (4.19).
    pub start_time: u64,
    /// True for a zombie or a dead process.
    pub ended: bool,
}

/// The parent pid, the state and the start time from the text of `/proc/<pid>/stat`. The parse
/// starts after the last `)`, because the name of a process can hold spaces and parentheses.
pub fn parse_entry(pid: u32, text: &str) -> Option<Entry> {
    let rest = &text[text.rfind(')')? + 1..];
    let mut fields = rest.split_ascii_whitespace();
    let state = fields.next()?.chars().next()?;
    let ppid = fields.next()?.parse().ok()?;
    // The start time is field 22: the 20th item after the `)`, so 17 skipped items after the parent.
    let start_time = fields.nth(17)?.parse().ok()?;
    Some(Entry { pid, ppid, start_time, ended: matches!(state, 'Z' | 'X') })
}

/// The table of the processes of the machine, from `/proc`.
pub fn process_table() -> Vec<Entry> {
    let Ok(entries) = fs::read_dir("/proc") else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            parse_entry(pid, &text)
        })
        .collect()
}

/// Each descendant of a pid in a table, in breadth-first order. The pid itself is not in the result.
pub fn descendants(table: &[Entry], root: u32) -> Vec<u32> {
    let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for e in table {
        children.entry(e.ppid).or_default().push(e.pid);
    }
    let mut seen = BTreeSet::from([root]);
    let mut order = Vec::new();
    let mut queue = std::collections::VecDeque::from([root]);
    while let Some(pid) = queue.pop_front() {
        for child in children.get(&pid).into_iter().flatten() {
            if seen.insert(*child) {
                order.push(*child);
                queue.push_back(*child);
            }
        }
    }
    order
}

/// A process that the kill of a tree stopped.
struct Frozen {
    fd: OwnedFd,
}

fn freeze(entry: &Entry) -> Option<Frozen> {
    let pid = Pid::from_raw(i32::try_from(entry.pid).ok()?)?;
    let fd = rustix::process::pidfd_open(pid, PidfdFlags::empty()).ok()?;
    // The pid can have a new owner since the table was read. The start time tells.
    let (_, start) = read_stat(entry.pid)?;
    if start != entry.start_time {
        return None;
    }
    rustix::process::pidfd_send_signal(&fd, Signal::STOP).ok()?;
    Some(Frozen { fd })
}

/// With `runner.cgroup = "none"`: end the child and each descendant (4.19). The call stops each
/// process with `SIGSTOP`, and it searches again until no new descendant appears, so a process
/// that forks while the call runs cannot escape. Then it sends `SIGKILL` to each one, and to the
/// process group of the child. It returns the count of processes that it ended.
///
/// The call does nothing when the pid does not have the identity (the same start time and the
/// same boot id): the runner never signals a process that is not the child (4.29). A process that
/// left the tree before the call, because its parent ended before the child, is not found (7.11 item 59).
pub fn kill_tree(root: &ProcessIdentity) -> usize {
    if boot_id().map_or(true, |b| b != root.boot_id) {
        return 0;
    }
    let table = process_table();
    let Some(entry) = table.iter().find(|e| e.pid == root.pid && e.start_time == root.start_time && !e.ended) else {
        return 0;
    };
    let mut frozen: BTreeMap<u32, Frozen> = BTreeMap::new();
    if let Some(f) = freeze(entry) {
        frozen.insert(entry.pid, f);
    } else {
        return 0;
    }
    for _ in 0..TREE_LOOPS {
        let table = process_table();
        let mut new = false;
        for pid in descendants(&table, root.pid) {
            if frozen.contains_key(&pid) {
                continue;
            }
            if let Some(e) = table.iter().find(|e| e.pid == pid && !e.ended)
                && let Some(f) = freeze(e)
            {
                frozen.insert(pid, f);
                new = true;
            }
        }
        if !new {
            break;
        }
    }
    if let Some(group) = i32::try_from(root.pid).ok().and_then(Pid::from_raw) {
        let _ = rustix::process::kill_process_group(group, Signal::KILL);
    }
    let count = frozen.len();
    for f in frozen.values() {
        let _ = rustix::process::pidfd_send_signal(&f.fd, Signal::KILL);
    }
    count
}

// The calls of the runner. Each one reads the settings and acts for the mode of the run.

/// Before the start of a phase: with `delegated`, make the leaf of the run with its bounds. With
/// both modes, write `<run>/cgroup.json`. The call is idempotent: the second phase of a run, and a
/// run that Pupitre adopts, call it again.
pub fn begin(settings: &HelperSettings, run_id: &str, run_dir: &Path) -> Result<(), CgroupError> {
    let identity = match settings.cgroup {
        CgroupMode::Delegated => {
            let leaf = Node::system()?.leaf(run_id)?;
            leaf.create(settings.run_max_pids, settings.run_max_memory)?;
            RunIdentity::Delegated { leaf: leaf.path().to_path_buf() }
        }
        CgroupMode::NoCgroup => RunIdentity::NoCgroup,
    };
    let file = run_dir.join(RUN_FILE);
    crate::disk::write_file(&file, &identity.to_file(), 0o600)
        .map_err(|e| io_fail("expected a run folder where the runner can write", &file, &e))
}

/// After the start of the child: with `delegated`, make sure that the child and each descendant
/// are in the leaf. With `none`, nothing: the child sets its own flag.
pub fn place(settings: &HelperSettings, run_id: &str, pid: u32) -> Result<(), CgroupError> {
    match settings.cgroup {
        CgroupMode::Delegated => Node::system()?.leaf(run_id)?.add_tree(pid),
        CgroupMode::NoCgroup => Ok(()),
    }
}

/// The stop of a child that did not end after `runner.cancel_grace` (4.19). With `delegated`,
/// `cgroup.kill` of the leaf. With `none`, `SIGKILL` to the process group and to each descendant
/// that the runner finds in `/proc`.
pub fn stop(settings: &HelperSettings, run_id: &str, child: &ProcessIdentity) -> Result<(), CgroupError> {
    match settings.cgroup {
        CgroupMode::Delegated => Node::system()?.leaf(run_id)?.kill(),
        CgroupMode::NoCgroup => {
            kill_tree(child);
            Ok(())
        }
    }
}

/// The end of a run (4.19): with `delegated`, kill each process of the leaf, also a process that
/// called `setsid` or forked two times, then remove the leaf. With `none`, nothing remains to
/// do: the stop did the work (7.11 item 59).
pub fn finish(settings: &HelperSettings, run_id: &str) -> Result<(), CgroupError> {
    match settings.cgroup {
        CgroupMode::Delegated => Node::system()?.leaf(run_id)?.remove(REMOVE_WAIT),
        CgroupMode::NoCgroup => Ok(()),
    }
}

/// The start check of the runner node (6.13): with `delegated`, the node can make a leaf with
/// the controllers `pids` and `memory`. The call also makes the base ready (see [`Node::prepare`]).
/// The error names the key `runner.cgroup`, the cause and the path.
pub fn check_node(settings: &HelperSettings) -> Result<(), CgroupError> {
    match settings.cgroup {
        CgroupMode::Delegated => Node::system()?.prepare(std::process::id()),
        CgroupMode::NoCgroup => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake cgroup tree in a folder: the base with its control files.
    fn fake_base(dir: &Path, controllers: &str) -> PathBuf {
        let base = dir.join("svc");
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("cgroup.controllers"), controllers).unwrap();
        fs::write(base.join("cgroup.subtree_control"), "").unwrap();
        base
    }

    #[test]
    fn the_cgroup_of_a_process_is_the_line_of_the_hierarchy_0() {
        assert_eq!(parse_proc_cgroup("0::/system.slice/pupitre.service\n"), Some("/system.slice/pupitre.service"));
        assert_eq!(parse_proc_cgroup("0::/a/b (deleted)\n"), Some("/a/b"));
        assert_eq!(parse_proc_cgroup("12:pids:/x\n0::/\n"), Some("/"));
        assert_eq!(parse_proc_cgroup("12:pids:/x\n"), None);
    }

    #[test]
    fn the_base_is_the_parent_of_main() {
        let dir = tempfile::tempdir().unwrap();
        let base = fake_base(dir.path(), "pids memory");
        fs::create_dir(base.join(MAIN_LEAF)).unwrap();
        let in_base = Node::from_proc(dir.path(), "0::/svc\n").unwrap();
        assert_eq!(in_base.base(), base);
        let in_main = Node::from_proc(dir.path(), "0::/svc/main\n").unwrap();
        assert_eq!(in_main.base(), base, "a restart finds the base again");
        let missing = Node::from_proc(dir.path(), "0::/other\n").unwrap_err();
        assert!(missing.cause.contains("expected the cgroup of the process"), "{missing}");
        assert!(Node::from_proc(dir.path(), "12:pids:/x\n").is_err());
    }

    #[test]
    fn the_check_names_a_missing_controller() {
        let dir = tempfile::tempdir().unwrap();
        let base = fake_base(dir.path(), "cpu pids\n");
        let node = Node::from_proc(dir.path(), "0::/svc\n").unwrap();
        let error = node.prepare(4242).unwrap_err();
        assert!(error.cause.contains("expected the controllers pids and memory"), "{error}");
        assert!(error.cause.contains("found \"cpu pids\""), "{error}");
        assert_eq!(error.path, Some(base.join("cgroup.controllers")));
        assert!(!base.join(MAIN_LEAF).exists(), "the check changes nothing before it passes the controllers");
    }

    #[test]
    fn the_check_without_a_control_file_names_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("svc");
        fs::create_dir_all(&base).unwrap();
        let node = Node::from_proc(dir.path(), "0::/svc\n").unwrap();
        let error = node.prepare(1).unwrap_err();
        assert!(error.cause.starts_with("expected a control file that the user can read, found:"), "{error}");
        assert_eq!(error.path, Some(base.join("cgroup.controllers")));
    }

    #[test]
    fn prepare_moves_the_process_and_turns_the_controllers_on() {
        let dir = tempfile::tempdir().unwrap();
        let base = fake_base(dir.path(), "cpu pids memory\n");
        let node = Node::from_proc(dir.path(), "0::/svc\n").unwrap();
        // The fake tree has no kernel: the test leaf needs its files, which the kernel makes.
        // The check fails on the first missing file, after the two steps that this test reads.
        let error = node.prepare(4242).unwrap_err();
        assert!(error.cause.contains("expected the file cgroup.procs in a leaf"), "{error}");
        assert_eq!(fs::read_to_string(base.join("main/cgroup.procs")).unwrap(), "4242");
        assert_eq!(fs::read_to_string(base.join("cgroup.subtree_control")).unwrap(), "+pids +memory");
        assert!(!base.join("check-4242").exists(), "the test leaf goes also after a failure");
    }

    #[test]
    fn prepare_writes_only_the_missing_controller() {
        let dir = tempfile::tempdir().unwrap();
        let base = fake_base(dir.path(), "pids memory\n");
        fs::write(base.join("cgroup.subtree_control"), "pids\n").unwrap();
        let node = Node::from_proc(dir.path(), "0::/svc/main\n");
        // The cgroup `main` does not exist: the error names the cgroup of the process.
        assert!(node.is_err());
        fs::create_dir(base.join(MAIN_LEAF)).unwrap();
        let node = Node::from_proc(dir.path(), "0::/svc/main\n").unwrap();
        let _ = node.prepare(7);
        assert_eq!(fs::read_to_string(base.join("cgroup.subtree_control")).unwrap(), "+memory");
        assert!(!base.join("main/cgroup.procs").exists(), "a process in main does not move");
    }

    #[test]
    fn a_leaf_has_the_bounds_of_4_19() {
        let dir = tempfile::tempdir().unwrap();
        let base = fake_base(dir.path(), "pids memory\n");
        let node = Node::from_proc(dir.path(), "0::/svc\n").unwrap();
        let leaf = node.leaf("018bcfe5-6801-7101-8101-010101010101").unwrap();
        assert_eq!(leaf.path(), base.join("run-018bcfe5-6801-7101-8101-010101010101"));
        // A real kernel makes `memory.swap.max` with the controller; the fake tree makes it here.
        fs::create_dir(leaf.path()).unwrap();
        fs::write(leaf.path().join("memory.swap.max"), "max").unwrap();
        leaf.create(1024, 4_294_967_296).unwrap();
        assert_eq!(fs::read_to_string(leaf.path().join("pids.max")).unwrap(), "1024");
        assert_eq!(fs::read_to_string(leaf.path().join("memory.max")).unwrap(), "4294967296");
        assert_eq!(fs::read_to_string(leaf.path().join("memory.swap.max")).unwrap(), "0");
        leaf.kill().unwrap();
        assert_eq!(fs::read_to_string(leaf.path().join("cgroup.kill")).unwrap(), "1");
        // A second call keeps the leaf and sets the bounds again.
        leaf.create(16, 268_435_456).unwrap();
        assert_eq!(fs::read_to_string(leaf.path().join("pids.max")).unwrap(), "16");
    }

    #[test]
    fn a_run_id_cannot_leave_the_base() {
        let dir = tempfile::tempdir().unwrap();
        fake_base(dir.path(), "pids memory\n");
        let node = Node::from_proc(dir.path(), "0::/svc\n").unwrap();
        for bad in ["", ".", "..", "a/b", "../x", "a\0b"] {
            assert!(node.leaf(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_leaf_with_no_process_goes_and_a_populated_leaf_stays() {
        let dir = tempfile::tempdir().unwrap();
        let base = fake_base(dir.path(), "pids memory\n");
        let node = Node::from_proc(dir.path(), "0::/svc\n").unwrap();
        for (name, events) in [("run-a", "populated 0\nfrozen 0\n"), ("run-b", "populated 1\nfrozen 0\n")] {
            fs::create_dir(base.join(name)).unwrap();
            fs::write(base.join(name).join("cgroup.events"), events).unwrap();
        }
        // Without files the fake folder can go with `remove_dir`: remove the events file as the kernel does.
        node.remove_empty_leaves();
        assert!(base.join("run-a").exists(), "the fake folder holds a file, so rmdir fails as on a busy leaf");
        fs::remove_file(base.join("run-a/cgroup.events")).unwrap();
        node.remove_empty_leaves();
        assert!(!base.join("run-a").exists());
        assert!(base.join("run-b").exists());
    }

    #[test]
    fn the_run_file_has_two_forms_and_no_other_member() {
        let delegated = RunIdentity::Delegated { leaf: "/sys/fs/cgroup/svc/run-1".into() };
        assert_eq!(
            String::from_utf8(delegated.to_file()).unwrap(),
            "{\n  \"leaf\": \"/sys/fs/cgroup/svc/run-1\",\n  \"mode\": \"delegated\"\n}\n"
        );
        assert_eq!(RunIdentity::from_file(&delegated.to_file()), Ok(delegated));
        assert_eq!(RunIdentity::from_file(&RunIdentity::NoCgroup.to_file()), Ok(RunIdentity::NoCgroup));
        for bad in [
            r#"{"mode": "none", "leaf": "/x"}"#,
            r#"{"mode": "delegated"}"#,
            r#"{"mode": "delegated", "leaf": "relative/path"}"#,
            r#"{"mode": "delegated", "leaf": "/x", "other": 1}"#,
            r#"{"mode": "other"}"#,
            r#"{"leaf": "/x"}"#,
            r#"[]"#,
            "not json",
        ] {
            assert!(RunIdentity::from_file(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn enter_with_a_leaf_writes_the_pid_into_it() {
        let dir = tempfile::tempdir().unwrap();
        let leaf = dir.path().join("leaf");
        fs::create_dir(&leaf).unwrap();
        fs::write(leaf.join("cgroup.procs"), "").unwrap();
        let identity = RunIdentity::Delegated { leaf: leaf.clone() };
        fs::write(dir.path().join(RUN_FILE), identity.to_file()).unwrap();
        enter(dir.path()).unwrap();
        assert_eq!(fs::read_to_string(leaf.join("cgroup.procs")).unwrap(), std::process::id().to_string());
        let error = enter(&dir.path().join("absent")).unwrap_err();
        assert!(error.cause.starts_with("expected a file that the process can read"), "{error}");
    }

    #[test]
    fn the_table_of_processes_gives_the_parent_the_state_and_the_start_time() {
        let text = "1234 (my (odd) name) S 77 1234 1234 0 -1 4194560 100 0 0 0 0 0 0 0 20 0 1 0 987654 1000 100 18446744073709551615 0 0 0 0 0 0 0 0 0 0 0 0 17 0 0 0 0 0 0";
        assert_eq!(parse_entry(1234, text), Some(Entry { pid: 1234, ppid: 77, start_time: 987_654, ended: false }));
        assert!(parse_entry(5, &text.replace(") S ", ") Z ")).unwrap().ended);
        assert_eq!(parse_entry(1, "1 (x) S 0"), None);
    }

    #[test]
    fn descendants_follow_the_parents_in_breadth_first_order() {
        let e = |pid, ppid| Entry { pid, ppid, start_time: 1, ended: false };
        let table = [e(1, 0), e(10, 1), e(11, 1), e(20, 10), e(30, 20), e(99, 98)];
        assert_eq!(descendants(&table, 10), vec![20, 30]);
        assert_eq!(descendants(&table, 1), vec![10, 11, 20, 30]);
        assert!(descendants(&table, 99).is_empty());
        // A loop in the table ends the search.
        let looped = [e(5, 6), e(6, 5)];
        assert_eq!(descendants(&looped, 5), vec![6]);
    }

    #[test]
    fn kill_tree_does_nothing_for_a_pid_that_is_not_the_child() {
        let (_, start) = read_stat(std::process::id()).unwrap();
        let id = ProcessIdentity { pid: std::process::id(), start_time: start + 1, boot_id: boot_id().unwrap() };
        assert_eq!(kill_tree(&id), 0, "a wrong start time");
        let id = ProcessIdentity { pid: std::process::id(), start_time: start, boot_id: "other".into() };
        assert_eq!(kill_tree(&id), 0, "another boot");
    }
}
