// SPDX-License-Identifier: MIT OR Apache-2.0
//! The real parts of a run (4.8 steps 3 to 9, `SystemParts`) in the loop of the runner node, with a
//! fake process control and with the fake `sandbox-exec` and helper that the plan tests use: two shell
//! scripts. The files of the volume are on a disk. A test with a real Ansible is
//! `tests/ansible/run.sh`.

mod executor_support;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use executor_support::*;
use pupitre_core::etag::sha256_hex;
use pupitre_core::folder::model::{FolderLimits, Layout, RelPath};
use pupitre_core::json::Json;
use pupitre_core::plan::outline::outline_bytes;
use pupitre_core::plan::testkit;
use pupitre_core::run::{RunReason, RunStatus, RunVarValue};
use pupitre_runner::PlanFailure;
use pupitre_runner::executor::{Copied, Failure, Options, Policy, RunCtx, RunParts, SystemParts, start_executor_with};
use pupitre_runner::process::SpawnSpec;
use pupitre_runner::seal::SealError;
use pupitre_runner::settings::Settings;
use pupitre_runner::vault::VaultPassword;
use pupitre_runner::{Stores, Wake};
use pupitre_store::store::{AnyFileStore, RunStore};
use pupitre_store::types::{SealKey, SealedInput};
use pupitre_store::volume::{VolumeFileStore, VolumeSettings};

/// `SystemParts` with the seal of a fake: the seal belongs to another part of the runner. Each other
/// step is the real one.
struct Real(SystemParts);

impl RunParts for Real {
    type Helpers = pupitre_runner::executor::broker::SshHelpers;

    fn new_seal_key(&self) -> SealKey {
        SealKey { key_id: "a".repeat(64), public_key: [7; 32] }
    }

    fn open_inputs(
        &self,
        _record: &pupitre_core::run::RunRecord,
        input: &SealedInput,
    ) -> Result<VaultPassword, SealError> {
        Ok(VaultPassword::from(input.sealed.clone()))
    }

    async fn write_copy(&self, ctx: &RunCtx<'_>) -> Result<Copied, Failure> {
        self.0.write_copy(ctx).await
    }

    async fn plan(&self, ctx: &RunCtx<'_>, copied: &Copied) -> Result<Vec<u8>, PlanFailure> {
        self.0.plan(ctx, copied).await
    }

    fn check_refused(&self, ctx: &RunCtx<'_>, copied: &Copied, plan: Option<&[u8]>) -> Result<(), Failure> {
        self.0.check_refused(ctx, copied, plan)
    }

    fn check_values(&self, ctx: &RunCtx<'_>, copied: &Copied, plan: Option<&[u8]>) -> Result<(), String> {
        self.0.check_values(ctx, copied, plan)
    }

    async fn prepare_child(&self, ctx: &RunCtx<'_>, vault: Option<&[u8]>) -> Result<SpawnSpec, Failure> {
        self.0.prepare_child(ctx, vault).await
    }

    async fn start_helpers(&self, ctx: &RunCtx<'_>) -> Result<Self::Helpers, Failure> {
        self.0.start_helpers(ctx).await
    }
}

const SITE: &str = "- hosts: all\n  tasks:\n    - name: Say\n      ansible.builtin.debug:\n        msg: hi\n";
const HOSTS: &str = "all:\n  hosts:\n    web-01:\n";
const BROKEN_ROLE: &str = "- name: [unclosed\n";

fn rp(text: &str) -> RelPath {
    RelPath::parse(text, 12).unwrap()
}

fn layout() -> Layout {
    Layout { inventories_dir: rp("inventories"), playbooks_dir: rp("playbooks"), excluded_dirs: vec![rp("scratch")] }
}

fn limits() -> FolderLimits {
    FolderLimits {
        max_volume_files: 100,
        max_volume_bytes: 1 << 20,
        max_file_bytes: 65_536,
        max_file_depth: 6,
        max_inventories: 10,
        max_hosts_per_inventory: 100,
        max_playbooks: 50,
        max_yaml_depth: 32,
    }
}

fn policy(max_forks: u32) -> Policy {
    Policy {
        analysis: pupitre_core::analysis::AnalysisConfig {
            modules: vec!["ansible.builtin.debug".to_string(), "ansible.builtin.copy".to_string()],
            lookups: Vec::new(),
            max_role_depth: 8,
            max_forks,
        },
        limits: limits(),
        layout: layout(),
        max_signatures_per_host: 7,
    }
}

