// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the server side of the plan (10.3, 10.4, 10.20). They use a fake binary and a fake
//! interpreter: two shell scripts that stand in for `sandbox-exec` and for the helper. A test with
//! a real Ansible is `tests/plan/run.sh`.

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pupitre_core::folder::model::{FileClass, FileEntry, FileMap, InventoryName, Layout, RelPath};
use pupitre_core::plan::outline::outline_bytes;
use pupitre_core::plan::testkit;

use super::*;
use crate::settings::{CgroupMode, KexPolicy, PlanLimits, SandboxMode};

fn settings(work: &Path, interpreter: &Path) -> Settings {
    Settings {
        enabled: true,
        execute: true,
        allow_apply_in_open_mode: false,
        max_hosts: 1000,
        max_parallel: 1,
        runs_keep: 10_000,
        work_dir: work.to_path_buf(),
        secrets_dir: work.join("secrets"),
        ansible_playbook: "/usr/bin/ansible-playbook".into(),
        ansible_python: interpreter.to_path_buf(),
        path: "/usr/local/bin:/usr/bin:/bin".into(),
        known_hosts_file: "/etc/pupitre/ssh/known_hosts".into(),
        run_timeout: Duration::from_secs(7200),
        forks: 5,
        cancel_grace: Duration::from_secs(30),
        lease_ttl: None,
        input_ttl: None,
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
        ssh_sign_timeout: Duration::from_secs(60),
        signer_lost_grace: Duration::from_secs(600),
        collections_paths: Vec::new(),
        key_types: vec![pupitre_core::run::KeyType::Ed25519],
        key_rsa_min_bits: None,
        stored_key_max_age: None,
        key_require_passphrase: true,
        key_min_kdf_rounds: 16,
        server_key_store: false,
        browser_key_store: false,
        plan: PlanLimits { timeout: Duration::from_secs(20), ..PlanLimits::default() },
    }
}

fn rel(text: &str) -> RelPath {
    RelPath::parse(text, 16).unwrap()
}

fn files() -> FileMap {
    let layout = Layout {
        inventories_dir: rel("inventories"),
        playbooks_dir: rel("playbooks"),
        excluded_dirs: vec![rel("scratch")],
    };
    let mut map = FileMap::new(layout);
    let mut add = |path: &str, text: String, class: FileClass| {
        map.insert(FileEntry::new(rel(path), text.into_bytes(), class));
    };
    add("playbooks/site.yml", testkit::file_text("playbooks/site.yml"), FileClass::Playbook);
    add("inventories/production/hosts.yml", "all: {}\n".to_string(), FileClass::Inventory);
    add("roles/app/tasks/main.yml", testkit::file_text("roles/app/tasks/main.yml"), FileClass::Role);
    add("scratch/notes.yml", "x: 1\n".to_string(), FileClass::Other);
    add("ansible.cfg", "[defaults]\nforks = 99\nroles_path = /elsewhere\ncallbacks_enabled = other\ngathering = explicit\ncowpath = /usr/bin/perl\nplaybook_vars_root = bottom\n[ssh_connection]\npipelining = True\n".to_string(), FileClass::AnsibleCfg);
    map
}

fn inventory() -> InventoryName {
    // A name of 2.1 that the folder `inventories/production` gives.
    InventoryName::parse("production").unwrap()
}

/// A shell script that stands in for the binary: `sandbox-exec --rules <file> -- <program> <args>`
/// becomes the call of the program.
fn fake_exe(dir: &Path) -> PathBuf {
    let path = dir.join("fake-exe.sh");
    script(&path, "#!/bin/sh\nshift 4\nexec \"$@\"\n");
    path
}

fn script(path: &Path, text: &str) -> PathBuf {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_path_buf()
}

