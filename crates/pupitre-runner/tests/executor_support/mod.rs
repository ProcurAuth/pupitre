// SPDX-License-Identifier: MIT OR Apache-2.0
//! The fixture of the tests of the runner loop (4.7 to 4.37): a SQLite store of the profile
//! `volume` or a PostgreSQL store, a fake process control, fake parts of a run and a memory log.

#![allow(dead_code)]

pub mod fake_parts;
pub mod fake_process;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pupitre_core::ids::RunId;
use pupitre_core::log_event::LogEvent;
use pupitre_core::run::{RunRecord, RunStatus};
use pupitre_runner::executor::{LogSink, MetricEvent, MetricsHook, Options, Timing, start_executor_with};
use pupitre_runner::settings::{CgroupMode, KexPolicy, SandboxMode, Settings};
use pupitre_runner::{RunnerHandle, Stores, Wake};
use pupitre_store::conformance::harness::{
    FileHarness, Profile, RunHarness, SECRET, holds, local_host, run_id, run_record,
};
use pupitre_store::store::{AnyRunStore, RunStore};
use pupitre_store::types::{SealedInput, StoreError};

pub use fake_parts::FakeParts;
#[allow(unused_imports)]
pub use fake_process::{FakeProcess, Script};

pub const OWN_BINARY: &str = "/test/pupitre";

/// The settings of a runner node whose folders are below `root`.
pub fn settings(root: &Path, lease_ttl: Option<Duration>) -> Settings {
    Settings {
        enabled: true,
        execute: true,
        allow_apply_in_open_mode: false,
        max_hosts: 100,
        max_parallel: 10,
        runs_keep: 10_000,
        work_dir: root.join("work"),
        secrets_dir: root.join("secrets"),
        ansible_playbook: root.join("bin/ansible-playbook"),
        ansible_python: "/usr/bin/python3".into(),
        path: "/usr/bin:/bin".into(),
        known_hosts_file: root.join("ssh/known_hosts"),
        run_timeout: Duration::from_secs(600),
        forks: 5,
        cancel_grace: Duration::from_millis(200),
        lease_ttl,
        input_ttl: lease_ttl.map(|_| Duration::from_secs(300)),
        max_log_bytes: 16 << 20,
        max_events: 100_000,
        max_event_bytes: 65_536,
        sandbox: SandboxMode::NoSandbox,
        sandbox_read_paths: Vec::new(),
        cgroup: CgroupMode::NoCgroup,
        run_max_pids: 1024,
        run_max_memory: 4_294_967_296,
        ssh_ports: vec![22],
        ssh_connect_timeout: Duration::from_secs(10),
        ssh_kex_policy: KexPolicy::Prefer,
        ssh_sign_timeout: Duration::from_secs(10),
        signer_lost_grace: Duration::from_secs(60),
        collections_paths: Vec::new(),
        key_types: Vec::new(),
        key_rsa_min_bits: None,
        stored_key_max_age: None,
        key_require_passphrase: false,
        key_min_kdf_rounds: 16,
        server_key_store: false,
        browser_key_store: false,
        plan: Default::default(),
    }
}

/// The options of the tests: short periods, a list of modules, a fake own binary.
pub fn options(root: &Path, log: LogSink) -> Options {
    Options {
        timing: Timing {
            pump: Duration::from_millis(20),
            probe: Duration::from_millis(20),
            poll: Duration::from_millis(30),
        },
        modules: vec!["ansible.builtin.copy".to_string(), "ansible.builtin.debug".to_string()],
        own_binary: PathBuf::from(OWN_BINARY),
        shm_dir: root.join("shm"),
        log,
        metrics: MetricsHook::default(),
        unprintable: None,
    }
}