/// 4.23, 6.14: the cap `limits.max_signatures_per_host` of the policy is the cap of the signer of each run.
/// No constructor has a default: real parts with no policy take the cap that the caller gives (R-R1A-6).
#[test]
fn p4_23_the_policy_gives_the_cap_of_signatures_to_the_signer() {
    assert_eq!(SystemParts::with_policy(policy(50)).max_signatures_per_host(), 7);
    assert_eq!(SystemParts::new(3).max_signatures_per_host(), 3);
}

/// A file store on a volume folder with these files.
fn volume(root: &Path, files: &[(&str, &str)]) -> Arc<AnyFileStore> {
    let volume = root.join("volume");
    for folder in [volume.clone(), volume.join("inventories"), volume.join("playbooks")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    for (path, text) in files {
        let target = volume.join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, text).unwrap();
    }
    let settings = VolumeSettings {
        path: volume,
        sqlite_path: root.join("state-files.sqlite"),
        layout: layout(),
        limits: limits(),
        history_keep: 5,
        read_only: false,
    };
    Arc::new(AnyFileStore::Volume(VolumeFileStore::open(&settings).unwrap()))
}

fn script(path: &Path, text: &str) -> PathBuf {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_path_buf()
}

/// The outline of the pair: the playbook and the hosts file, with the hashes of the real files.
fn outline_for(files: &[(&str, &str)]) -> Vec<u8> {
    let step = testkit::step("Say", "ansible.builtin.debug", "playbooks/site.yml", 4);
    let mut outline = testkit::outline(vec![testkit::play(1, "all", vec![step])], Vec::new());
    outline.files.clear();
    for (path, text) in files {
        outline.files.insert(rp(path), sha256_hex(text.as_bytes()));
    }
    outline_bytes(&outline)
}

/// The settings and the options of a node with a fake binary and a fake interpreter. The interpreter
/// copies `outline` to the file that the helper writes, or fails when `outline` is `None`.
fn parts_setup(root: &Path, outline: Option<&[u8]>) -> (Settings, Options) {
    let mut settings = settings(root, None);
    let python = match outline {
        Some(bytes) => {
            let file = root.join("outline.json");
            std::fs::write(&file, bytes).unwrap();
            format!("#!/bin/sh\ncp {} \"$5/plan.json\"\n", file.display())
        }
        None => "#!/bin/sh\nexit 3\n".to_string(),
    };
    settings.ansible_python = script(&root.join("fake-python.sh"), &python);
    let exe = script(&root.join("fake-exe.sh"), "#!/bin/sh\nshift 4\nexec \"$@\"\n");
    let mut options = options(root, pupitre_runner::executor::LogSink::Memory(Default::default()));
    options.own_binary = exe;
    (settings, options)
}

struct Fixture {
    _fx: VolumeFixture,
    stores: Stores,
    settings: Settings,
    options: Options,
    process: FakeProcess,
}

async fn fixture(files: &[(&str, &str)], outline: Option<&[u8]>) -> Fixture {
    let fx = VolumeFixture::new().await;
    let (settings, options) = parts_setup(fx.dir.path(), outline);
    for dir in ["shm", "work/runs", "secrets"] {
        std::fs::create_dir_all(fx.dir.path().join(dir)).unwrap();
    }
    let stores = Stores { files: volume(fx.dir.path(), files), runs: fx.runs().await };
    Fixture { _fx: fx, stores, settings, options, process: FakeProcess::new(Default::default()) }
}

impl Fixture {
    async fn run(
        &self,
        parts: SystemParts,
        change: impl FnOnce(&mut pupitre_core::run::RunRecord),
    ) -> pupitre_core::run::RunRecord {
        let record = create_run_with(self.stores.runs.as_ref(), 1, None, change).await;
        let handle = start_executor_with(
            self.settings.clone(),
            self.stores.clone(),
            Wake::new(),
            self.process.clone(),
            Real(parts),
            self.options.clone(),
        )
        .await
        .expect("the runner node starts");
        until("the run ends", || async {
            let status = self.stores.runs.get_run(&record.id).await.unwrap().status;
            status != RunStatus::Starting && status != RunStatus::Running
        })
        .await;
        handle.stop(std::time::Duration::from_secs(5)).await;
        self.stores.runs.get_run(&record.id).await.unwrap()
    }

    async fn output(&self, record: &pupitre_core::run::RunRecord) -> String {
        let chunk = self.stores.runs.read_output(&record.id, 0, 1 << 20).await.unwrap();
        String::from_utf8_lossy(&chunk.bytes).into_owned()
    }
}

const FILES: [(&str, &str); 4] = [
    ("playbooks/site.yml", SITE),
    ("inventories/production/hosts.yml", HOSTS),
    ("inventories/staging/hosts.yml", HOSTS),
    ("ansible.cfg", "[defaults]\nforks = 3\n"),
];

