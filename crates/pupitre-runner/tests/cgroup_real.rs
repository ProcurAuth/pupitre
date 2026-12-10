// SPDX-License-Identifier: MIT OR Apache-2.0
//! The real tests of the delegated cgroup (4.19, 6.13, 7.11 item 59) with real processes and the real kernel.
//!
//! The tests of `runner.cgroup = "none"` need only `/proc` and `prctl`. They run in `scripts/check.sh`.
//!
//! The tests of `runner.cgroup = "delegated"` need a delegated cgroup subtree with the controllers
//! `pids` and `memory`, and a user that is not root. They carry `#[ignore]`, so a plain
//! `cargo test` does not run them. `tests/ci/cgroup-real.sh` runs them in a Docker container with
//! systemd as a service with `Delegate=yes`, as an operator runs Pupitre. A test of that group
//! fails, and never skips, when the kernel or the container gives no delegation.
//!
//! Two helpers play the part of the command `sandbox-exec`: the function
//! `helper_enter_exec` calls `cgroup::enter` as its first step, then replaces itself with the
//! program of the test, as the specification says for the child (4.17, 4.19).

mod executor_support;

use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use executor_support::{Node, VolumeFixture, create_run};
use pupitre_core::run::{RunReason, RunStatus};
use pupitre_runner::cgroup::{self, Node as CgroupNode, RunIdentity};
use pupitre_runner::executor::{Options, check_runner_node, start_executor_with};
use pupitre_runner::process::{
    Child, Exit, ProcessControl, ProcessIdentity, SpawnSpec, SystemChild, SystemProcess, read_stat,
};
use pupitre_runner::settings::{CgroupMode, Settings};

// The helpers.