/// Wait until a condition holds. A test never waits more than 10 seconds.
pub async fn until<F, Fut>(what: &str, mut f: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let end = Instant::now() + Duration::from_secs(10);
    while !f().await {
        assert!(Instant::now() < end, "timeout: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// One runner node on a store.
pub struct Node {
    pub root: PathBuf,
    pub settings: Settings,
    pub stores: Stores,
    pub wake: Wake,
    pub process: FakeProcess,
    pub parts: FakeParts,
    pub steps: Arc<Mutex<Vec<String>>>,
    pub log: Arc<Mutex<Vec<LogEvent>>>,
    pub sink: LogSink,
    /// The events that the runner node gave to its metrics hook (6.31).
    pub metrics: Arc<Mutex<Vec<MetricEvent>>>,
    pub handle: Option<RunnerHandle>,
}

impl Node {
    /// A node with its own folders below `root`, on a run store. `files` keeps the file store alive.
    pub fn new(
        root: &Path,
        runs: Arc<AnyRunStore>,
        files: Arc<pupitre_store::store::AnyFileStore>,
        ttl: Option<Duration>,
    ) -> Node {
        let steps = Arc::new(Mutex::new(Vec::new()));
        let (sink, log) = LogSink::memory();
        let parts = FakeParts::new(steps.clone(), PathBuf::from(OWN_BINARY));
        *parts.runs.lock().unwrap() = Some(runs.clone());
        for dir in ["shm", "work/runs", "secrets"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        Node {
            root: root.to_path_buf(),
            settings: settings(root, ttl),
            stores: Stores { files, runs },
            wake: Wake::new(),
            process: FakeProcess::new(steps.clone()),
            parts,
            steps,
            log,
            sink,
            metrics: Arc::new(Mutex::new(Vec::new())),
            handle: None,
        }
    }

    pub fn runs(&self) -> &AnyRunStore {
        &self.stores.runs
    }

    pub async fn start(&mut self) {
        let handle = start_executor_with(
            self.settings.clone(),
            self.stores.clone(),
            self.wake.clone(),
            self.process.clone(),
            self.parts.clone(),
            {
                let seen = self.metrics.clone();
                let mut options = options(&self.root, self.sink.clone());
                options.metrics = MetricsHook::new(move |event| seen.lock().unwrap().push(event));
                options
            },
        )
        .await
        .expect("the runner node starts");
        self.handle = Some(handle);
    }

    pub async fn stop(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.stop(Duration::from_secs(5)).await;
        }
    }

    pub fn steps(&self) -> Vec<String> {
        self.steps.lock().unwrap().clone()
    }

    pub fn log(&self) -> Vec<LogEvent> {
        self.log.lock().unwrap().clone()
    }

    pub fn metrics(&self) -> Vec<MetricEvent> {
        self.metrics.lock().unwrap().clone()
    }

    /// Write the node id before the start, so a test can make runs of this node.
    pub fn seed_node_id(&self) -> String {
        let id = "018bcfe5-6801-4101-8101-010101010101".to_string();
        std::fs::write(self.settings.work_dir.join("node-id"), format!("{id}\n")).unwrap();
        id
    }

    /// Move a run to `running` as a node that died left it, with a pid file for a process.
    pub async fn leave_running(
        &self,
        id: &RunId,
        node: &str,
        identity: Option<&pupitre_runner::process::ProcessIdentity>,
    ) {
        let mut record = self.runs().get_run(id).await.unwrap();
        record.node = Some(node.to_string());
        let from = record.status;
        record.status = RunStatus::Running;
        record.started_at = Some(pupitre_core::time::UtcMillis(pupitre_core::time::UtcMillis::now().0 - 5_000));
        self.runs().update_run(from, &record, None).await.unwrap();
        let folders = self.folders(id);
        std::fs::create_dir_all(&folders.run).unwrap();
        std::fs::create_dir_all(&folders.secrets).unwrap();
        std::fs::write(folders.secrets.join("vault-pass"), b"vault-password").unwrap();
        if let Some(identity) = identity {
            write_pid(&folders.run.join("pid"), identity);
        }
    }

    pub fn node_id(&self) -> String {
        std::fs::read_to_string(self.settings.work_dir.join("node-id")).unwrap().trim().to_string()
    }

    pub async fn run(&self, id: &RunId) -> RunRecord {
        self.runs().get_run(id).await.unwrap()
    }

    pub async fn output(&self, id: &RunId) -> String {
        let chunk = self.runs().read_output(id, 0, 1 << 20).await.unwrap();
        String::from_utf8_lossy(&chunk.bytes).into_owned()
    }

    pub async fn events(&self, id: &RunId) -> Vec<String> {
        self.runs()
            .read_events(id, 0, 1000)
            .await
            .unwrap()
            .into_iter()
            .map(|e| String::from_utf8_lossy(&e.line).into_owned())
            .collect()
    }

    /// Wait until a run has a status.
    pub async fn wait_status(&self, id: &RunId, status: RunStatus) -> RunRecord {
        until(&format!("run {id} reaches {status:?}"), || async { self.run(id).await.status == status }).await;
        self.run(id).await
    }

    pub fn folders(&self, id: &RunId) -> pupitre_runner::child::RunFolders {
        pupitre_runner::child::RunFolders::of(&self.settings, &id.to_string())
    }
}

/// A store of the profile `volume`, with the file store, kept alive.
pub struct VolumeFixture {
    pub dir: tempfile::TempDir,
    pub harness: RunHarness,
    pub files: Arc<pupitre_store::store::AnyFileStore>,
}

impl VolumeFixture {
    pub async fn new() -> VolumeFixture {
        let dir = tempfile::tempdir().unwrap();
        let harness = RunHarness::open(Profile::Volume).await;
        // The fake parts never read a file, so the folder of the file store can go with the harness.
        let files = Arc::new(FileHarness::open(Profile::Volume).await.store);
        VolumeFixture { dir, harness, files }
    }

    /// A second store on the same state, for a node.
    pub async fn runs(&self) -> Arc<AnyRunStore> {
        Arc::new(self.harness.reopen(&SECRET).await.unwrap())
    }
}

/// Create a run in the store: the run record `n` with local hosts, and sealed inputs when given.
pub async fn create_run(store: &AnyRunStore, n: u64, vault: Option<&[u8]>) -> RunRecord {
    let mut record = run_record(n, &["web-01"]);
    record.vault = vault.is_some();
    let inputs = vault.map(|v| SealedInput { key_id: "k".repeat(64), sealed: v.to_vec() });
    store
        .create_run(&record, &holds(false, vec![local_host("web-01")], 100), inputs.as_ref())
        .await
        .expect("the run is created");
    record
}

/// Create a run as `create_run`, after a change of the record.
pub async fn create_run_with(
    store: &AnyRunStore,
    n: u64,
    vault: Option<&[u8]>,
    change: impl FnOnce(&mut RunRecord),
) -> RunRecord {
    let mut record = run_record(n, &["web-01"]);
    record.vault = vault.is_some();
    change(&mut record);
    let inputs = vault.map(|v| SealedInput { key_id: "k".repeat(64), sealed: v.to_vec() });
    store
        .create_run(&record, &holds(false, vec![local_host("web-01")], 100), inputs.as_ref())
        .await
        .expect("the run is created");
    record
}

/// Write the file of the pinned host keys with one line for each host.
pub fn pin_hosts(root: &Path, hosts: &[&str]) {
    let mut text = String::new();
    for host in hosts {
        text.push_str(&format!(
            "{host} ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl\n"
        ));
    }
    std::fs::create_dir_all(root.join("ssh")).unwrap();
    std::fs::write(root.join("ssh/known_hosts"), text).unwrap();
}

/// Write a pid file (4.21).
pub fn write_pid(path: &Path, identity: &pupitre_runner::process::ProcessIdentity) {
    let text = format!(
        r#"{{"boot_id":"{}","phase":"main","pid":{},"start_time":{}}}"#,
        identity.boot_id, identity.pid, identity.start_time
    );
    std::fs::write(path, text).unwrap();
}

pub fn id(n: u64) -> RunId {
    run_id(n)
}

pub fn is_event(list: &[LogEvent], name: &str) -> bool {
    list.iter().any(|e| e.name() == name)
}

pub fn count_events(list: &[LogEvent], name: &str) -> usize {
    list.iter().filter(|e| e.name() == name).count()
}

#[allow(unused)]
fn _use(_: StoreError) {}
