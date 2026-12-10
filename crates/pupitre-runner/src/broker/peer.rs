// SPDX-License-Identifier: MIT OR Apache-2.0
//! The peer rule of a socket of the broker (4.22 socket rule 1).
//!
//! A peer of a socket MUST be a process of the run. The broker takes a pidfd of the peer from the
//! socket with `SO_PEERPIDFD` (Linux 6.5 or later): the pidfd names the process that connected,
//! so a pid that the kernel gives again cannot take its place. The broker reads the pid of the
//! pidfd in `/proc/self/fdinfo`, checks the process, and reads the pid of the pidfd again. The
//! pid of a pidfd is `-1` once the kernel released the process, and the kernel gives a pid again
//! only after that. So two equal reads around the check prove that the check read the peer.
//!
//! - With `runner.cgroup = "delegated"`, the peer MUST be in the leaf cgroup of the run (4.19).
//! - With `none`, the peer MUST descend from the child of the run. Each process of `sandbox-exec`
//!   sets `PR_SET_CHILD_SUBREAPER`, so an orphan of the run stays below the child.

use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::path::{Path, PathBuf};

use crate::cgroup;
use crate::process::ProcessIdentity;

/// The most steps of the walk up the parents of a peer.
const MAX_DEPTH: usize = 4096;

/// The rule of the peers of one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerRule {
    /// `delegated`: the peer is in this leaf cgroup.
    Cgroup {
        /// The folder of the leaf below `/sys/fs/cgroup`.
        leaf: PathBuf,
    },
    /// `none`: the peer descends from the child of the run.
    Descendant {
        /// The child of the main phase.
        child: ProcessIdentity,
    },
}

/// Why a peer gets no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerRefused(pub String);

impl std::fmt::Display for PeerRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The pidfd of the peer of a connected Unix socket (`SO_PEERPIDFD`).
pub fn peer_pidfd(socket: &impl AsFd) -> Result<OwnedFd, PeerRefused> {
    nix::sys::socket::getsockopt(socket, nix::sys::socket::sockopt::PeerPidfd)
        .map_err(|e| PeerRefused(format!("SO_PEERPIDFD failed: {e}")))
}

/// The pid of a pidfd, from `/proc/self/fdinfo`. `None` when the process is released.
pub fn pid_of_pidfd(pidfd: &OwnedFd) -> Option<u32> {
    let text = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", pidfd.as_raw_fd())).ok()?;
    let value = text.lines().find_map(|l| l.strip_prefix("Pid:"))?.trim();
    value.parse::<i64>().ok().filter(|p| *p > 0).and_then(|p| u32::try_from(p).ok())
}

/// The cgroup of a process, as a folder below the mount of cgroup v2.
fn cgroup_of(pid: u32) -> Option<PathBuf> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    let path = cgroup::parse_proc_cgroup(&text)?;
    Some(Path::new(cgroup::MOUNT).join(path.trim_start_matches('/')))
}

/// True when `pid` descends from the child: the walk up the parents meets the pid of the child
/// with its start time.
fn descends(pid: u32, child: &ProcessIdentity) -> bool {
    walk(pid, child).0
}

/// The walk up the parents of a process, and its count of steps. Each process of the tree of the
/// child started at the start of the child or later, so the walk stops at the first older
/// process. A parent never starts after its child: such a parent is a pid that the kernel gave
/// again, and the walk stops there too.
fn walk(pid: u32, child: &ProcessIdentity) -> (bool, usize) {
    let mut current = pid;
    let mut below: Option<u64> = None;
    for step in 1..=MAX_DEPTH {
        let Ok(text) = std::fs::read_to_string(format!("/proc/{current}/stat")) else { return (false, step) };
        let Some(entry) = cgroup::parse_entry(current, &text) else { return (false, step) };
        if current == child.pid {
            return (entry.start_time == child.start_time, step);
        }
        if entry.start_time < child.start_time || below.is_some_and(|b| entry.start_time > b) || entry.ppid <= 1 {
            return (false, step);
        }
        below = Some(entry.start_time);
        current = entry.ppid;
    }
    (false, MAX_DEPTH)
}

/// Check the peer of a socket against the rule of the run.
pub fn check(socket: &impl AsFd, rule: &PeerRule) -> Result<u32, PeerRefused> {
    let pidfd = peer_pidfd(socket)?;
    check_pidfd(&pidfd, rule)
}