fn used() -> [(&'static str, &'static str); 2] {
    [("playbooks/site.yml", SITE), ("inventories/production/hosts.yml", HOSTS)]
}

/// 4.8 steps 3 to 5, 4.10, 4.17: the run copy has each file of the volume except the other
/// inventories, with the effective `ansible.cfg`. The manifest is written one time, and the run hash
/// is the hash of the manifest that the store holds. The plan is in the store.
#[tokio::test(flavor = "multi_thread")]
async fn p4_8_the_system_parts_write_the_copy_the_manifest_and_the_plan() {
    let outline = outline_for(&used());
    let fixture = fixture(&FILES, Some(&outline)).await;
    fixture.process.push(Script::passes());
    let done = fixture.run(SystemParts::with_policy(policy(50)), |_| {}).await;
    assert_eq!(done.status, RunStatus::Passed, "{} {:?}", fixture.output(&done).await, done.reason);
    let manifest = fixture.stores.runs.get_manifest(&done.id).await.unwrap();
    let text = String::from_utf8(manifest.clone()).unwrap();
    assert!(text.contains("playbooks/site.yml") && text.contains("inventories/production/hosts.yml"), "{text}");
    assert!(text.contains("\"ansible.cfg\""), "the effective file is in the manifest: {text}");
    assert!(!text.contains("staging"), "a file of another inventory is not in the copy: {text}");
    let hash = format!("sha256:{}", sha256_hex(&manifest));
    assert_eq!(done.run_hash.as_ref().map(|h| h.as_str().to_string()), Some(hash), "the hash is final at step 4");
    assert_eq!(fixture.stores.runs.get_plan(&done.id).await.unwrap(), outline);
    // The child starts with the own binary, `sandbox-exec` and the program of the run.
    let spawned = fixture.process.spawned();
    assert_eq!(spawned.len(), 1);
    assert_eq!(spawned[0].program, fixture.options.own_binary);
    assert_eq!(spawned[0].args.first().map(String::as_str), Some("sandbox-exec"));
}

/// 2.7, 4.8 step 5: a refused file that the plan does not use does not stop the run, and the run copy
/// has no refused file.
#[tokio::test(flavor = "multi_thread")]
async fn p2_7_a_refused_file_that_no_pair_uses_does_not_stop_the_run() {
    let outline = outline_for(&used());
    let mut files = FILES.to_vec();
    files.push(("roles/broken/tasks/main.yml", BROKEN_ROLE));
    let fixture = fixture(&files, Some(&outline)).await;
    fixture.process.push(Script::passes());
    let done = fixture.run(SystemParts::with_policy(policy(50)), |_| {}).await;
    assert_eq!(done.status, RunStatus::Passed, "{} {:?}", fixture.output(&done).await, done.reason);
    let manifest = String::from_utf8(fixture.stores.runs.get_manifest(&done.id).await.unwrap()).unwrap();
    assert!(!manifest.contains("broken"), "the copy lacks a refused file: {manifest}");
}

/// 2.7, 4.8 step 5: with no run plan, each refused file ends the run `file_refused`. The plan failed
/// here. The text names the file and the rule, and no child starts.
#[tokio::test(flavor = "multi_thread")]
async fn p2_7_without_a_plan_each_refused_file_ends_the_run() {
    let mut files = FILES.to_vec();
    files.push(("roles/broken/tasks/main.yml", BROKEN_ROLE));
    let fixture = fixture(&files, None).await;
    let done = fixture.run(SystemParts::with_policy(policy(50)), |_| {}).await;
    assert_eq!(done.status, RunStatus::Failed);
    assert_eq!(done.reason, Some(RunReason::FileRefused));
    assert!(fixture.output(&done).await.contains("roles/broken/tasks/main.yml"));
    assert!(fixture.process.spawned().is_empty());
}