/// The process that plays `sandbox-exec`: it enters the cgroup identity of the run, then it
/// replaces itself with the program. The variables name the run folder and the program. Without
/// them, the function does nothing, so a normal run of the test file passes it.
#[test]
#[ignore = "helper: the other tests start it with the variables PUPITRE_TEST_*"]
fn helper_enter_exec() {
    let (Ok(run), Ok(program)) = (std::env::var("PUPITRE_TEST_RUN_DIR"), std::env::var("PUPITRE_TEST_PROGRAM")) else {
        return;
    };
    if let Err(e) = cgroup::enter(Path::new(&run)) {
        eprintln!("enter failed: {e}");
        std::process::exit(120);
    }
    let error = std::process::Command::new(program)
        .env_remove("PUPITRE_TEST_RUN_DIR")
        .env_remove("PUPITRE_TEST_PROGRAM")
        .exec();
    eprintln!("exec failed: {error}");
    std::process::exit(121);
}

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A run id that is unique in the process and in the cgroup tree.
fn unique_run_id() -> String {
    format!("e7b-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst))
}

fn write_script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn read_pid(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn wait_until(what: &str, seconds: u64, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(seconds);
    while !f() {
        assert!(Instant::now() < end, "timeout while waiting for: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The pids that the script wrote in the files `p1`, `p2`, ... of a folder.
fn wait_pids(dir: &Path, count: usize) -> Vec<u32> {
    let names: Vec<String> = (1..=count).map(|n| format!("p{n}")).collect();
    wait_until("the script writes its pid files", 10, || names.iter().all(|n| read_pid(&dir.join(n)).is_some()));
    names.iter().map(|n| read_pid(&dir.join(n)).unwrap()).collect()
}

/// True when the process is gone or is a zombie that nobody reaped yet.
fn is_gone(pid: u32) -> bool {
    read_stat(pid).is_none_or(|(state, _)| matches!(state, 'Z' | 'X'))
}

fn all_gone(pids: &[u32]) {
    wait_until(&format!("the processes {pids:?} end"), 10, || pids.iter().all(|p| is_gone(*p)));
}

fn ppid_of(pid: u32) -> u32 {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let rest = &text[text.rfind(')').unwrap() + 2..];
    rest.split(' ').nth(1).unwrap().parse().unwrap()
}

/// The processes of the test script. Each line writes its own pid and replaces itself with `sleep`,
/// so the pid in the file is the pid of the process that lives.
///
/// - `p1`: two forks and `setsid`, so the process is an orphan of another session.
/// - `p2`: two forks.
/// - `p3`: a child.
/// - `p4`: a child with `setsid`.
fn leak_lines(dir: &Path) -> String {
    let d = dir.display();
    format!(
        "( setsid sh -c 'echo $$ > {d}/p1; exec sleep 300' & )\n\
         ( sh -c 'echo $$ > {d}/p2; exec sleep 300' & )\n\
         sh -c 'echo $$ > {d}/p3; exec sleep 300' &\n\
         setsid sh -c 'echo $$ > {d}/p4; exec sleep 300' &\n"
    )
}

/// Start a program as `sandbox-exec` does: through `helper_enter_exec`. The run folder holds
/// `cgroup.json` before.
fn spawn_through_helper(run_dir: &Path, program: &Path) -> SystemChild {
    let exe = std::env::current_exe().unwrap();
    let spec = SpawnSpec {
        program: exe,
        args: ["--exact", "helper_enter_exec", "--ignored", "--nocapture", "--test-threads=1"]
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        env: vec![
            ("PATH".into(), "/usr/bin:/bin".into()),
            ("PUPITRE_TEST_RUN_DIR".into(), run_dir.display().to_string()),
            ("PUPITRE_TEST_PROGRAM".into(), program.display().to_string()),
        ],
        cwd: run_dir.to_path_buf(),
        output: run_dir.join("output.log"),
        own_session: false,
    };
    SystemProcess.spawn(&spec).expect("start the helper")
}

fn settings_with(dir: &Path, mode: CgroupMode) -> Settings {
    let mut s = executor_support::settings(dir, None);
    s.cgroup = mode;
    s
}

fn identity_of(child: &SystemChild) -> ProcessIdentity {
    child.identity().clone()
}

// With `runner.cgroup = "none"` (4.19, 7.11 item 59).

/// 4.19: `PR_SET_CHILD_SUBREAPER` stays after `execve`. The helper sets the flag and replaces
/// itself with a shell. An orphan of the shell then has the shell as its parent, not `init`.
#[tokio::test(flavor = "multi_thread")]
async fn none_subreaper_stays_after_execve() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path();
    let script = work.join("child.sh");
    write_script(&script, &format!("{}sleep 300", leak_lines(work)));
    std::fs::write(work.join(cgroup::RUN_FILE), RunIdentity::NoCgroup.to_file()).unwrap();
    let mut child = spawn_through_helper(work, &script);
    let id = identity_of(&child);
    let pids = wait_pids(work, 4);
    // p1 and p2 lost their parent: the subreaper took them, and the subreaper is the shell after `exec`.
    for orphan in [pids[0], pids[1]] {
        wait_until("the orphan has its new parent", 5, || ppid_of(orphan) == id.pid);
    }
    assert!(cgroup::kill_tree(&id) >= 5, "the shell and four descendants");
    all_gone(&pids);
    assert!(matches!(child.wait().await, Ok(Exit::Signal(9))));
}

/// 4.19: with `none`, a stop ends the child and each descendant: two forks, `setsid`, and both.
/// The call that the runner makes after `SIGKILL` to the group finds them in `/proc`.
#[tokio::test(flavor = "multi_thread")]
async fn none_stop_kills_each_descendant() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path();
    let script = work.join("child.sh");
    write_script(&script, &format!("{}sleep 300", leak_lines(work)));
    std::fs::write(work.join(cgroup::RUN_FILE), RunIdentity::NoCgroup.to_file()).unwrap();
    let mut child = spawn_through_helper(work, &script);
    let id = identity_of(&child);
    let pids = wait_pids(work, 4);
    let settings = settings_with(work, CgroupMode::NoCgroup);
    cgroup::stop(&settings.helper(), "r1", &id).unwrap();
    all_gone(&pids);
    assert!(child.wait().await.is_ok());
    assert!(is_gone(id.pid));
}

/// 7.11 item 59: with `none`, a process that left the tree before the stop lives after it. Here
/// the child ends first, so the orphan goes to `init` and no pid of the tree leads to it.
#[tokio::test(flavor = "multi_thread")]
async fn none_a_process_that_leaves_the_tree_lives_on() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path();
    let script = work.join("child.sh");
    let d = work.display();
    write_script(&script, &format!("( setsid sh -c 'echo $$ > {d}/p1; exec sleep 300' & )\nsleep 0.3\nexit 0"));
    std::fs::write(work.join(cgroup::RUN_FILE), RunIdentity::NoCgroup.to_file()).unwrap();
    let mut child = spawn_through_helper(work, &script);
    let id = identity_of(&child);
    let pids = wait_pids(work, 1);
    assert!(matches!(child.wait().await, Ok(Exit::Code(0))));
    let settings = settings_with(work, CgroupMode::NoCgroup);
    cgroup::stop(&settings.helper(), "r1", &id).unwrap();
    cgroup::finish(&settings.helper(), "r1").unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(!is_gone(pids[0]), "the limit of 7.11 item 59: the process lives after the end of the run");
    // The test ends the process that it made.
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(i32::try_from(pids[0]).unwrap()).unwrap(),
        rustix::process::Signal::KILL,
    )
    .unwrap();
    all_gone(&pids);
}

/// The call of `begin` writes the run identity file for each mode (4.19).
#[test]
fn none_begin_writes_the_identity_file() {
    let dir = tempfile::tempdir().unwrap();
    let settings = settings_with(dir.path(), CgroupMode::NoCgroup);
    cgroup::begin(&settings.helper(), "r1", dir.path()).unwrap();
    let text = std::fs::read(dir.path().join(cgroup::RUN_FILE)).unwrap();
    assert_eq!(RunIdentity::from_file(&text), Ok(RunIdentity::NoCgroup));
    assert_eq!(std::fs::metadata(dir.path().join(cgroup::RUN_FILE)).unwrap().permissions().mode() & 0o777, 0o600);
}

/// A folder on `tmpfs` outside `/dev/shm` for `runner.secrets_dir` (6.15): the check refuses a folder below
/// `/dev/shm`. The first writable `tmpfs` mount gives it. The lab mounts `/tmp` as `tmpfs`.
fn tmpfs_outside_shm() -> tempfile::TempDir {
    let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap();
    for line in mounts.lines() {
        let mut parts = line.split(' ');
        let (_, Some(at), Some("tmpfs")) = (parts.next(), parts.next(), parts.next()) else { continue };
        if at.starts_with("/dev/shm") || at.starts_with("/run/credentials") {
            continue;
        }
        if let Ok(dir) = tempfile::Builder::new().prefix("pupitre-e7b-").tempdir_in(at) {
            return dir;
        }
    }
    panic!("no tmpfs mount that the user can write, outside /dev/shm");
}

/// The settings of a node that passes the checks of 7.8 with `runner.cgroup = "none"`.
struct Checked {
    settings: Settings,
}

fn checked_node(root: &Path, secrets: &Path) -> Checked {
    let mut settings = executor_support::settings(root, None);
    settings.secrets_dir = secrets.to_path_buf();
    std::fs::set_permissions(&settings.secrets_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::create_dir_all(settings.ansible_playbook.parent().unwrap()).unwrap();
    write_script(
        &settings.ansible_playbook,
        "echo 'ansible-playbook [core 2.20.11]'; echo '  python version = 3.11.2 (main) [GCC 12.2.0] (/usr/bin/python3)'",
    );
    std::fs::create_dir_all(settings.known_hosts_file.parent().unwrap()).unwrap();
    std::fs::write(
        &settings.known_hosts_file,
        "web-01 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl\n",
    )
    .unwrap();
    std::fs::create_dir_all(&settings.work_dir).unwrap();
    std::fs::set_permissions(&settings.work_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    Checked { settings }
}

// The runner loop with a real child (4.19, 4.27, 4.29, 4.30).

/// The stand-in of `sandbox-exec`: a wrapper that enters the run identity through `helper_enter_exec`
/// and starts the script of the test, with the pid files and the event `stats` of a small run.
fn write_executor_script(dir: &Path, trap_term: bool, tail: &str) -> std::path::PathBuf {
    let wrapper = dir.join("sandbox-exec-stand-in");
    let real = dir.join("real.sh");
    let stats = r#"{"v":1,"kind":"stats","hosts":{"web-01":{"changed":0,"failed":0,"ignored":0,"ok":1,"rescued":0,"skipped":0,"unreachable":0}}}"#;
    let trap = if trap_term { "trap '' TERM\n" } else { "" };
    write_script(&real, &format!("{trap}{leaks}echo '{stats}' >> events.jsonl\n{tail}", leaks = leak_lines(dir)));
    write_script(
        &wrapper,
        &format!(
            "PUPITRE_TEST_RUN_DIR=\"$PWD\" PUPITRE_TEST_PROGRAM={real} exec {exe} \
             --exact helper_enter_exec --ignored --nocapture --test-threads=1",
            real = real.display(),
            exe = std::env::current_exe().unwrap().display()
        ),
    );
    wrapper
}

/// Start a runner node with the real process control and the stand-in as its own binary.
async fn start_real(node: &mut Node, wrapper: &Path) {
    let mut options: Options = executor_support::options(&node.root, node.sink.clone());
    options.own_binary = wrapper.to_path_buf();
    options.timing.pump = Duration::from_millis(100);
    options.timing.probe = Duration::from_millis(100);
    *node.parts.program.lock().unwrap() = wrapper.to_path_buf();
    node.parts.set(|c| c.env = vec![("PATH".to_string(), "/usr/bin:/bin".to_string())]);
    let handle = start_executor_with(
        node.settings.clone(),
        node.stores.clone(),
        node.wake.clone(),
        SystemProcess,
        node.parts.clone(),
        options,
    )
    .await
    .unwrap();
    node.handle = Some(handle);
}

async fn real_node(dir: &Path, mode: CgroupMode, grace: Duration, timeout: Option<Duration>) -> (VolumeFixture, Node) {
    let fx = VolumeFixture::new().await;
    let runs = fx.runs().await;
    let mut node = Node::new(&dir.join("node"), runs, fx.files.clone(), None);
    node.settings.cgroup = mode;
    node.settings.cancel_grace = grace;
    if let Some(t) = timeout {
        node.settings.run_timeout = t;
    }
    (fx, node)
}

/// 4.19, 4.29: with `none`, a Stop of a child that ignores `SIGTERM` ends a descendant that called
/// `setsid` (the group kill does not reach it) after `runner.cancel_grace`.
#[tokio::test(flavor = "multi_thread")]
async fn none_executor_cancel_ends_a_setsid_descendant() {
    let dir = tempfile::tempdir().unwrap();
    let (_fx, mut node) = real_node(dir.path(), CgroupMode::NoCgroup, Duration::from_millis(300), None).await;
    let wrapper = write_executor_script(dir.path(), true, "while true; do sleep 1; done");
    let record = create_run(node.runs(), 1, None).await;
    start_real(&mut node, &wrapper).await;
    let pids = wait_pids(dir.path(), 4);
    use pupitre_store::store::RunStore;
    node.runs().request_stop(&record.id).await.unwrap();
    node.wake.wake();
    node.wait_status(&record.id, RunStatus::Canceled).await;
    all_gone(&pids);
    node.stop().await;
}

// With `runner.cgroup = "delegated"` (4.19, 6.13): the lab only.

/// The node of the lab: the test needs a user that is not root and a delegated subtree.
fn lab_node(dir: &Path) -> (Settings, CgroupNode) {
    assert_ne!(
        rustix::process::geteuid().as_raw(),
        0,
        "this test needs a user that is not root: run tests/ci/cgroup-real.sh"
    );
    let settings = settings_with(dir, CgroupMode::Delegated);
    cgroup::check_node(&settings.helper()).unwrap_or_else(|e| panic!("the lab gives no delegated subtree: {e}"));
    let node = CgroupNode::system().unwrap();
    let owner = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(node.base()).unwrap());
    assert_eq!(owner, rustix::process::geteuid().as_raw(), "the user owns the delegated subtree: it is rootless");
    (settings, node)
}

fn read_file(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn event(leaf: &Path, file: &str, key: &str) -> u64 {
    read_file(&leaf.join(file))
        .lines()
        .find_map(|l| l.strip_prefix(key).and_then(|r| r.trim().parse().ok()))
        .unwrap_or_else(|| panic!("no {key} in {file}"))
}

/// 6.13: a node with a delegated subtree passes the start check. The leaf has the controllers.
#[test]
#[ignore = "lab: needs a delegated cgroup subtree and a user that is not root"]
fn delegated_rootless_subtree_passes_the_start_check() {
    let dir = tempfile::tempdir().unwrap();
    let (settings, node) = lab_node(dir.path());
    let controllers = read_file(&node.base().join("cgroup.subtree_control"));
    assert!(controllers.contains("pids") && controllers.contains("memory"), "{controllers}");
    let leaf = node.leaf(&unique_run_id()).unwrap();
    leaf.create(settings.run_max_pids, settings.run_max_memory).unwrap();
    assert_eq!(read_file(&leaf.path().join("pids.max")).trim(), "1024");
    assert_eq!(read_file(&leaf.path().join("memory.max")).trim(), "4294967296");
    leaf.remove(Duration::from_secs(5)).unwrap();
    assert!(!leaf.path().exists());
    // The check also works a second time: Pupitre is in `main` now.
    cgroup::check_node(&settings.helper()).unwrap();
}

/// 6.13: the same check through `check_runner_node`, so the error shape is the one of the start.
#[test]
#[ignore = "lab: needs a delegated cgroup subtree and a user that is not root"]
fn delegated_check_runner_node_passes() {
    let dir = tempfile::tempdir().unwrap();
    let secrets = tmpfs_outside_shm();
    let mut node = checked_node(dir.path(), secrets.path());
    node.settings.cgroup = CgroupMode::Delegated;
    check_runner_node(&node.settings).unwrap();
}

/// 6.13, 8.12: a node with no delegation and `runner.cgroup = "delegated"` stops at start. The
/// error names the key, the cause and the path. The lab runs this test in a service with no `Delegate=yes`.
#[test]
#[ignore = "lab: needs a service with no delegation and a user that is not root"]
fn no_delegation_stops_the_start() {
    let dir = tempfile::tempdir().unwrap();
    assert_ne!(rustix::process::geteuid().as_raw(), 0, "this test needs a user that is not root");
    let secrets = tmpfs_outside_shm();
    let mut node = checked_node(dir.path(), secrets.path());
    // The same node passes with `none`.
    check_runner_node(&node.settings).unwrap();
    node.settings.cgroup = CgroupMode::Delegated;
    let error = match check_runner_node(&node.settings) {
        Err(pupitre_runner::ExecutorError(text)) => text,
        other => panic!("expected a failed check, found {other:?}"),
    };
    assert!(error.starts_with("runner.cgroup: expected a delegated cgroup subtree"), "{error}");
    assert!(error.contains("(path /sys/fs/cgroup/"), "{error}");
}

/// 4.19: a process that calls `setsid` or forks two times ends with its run. The child enters the
/// leaf as its first step (`enter`), so each descendant starts in the leaf.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lab: needs a delegated cgroup subtree and a user that is not root"]
async fn delegated_cgroup_kill_ends_setsid_and_double_fork() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path();
    let (settings, node) = lab_node(work);
    let run_id = unique_run_id();
    cgroup::begin(&settings.helper(), &run_id, work).unwrap();
    let leaf = node.leaf(&run_id).unwrap();
    let script = work.join("child.sh");
    write_script(&script, &format!("{}sleep 300", leak_lines(work)));
    let mut child = spawn_through_helper(work, &script);
    let id = identity_of(&child);
    let pids = wait_pids(work, 4);
    for pid in pids.iter().chain([&id.pid]) {
        assert!(leaf.is_member(*pid), "the process {pid} is in the leaf, as its parent");
    }
    assert!(leaf.populated());
    // The stop of the runner after the grace time.
    cgroup::stop(&settings.helper(), &run_id, &id).unwrap();
    all_gone(&pids);
    assert!(matches!(child.wait().await, Ok(Exit::Signal(9))));
    cgroup::finish(&settings.helper(), &run_id).unwrap();
    assert!(!leaf.path().exists(), "the leaf goes with the run");
}

/// 4.19: the runner moves a child that did not enter the leaf. The descendants that exist at
/// that time move too, and the descendants that fork later start in the leaf.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lab: needs a delegated cgroup subtree and a user that is not root"]
async fn delegated_place_moves_the_child_and_its_descendants() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path();
    let (settings, node) = lab_node(work);
    let run_id = unique_run_id();
    cgroup::begin(&settings.helper(), &run_id, work).unwrap();
    let leaf = node.leaf(&run_id).unwrap();
    let script = work.join("child.sh");
    let d = work.display();
    // `p3` is a child before the move. `p1` is an orphan after the move: the script waits for the file `go`.
    write_script(
        &script,
        &format!(
            "sh -c 'echo $$ > {d}/p3; exec sleep 300' &\n\
             while [ ! -e {d}/go ]; do sleep 0.05; done\n\
             ( setsid sh -c 'echo $$ > {d}/p1; exec sleep 300' & )\n\
             sleep 300"
        ),
    );
    let spec = SpawnSpec {
        program: script.clone(),
        args: Vec::new(),
        env: vec![("PATH".into(), "/usr/bin:/bin".into())],
        cwd: work.to_path_buf(),
        output: work.join("output.log"),
        own_session: false,
    };
    let mut child = SystemProcess.spawn(&spec).unwrap();
    let id = identity_of(&child);
    wait_until("the child before the move", 10, || read_pid(&work.join("p3")).is_some());
    assert!(!leaf.is_member(id.pid), "the child starts outside the leaf");
    cgroup::place(&settings.helper(), &run_id, id.pid).unwrap();
    assert!(leaf.is_member(id.pid));
    assert!(leaf.is_member(read_pid(&work.join("p3")).unwrap()), "a descendant that exists moves too");
    std::fs::write(work.join("go"), "").unwrap();
    let p1 = wait_pids(work, 1)[0];
    wait_until("the orphan is in the leaf", 5, || leaf.is_member(p1));
    cgroup::stop(&settings.helper(), &run_id, &id).unwrap();
    all_gone(&[p1, read_pid(&work.join("p3")).unwrap()]);
    assert!(child.wait().await.is_ok());
    cgroup::finish(&settings.helper(), &run_id).unwrap();
}

/// 4.19: `pids.max` applies. A script that starts 20 processes in a leaf with the bound 8 gets
/// refusals of `fork`, and the kernel counts them.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lab: needs a delegated cgroup subtree and a user that is not root"]
async fn delegated_pids_max_applies() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path();
    let (mut settings, node) = lab_node(work);
    settings.run_max_pids = 8;
    let run_id = unique_run_id();
    cgroup::begin(&settings.helper(), &run_id, work).unwrap();
    let leaf = node.leaf(&run_id).unwrap();
    assert_eq!(read_file(&leaf.path().join("pids.max")).trim(), "8");
    let script = work.join("child.sh");
    write_script(&script, "i=0\nwhile [ $i -lt 20 ]; do sleep 300 & i=$((i+1)); done 2>/dev/null\nsleep 300");
    let mut child = spawn_through_helper(work, &script);
    let id = identity_of(&child);
    wait_until("the kernel refuses a fork", 10, || event(leaf.path(), "pids.events", "max") > 0);
    let current: u64 = read_file(&leaf.path().join("pids.current")).trim().parse().unwrap();
    assert!(current <= 8, "pids.current = {current}");
    cgroup::stop(&settings.helper(), &run_id, &id).unwrap();
    assert!(child.wait().await.is_ok());
    cgroup::finish(&settings.helper(), &run_id).unwrap();
}