/// A fake interpreter. `body` is shell text. `$4` is the folder `out` (the arguments are `-I -B <helper> <input> <out>`).
fn interpreter(dir: &Path, body: &str) -> PathBuf {
    script(&dir.join("fake-python.sh"), &format!("#!/bin/sh\nout=\"$5\"\n{body}\n"))
}

async fn run(dir: &Path, body: &str, edit: impl FnOnce(&mut Settings)) -> Result<Outline, PlanFailure> {
    let mut s = settings(&dir.join("work"), &interpreter(dir, body));
    edit(&mut s);
    run_helper(&SystemProcess, &fake_exe(dir), &s.helper(), &files(), &inventory(), &rel("playbooks/site.yml"), &[])
        .await
}

/// A script body that writes `bytes` as the outline.
fn writes(bytes: &[u8]) -> String {
    let path = std::env::temp_dir().join(format!("pupitre-plan-test-{}-{}", std::process::id(), fresh_name()));
    std::fs::write(&path, bytes).unwrap();
    format!("cp {} \"$out/plan.json\"", path.display())
}

fn outline_for_files() -> Outline {
    // The copy of the test: the playbook, the inventory and the file of a role.
    let step = testkit::step("Run", "ansible.builtin.debug", "roles/app/tasks/main.yml", 1);
    let mut outline = testkit::outline(vec![testkit::play(1, "all", vec![step])], Vec::new());
    outline.files.clear();
    for entry in files().iter() {
        if !entry.path.as_str().starts_with("scratch/") && entry.class != FileClass::AnsibleCfg {
            outline.files.insert(entry.path.clone(), entry.etag.to_hex());
        }
    }
    outline
}

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn is_failure(result: Result<Outline, PlanFailure>, reason: PlanFailReason, limit: Option<&'static str>) {
    match result {
        Err(f) => assert_eq!((f.reason, f.limit), (reason, limit)),
        Ok(_) => panic!("expected the failure {reason:?}"),
    }
}

fn no_plan_folder_stays(dir: &Path) {
    let parent = dir.join("work/plans");
    let left: Vec<_> =
        std::fs::read_dir(&parent).map(|d| d.map(|e| e.unwrap().file_name()).collect()).unwrap_or_default();
    assert!(left.is_empty(), "plan folders stay: {left:?}");
}

/// 10.20: a helper that writes a good outline gives the outline. The folder goes away.
#[tokio::test]
async fn p10_20_a_good_outline() {
    let dir = tmp();
    let outline = outline_for_files();
    let result = run(dir.path(), &writes(&outline_bytes(&outline)), |_| {}).await;
    assert_eq!(result.unwrap(), outline);
    no_plan_folder_stays(dir.path());
}