/// 2.7, 10.20: a failed plan stops no run when no file is refused, and the run keeps the failed plan.
#[tokio::test(flavor = "multi_thread")]
async fn p2_7_a_failed_plan_stops_no_run_when_no_file_is_refused() {
    let fixture = fixture(&FILES, None).await;
    fixture.process.push(Script::passes());
    let done = fixture.run(SystemParts::with_policy(policy(50)), |_| {}).await;
    assert_eq!(done.status, RunStatus::Passed, "{} {:?}", fixture.output(&done).await, done.reason);
    // 10.20: the run keeps the failed plan, in its stored form.
    let stored = fixture.stores.runs.get_plan(&done.id).await.expect("the failed plan is in the store");
    let bounds = pupitre_core::plan::outline::OutlineBounds {
        max_bytes: 1 << 20,
        max_files: 2000,
        max_steps: 5000,
        max_uses_per_step: 256,
        max_file_depth: 12,
    };
    match pupitre_core::plan::outline::parse_stored_plan(&stored, &bounds) {
        Ok(pupitre_core::plan::outline::StoredPlan::Failed(failed)) => {
            assert_eq!(
                stored,
                pupitre_core::plan::outline::failed_plan_bytes(failed.reason, failed.limit.map(|l| l.key()))
            );
        }
        other => panic!("the stored plan is not a failed plan: {other:?}"),
    }
}

/// 4.8 step 3: `SystemParts::new` has no policy, so each run ends `file_refused`.
#[tokio::test(flavor = "multi_thread")]
async fn p4_8_a_node_with_no_policy_ends_each_run_file_refused() {
    let fixture = fixture(&FILES, None).await;
    let done = fixture.run(SystemParts::new(7), |_| {}).await;
    assert_eq!(done.reason, Some(RunReason::FileRefused));
    assert!(fixture.output(&done).await.contains("no policy"));
}

/// 4.12, 4.8 step 4: the `ansible.cfg` of the folder with a `forks` above `runner.forks` ends the run
/// `file_refused`. The limit of the analysis is high here, so the effective file is the cause.
#[tokio::test(flavor = "multi_thread")]
async fn p4_12_a_folder_config_that_the_effective_file_refuses_ends_the_run_file_refused() {
    let mut files = FILES.to_vec();
    files.retain(|(p, _)| *p != "ansible.cfg");
    files.push(("ansible.cfg", "[defaults]\nforks = 99\n"));
    let outline = outline_for(&used());
    let fixture = fixture(&files, Some(&outline)).await;
    let done = fixture.run(SystemParts::with_policy(policy(1000)), |_| {}).await;
    assert_eq!(done.reason, Some(RunReason::FileRefused));
    assert!(fixture.output(&done).await.contains("ansible.cfg"));
    assert!(fixture.process.spawned().is_empty());
}

/// 4.8 step 6, 10.12: a Run variable with a reserved name ends the run `invalid_values`. The text
/// names the variable and holds no value.
#[tokio::test(flavor = "multi_thread")]
async fn p10_12_a_reserved_name_ends_the_run_invalid_values() {
    let outline = outline_for(&used());
    let fixture = fixture(&FILES, Some(&outline)).await;
    let done = fixture
        .run(SystemParts::with_policy(policy(50)), |r| {
            r.vars.push(RunVarValue { name: "pupitre_secret".to_string(), value: Json::str("hunter2") });
        })
        .await;
    assert_eq!(done.reason, Some(RunReason::InvalidValues));
    let output = fixture.output(&done).await;
    assert!(output.contains("pupitre_secret"), "{output}");
    assert!(!output.contains("hunter2"), "{output}");
}

/// 10.12: a text with a template marker ends the run `invalid_values`.
#[tokio::test(flavor = "multi_thread")]
async fn p10_12_a_template_marker_ends_the_run_invalid_values() {
    let outline = outline_for(&used());
    let fixture = fixture(&FILES, Some(&outline)).await;
    let done = fixture
        .run(SystemParts::with_policy(policy(50)), |r| {
            r.vars.push(RunVarValue { name: "greeting".to_string(), value: Json::str("{{ lookup('env', 'HOME') }}") });
        })
        .await;
    assert_eq!(done.reason, Some(RunReason::InvalidValues));
    assert!(fixture.output(&done).await.contains("greeting"));
}