/// 4.19: `memory.max` applies. A process that takes 1 GiB in a leaf with the bound 256 MiB gets
/// `SIGKILL` from the kernel. The test needs `python3`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lab: needs a delegated cgroup subtree and a user that is not root"]
async fn delegated_memory_max_applies() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path();
    let (mut settings, node) = lab_node(work);
    settings.run_max_memory = 268_435_456;
    let run_id = unique_run_id();
    cgroup::begin(&settings.helper(), &run_id, work).unwrap();
    let leaf = node.leaf(&run_id).unwrap();
    assert_eq!(read_file(&leaf.path().join("memory.max")).trim(), "268435456");
    let script = work.join("child.sh");
    write_script(&script, "exec python3 -c \"b = b'x' * (1 << 30); print(len(b))\"");
    let mut child = spawn_through_helper(work, &script);
    let end = child.wait().await.expect("the child ends");
    assert_eq!(end, Exit::Signal(9), "the kernel ended the process that took the memory");
    assert!(event(leaf.path(), "memory.events", "oom_kill") >= 1);
    cgroup::finish(&settings.helper(), &run_id).unwrap();
}

/// 4.19 with the runner loop: a run that passes leaves no process, also not a process that called
/// `setsid` or forked two times. The record is `passed`, and the leaf is gone.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lab: needs a delegated cgroup subtree and a user that is not root"]
async fn delegated_executor_ends_each_process_with_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let (_fx, mut node) = real_node(dir.path(), CgroupMode::Delegated, Duration::from_millis(300), None).await;
    cgroup::check_node(&node.settings.helper()).unwrap_or_else(|e| panic!("the lab gives no delegated subtree: {e}"));
    let wrapper = write_executor_script(dir.path(), false, "sleep 1\nexit 0");
    let record = create_run(node.runs(), 1, None).await;
    start_real(&mut node, &wrapper).await;
    let pids = wait_pids(dir.path(), 4);
    let done = node.wait_status(&record.id, RunStatus::Passed).await;
    all_gone(&pids);
    assert!(done.reason.is_none());
    let folders = node.folders(&record.id);
    let identity = RunIdentity::from_file(&std::fs::read(folders.run.join(cgroup::RUN_FILE)).unwrap()).unwrap();
    let RunIdentity::Delegated { leaf } = identity else { panic!("the mode of the run is delegated") };
    assert!(!leaf.exists(), "the leaf of the run goes with the run: {}", leaf.display());
    node.stop().await;
}