/// 10.3: the helper gets the arguments of the specification, a session of its own, the 8 variables,
/// and the files of the plan folder with the right content. The fake interpreter writes what it sees.
#[tokio::test]
async fn p10_3_what_the_helper_sees() {
    let dir = tmp();
    let seen = dir.path().join("seen");
    let body = format!(
        "mkdir -p {seen}\nprintf '%s\\n' \"$@\" > {seen}/args\nenv | sort > {seen}/env\n\
         cp \"$4\" {seen}/input.json\ncp \"$3\" {seen}/helper.py\ncp \"$ANSIBLE_CONFIG\" {seen}/ansible.cfg\n\
         ls -A \"$(dirname \"$3\")/../copy\" > {seen}/copy.list\nls -A \"$(dirname \"$3\")\" > {seen}/plan.list\n\
         stat -c %a \"$(dirname \"$3\")\" > {seen}/mode\ncp {seen}/args \"$out/plan.json\"",
        seen = seen.display()
    );
    let result = run(dir.path(), &body, |_| {}).await;
    // The helper wrote no outline: the reader refuses it, and the files are still to read.
    is_failure(result, PlanFailReason::InvalidOutput, None);
    let args = std::fs::read_to_string(seen.join("args")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert_eq!(&args[..2], ["-I", "-B"]);
    assert!(
        args[2].ends_with("/plan/pupitre_plan.py")
            && args[3].ends_with("/plan/input.json")
            && args[4].ends_with("/plan/out")
    );
    let env = std::fs::read_to_string(seen.join("env")).unwrap();
    let names: Vec<&str> = env
        .lines()
        .filter_map(|l| l.split('=').next())
        .filter(|n| !matches!(*n, "PWD" | "SHLVL" | "_" | "OLDPWD"))
        .collect();
    assert_eq!(
        names,
        ["ANSIBLE_CONFIG", "ANSIBLE_LOCAL_TEMP", "HOME", "LANG", "LC_ALL", "PATH", "PYTHONDONTWRITEBYTECODE", "TMPDIR"]
    );
    assert!(!env.contains("PUPITRE_EVENTS"));
    assert_eq!(std::fs::read_to_string(seen.join("helper.py")).unwrap(), HELPER);
    let input = std::fs::read_to_string(seen.join("input.json")).unwrap();
    let input = HelperInput::parse(input.as_bytes()).unwrap();
    assert_eq!(input.playbook, "copy/playbooks/site.yml");
    assert_eq!(input.inventory, "copy/inventories/production/hosts.yml");
    assert_eq!((input.limits.max_steps, input.limits.max_uses_per_step), (5000, 256));
    assert!(input.hosts.is_empty() && input.values.is_empty());
    // The copy holds the volume without the excluded folder.
    let copy = std::fs::read_to_string(seen.join("copy.list")).unwrap();
    assert_eq!(copy.lines().collect::<Vec<_>>(), ["ansible.cfg", "inventories", "playbooks", "roles"]);
    assert_eq!(std::fs::read_to_string(seen.join("mode")).unwrap().trim(), "700");
}

/// 10.3: the `ansible.cfg` of the helper has the permitted options of the folder file and the forced options that
/// name a path or a plugin. It has no callback, no key, no vault password file and no SSH setting.
#[tokio::test]
async fn p10_3_the_ansible_cfg_of_the_helper() {
    let dir = tmp();
    let seen = dir.path().join("cfg");
    let body = format!("cp \"$ANSIBLE_CONFIG\" {}", seen.display());
    let _ = run(dir.path(), &body, |_| {}).await;
    let text = std::fs::read_to_string(&seen).unwrap();
    // The options of the folder file stay, and a forced option wins over the row of the folder file.
    assert!(text.contains("gathering = explicit"), "{text}");
    // An option that is neither forced nor permitted (4.12) never reaches the file of the helper.
    for gone in ["cowpath", "playbook_vars_root", "/usr/bin/perl"] {
        assert!(!text.contains(gone), "{gone} in {text}");
    }
    assert!(text.contains("/copy/roles\n") && !text.contains("/elsewhere"), "{text}");
    assert!(
        text.contains("retry_files_enabled = False") && text.contains("collections_scan_sys_path = False"),
        "{text}"
    );
    assert!(
        text.contains("vars_plugins_enabled = host_group_vars") && text.contains("enable_plugins = yaml\n"),
        "{text}"
    );
    for forbidden in [
        "callbacks_enabled",
        "callback_plugins",
        "vault_password_file",
        "private_key_file",
        "ssh_",
        "pipelining",
        "forks",
        "[ssh_connection]",
        "transport",
        "host_key_checking",
        "log_path",
    ] {
        assert!(!text.contains(forbidden), "{forbidden} in {text}");
    }
}

/// 10.20: a helper that does not end in `runner.plan.timeout` is killed, with its process group. The reason is `timeout`.
#[tokio::test]
async fn p10_20_a_timeout() {
    let dir = tmp();
    let pid_file = dir.path().join("pid");
    let body = format!("echo $$ > {}\nexec sleep 300", pid_file.display());
    let started = std::time::Instant::now();
    let result = run(dir.path(), &body, |s| s.plan.timeout = Duration::from_millis(500)).await;
    is_failure(result, PlanFailReason::Timeout, None);
    assert!(started.elapsed() < Duration::from_secs(15));
    let pid: u32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
    // The process is gone: no entry in /proc, or a zombie that waits for its parent.
    let state = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok();
    assert!(state.is_none_or(|s| s.contains(") Z ")), "the helper still runs");
    no_plan_folder_stays(dir.path());
}

/// 10.4, 10.20: the exit codes give the reasons.
#[tokio::test]
async fn p10_20_the_exit_codes() {
    let cases: [(u8, PlanFailReason, Option<&'static str>); 10] = [
        (2, PlanFailReason::HelperError, None),
        (3, PlanFailReason::Memory, None),
        (4, PlanFailReason::Limit, Some("runner.plan.max_bytes")),
        (5, PlanFailReason::Limit, Some("runner.plan.max_files")),
        (6, PlanFailReason::Limit, Some("runner.plan.max_steps")),
        (7, PlanFailReason::UnsupportedAnsible, None),
        (125, PlanFailReason::SandboxFailed, None),
        (126, PlanFailReason::SpawnFailed, None),
        (127, PlanFailReason::SpawnFailed, None),
        (1, PlanFailReason::HelperError, None),
    ];
    for (code, reason, limit) in cases {
        let dir = tmp();
        let result = run(dir.path(), &format!("exit {code}"), |_| {}).await;
        is_failure(result, reason, limit);
        no_plan_folder_stays(dir.path());
    }
}

/// 10.20: a signal that ends the helper (a crash) gives `helper_error`.
#[tokio::test]
async fn p10_20_a_crash() {
    let dir = tmp();
    let result = run(dir.path(), "kill -SEGV $$", |_| {}).await;
    is_failure(result, PlanFailReason::HelperError, None);
}

/// 10.20: an interpreter that cannot start gives `spawn_failed`. So does a volume with no hosts file.
#[tokio::test]
async fn p10_20_spawn_failed() {
    let dir = tmp();
    let mut s = settings(&dir.path().join("work"), &dir.path().join("no-such-python"));
    let exe = fake_exe(dir.path());
    // The interpreter does not exist: `sandbox-exec` ends with the code 127.
    let result =
        run_helper(&SystemProcess, &exe, &s.helper(), &files(), &inventory(), &rel("playbooks/site.yml"), &[]).await;
    is_failure(result, PlanFailReason::SpawnFailed, None);
    // A binary that does not exist: the process cannot start.
    s.ansible_python = dir.path().join("python");
    let result = run_helper(
        &SystemProcess,
        &dir.path().join("no-such-exe"),
        &s.helper(),
        &files(),
        &inventory(),
        &rel("playbooks/site.yml"),
        &[],
    )
    .await;
    is_failure(result, PlanFailReason::SpawnFailed, None);
    // No hosts file for the inventory.
    let other = InventoryName::parse("staging").unwrap();
    let result = run_helper(&SystemProcess, &exe, &s.helper(), &files(), &other, &rel("playbooks/site.yml"), &[]).await;
    is_failure(result, PlanFailReason::SpawnFailed, None);
    // A folder `work` that is a file: the plan folder cannot be written.
    std::fs::write(dir.path().join("blocked"), b"x").unwrap();
    s.work_dir = dir.path().join("blocked");
    let result =
        run_helper(&SystemProcess, &exe, &s.helper(), &files(), &inventory(), &rel("playbooks/site.yml"), &[]).await;
    is_failure(result, PlanFailReason::SpawnFailed, None);
}

/// 10.4: an output above `max_bytes` is the limit, from the size of the file and not from its text.
#[tokio::test]
async fn p10_4_an_output_over_the_limit() {
    let dir = tmp();
    let bytes = outline_bytes(&outline_for_files());
    let result = run(dir.path(), &writes(&bytes), |s| s.plan.max_bytes = bytes.len() as u64 - 1).await;
    is_failure(result, PlanFailReason::Limit, Some("runner.plan.max_bytes"));
    let dir = tmp();
    let result = run(dir.path(), &writes(&bytes), |s| s.plan.max_bytes = bytes.len() as u64).await;
    assert!(result.is_ok());
    let dir = tmp();
    let result = run(dir.path(), "head -c 100000 /dev/zero > \"$out/plan.json\"", |s| s.plan.max_bytes = 1000).await;
    is_failure(result, PlanFailReason::Limit, Some("runner.plan.max_bytes"));
}

/// 10.4: the counts of 10.23 in the output give the limit, and a form error gives `invalid_output`.
#[tokio::test]
async fn p10_4_the_checks_of_the_output() {
    let bytes = outline_bytes(&outline_for_files());
    let dir = tmp();
    let result = run(dir.path(), &writes(&bytes), |s| s.plan.max_files = 1).await;
    is_failure(result, PlanFailReason::Limit, Some("runner.plan.max_files"));
    let dir = tmp();
    let result = run(dir.path(), &writes(&bytes), |s| s.plan.max_steps = 0).await;
    is_failure(result, PlanFailReason::Limit, Some("runner.plan.max_steps"));
    // The step of the test has no use, so the bound 0 of the uses is no limit.
    let dir = tmp();
    assert!(run(dir.path(), &writes(&bytes), |s| s.plan.max_uses_per_step = 0).await.is_ok());
    for body in ["echo '{}' > \"$out/plan.json\"", "printf 'not json' > \"$out/plan.json\"", ":"] {
        let dir = tmp();
        is_failure(run(dir.path(), body, |_| {}).await, PlanFailReason::InvalidOutput, None);
    }
}

/// 10.4: `out` holds `plan.json` and no other entry. The file is a regular file and not a link.
#[tokio::test]
async fn p10_4_the_folder_out() {
    let bytes = outline_bytes(&outline_for_files());
    let good = writes(&bytes);
    let cases = [
        format!("{good}\ntouch \"$out/other\""),
        format!("{good}\nmkdir \"$out/dir\""),
        "ln -s /etc/hostname \"$out/plan.json\"".to_string(),
        "mkfifo \"$out/plan.json\"".to_string(),
        "mkdir \"$out/plan.json\"".to_string(),
        format!("{good}\nmv \"$out/plan.json\" \"$out/plan.json.old\""),
    ];
    for body in cases {
        let dir = tmp();
        is_failure(run(dir.path(), &body, |_| {}).await, PlanFailReason::InvalidOutput, None);
    }
}

/// 10.4 steps 3 and 4: an outline with a path or a hash that the copy does not hold is `invalid_output`.
#[tokio::test]
async fn p10_4_the_outline_must_match_the_copy() {
    let mut other_hash = outline_for_files();
    *other_hash.files.get_mut(&rel("playbooks/site.yml")).unwrap() = "c".repeat(64);
    let mut other_path = outline_for_files();
    other_path.files.insert(rel("playbooks/none.yml"), "d".repeat(64));
    let mut excluded = outline_for_files();
    excluded.files.insert(rel("scratch/notes.yml"), files().get(&rel("scratch/notes.yml")).unwrap().etag.to_hex());
    for outline in [other_hash, other_path, excluded] {
        let dir = tmp();
        let result = run(dir.path(), &writes(&outline_bytes(&outline)), |_| {}).await;
        is_failure(result, PlanFailReason::InvalidOutput, None);
    }
}

/// 6.30, 10.20: the event of a failed plan.
#[test]
fn p10_20_the_event() {
    let run = RunId::parse("0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42").unwrap();
    let event =
        plan_failed_event(run, &PlanFailure { reason: PlanFailReason::Limit, limit: Some("runner.plan.max_files") });
    assert_eq!(
        event,
        LogEvent::PlanFailed { run: Some(run), reason: "limit".into(), limit: Some("runner.plan.max_files".into()) }
    );
    let event = plan_failed_event(run, &fail(PlanFailReason::Timeout));
    assert_eq!(event, LogEvent::PlanFailed { run: Some(run), reason: "timeout".into(), limit: None });
}

/// 10.9: the function of the key is in the helper and in the plugin with the same bytes.
#[test]
fn p10_9_the_two_copies_of_the_key_are_the_same_bytes() {
    let key = include_str!("step_key.py");
    assert!(HELPER.contains(key), "the helper holds the text of step_key.py");
    assert!(EVENTS_PLUGIN.contains(key), "the plugin holds the text of step_key.py");
    assert!(!HELPER.contains("goes here at build time") && !EVENTS_PLUGIN.contains("goes here at build time"));
    assert_eq!(HELPER.matches("def pupitre_step_key(").count(), 1);
    assert_eq!(EVENTS_PLUGIN.matches("def pupitre_step_key(").count(), 1);
}

/// 10.3: a stale plan folder goes away at the start.
#[test]
fn p10_3_stale_folders_are_removed() {
    let dir = tmp();
    let s = settings(&dir.path().join("work"), Path::new("/usr/bin/python3"));
    remove_stale_plans(&s).unwrap();
    let stale = PlanFolder::of(&s.helper(), "old");
    std::fs::create_dir_all(stale.out()).unwrap();
    std::fs::write(stale.out().join("x"), b"x").unwrap();
    std::os::unix::fs::symlink("/etc", stale.root.join("link")).unwrap();
    remove_stale_plans(&s).unwrap();
    assert!(!stale.root.exists());
    assert!(Path::new("/etc/hostname").exists() || Path::new("/etc").exists());
}

/// 4.21, 10.3: a plan on demand has its own leaf. `prepare` writes `<plan>/cgroup.json` and
/// `<plan>/sandbox.json` before the helper starts, and the leaf name has the form `plan-<name>`.
#[tokio::test]
async fn p4_21_the_plan_on_demand_writes_its_cgroup_file_before_the_helper() {
    let dir = tmp();
    let seen = dir.path().join("seen");
    let body = format!(
        "mkdir -p {seen}\nroot=\"$(dirname \"$(dirname \"$3\")\")\"\n\
         cp \"$root/cgroup.json\" {seen}/cgroup.json\ncp \"$root/sandbox.json\" {seen}/sandbox.json",
        seen = seen.display()
    );
    let _ = run(dir.path(), &body, |_| {}).await;
    let cgroup = std::fs::read_to_string(seen.join("cgroup.json")).unwrap();
    assert!(cgroup.contains("\"mode\": \"none\""), "the file of the cgroup names the mode: {cgroup}");
    assert!(seen.join("sandbox.json").is_file(), "the rules of the sandbox exist before the helper");
    no_plan_folder_stays(dir.path());
    let folder = PlanFolder::of(&settings(&dir.path().join("work"), Path::new("/x")).helper(), "abc");
    assert_eq!(plan_leaf_id(&folder), "plan-abc");
}

/// 4.21: a prepared plan folder holds `cgroup.json`, and the guard removes the folder.
#[test]
fn p4_21_prepare_writes_the_cgroup_file_and_the_guard_removes_the_folder() {
    let dir = tmp();
    let s = settings(&dir.path().join("work"), Path::new("/usr/bin/python3"));
    let (folder, guard, leaf) =
        prepare(&s.helper(), &files(), &inventory(), &rel("playbooks/site.yml"), &[]).map_err(|f| f.reason).unwrap();
    assert!(folder.root.join("cgroup.json").is_file());
    assert!(folder.rules().is_file());
    assert_eq!(leaf, plan_leaf_id(&folder));
    drop(guard);
    assert!(!folder.root.exists());
}

/// A run for the tests of the run mode: the run folder has the copy and the folders of a run.
fn run_folders(dir: &Path) -> RunFolders {
    let folders = RunFolders { run: dir.join("work/runs/r1"), secrets: dir.join("secrets/r1") };
    std::fs::create_dir_all(folders.run.join("copy")).unwrap();
    std::fs::create_dir_all(folders.run.join("empty")).unwrap();
    std::fs::write(folders.run.join("manifest.json"), b"{}").unwrap();
    folders
}

async fn run_in_run(dir: &Path, body: &str, refused: &[&str]) -> (Result<Outline, PlanFailure>, RunFolders) {
    let s = settings(&dir.join("work"), &interpreter(dir, body));
    let folders = run_folders(dir);
    let files = files();
    let refused: BTreeSet<String> = refused.iter().map(|p| (*p).to_string()).collect();
    let playbook = rel("playbooks/site.yml");
    let inventory_path = rel("inventories/production/hosts.yml");
    let hosts = vec!["web-01".to_string()];
    let exe = fake_exe(dir);
    let helper = s.helper();
    let run = RunPlan {
        exe: &exe,
        settings: &helper,
        folders: &folders,
        run_id: "r1",
        files: &files,
        refused: &refused,
        inventory_path: &inventory_path,
        playbook: &playbook,
        hosts: &hosts,
    };
    (run_helper_in_run(&SystemProcess, &run).await, folders)
}

/// 4.8 step 5, 10.3: in a run the helper uses the run folder as its plan folder. It reads the copy of
/// the run, it gets the selected hosts, and `<run>/plan` goes away when it ends. The copy, the
/// manifest and the other files of the run stay.
#[tokio::test]
async fn p4_8_the_helper_of_a_run_uses_the_run_folder() {
    let dir = tmp();
    let seen = dir.path().join("seen");
    let outline = outline_for_files();
    let out_file = dir.path().join("outline.json");
    std::fs::write(&out_file, outline_bytes(&outline)).unwrap();
    let body = format!(
        "mkdir -p {seen}\nroot=\"$(dirname \"$(dirname \"$3\")\")\"\ncp \"$4\" {seen}/input.json\n\
         echo \"$root\" > {seen}/root\nls -A \"$root\" | sort > {seen}/run.list\ncp {out} \"$out/plan.json\"",
        seen = seen.display(),
        out = out_file.display()
    );
    let (result, folders) = run_in_run(dir.path(), &body, &[]).await;
    assert_eq!(result.unwrap(), outline);
    let root = std::fs::read_to_string(seen.join("root")).unwrap();
    assert_eq!(Path::new(root.trim()), folders.run);
    let input = std::fs::read_to_string(seen.join("input.json")).unwrap();
    let input = HelperInput::parse(input.as_bytes()).unwrap();
    assert_eq!(input.hosts, ["web-01"]);
    let list = std::fs::read_to_string(seen.join("run.list")).unwrap();
    assert!(list.lines().any(|l| l == "copy") && list.lines().any(|l| l == "plan"), "{list}");
    assert!(!folders.run.join("plan").exists(), "the folder plan goes away");
    assert!(folders.run.join("copy").is_dir() && folders.run.join("manifest.json").is_file());
}

/// 2.7, 10.4: in a run, an outline that names a refused file is not valid. The copy of the run lacks the
/// file, so the plan fails `invalid_output` and the run goes on to the check of the refused files.
#[tokio::test]
async fn p2_7_the_outline_of_a_run_names_no_refused_file() {
    let dir = tmp();
    let outline = outline_for_files();
    let out_file = dir.path().join("outline.json");
    std::fs::write(&out_file, outline_bytes(&outline)).unwrap();
    let body = format!("cp {} \"$out/plan.json\"", out_file.display());
    let (result, folders) = run_in_run(dir.path(), &body, &["roles/app/tasks/main.yml"]).await;
    is_failure(result, PlanFailReason::InvalidOutput, None);
    assert!(!folders.run.join("plan").exists());
}