/// 4.14, 4.16, 4.21: `prepare_child` writes the files of the child and gives the command with the own
/// binary. The vault password goes to a private file with the mode 0400.
#[tokio::test(flavor = "multi_thread")]
async fn p4_14_prepare_child_writes_the_files_and_gives_the_command() {
    let fixture = fixture(&FILES, None).await;
    let record = create_run(fixture.stores.runs.as_ref(), 1, Some(b"vault-password")).await;
    let folders = pupitre_runner::child::RunFolders::of(&fixture.settings, &record.id.to_string());
    let fence = pupitre_store::types::Fence { holder: "node".to_string(), generation: 1 };
    let ctx = RunCtx {
        settings: &fixture.settings,
        record: &record,
        folders: &folders,
        files: fixture.stores.files.as_ref(),
        runs: &fixture.stores.runs,
        fence: &fence,
        log: &fixture.options.log,
        options: &fixture.options,
    };
    let spec = SystemParts::new(7).prepare_child(&ctx, Some(b"vault-password")).await.unwrap();
    assert_eq!(spec.program, fixture.options.own_binary);
    assert_eq!(spec.cwd, folders.copy());
    let plugin = folders.callback_plugins().join("pupitre_events.py");
    assert!(plugin.is_file());
    let secrets: Vec<_> = std::fs::read_dir(&folders.secrets).unwrap().map(|e| e.unwrap().path()).collect();
    let vault = secrets.iter().find(|p| std::fs::read(p).map(|b| b == b"vault-password").unwrap_or(false));
    let vault = vault.expect("a private file holds the vault password");
    assert_eq!(std::fs::metadata(vault).unwrap().permissions().mode() & 0o777, 0o600);
    // The failure of the step is `spawn_failed`: the private folder is a file.
    std::fs::remove_dir_all(&folders.secrets).unwrap();
    std::fs::write(&folders.secrets, b"x").unwrap();
    let failure: Failure = SystemParts::new(7).prepare_child(&ctx, None).await.unwrap_err();
    assert_eq!(failure.reason, RunReason::SpawnFailed);
}

/// 4.22: the start of the signer and the broker fails with `spawn_failed` and starts no process when the
/// run has no key or an SSH host has no address. The real start is the work of `tests/ci/broker-real.sh`.
#[tokio::test(flavor = "multi_thread")]
async fn p4_22_start_helpers_gives_spawn_failed_for_a_run_with_no_key_and_for_a_host_with_no_address() {
    let fixture = fixture(&FILES, None).await;
    let record = create_run(fixture.stores.runs.as_ref(), 1, None).await;
    let folders = pupitre_runner::child::RunFolders::of(&fixture.settings, &record.id.to_string());
    let fence = pupitre_store::types::Fence { holder: "node".to_string(), generation: 1 };
    async fn start(
        fixture: &Fixture,
        record: &pupitre_core::run::RunRecord,
        folders: &pupitre_runner::child::RunFolders,
        fence: &pupitre_store::types::Fence,
    ) -> Option<Failure> {
        let ctx = RunCtx {
            settings: &fixture.settings,
            record,
            folders,
            files: fixture.stores.files.as_ref(),
            runs: &fixture.stores.runs,
            fence,
            log: &fixture.options.log,
            options: &fixture.options,
        };
        SystemParts::new(7).start_helpers(&ctx).await.err()
    }
    // The record has no key.
    let failure = start(&fixture, &record, &folders, &fence).await.expect("no key");
    assert_eq!(failure.reason, RunReason::SpawnFailed);
    assert!(failure.lines[0].contains("no key"), "{failure:?}");
    // A key and a user, but the lock rows of the run have no address (the host is local).
    std::fs::create_dir_all(fixture.settings.known_hosts_file.parent().unwrap()).unwrap();
    std::fs::write(
        &fixture.settings.known_hosts_file,
        "web-01 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl\n",
    )
    .unwrap();
    let mut with_key = record.clone();
    with_key.key = Some(pupitre_core::run::RecordKey {
        key_type: pupitre_core::run::KeyType::Ed25519,
        public_key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJPijFwJ1n24q7RPsOrCMwaT4O+MAAqvFkMCpuqK8sLE".to_string(),
        fingerprint: "SHA256:x".to_string(),
        place: pupitre_core::run::Place::Page,
    });
    with_key.users.insert("web-01".to_string(), "deploy".to_string());
    let failure = start(&fixture, &with_key, &folders, &fence).await.expect("no address");
    assert_eq!(failure.reason, RunReason::SpawnFailed);
    assert!(failure.lines[0].contains("web-01") && failure.lines[0].contains("no address"), "{failure:?}");
    assert!(!folders.run.join("ssh.json").exists(), "no file and no process before the checks pass");
}

/// 4.37, 7.8: `start_executor_configured` runs the checks of 7.8 before it serves, as `start_executor`
/// does. The known hosts file of these settings does not exist, so the start stops with the key.
#[tokio::test(flavor = "multi_thread")]
async fn p4_37_start_executor_configured_runs_the_checks_of_7_8_before_it_serves() {
    let fixture = fixture(&FILES, None).await;
    let result = pupitre_runner::start_executor_configured(
        fixture.settings.clone(),
        fixture.stores.clone(),
        Wake::new(),
        policy(50),
        fixture.options.clone(),
    )
    .await;
    let Err(pupitre_runner::ExecutorError(text)) = result else { panic!("the start must stop") };
    assert!(text.starts_with("runner.known_hosts_file: "), "{text}");
}