/// 4.19, 4.29, 4.30 with the runner loop: a Stop and a timeout of a child that ignores `SIGTERM` end each
/// process of the run through `cgroup.kill`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lab: needs a delegated cgroup subtree and a user that is not root"]
async fn delegated_executor_cancel_and_timeout_end_each_process() {
    for timeout in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let limit = timeout.then_some(Duration::from_secs(2));
        let (_fx, mut node) = real_node(dir.path(), CgroupMode::Delegated, Duration::from_millis(300), limit).await;
        cgroup::check_node(&node.settings.helper())
            .unwrap_or_else(|e| panic!("the lab gives no delegated subtree: {e}"));
        let wrapper = write_executor_script(dir.path(), true, "while true; do sleep 1; done");
        let record = create_run(node.runs(), 1, None).await;
        start_real(&mut node, &wrapper).await;
        let pids = wait_pids(dir.path(), 4);
        if timeout {
            let done = node.wait_status(&record.id, RunStatus::Failed).await;
            assert_eq!(done.reason, Some(RunReason::Timeout));
        } else {
            use pupitre_store::store::RunStore;
            node.runs().request_stop(&record.id).await.unwrap();
            node.wake.wake();
            node.wait_status(&record.id, RunStatus::Canceled).await;
        }
        all_gone(&pids);
        node.stop().await;
    }
}