/// Check the process of a pidfd against the rule of the run. The answer is its pid.
pub fn check_pidfd(pidfd: &OwnedFd, rule: &PeerRule) -> Result<u32, PeerRefused> {
    let before = pid_of_pidfd(pidfd).ok_or_else(|| PeerRefused("the peer process is gone".to_string()))?;
    let ok = match rule {
        PeerRule::Cgroup { leaf } => cgroup_of(before).is_some_and(|c| c == *leaf),
        PeerRule::Descendant { child } => descends(before, child),
    };
    let after = pid_of_pidfd(pidfd);
    if after != Some(before) {
        return Err(PeerRefused("the peer process ended during the check".to_string()));
    }
    if ok { Ok(before) } else { Err(PeerRefused(format!("the process {before} is not a process of the run"))) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::{UnixListener, UnixStream};

    fn this_process() -> ProcessIdentity {
        let pid = std::process::id();
        let (_, start_time) = crate::process::read_stat(pid).unwrap();
        ProcessIdentity { pid, start_time, boot_id: String::new() }
    }

    /// SO_PEERPIDFD names this process for a socket pair. The kernel of the lab must have it
    /// (Linux 6.5 or later); a kernel without it refuses each peer, which fails this test.
    #[test]
    fn the_peer_of_a_socket_pair_is_this_process_and_descends_from_it() {
        let (a, _b) = UnixStream::pair().unwrap();
        let pidfd = peer_pidfd(&a).unwrap();
        assert_eq!(pid_of_pidfd(&pidfd), Some(std::process::id()));
        assert_eq!(check(&a, &PeerRule::Descendant { child: this_process() }), Ok(std::process::id()));
    }

    #[test]
    fn a_child_process_descends_and_another_start_time_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s");
        let listener = UnixListener::bind(&path).unwrap();
        // A child that connects and waits: it descends from this process. The child is this
        // test binary, which runs the helper below.
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "broker::peer::tests::helper_connect_and_wait", "--nocapture"])
            .env("PUPITRE_PEER_SOCKET", &path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let (stream, _) = listener.accept().unwrap();
        assert!(check(&stream, &PeerRule::Descendant { child: this_process() }).is_ok());
        let mut wrong = this_process();
        wrong.start_time += 1;
        assert!(check(&stream, &PeerRule::Descendant { child: wrong }).is_err());
        // The child is not an ancestor of itself in another identity: a process that is not the child.
        let other = ProcessIdentity { pid: 1, start_time: 0, boot_id: String::new() };
        assert!(check(&stream, &PeerRule::Descendant { child: other }).is_err());
        // A leaf that the process is not in.
        assert!(check(&stream, &PeerRule::Cgroup { leaf: "/sys/fs/cgroup/run-none".into() }).is_err());
        // A pidfd taken while the peer lives keeps naming that process only: after its end the
        // pid of the pidfd is -1, so a new process with the same pid cannot pass (rule 1).
        let held = peer_pidfd(&stream).unwrap();
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(pid_of_pidfd(&held), None);
        let refused = check_pidfd(&held, &PeerRule::Descendant { child: this_process() }).unwrap_err();
        assert!(refused.0.contains("gone"), "{refused}");
        // The peer is gone: the kernel gives no pidfd of a released process (EINVAL on Linux
        // 6.12), so the check refuses it.
        assert!(check(&stream, &PeerRule::Descendant { child: this_process() }).is_err());
    }

    /// The walk stops at the first process that started before the child: this process is older
    /// than its own child, so the walk from it ends after one step.
    #[test]
    fn the_walk_stops_at_a_process_older_than_the_child() {
        let mut younger = std::process::Command::new("sleep").arg("5").spawn().unwrap();
        let pid = younger.id();
        let (_, start_time) = crate::process::read_stat(pid).unwrap();
        let child = ProcessIdentity { pid, start_time, boot_id: String::new() };
        assert_eq!(walk(pid, &child), (true, 1));
        // The start time has the unit of one clock tick (10 ms). The test process and the spawned `sleep` can start in
        // the same tick, and the walk must not stop at an equal start time: a real child can start in the tick of its
        // parent. So the older process is made by a child that starts one tick after this process, not by the clock.
        let (_, own_start) = crate::process::read_stat(std::process::id()).unwrap();
        let later_child = ProcessIdentity { pid, start_time: own_start + 1, boot_id: String::new() };
        assert_eq!(walk(std::process::id(), &later_child), (false, 1));
        let _ = younger.kill();
        let _ = younger.wait();
    }

    /// The helper of `a_child_process_descends_and_another_start_time_does_not`: it connects to the
    /// socket and waits.
    #[test]
    #[ignore = "a helper process of a_child_process_descends_and_another_start_time_does_not"]
    fn helper_connect_and_wait() {
        let Some(path) = std::env::var_os("PUPITRE_PEER_SOCKET") else { return };
        let _s = UnixStream::connect(path).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(10));
    }

    /// The leaf rule reads the cgroup of the process: this process is in its own cgroup.
    #[test]
    fn the_cgroup_rule_compares_the_leaf() {
        let (a, _b) = UnixStream::pair().unwrap();
        let own = cgroup_of(std::process::id()).unwrap();
        assert_eq!(check(&a, &PeerRule::Cgroup { leaf: own.clone() }), Ok(std::process::id()));
        assert!(check(&a, &PeerRule::Cgroup { leaf: own.join("child") }).is_err());
    }
}