/// 4.22 socket rule 1 with `runner.cgroup = "delegated"`: the peer of a socket of run A MUST be in the leaf of run A.
/// The test makes two leaves. A process of leaf B that connects to the socket of run A is refused, and so is the test
/// process, which is in no leaf. A process of leaf A passes. The check is the one of `broker::session::serve`, which logs a
/// line with the reason `peer` for each refusal (`p8_12_a_process_of_another_run_gets_no_answer` of `broker_real.rs` reads it
/// with `runner.cgroup = "none"`).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "lab: needs a delegated cgroup subtree and a user that is not root"]
async fn delegated_the_socket_of_run_a_gives_no_answer_to_a_process_of_leaf_b() {
    use pupitre_runner::broker::peer::{PeerRule, check};
    use std::os::unix::net::{UnixListener, UnixStream};

    let dir = tempfile::tempdir().unwrap();
    let (work_a, work_b) = (dir.path().join("a"), dir.path().join("b"));
    std::fs::create_dir_all(&work_a).unwrap();
    std::fs::create_dir_all(&work_b).unwrap();
    let (settings, node) = lab_node(dir.path());
    let (run_a, run_b) = (unique_run_id(), unique_run_id());
    cgroup::begin(&settings.helper(), &run_a, &work_a).unwrap();
    cgroup::begin(&settings.helper(), &run_b, &work_b).unwrap();
    let (leaf_a, leaf_b) = (node.leaf(&run_a).unwrap(), node.leaf(&run_b).unwrap());
    let rule_a = PeerRule::Cgroup { leaf: leaf_a.path().to_path_buf() };
    let rule_b = PeerRule::Cgroup { leaf: leaf_b.path().to_path_buf() };

    // The socket of run A. A peer connects to it and waits.
    let socket = dir.path().join("run-a.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let python = settings.ansible_python.clone();
    let connect = |work: &Path, name: &str| {
        let script = work.join(format!("{name}.sh"));
        write_script(
            &script,
            &format!(
                "exec {} -c 'import socket, time; s = socket.socket(socket.AF_UNIX); s.connect(\"{}\"); time.sleep(300)'",
                python.display(),
                socket.display()
            ),
        );
        spawn_through_helper(work, &script)
    };

    // A process of leaf B.
    let mut peer_b = connect(&work_b, "peer");
    let (stream_b, _) = listener.accept().unwrap();
    assert!(leaf_b.is_member(identity_of(&peer_b).pid), "the peer starts in leaf B");
    let refused = check(&stream_b, &rule_a).expect_err("a process of leaf B gets no answer from the socket of run A");
    assert!(refused.0.contains("is not a process of the run"), "{refused}");
    assert!(check(&stream_b, &rule_b).is_ok(), "the same process passes the rule of its own leaf");

    // The test process is in no leaf of the two runs.
    let own = UnixStream::connect(&socket).unwrap();
    let (stream_own, _) = listener.accept().unwrap();
    assert!(check(&stream_own, &rule_a).is_err(), "the process of the runner node is not a process of run A");
    drop(own);

    // A process of leaf A passes.
    let mut peer_a = connect(&work_a, "peer");
    let (stream_a, _) = listener.accept().unwrap();
    assert!(leaf_a.is_member(identity_of(&peer_a).pid), "the peer starts in leaf A");
    assert_eq!(check(&stream_a, &rule_a), Ok(identity_of(&peer_a).pid));
    assert!(check(&stream_a, &rule_b).is_err(), "a process of leaf A gets no answer from the socket of run B");

    for (id, peer) in [(identity_of(&peer_a), &mut peer_a), (identity_of(&peer_b), &mut peer_b)] {
        let run = if leaf_a.is_member(id.pid) { &run_a } else { &run_b };
        cgroup::stop(&settings.helper(), run, &id).unwrap();
        let _ = peer.wait().await;
    }
    cgroup::finish(&settings.helper(), &run_a).unwrap();
    cgroup::finish(&settings.helper(), &run_b).unwrap();
}
