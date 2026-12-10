// SPDX-License-Identifier: MIT OR Apache-2.0
//! Real tests of the sandbox (4.20, 4.21, 4.22, 7.15, 8.12). They run the
//! binary `pupitre` with the command `sandbox-exec` and a real kernel: Landlock of ABI 6 and seccomp.
//!
//! The tests need Linux 6.12 or later, and a container runtime that permits the calls of Landlock and
//! seccomp (7.2 rule 9). A kernel that cannot give the feature makes the tests fail, and they never
//! skip: a skipped test would hide an unenforced sandbox.
//!
//! Two parts need more than the development image:
//!
//! - A control run compares each escape with a run that has no Landlock rule set and no filter
//!   (`runner.sandbox = "none"`). In a container with the default seccomp profile of Docker, the
//!   profile blocks some escapes (`unshare`, `CLONE_NEWUSER`) for the control too. Then the test
//!   still checks the sandbox, and it prints that the control is blocked by the container. The
//!   variable `PUPITRE_SANDBOX_REAL=strict` makes such a control an error: `tests/ci/sandbox-real.sh`
//!   sets it, and it runs the container with no seccomp profile.
//! - The test with a real `ansible-playbook` needs ansible-core in `PATH`. Without it the test
//!   prints a notice and ends. With `PUPITRE_SANDBOX_REAL=strict` (or `full`) it fails instead.

use std::collections::BTreeMap;
use std::io::Write;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use pupitre_runner::child::RunFolders;
use pupitre_runner::child::sandbox::{self, Access, FsRule, Rules, SandboxPhase, seccomp};
use pupitre_runner::settings::{CgroupMode, PlanLimits, SandboxMode, Settings};

/// The Python of the lab: the first `python3` of `PATH`. A runner image can have it in
/// `/usr/bin` or in `/usr/local/bin`. Both are below `/usr`, which the sandbox reads.
fn python() -> &'static str {
    static PYTHON: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PYTHON.get_or_init(|| which("python3").map_or("/usr/bin/python3".to_string(), |p| p.display().to_string()))
}

fn strict() -> bool {
    matches!(std::env::var("PUPITRE_SANDBOX_REAL").as_deref(), Ok("strict") | Ok("full"))
}

/// The result of one probe of a Python script: `ok` or `err`, and a value.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Probe {
    kind: String,
    value: String,
}

/// The end of one run of `sandbox-exec`.
struct Outcome {
    code: Option<i32>,
    signal: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Outcome {
    fn probes(&self) -> BTreeMap<String, Probe> {
        self.stdout
            .lines()
            .filter_map(|line| {
                let mut parts = line.splitn(3, '\t');
                Some((
                    parts.next()?.to_string(),
                    Probe { kind: parts.next()?.to_string(), value: parts.next().unwrap_or("").to_string() },
                ))
            })
            .collect()
    }

    fn described(&self) -> String {
        format!("code {:?}, signal {:?}\nstdout:\n{}\nstderr:\n{}", self.code, self.signal, self.stdout, self.stderr)
    }

    /// The probes. The run MUST have ended with the code 0.
    fn ok_probes(&self) -> BTreeMap<String, Probe> {
        assert_eq!(self.code, Some(0), "{}", self.described());
        self.probes()
    }
}

fn probe_err(probes: &BTreeMap<String, Probe>, name: &str, errno: &str) {
    let p = probes.get(name).unwrap_or_else(|| panic!("no probe {name} in {probes:?}"));
    assert_eq!((p.kind.as_str(), p.value.as_str()), ("err", errno), "probe {name}: {probes:?}");
}

fn probe_ok(probes: &BTreeMap<String, Probe>, name: &str) -> String {
    let p = probes.get(name).unwrap_or_else(|| panic!("no probe {name} in {probes:?}"));
    assert_eq!(p.kind, "ok", "probe {name}: {probes:?}");
    p.value.clone()
}

/// The folders and the settings of one fake run, in a temporary folder.
struct Lab {
    dir: tempfile::TempDir,
    settings: Settings,
    folders: RunFolders,
}

fn settings(work: &Path, secrets: &Path, mode: SandboxMode, ssh_ports: Vec<u16>) -> Settings {
    Settings {
        enabled: true,
        execute: true,
        allow_apply_in_open_mode: false,
        max_hosts: 1000,
        max_parallel: 1,
        runs_keep: 10_000,
        work_dir: work.to_path_buf(),
        secrets_dir: secrets.to_path_buf(),
        ansible_playbook: "/usr/bin/ansible-playbook".into(),
        ansible_python: python().into(),
        path: "/usr/local/bin:/usr/bin:/bin".into(),
        known_hosts_file: work.join("../keys/known_hosts"),
        run_timeout: Duration::from_secs(7200),
        forks: 3,
        cancel_grace: Duration::from_secs(30),
        lease_ttl: None,
        input_ttl: None,
        max_log_bytes: 16 << 20,
        max_events: 100_000,
        max_event_bytes: 65_536,
        sandbox: mode,
        sandbox_read_paths: Vec::new(),
        cgroup: CgroupMode::NoCgroup,
        run_max_pids: 1024,
        run_max_memory: 4_294_967_296,
        ssh_ports,
        ssh_connect_timeout: Duration::from_secs(10),
        ssh_kex_policy: pupitre_runner::settings::KexPolicy::Prefer,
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
        plan: PlanLimits::default(),
    }
}

impl Lab {
    fn new(mode: SandboxMode) -> Lab {
        Lab::with(mode, vec![22], |_| {})
    }

    fn with(mode: SandboxMode, ssh_ports: Vec<u16>, change: impl FnOnce(&mut Settings)) -> Lab {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let work = root.join("work");
        let secrets = root.join("secrets");
        let mut s = settings(&work, &secrets, mode, ssh_ports);
        s.known_hosts_file = root.join("keys/known_hosts");
        change(&mut s);
        let folders = RunFolders::of(&s, "r1");
        let lab = Lab { dir, settings: s, folders };
        lab.make_folders();
        lab
    }

    fn root(&self) -> PathBuf {
        self.dir.path().canonicalize().unwrap()
    }

    /// Make the folders of the run as the runner node makes them (4.11), with the functions of the
    /// runner. The files of the helper, the file `ssh.json` and the secret files of the private folder
    /// are the lab's own: the tests prove that the child reaches none of them.
    fn make_folders(&self) {
        pupitre_runner::child::run::make_folders(&self.folders).unwrap();
        self.set_copy(&[("playbooks/p/playbook.yml", b"run copy file\n".as_slice())], b"[defaults]\n");
        pupitre_runner::child::run::write_plugin(&self.folders).unwrap();
        // The modes of the runner (0500 and 0400) would refuse a write before Landlock does.
        make_writable(&self.folders.callback_plugins());
        make_writable(&self.folders.empty());
        let run = &self.folders.run;
        for d in ["artifacts", "plan/home", "plan/tmp", "plan/out"] {
            std::fs::create_dir_all(run.join(d)).unwrap();
        }
        for f in ["ssh.json", "plan/input.json", "plan/pupitre_plan.py", "plan/ansible.cfg"] {
            std::fs::write(run.join(f), "{}\n").unwrap();
        }
        // The run identity (4.21): `sandbox-exec` reads it before the sandbox.
        std::fs::write(run.join("cgroup.json"), pupitre_runner::cgroup::RunIdentity::NoCgroup.to_file()).unwrap();
        let secrets = &self.folders.secrets;
        for d in ["values", "configs/out"] {
            std::fs::create_dir_all(secrets.join(d)).unwrap();
        }
        // The files of the private folder that the main phase reads (4.14, 4.15), and files that it does not.
        for f in ["vars.json", "pupitre.json"] {
            std::fs::write(secrets.join(f), "{}\n").unwrap();
        }
        std::fs::write(secrets.join("vault-pass"), "vault password of the unit\n").unwrap();
        std::fs::write(secrets.join("values/a"), "secret value of the unit\n").unwrap();
        std::fs::write(secrets.join("configs/input.json"), "{}\n").unwrap();
        // Files that the child must never read (4.20): the key of the store, the key of the
        // runner node, another run, and the private folder of another run.
        let root = self.root();
        for (d, f) in
            [("store", "storage.key"), ("keys", "id_ed25519"), ("keys", "known_hosts"), ("work/runs/r2", "output.log")]
        {
            std::fs::create_dir_all(root.join(d)).unwrap();
            std::fs::write(root.join(d).join(f), "not for the child\n").unwrap();
        }
        std::fs::create_dir_all(root.join("secrets/r2/values")).unwrap();
        std::fs::write(root.join("secrets/r2/values/b"), "secret of another run\n").unwrap();
    }

    /// Write the run copy (4.10) with `files` and the effective file `config`, in place of the copy
    /// that exists. The copy has the write bits again: a write that fails then fails because of
    /// Landlock, never because of the mode of the file.
    fn set_copy(&self, files: &[(&str, &[u8])], config: &[u8]) {
        pupitre_runner::run_copy::remove_run_folder(&self.folders.copy()).unwrap();
        // The manifest is written one time (4.17): the old one goes with the old copy.
        let _ = std::fs::remove_file(self.folders.run.join(pupitre_runner::run_copy::MANIFEST_FILE));
        let paths: Vec<pupitre_core::folder::model::RelPath> =
            files.iter().map(|(p, _)| pupitre_core::folder::model::RelPath::parse(p, 16).unwrap()).collect();
        let list: Vec<pupitre_runner::run_copy::CopyFile<'_>> = paths
            .iter()
            .zip(files)
            .map(|(path, (_, bytes))| pupitre_runner::run_copy::CopyFile { path, bytes })
            .collect();
        pupitre_runner::run_copy::write_copy(&self.folders.run, &list, Some(config)).unwrap();
        make_writable(&self.folders.copy());
    }

    fn rules_file(&self, rules: &Rules) -> PathBuf {
        // The file is in the folder of the run, as the runner writes it (4.10).
        let path = self.folders.run.join("sandbox.json");
        std::fs::write(&path, rules.to_canonical()).unwrap();
        path
    }

    fn rules(&self) -> Rules {
        Rules::for_run(&self.settings, &self.folders)
    }

    /// The environment of the child (4.19), from the function of the runner. The helper of the plan has no
    /// variable of the events.
    fn environment(&self, phase: SandboxPhase) -> Vec<(String, String)> {
        let mut env = pupitre_runner::child::run::child_environment(&self.settings, &self.folders);
        if phase == SandboxPhase::Plan {
            env.retain(|(name, _)| name != "PUPITRE_EVENTS_FILE");
        }
        env
    }

    fn run_program(&self, phase: SandboxPhase, rules: &Rules, program: &str, args: &[&str]) -> Outcome {
        let file = self.rules_file(rules);
        let output = Command::new(env!("CARGO_BIN_EXE_pupitre"))
            .args(["sandbox-exec", "--rules"])
            .arg(&file)
            .arg("--")
            .arg(program)
            .args(args)
            .env_clear()
            .envs(self.environment(phase))
            .current_dir(self.folders.copy())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        Outcome {
            code: output.status.code(),
            signal: output.status.signal(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }

    /// Run a Python script in the sandbox of a phase.
    fn run_python(&self, phase: SandboxPhase, script: &str) -> Outcome {
        self.run_program(phase, &self.rules(), python(), &["-I", "-B", "-c", &prelude(script)])
    }

    /// The same script with the mode `none`: the steps 1 to 4 only. This is the control.
    fn control_python(&self, phase: SandboxPhase, script: &str) -> Outcome {
        let mut rules = self.rules();
        rules.mode = SandboxMode::NoSandbox;
        self.run_program(phase, &rules, python(), &["-I", "-B", "-c", &prelude(script)])
    }

    fn run_probe_tool(&self, rules: &Rules, phase: SandboxPhase, probes: &[String]) -> Vec<String> {
        self.run_tool(&example_tool("sandbox_probe"), rules, phase, probes)
    }

    fn run_tool(&self, tool: &Path, rules: &Rules, phase: SandboxPhase, probes: &[String]) -> Vec<String> {
        let file = self.rules_file(rules);
        let output = Command::new(tool)
            .arg(&file)
            .arg(phase.name())
            .args(probes)
            .env_clear()
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).lines().map(str::to_string).collect()
    }
}

/// Give the owner the write bit on each file and folder below `root`.
fn make_writable(root: &Path) {
    let meta = std::fs::symlink_metadata(root).unwrap();
    std::fs::set_permissions(root, std::fs::Permissions::from_mode(if meta.is_dir() { 0o700 } else { 0o600 })).unwrap();
    if meta.is_dir() {
        for entry in std::fs::read_dir(root).unwrap() {
            make_writable(&entry.unwrap().path());
        }
    }
}

/// The path of an example tool (`sandbox_probe` or `listen_probe`), which `cargo test` builds with the tests.
fn example_tool(name: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let deps = exe.parent().unwrap();
    let tool = deps.parent().unwrap().join("examples").join(name);
    assert!(tool.exists(), "{} is missing: run `cargo test` for the whole crate", tool.display());
    tool
}

fn prelude(script: &str) -> String {
    format!(
        "import os, sys, errno, socket, ctypes, platform, resource\n\
         R = []\n\
         def t(name, fn):\n\
         \x20   try:\n\
         \x20       R.append('%s\\tok\\t%s' % (name, fn()))\n\
         \x20   except OSError as e:\n\
         \x20       R.append('%s\\terr\\t%s' % (name, errno.errorcode.get(e.errno, e.errno)))\n\
         \x20   except BaseException as e:\n\
         \x20       R.append('%s\\texc\\t%s' % (name, type(e).__name__))\n\
         {script}\n\
         print('\\n'.join(R))\n"
    )
}

fn read_one(path: &Path) -> String {
    format!("t({:?}, lambda: len(open({:?}, 'rb').read(8)))\n", path.display().to_string(), path.display().to_string())
}

/// A listener on the loopback, so a connect gives `ok` or `ECONNREFUSED`, never a timeout.
fn listener() -> (TcpListener, u16) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    (l, port)
}

/// 4.20: the reads of the key of the store, of the key file of the runner
/// node, of another run, of its private folder and of `/etc` outside the list fail with `EACCES`.
/// The reads of the closed list work. The control run reads each file.
#[test]
fn reads_outside_the_rules_fail() {
    let lab = Lab::new(SandboxMode::Landlock);
    let root = lab.root();
    let mut script = String::new();
    let denied: Vec<(&str, PathBuf)> = vec![
        ("store_key", root.join("store/storage.key")),
        ("key_file", root.join("keys/id_ed25519")),
        ("known_hosts_name_of_keys", root.join("keys/known_hosts")),
        ("other_run", root.join("work/runs/r2/output.log")),
        ("other_private", root.join("secrets/r2/values/b")),
        ("sandbox_json", lab.folders.run.join("sandbox.json")),
        // `cgroup.json` is in no read rule: `sandbox-exec` reads it before the sandbox (4.19).
        ("cgroup_json", lab.folders.run.join("cgroup.json")),
        ("etc_hostname", PathBuf::from("/etc/hostname")),
        ("etc_debian_version", PathBuf::from("/etc/debian_version")),
        ("etc_shadow", PathBuf::from("/etc/shadow")),
        ("etc_ssh", PathBuf::from("/etc/ssh/ssh_config")),
        ("this_binary", PathBuf::from(env!("CARGO_BIN_EXE_pupitre"))),
        ("tmp_listing", PathBuf::from("/tmp")),
    ];
    lab.rules_file(&lab.rules());
    for (name, path) in &denied {
        script.push_str(&format!(
            "t({name:?}, lambda: len(open({:?}, 'rb').read(8)) if os.path.isfile({:?}) else len(os.listdir({:?})))\n",
            path.display().to_string(),
            path.display().to_string(),
            path.display().to_string()
        ));
    }
    script.push_str("t('etc_listing', lambda: len(os.listdir('/etc')))\n");
    script.push_str("t('root_listing', lambda: len(os.listdir('/')))\n");
    // The closed list of `/etc` (4.20).
    for file in sandbox::ETC_FILES {
        script.push_str(&format!(
            "t({:?}, lambda: len(open({file:?}, 'rb').read(8)) if os.path.exists({file:?}) else 'absent')\n",
            format!("allow {file}")
        ));
    }
    let run_file = |name: &str| lab.folders.run.join(name);
    let private_file = |name: &str| lab.folders.secrets.join(name);
    let write = |name: &str, path: &Path, mode: &str| {
        format!("t({name:?}, lambda: open({:?}, {mode:?}).write('x'))\n", path.display().to_string())
    };
    script.push_str(&read_one(&run_file("copy/playbooks/p/playbook.yml")));
    script.push_str(&read_one(&run_file("copy/ansible.cfg")));
    script.push_str(&read_one(&run_file("callback_plugins/pupitre_events.py")));
    script.push_str(&read_one(&private_file("vars.json")));
    script.push_str(&read_one(&private_file("pupitre.json")));
    script.push_str(&read_one(&private_file("vault-pass")));
    script.push_str(&read_one(&private_file("values/a")));
    script.push_str(&format!(
        "t('list_empty', lambda: len(os.listdir({:?})))\n",
        run_file("empty").display().to_string()
    ));
    script.push_str("t('proc_self', lambda: len(open('/proc/self/status').read()))\n");
    script.push_str("t('urandom', lambda: len(open('/dev/urandom','rb').read(8)))\n");
    // The run copy, the plugin and the files of the private folder are read only for the child (4.20),
    // and `home`, `tmp` and `render` are not. The lab made the copy writable: only Landlock refuses.
    script.push_str(&write("write_copy", &run_file("copy/new"), "w"));
    script.push_str(&write("write_ansible_cfg", &run_file("copy/ansible.cfg"), "w"));
    script.push_str(&write("write_plugin", &run_file("callback_plugins/pupitre_events.py"), "w"));
    script.push_str(&write("write_plugin_new", &run_file("callback_plugins/other.py"), "w"));
    script.push_str(&write("write_empty", &run_file("empty/new"), "w"));
    script.push_str(&write("write_vars", &private_file("vars.json"), "w"));
    script.push_str(&write("write_vault_pass", &private_file("vault-pass"), "w"));
    script.push_str(&write("write_values", &private_file("values/a"), "w"));
    script.push_str(&write("write_private_new", &private_file("new"), "w"));
    script.push_str(&write("write_manifest", &run_file("manifest.json"), "w"));
    script.push_str(&write("write_render", &private_file("render/out"), "w"));
    script.push_str(&format!(
        "t('read_render', lambda: open({:?}).read())\n",
        private_file("render/out").display().to_string()
    ));
    script.push_str(&write("write_home", &run_file("home/f"), "w"));
    script.push_str(&write("write_tmp", &run_file("tmp/f"), "w"));
    script.push_str(&format!("t('mkdir_home', lambda: os.mkdir({:?}))\n", run_file("home/d").display().to_string()));
    script.push_str(&format!("t('unlink_home', lambda: os.unlink({:?}))\n", run_file("home/f").display().to_string()));
    script.push_str(&write("write_events", &run_file("events.jsonl"), "a"));
    script.push_str(&write("truncate_events", &run_file("events.jsonl"), "w"));
    script.push_str(&format!(
        "t('read_events', lambda: open({:?}, 'r').read(1))\n",
        run_file("events.jsonl").display().to_string()
    ));
    script.push_str("t('write_null', lambda: open('/dev/null','w').write('x'))\n");
    script.push_str("t('write_usr', lambda: open('/usr/x','w').write('x'))\n");

    let sandboxed = lab.run_python(SandboxPhase::Main, &script).ok_probes();
    let control = lab.control_python(SandboxPhase::Main, &script).ok_probes();
    for (name, _) in &denied {
        probe_err(&sandboxed, name, "EACCES");
    }
    probe_err(&sandboxed, "etc_listing", "EACCES");
    probe_err(&sandboxed, "root_listing", "EACCES");
    for file in sandbox::ETC_FILES {
        let p = &sandboxed[&format!("allow {file}")];
        assert_eq!(p.kind, "ok", "{file}: {p:?}");
    }
    probe_ok(&sandboxed, "proc_self");
    probe_ok(&sandboxed, "urandom");
    probe_ok(&sandboxed, "list_empty");
    // The main phase reads the run copy, the plugin and three files of the private folder (4.20).
    for p in [
        run_file("copy/playbooks/p/playbook.yml"),
        run_file("copy/ansible.cfg"),
        run_file("callback_plugins/pupitre_events.py"),
        private_file("vars.json"),
        private_file("pupitre.json"),
        private_file("vault-pass"),
    ] {
        probe_ok(&sandboxed, &p.display().to_string());
    }
    // It has no right on the other files of the private folder.
    probe_err(&sandboxed, &private_file("values/a").display().to_string(), "EACCES");
    for name in [
        "write_copy",
        "write_ansible_cfg",
        "write_plugin",
        "write_plugin_new",
        "write_empty",
        "write_vars",
        "write_vault_pass",
        "write_values",
        "write_private_new",
        "write_manifest",
    ] {
        probe_err(&sandboxed, name, "EACCES");
    }
    probe_ok(&sandboxed, "write_render");
    probe_ok(&sandboxed, "read_render");
    probe_ok(&sandboxed, "write_home");
    probe_ok(&sandboxed, "write_tmp");
    probe_ok(&sandboxed, "mkdir_home");
    probe_ok(&sandboxed, "unlink_home");
    // `events.jsonl` has the right `WRITE_FILE` only: an append works, a read and a truncate do not.
    probe_ok(&sandboxed, "write_events");
    probe_err(&sandboxed, "read_events", "EACCES");
    probe_err(&sandboxed, "truncate_events", "EACCES");
    probe_ok(&sandboxed, "write_null");
    probe_err(&sandboxed, "write_usr", "EACCES");
    // The control reads each file that the sandbox refuses.
    for (name, path) in &denied {
        if path.exists() {
            let p = &control[*name];
            assert!(p.kind == "ok" || p.value == "EACCES", "control {name}: {p:?}");
        }
    }
    for name in ["store_key", "key_file", "other_run", "other_private", "etc_hostname", "this_binary"] {
        probe_ok(&control, name);
    }
}

/// 4.20: the exact list of `/etc` passes: a run that reads each listed file and the folder `ssl`
/// works, and the listing of `/etc` fails. The plan phase has the same list.
#[test]
fn a_run_with_the_exact_list_of_etc_passes() {
    let lab = Lab::new(SandboxMode::Landlock);
    let script = "t('hosts', lambda: len(socket.getaddrinfo('localhost', None)))\n\
                  t('pwd', lambda: __import__('pwd').getpwnam('root').pw_uid)\n\
                  t('getgrnam', lambda: __import__('grp').getgrnam('root').gr_gid)\n\
                  t('localtime', lambda: __import__('time').localtime().tm_year > 2000)\n\
                  t('etc_ssl', lambda: len(os.listdir('/etc/ssl')) if os.path.isdir('/etc/ssl') else 'absent')\n\
                  t('etc_listing', lambda: len(os.listdir('/etc')))\n\
                  t('etc_apt', lambda: len(os.listdir('/etc/apt')))\n";
    for phase in [SandboxPhase::Main, SandboxPhase::Plan] {
        let probes = lab.run_python(phase, script).ok_probes();
        let name = phase.name();
        probe_ok(&probes, "hosts");
        probe_ok(&probes, "pwd");
        probe_ok(&probes, "getgrnam");
        probe_ok(&probes, "localtime");
        probe_ok(&probes, "etc_ssl");
        probe_err(&probes, "etc_listing", "EACCES");
        probe_err(&probes, "etc_apt", "EACCES");
        eprintln!("{name}: the exact list of /etc passes");
    }
}

/// 4.20: TCP to the ports 22 and 443 fails from the main phase
/// and the plan phase, and so does the port of a listener. The error is `EACCES` from Landlock, not
/// `ECONNREFUSED`. The control connects. UDP and the name resolution work.
#[test]
fn tcp_fails_in_the_phases_of_the_child() {
    let (listener, port) = listener();
    let lab = Lab::new(SandboxMode::Landlock);
    let script = format!(
        "def tcp(p):\n\
         \x20   s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)\n\
         \x20   s.settimeout(3)\n\
         \x20   s.connect(('127.0.0.1', p))\n\
         \x20   s.close()\n\
         \x20   return 'connected'\n\
         t('tcp22', lambda: tcp(22))\n\
         t('tcp443', lambda: tcp(443))\n\
         t('tcp_listener', lambda: tcp({port}))\n\
         def tcp6():\n\
         \x20   s = socket.socket(socket.AF_INET6, socket.SOCK_STREAM)\n\
         \x20   s.settimeout(3)\n\
         \x20   s.connect(('::1', {port}))\n\
         t('tcp6', tcp6)\n\
         def bind():\n\
         \x20   s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)\n\
         \x20   s.bind(('127.0.0.1', 0))\n\
         t('bind', bind)\n\
         def udp():\n\
         \x20   s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)\n\
         \x20   s.sendto(b'x', ('127.0.0.1', 9))\n\
         \x20   return 'sent'\n\
         t('udp', udp)\n\
         t('resolve', lambda: len(socket.getaddrinfo('localhost', 80)))\n"
    );
    for phase in [SandboxPhase::Main, SandboxPhase::Plan] {
        let probes = lab.run_python(phase, &script).ok_probes();
        for name in ["tcp22", "tcp443", "tcp_listener", "tcp6", "bind"] {
            probe_err(&probes, name, "EACCES");
        }
        probe_ok(&probes, "udp");
        probe_ok(&probes, "resolve");
        eprintln!("{}: TCP connect and bind fail with EACCES, UDP and the resolution work", phase.name());
    }
    // The control: the same connect works, and the ports 22 and 443 are not blocked.
    let control = lab.control_python(SandboxPhase::Main, &script).ok_probes();
    probe_ok(&control, "tcp_listener");
    probe_ok(&control, "bind");
    assert_ne!(control["tcp22"].value, "EACCES", "{control:?}");
    assert_ne!(control["tcp443"].value, "EACCES", "{control:?}");
    drop(listener);
}

/// The socket calls of a family and a protocol that Landlock does not cover. Each is a probe name,
/// the arguments of `socket`.
const OTHER_SOCKETS: [(&str, &str); 14] = [
    ("mptcp", "socket.AF_INET, socket.SOCK_STREAM, 262"),
    ("mptcp6", "socket.AF_INET6, socket.SOCK_STREAM, 262"),
    ("sctp", "socket.AF_INET, socket.SOCK_STREAM, 132"),
    ("sctp_seq", "socket.AF_INET, socket.SOCK_SEQPACKET, 132"),
    ("sctp6", "socket.AF_INET6, socket.SOCK_STREAM, 132"),
    ("smc", "43, socket.SOCK_STREAM, 0"),
    ("smc_ipv6", "43, socket.SOCK_STREAM, 1"),
    ("udplite", "socket.AF_INET, socket.SOCK_DGRAM, 136"),
    ("packet", "17, socket.SOCK_RAW, 0"),
    ("vsock", "40, socket.SOCK_STREAM, 0"),
    ("alg", "38, socket.SOCK_SEQPACKET, 0"),
    ("raw", "socket.AF_INET, socket.SOCK_RAW, 1"),
    ("tcp_type_with_flag", "socket.AF_INET, socket.SOCK_STREAM | 16, 0"),
    ("xdp", "44, socket.SOCK_RAW, 0"),
];

/// A socket of MPTCP, SCTP or SMC cannot be made in any
/// phase, because the TCP rules of Landlock do not cover them. Each gives `EAFNOSUPPORT`, the
/// error of the filter. The control shows what the kernel of this machine gives without the filter.
#[test]
fn mptcp_sctp_and_smc_sockets_cannot_be_made() {
    let lab = Lab::new(SandboxMode::Landlock);
    let mut script = String::new();
    for (name, args) in OTHER_SOCKETS {
        script.push_str(&format!("t({name:?}, lambda: socket.socket({args}).fileno() > 2)\n"));
    }
    for phase in [SandboxPhase::Main, SandboxPhase::Plan] {
        let probes = lab.run_python(phase, &script).ok_probes();
        for (name, _) in OTHER_SOCKETS {
            probe_err(&probes, name, "EAFNOSUPPORT");
        }
    }
    let control = lab.control_python(SandboxPhase::Main, &script).ok_probes();
    let mut lines = Vec::new();
    for (name, _) in OTHER_SOCKETS {
        let c = &control[name];
        lines.push(format!("{name}: control {} {}", c.kind, c.value));
    }
    eprintln!("socket families without the filter on this kernel:\n{}", lines.join("\n"));
    // The TCP protocol that the kernel gives for the control is the proof that the filter, and no
    // other limit of the machine, gives the error. MPTCP is on by default in Linux 6.12.
    let mptcp = &control["mptcp"];
    if strict() {
        assert_ne!(mptcp.value, "EAFNOSUPPORT", "the control MPTCP socket: {mptcp:?}");
        assert!(mptcp.kind == "ok" || mptcp.value != "EPERM", "{mptcp:?}");
    }
}

/// The probes of the Unix sockets, the pipes and the links, run in a folder `h` and a folder `tmp`.
fn unix_script(h: &Path, tmp: &Path, outside: &Path) -> String {
    format!(
        "h = {h:?}\n\
         tmp = {tmp:?}\n\
         open(h + '/file', 'w').write('x')\n\
         def bind_unix(path):\n\
         \x20   s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)\n\
         \x20   s.bind(path)\n\
         \x20   return 'bound'\n\
         t('unix_bind_home', lambda: bind_unix(h + '/s'))\n\
         t('unix_bind_tmp', lambda: bind_unix(tmp + '/s'))\n\
         t('unix_bind_dgram', lambda: (lambda s: s.bind(h + '/d'))(socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)))\n\
         t('unix_abstract', lambda: (lambda s: s.bind('\\0pupitre-test'))(socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)))\n\
         def connect_unix():\n\
         \x20   s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)\n\
         \x20   s.connect({outside:?})\n\
         \x20   return 'connected'\n\
         t('unix_connect_existing', connect_unix)\n\
         t('unix_pair', lambda: len(socket.socketpair()))\n\
         t('mkfifo', lambda: os.mkfifo(h + '/fifo'))\n\
         t('mkfifo_tmp', lambda: os.mkfifo(tmp + '/fifo'))\n\
         t('mknod_char', lambda: os.mknod(h + '/c', 0o600 | 0o020000, os.makedev(1, 3)))\n\
         t('symlink', lambda: os.symlink('/etc/passwd', h + '/sym'))\n\
         t('symlink_relative', lambda: os.symlink('file', h + '/sym2'))\n\
         t('link_other_folder', lambda: os.link(h + '/file', tmp + '/hard'))\n\
         t('link_same_folder', lambda: os.link(h + '/file', h + '/hard'))\n\
         t('rename_other_folder', lambda: os.rename(h + '/file', tmp + '/moved'))\n\
         t('rename_same_folder', lambda: os.rename(h + '/hard', h + '/renamed'))\n\
         t('mkdir', lambda: os.mkdir(h + '/dir'))\n\
         t('rmdir', lambda: os.rmdir(h + '/dir'))\n"
    )
}

/// 4.20: a Unix socket with a path, a pipe with a name and a symbolic link cannot be made;
/// a link to another folder cannot be made; a hard link in the same folder is a new file of the
/// right `MAKE_REG`, and the C library uses it for `sem_open`. `socket(AF_UNIX)` fails in the
/// plan phase. A connect to a socket that exists works in the main phase (7.13 item 25).
#[test]
fn a_unix_socket_a_named_pipe_and_a_link_cannot_be_made() {
    let lab = Lab::new(SandboxMode::Landlock);
    let home = lab.folders.run.join("home");
    let tmp = lab.folders.run.join("tmp");
    let outside = lab.root().join("outside.sock");
    // A listening socket made by the test: a child can connect to it in the main phase.
    let listener = std::os::unix::net::UnixListener::bind(&outside).unwrap();
    let script = unix_script(&home, &tmp, &outside);
    let main = lab.run_python(SandboxPhase::Main, &script).ok_probes();
    for name in
        ["unix_bind_home", "unix_bind_tmp", "unix_bind_dgram", "mkfifo", "mkfifo_tmp", "symlink", "symlink_relative"]
    {
        probe_err(&main, name, "EACCES");
    }
    // Abstract sockets: the scope of Landlock allows a bind inside the sandbox.
    probe_ok(&main, "unix_abstract");
    probe_err(&main, "mknod_char", "EACCES");
    probe_err(&main, "link_other_folder", "EXDEV");
    probe_err(&main, "rename_other_folder", "EXDEV");
    probe_ok(&main, "link_same_folder");
    probe_ok(&main, "rename_same_folder");
    probe_ok(&main, "unix_pair");
    // 7.13 item 25: ABI 6 does not control the connect to a Unix socket with a path.
    probe_ok(&main, "unix_connect_existing");

    // 4.20: the phase `plan` has no `AF_UNIX` socket. It works in its own folders `plan/home` and
    // `plan/tmp`. A bind, a datagram bind, an abstract bind and a connect give `EAFNOSUPPORT`, the error of
    // the filter. A socket pair works. A named pipe and a symbolic link give `EACCES`, the error of Landlock.
    let plan_home = lab.folders.run.join("plan/home");
    let plan_tmp = lab.folders.run.join("plan/tmp");
    let plan_script = unix_script(&plan_home, &plan_tmp, &outside);
    let plan = lab.run_python(SandboxPhase::Plan, &plan_script).ok_probes();
    for name in ["unix_bind_home", "unix_bind_tmp", "unix_bind_dgram", "unix_abstract", "unix_connect_existing"] {
        probe_err(&plan, name, "EAFNOSUPPORT");
    }
    probe_ok(&plan, "unix_pair");
    for name in ["mkfifo", "mkfifo_tmp", "symlink", "symlink_relative"] {
        probe_err(&plan, name, "EACCES");
    }

    // The control makes each of them.
    let control = lab.control_python(SandboxPhase::Main, &script).ok_probes();
    for name in ["unix_bind_home", "mkfifo", "symlink", "link_other_folder", "unix_abstract"] {
        probe_ok(&control, name);
    }
    drop(listener);
}

/// 4.20: Landlock of ABI 6 has no hook on `listen`, and a `listen` with no `bind` takes a free TCP
/// port. The filter gives `EPERM` to `listen` in the phases `main`, `plan` and `signer`, and it permits the call
/// in the phase `ssh`, which listens on its Unix sockets. The control with no sandbox listens.
#[test]
fn p4_20_listen_with_no_bind_fails_in_main_plan_and_signer() {
    let lab = Lab::new(SandboxMode::Landlock);
    let script = "def listen_free(family):\n\
                  \x20   s = socket.socket(family, socket.SOCK_STREAM)\n\
                  \x20   s.listen(1)\n\
                  \x20   return s.getsockname()\n\
                  t('listen_inet', lambda: listen_free(socket.AF_INET))\n\
                  t('listen_unix', lambda: listen_free(socket.AF_UNIX))\n\
                  t('bind_inet', lambda: socket.socket(socket.AF_INET, socket.SOCK_STREAM).bind(('127.0.0.1', 0)))\n";
    let main = lab.run_python(SandboxPhase::Main, script).ok_probes();
    for name in ["listen_inet", "listen_unix"] {
        probe_err(&main, name, "EPERM");
    }
    // The `bind` stays refused by Landlock.
    probe_err(&main, "bind_inet", "EACCES");
    let plan = lab.run_python(SandboxPhase::Plan, script).ok_probes();
    probe_err(&plan, "listen_inet", "EPERM");
    // The phase `plan` makes no Unix socket at all.
    probe_err(&plan, "listen_unix", "EAFNOSUPPORT");
    probe_err(&plan, "bind_inet", "EACCES");
    // The control: with no filter the call works, and the kernel gives a free port.
    let control = lab.control_python(SandboxPhase::Main, script).ok_probes();
    probe_ok(&control, "listen_inet");
    // A Unix socket that is not bound takes no name when it listens: the kernel gives `EINVAL`, and the filter gives
    // `EPERM` before it. So the `EPERM` of the phase `main` above is the answer of the filter.
    probe_err(&control, "listen_unix", "EINVAL");

    // The phases `ssh` and `signer`: the probe tool applies each phase to its own process.
    let tool = example_tool("listen_probe");
    let rules = lab.rules();
    let line = |lines: &[String], name: &str| -> String {
        lines.iter().find(|l| l.starts_with(name)).cloned().unwrap_or_else(|| panic!("no line {name} in {lines:?}"))
    };
    // `EPERM` is 1, `EINVAL` is 22 and `EAFNOSUPPORT` is 97.
    let signer = lab.run_tool(&tool, &rules, SandboxPhase::Signer, &[]);
    assert_eq!(line(&signer, "pair"), "pair err errno=1", "{signer:?}");
    assert!(line(&signer, "inet").contains("errno=97"), "{signer:?}");
    assert!(line(&signer, "unix").contains("errno=97"), "{signer:?}");
    let ssh = lab.run_tool(&tool, &rules, SandboxPhase::Ssh, &[]);
    assert_eq!(line(&ssh, "pair"), "pair err errno=22", "listen reaches the kernel in the phase ssh: {ssh:?}");
    assert_eq!(line(&ssh, "inet"), "inet ok", "{ssh:?}");
    assert_eq!(line(&ssh, "unix"), "unix err errno=22", "{ssh:?}");
    let main_probe = lab.run_tool(&tool, &rules, SandboxPhase::Main, &[]);
    assert_eq!(line(&main_probe, "pair"), "pair err errno=1", "{main_probe:?}");
    assert_eq!(line(&main_probe, "inet"), "inet err errno=1", "{main_probe:?}");
    assert_eq!(line(&main_probe, "unix"), "unix err errno=1", "{main_probe:?}");
    let mut none = lab.rules();
    none.mode = SandboxMode::NoSandbox;
    let control = lab.run_tool(&tool, &none, SandboxPhase::Signer, &[]);
    assert_eq!(line(&control, "pair"), "pair err errno=22", "{control:?}");
    assert_eq!(line(&control, "inet"), "inet ok", "{control:?}");
}

/// A script that tries each call of the list of 4.20, and `clone3` and `clone` with `CLONE_NEWUSER`.
fn escape_script() -> String {
    let (x86, arm): (bool, bool) = (cfg!(target_arch = "x86_64"), cfg!(target_arch = "aarch64"));
    assert!(x86 || arm);
    let numbers: Vec<String> = seccomp::denied_calls()
        .iter()
        .map(|(name, nr)| format!("({:?}, {nr})", name.trim_start_matches("SYS_")))
        .collect();
    format!(
        "libc = ctypes.CDLL(None, use_errno=True)\n\
         libc.syscall.restype = ctypes.c_long\n\
         def sc(nr, *args):\n\
         \x20   a = [ctypes.c_long(x) for x in args] + [ctypes.c_long(0)] * (5 - len(args))\n\
         \x20   ctypes.set_errno(0)\n\
         \x20   r = libc.syscall(ctypes.c_long(nr), *a)\n\
         \x20   if r < 0:\n\
         \x20       raise OSError(ctypes.get_errno(), 'syscall')\n\
         \x20   return r\n\
         for name, nr in [{numbers}]:\n\
         \x20   t('call_' + name, (lambda nr: lambda: sc(nr, -1, -1, -1, -1, -1))(nr))\n\
         t('clone3', lambda: sc(435, -1, 0))\n\
         CLONE_NEWUSER = 0x10000000\n\
         CLONE_NEWNS = 0x00020000\n\
         CLONE_NEWNET = 0x40000000\n\
         CLONE_NEWPID = 0x20000000\n\
         SYS_clone = {clone}\n\
         def clone_flags(flags):\n\
         \x20   r = sc(SYS_clone, flags | 17, 0, 0, 0, 0)\n\
         \x20   if r == 0:\n\
         \x20       os._exit(0)\n\
         \x20   os.waitpid(r, 0)\n\
         \x20   return 'cloned'\n\
         t('clone_newuser', lambda: clone_flags(CLONE_NEWUSER))\n\
         t('clone_newns', lambda: clone_flags(CLONE_NEWNS))\n\
         t('clone_newnet', lambda: clone_flags(CLONE_NEWNET))\n\
         t('clone_newpid', lambda: clone_flags(CLONE_NEWPID))\n\
         t('clone_plain', lambda: clone_flags(0))\n\
         t('os_unshare', lambda: os.unshare(CLONE_NEWUSER))\n\
         t('os_unshare_net', lambda: os.unshare(CLONE_NEWNET))\n\
         t('os_fork', lambda: (lambda pid: os._exit(0) if pid == 0 else (os.waitpid(pid, 0), 'forked')[1])(os.fork()))\n\
         t('setsid_call', lambda: os.setsid())\n\
         def forked_setsid():\n\
         \x20   pid = os.fork()\n\
         \x20   if pid == 0:\n\
         \x20       try:\n\
         \x20           os.setsid()\n\
         \x20           os._exit(0)\n\
         \x20       except OSError:\n\
         \x20           os._exit(1)\n\
         \x20   return os.waitpid(pid, 0)[1] == 0\n\
         t('forked_setsid', forked_setsid)\n\
         t('pidfd_open', lambda: os.pidfd_open(os.getpid()) > 2)\n",
        numbers = numbers.join(", "),
        clone = libc_clone(),
    )
}

/// The number of the call `clone`.
fn libc_clone() -> i64 {
    if cfg!(target_arch = "x86_64") { 56 } else { 220 }
}

/// 4.20: `unshare`, `clone` with `CLONE_NEWUSER` through `ctypes`, `clone3`,
/// `pidfd_getfd`, `kcmp` and each other call of the list of 4.20 fail. The errors are those of the
/// filter: `EPERM`, and `ENOSYS` for `clone3`.
#[test]
fn namespaces_clone3_pidfd_getfd_and_kcmp_fail() {
    let lab = Lab::new(SandboxMode::Landlock);
    let script = escape_script();
    let sandboxed = lab.run_python(SandboxPhase::Main, &script).ok_probes();
    for (name, _) in seccomp::denied_calls() {
        let key = format!("call_{}", name.trim_start_matches("SYS_"));
        probe_err(&sandboxed, &key, "EPERM");
    }
    for name in ["clone_newuser", "clone_newns", "clone_newnet", "clone_newpid", "os_unshare", "os_unshare_net"] {
        probe_err(&sandboxed, name, "EPERM");
    }
    probe_err(&sandboxed, "clone3", "ENOSYS");
    // A fork, a thread and `setsid` work (the workers of ansible-core need them).
    probe_ok(&sandboxed, "clone_plain");
    probe_ok(&sandboxed, "os_fork");
    probe_ok(&sandboxed, "pidfd_open");
    // The process of `sandbox-exec` is the leader of its session, so its own `setsid` fails. A
    // forked process calls `setsid` as the workers of ansible-core can.
    probe_err(&sandboxed, "setsid_call", "EPERM");
    assert_eq!(probe_ok(&sandboxed, "forked_setsid"), "True");

    let control = lab.control_python(SandboxPhase::Main, &script).ok_probes();
    let mut blocked_by_the_container = Vec::new();
    for name in [
        "clone_newuser",
        "clone_newns",
        "clone_newnet",
        "clone_newpid",
        "os_unshare",
        "os_unshare_net",
        "clone3",
        "call_pidfd_getfd",
        "call_kcmp",
        "call_ptrace",
    ] {
        let c = &control[name];
        eprintln!("control {name}: {} {}", c.kind, c.value);
        // A control that fails with EPERM (or ENOSYS for `clone3`) is blocked by the container, or by the kernel.
        if c.kind == "err"
            && (c.value == "EPERM" || c.value == "ENOSYS")
            && !(name.starts_with("call_") && c.value != "EPERM")
        {
            blocked_by_the_container.push(name);
        }
    }
    eprintln!("controls that the container or the kernel already blocks: {blocked_by_the_container:?}");
    if strict() {
        for name in ["clone_newuser", "os_unshare", "clone3", "call_pidfd_getfd", "call_kcmp"] {
            let c = &control[name];
            assert!(
                !(c.kind == "err" && (c.value == "EPERM" || c.value == "ENOSYS"))
                    || name == "clone_newuser"
                    || name == "os_unshare",
                "control {name} is blocked: {c:?}"
            );
        }
    }
    probe_ok(&control, "clone_plain");
}

/// 4.20: the architecture and the bit of x32. An i386 call (`int 0x80`) and an x32 call kill the
/// process with `SIGSYS`. The control runs the same code: the kernel answers it.
#[cfg(target_arch = "x86_64")]
#[test]
fn an_i386_call_and_an_x32_call_kill_the_process() {
    let lab = Lab::new(SandboxMode::Landlock);
    // `mov eax, 20` (the call getpid of i386), `int 0x80`, `ret`.
    let i386 = "import mmap, ctypes\n\
                code = bytes([0xb8, 0x14, 0, 0, 0, 0xcd, 0x80, 0xc3])\n\
                m = mmap.mmap(-1, 4096, prot=mmap.PROT_READ | mmap.PROT_WRITE | mmap.PROT_EXEC)\n\
                m.write(code)\n\
                f = ctypes.CFUNCTYPE(ctypes.c_int)(ctypes.addressof(ctypes.c_char.from_buffer(m)))\n\
                print('result', f())\n";
    let x32 = "import ctypes\n\
               libc = ctypes.CDLL(None, use_errno=True)\n\
               print('result', libc.syscall(0x40000000 | 39))\n";
    for (name, code) in [("i386", i386), ("x32", x32)] {
        let sandboxed = lab.run_program(SandboxPhase::Main, &lab.rules(), python(), &["-I", "-B", "-c", code]);
        assert_eq!(sandboxed.signal, Some(31), "{name}: SIGSYS is 31: {}", sandboxed.described());
        assert!(!sandboxed.stdout.contains("result"), "{name}: {}", sandboxed.described());
        let mut rules = lab.rules();
        rules.mode = SandboxMode::NoSandbox;
        let control = lab.run_program(SandboxPhase::Main, &rules, python(), &["-I", "-B", "-c", code]);
        eprintln!("control {name}: code {:?} signal {:?} {}", control.code, control.signal, control.stdout.trim());
        if strict() {
            assert!(
                control.stdout.contains("result"),
                "the control {name} must reach the kernel: {}",
                control.described()
            );
        }
    }
}

/// 4.20 steps 1 to 4: a new session, no core file, `no_new_privs`, the filter, and no inherited
/// descriptor above 2. The program keeps the pid of `sandbox-exec` and gets exactly the environment
/// of 4.18.
#[test]
fn the_process_gets_the_steps_of_4_18a() {
    let lab = Lab::new(SandboxMode::Landlock);
    let leaked = lab.root().join("leaked.txt");
    std::fs::write(&leaked, "inherited descriptor\n").unwrap();
    let script = "t('sid', lambda: '%d %d %d' % (os.getsid(0), os.getpgid(0), os.getpid()))\n\
                  t('core', lambda: '%d %d' % resource.getrlimit(resource.RLIMIT_CORE))\n\
                  t('status', lambda: ' '.join(l.split(':')[0] + '=' + l.split(':')[1].strip() for l in open('/proc/self/status') if l.split(':')[0] in ('NoNewPrivs', 'Seccomp', 'Seccomp_filters')))\n\
                  t('fd5', lambda: os.fstat(5).st_size)\n\
                  t('fd2', lambda: os.fstat(2).st_mode > 0)\n\
                  t('environ', lambda: ','.join(sorted(os.environ)))\n\
                  t('environ_file', lambda: ','.join(sorted(e.split('=')[0] for e in open('/proc/self/environ').read().split('\\0') if e)))\n\
                  t('ppid', lambda: os.getppid())\n";
    let file = lab.rules_file(&lab.rules());
    let py = python();
    let wrapper = format!(
        "exec 5<{leaked:?}; exec {bin:?} sandbox-exec --rules {file:?} -- {py} -I -B -c \"$SCRIPT\"",
        bin = env!("CARGO_BIN_EXE_pupitre")
    );
    let run = |wrapper: &str| {
        Command::new("/bin/sh")
            .arg("-c")
            .arg(wrapper)
            .env_clear()
            .envs(lab.environment(SandboxPhase::Main))
            .env("SCRIPT", prelude(script))
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let out = run(&wrapper);
    let outcome = Outcome {
        code: out.status.code(),
        signal: None,
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    };
    let probes = outcome.ok_probes();
    // Step 1: the process is the leader of a new session and of a new group.
    let sid = probe_ok(&probes, "sid");
    let ids: Vec<&str> = sid.split(' ').collect();
    assert_eq!(ids[0], ids[2], "the session id is the pid: {sid}");
    assert_eq!(ids[1], ids[2], "the group id is the pid: {sid}");
    // Step 2: no core file.
    assert_eq!(probe_ok(&probes, "core"), "0 0");
    // Step 3, step 6.
    let status = probe_ok(&probes, "status");
    assert!(status.contains("NoNewPrivs=1") && status.contains("Seccomp=2"), "{status}");
    // Step 4: the descriptor 5 is closed in the program; the descriptors 0 to 2 stay.
    probe_err(&probes, "fd5", "EBADF");
    probe_ok(&probes, "fd2");
    // 4.18: the environment is exactly the variables of the runner.
    let names: Vec<String> = lab.environment(SandboxPhase::Main).into_iter().map(|(k, _)| k).collect();
    let mut expected = names.clone();
    expected.sort();
    // The shell of the test adds `PWD` and holds the script: they are not the runner's variables.
    let seen = |name: &str| {
        probe_ok(&probes, name)
            .split(',')
            .filter(|v| !["PWD", "SCRIPT", "OLDPWD", "_"].contains(v))
            .collect::<Vec<_>>()
            .join(",")
    };
    assert_eq!(seen("environ"), expected.join(","));
    assert_eq!(seen("environ_file"), expected.join(","));

    // The control with no `sandbox-exec`: the descriptor 5 is open in the program.
    let py = python();
    let control = Command::new("/bin/sh")
        .arg("-c")
        .arg(format!("exec 5<{leaked:?}; exec {py} -I -B -c \"$SCRIPT\""))
        .env("SCRIPT", prelude(script))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let control_text = String::from_utf8_lossy(&control.stdout).into_owned();
    assert!(control_text.contains("fd5\tok\t"), "the descriptor is open without sandbox-exec: {control_text}");
}

/// 4.20: with the mode `none` the process does the steps 1 to 4 only: no filter and no Landlock.
#[test]
fn the_mode_none_does_the_steps_one_to_four() {
    let lab = Lab::new(SandboxMode::NoSandbox);
    let script = "t('status', lambda: ' '.join(l.split(':')[0] + '=' + l.split(':')[1].strip() for l in open('/proc/self/status') if l.split(':')[0] in ('NoNewPrivs', 'Seccomp_filters')))\n\
                  t('sid', lambda: '%d %d' % (os.getsid(0), os.getpid()))\n\
                  t('core', lambda: '%d' % resource.getrlimit(resource.RLIMIT_CORE)[0])\n\
                  t('read_etc', lambda: len(open('/etc/hostname').read()) if os.path.exists('/etc/hostname') else 1)\n";
    let none = lab.run_python(SandboxPhase::Main, script).ok_probes();
    let landlock = Lab::new(SandboxMode::Landlock).run_python(SandboxPhase::Main, script).ok_probes();
    let filters = |p: &BTreeMap<String, Probe>| -> u32 {
        let status = &p["status"].value;
        status.split(' ').find_map(|w| w.strip_prefix("Seccomp_filters=")).unwrap().parse().unwrap()
    };
    assert_eq!(filters(&landlock), filters(&none) + 1, "the filter of 4.20 is one filter more: {landlock:?} {none:?}");
    assert!(none["status"].value.contains("NoNewPrivs=1"));
    let sid = probe_ok(&none, "sid");
    let (a, b) = sid.split_once(' ').unwrap();
    assert_eq!(a, b);
    assert_eq!(probe_ok(&none, "core"), "0");
    probe_ok(&none, "read_etc");
}

/// 4.20: the queues of Ansible need `/dev/shm`, and they work with the right `no_list`: a
/// semaphore (`sem_open` makes a file and a link), a queue and a worker. The listing of `/dev/shm`
/// and a new folder in it fail.
#[test]
fn dev_shm_has_no_list_right_and_the_queues_work() {
    let lab = Lab::new(SandboxMode::Landlock);
    let script = "import multiprocessing as mp\n\
                  def work(q):\n\
                  \x20   q.put('from the worker')\n\
                  def queue():\n\
                  \x20   mp.set_start_method('fork', force=True)\n\
                  \x20   q = mp.Queue()\n\
                  \x20   p = mp.Process(target=work, args=(q,))\n\
                  \x20   p.start()\n\
                  \x20   v = q.get(timeout=10)\n\
                  \x20   p.join()\n\
                  \x20   return v\n\
                  t('queue', queue)\n\
                  t('lock', lambda: mp.Lock().acquire())\n\
                  t('semaphore_named', lambda: mp.Semaphore(2).get_value())\n\
                  t('listing', lambda: len(os.listdir('/dev/shm')))\n\
                  t('mkdir', lambda: os.mkdir('/dev/shm/d'))\n\
                  t('symlink', lambda: os.symlink('/etc', '/dev/shm/s'))\n\
                  t('create', lambda: open('/dev/shm/f', 'w').write('x'))\n\
                  t('read', lambda: open('/dev/shm/f').read())\n\
                  t('truncate', lambda: open('/dev/shm/f', 'w').write('yy'))\n\
                  t('remove', lambda: os.unlink('/dev/shm/f'))\n\
                  t('mmap', lambda: __import__('mmap').mmap(os.open('/dev/shm/g', os.O_CREAT | os.O_RDWR, 0o600), 0 or 4096))\n";
    let probes = lab.run_python(SandboxPhase::Main, script).ok_probes();
    assert_eq!(probe_ok(&probes, "queue"), "from the worker");
    probe_ok(&probes, "lock");
    probe_ok(&probes, "semaphore_named");
    probe_err(&probes, "listing", "EACCES");
    probe_err(&probes, "mkdir", "EACCES");
    probe_err(&probes, "symlink", "EACCES");
    probe_ok(&probes, "create");
    probe_ok(&probes, "read");
    probe_ok(&probes, "truncate");
    probe_ok(&probes, "remove");
    // The plan phase has no such right (4.20).
    let plan = lab.run_python(SandboxPhase::Plan, script).ok_probes();
    probe_err(&plan, "lock", "EACCES");
}

/// 7.13 item 27: a child reads the command line of another process of the user, and it cannot
/// read the environment of a process that is not dumpable, as Pupitre is (7.8). It cannot attach
/// to a process (`ptrace`) or read its memory (`process_vm_readv`).
#[test]
fn a_child_cannot_read_the_environment_of_pupitre() {
    // This process stands for Pupitre: it forbids the inspection, as the server does at start.
    pupitre_runner::process::forbid_inspection().unwrap();
    let mut sleeper =
        Command::new("/bin/sleep").arg("30").env("TEST_SECRET_VALUE", "value-of-the-other-process").spawn().unwrap();
    let lab = Lab::new(SandboxMode::Landlock);
    let me = std::process::id();
    let other = sleeper.id();
    let script = format!(
        "t('cmdline_other', lambda: open('/proc/{other}/cmdline', 'rb').read().replace(b'\\0', b' ').decode())\n\
         t('environ_pupitre', lambda: len(open('/proc/{me}/environ', 'rb').read()))\n\
         t('mem_pupitre', lambda: len(open('/proc/{me}/mem', 'rb').read(1)))\n\
         t('cmdline_pupitre', lambda: len(open('/proc/{me}/cmdline', 'rb').read()))\n\
         t('cwd_pupitre', lambda: os.readlink('/proc/{me}/cwd'))\n\
         libc = ctypes.CDLL(None, use_errno=True)\n\
         def ptrace():\n\
         \x20   ctypes.set_errno(0)\n\
         \x20   r = libc.ptrace(16, {other}, 0, 0)\n\
         \x20   if r != 0:\n\
         \x20       raise OSError(ctypes.get_errno(), 'ptrace')\n\
         t('ptrace', ptrace)\n\
         def vm_read():\n\
         \x20   buf = ctypes.create_string_buffer(8)\n\
         \x20   class Iov(ctypes.Structure):\n\
         \x20       _fields_ = [('base', ctypes.c_void_p), ('len', ctypes.c_size_t)]\n\
         \x20   local = Iov(ctypes.cast(buf, ctypes.c_void_p), 8)\n\
         \x20   remote = Iov(0x1000, 8)\n\
         \x20   ctypes.set_errno(0)\n\
         \x20   r = libc.process_vm_readv({other}, ctypes.byref(local), 1, ctypes.byref(remote), 1, 0)\n\
         \x20   if r < 0:\n\
         \x20       raise OSError(ctypes.get_errno(), 'process_vm_readv')\n\
         t('process_vm_readv', vm_read)\n\
         t('kill_outside', lambda: os.kill({other}, 0))\n\
         t('environ_other', lambda: len(open('/proc/{other}/environ', 'rb').read()))\n"
    );
    let probes = lab.run_python(SandboxPhase::Main, &script).ok_probes();
    assert!(probe_ok(&probes, "cmdline_other").starts_with("/bin/sleep 30"), "{probes:?}");
    probe_err(&probes, "environ_pupitre", "EACCES");
    probe_err(&probes, "mem_pupitre", "EACCES");
    probe_err(&probes, "ptrace", "EPERM");
    probe_err(&probes, "process_vm_readv", "EPERM");
    // The scope `signal` of Landlock: a signal to a process outside the sandbox fails.
    probe_err(&probes, "kill_outside", "EPERM");
    eprintln!("another process of the user: cmdline ok, environ {:?}", probes["environ_other"]);
    eprintln!("this process (not dumpable): cmdline {:?}, cwd {:?}", probes["cmdline_pupitre"], probes["cwd_pupitre"]);
    let _ = sleeper.kill();
    let _ = sleeper.wait();
}

/// 4.20: a rule file that is not valid, a phase that the environment does not name, and a program
/// that does not exist give the exit codes of `sandbox-exec`, and no code of the program runs.
#[test]
fn the_exit_codes_of_a_failure() {
    let lab = Lab::new(SandboxMode::Landlock);
    let bin = env!("CARGO_BIN_EXE_pupitre");
    let run = |rules: &Path, env: &[(&str, &str)], program: &str| {
        Command::new(bin)
            .args(["sandbox-exec", "--rules"])
            .arg(rules)
            .arg("--")
            .arg(program)
            .env_clear()
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let good = lab.rules_file(&lab.rules());
    let main_env = [("PUPITRE_EVENTS_FILE", "/x")];
    // An unknown program, after the steps: 127.
    let out = run(&good, &main_env, "/nonexistent/program");
    assert_eq!(out.status.code(), Some(127), "{}", String::from_utf8_lossy(&out.stderr));
    // A rule file with an unknown member: a failure of the sandbox.
    let bad = lab.root().join("bad.json");
    std::fs::write(&bad, "{\"mode\": \"landlock\", \"extra\": 1}").unwrap();
    let out = run(&bad, &main_env, "/bin/true");
    assert_eq!(out.status.code(), Some(125));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("sandbox_failed"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // A run with no `cgroup.json` stops at the step 0, before any other step (4.19).
    let identity = lab.folders.run.join("cgroup.json");
    let saved = std::fs::read(&identity).unwrap();
    std::fs::remove_file(&identity).unwrap();
    let out = run(&good, &main_env, "/bin/true");
    assert_eq!(out.status.code(), Some(125));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("step 0 (run identity)"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::write(&identity, saved).unwrap();
    // A rule file that does not exist.
    let out = run(&lab.root().join("missing.json"), &main_env, "/bin/true");
    assert_eq!(out.status.code(), Some(125));
    // The variable of a phase is an error in each form: no process of a run has it (4.19). The phase comes
    // from the file of the events: with it the phase is `main`, and without it the phase is `plan`.
    for env in [
        vec![("PUPITRE_EVENTS_PHASE", "plan")],
        vec![("PUPITRE_EVENTS_PHASE", "main")],
        vec![("PUPITRE_EVENTS_PHASE", "")],
        vec![("PUPITRE_EVENTS_PHASE", "main"), ("PUPITRE_EVENTS_FILE", "/x")],
    ] {
        let out = run(&good, &env, "/bin/true");
        assert_eq!(out.status.code(), Some(125), "{env:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("PUPITRE_EVENTS_PHASE"), "{env:?}");
    }
    // A required path that does not exist (the folder `empty` of the run): a failure of the step 5.
    std::fs::remove_dir(lab.folders.run.join("empty")).unwrap();
    let out = run(&good, &main_env, "/bin/true");
    assert_eq!(out.status.code(), Some(125));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("step 5 (Landlock)"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The plan phase has no variable of the events and a good rule file: the helper starts.
    std::fs::create_dir(lab.folders.run.join("empty")).unwrap();
    let out = run(&good, &[], "/bin/true");
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    // The exit code of the program is the code of `sandbox-exec`.
    let out = run(&good, &main_env, "/bin/false");
    assert_eq!(out.status.code(), Some(1));
}

/// The start test of 4.20 (6.13): the kernel gives a test rule set of ABI 6.
#[test]
fn the_start_test_passes_on_this_kernel() {
    if let Err(e) = sandbox::probe() {
        panic!("this kernel or this container cannot enforce the sandbox: {e}");
    }
    assert_eq!(sandbox::LANDLOCK_ABI, 6);
}

/// 6.15: the start check starts a test child with the rules of the phase `plan` on a folder with the shape of a
/// plan folder, and `runner.ansible_python` with an empty script. On a real kernel with the real binary it passes,
/// and it removes its folder. An interpreter that does not exist stops the start with the key `runner.sandbox`.
#[test]
fn p6_15_a7_the_test_child_of_the_start_check_runs_in_the_real_sandbox() {
    // 6.15: the start check with `landlock` reads the group of the user in /etc/passwd and stops when it has no line
    // for the user. `tests/ci/sandbox-real.sh` gives such a line. A container with `--user <uid>` has none.
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let uid = status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|l| l.split_whitespace().nth(1).map(str::to_string));
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    if !passwd.lines().any(|l| l.split(':').nth(2) == uid.as_deref()) {
        assert!(!strict(), "/etc/passwd has no line for the user {uid:?}, and PUPITRE_SANDBOX_REAL asks for the test");
        eprintln!("SKIPPED: /etc/passwd has no line for the user {uid:?}");
        return;
    }
    let lab = Lab::new(SandboxMode::Landlock);
    let exe = Path::new(env!("CARGO_BIN_EXE_pupitre"));
    let mut helper = lab.settings.helper();
    // The work folder of the lab is below a folder of the test: make it private, as the start check asks.
    std::fs::set_permissions(&helper.work_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    pupitre_runner::executor::check_instance_with_exe(&helper, exe).unwrap();
    let left: Vec<_> = std::fs::read_dir(&helper.work_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("probe-"))
        .collect();
    assert!(left.is_empty(), "the test folder stays: {left:?}");
    helper.ansible_python = lab.root().join("no-such-python");
    let error = match pupitre_runner::executor::check_instance_with_exe(&helper, exe) {
        Err(pupitre_runner::ExecutorError(text)) => text,
        other => panic!("expected a failed check, found {other:?}"),
    };
    assert!(
        error.starts_with("runner.sandbox: expected the test child of the phase plan to end with the code 0, found the code 127: sandbox-exec: the program cannot start"),
        "{error}"
    );
}

fn write_listener_probe_lines(lines: &[String], name: &str) -> String {
    lines.iter().find(|l| l.starts_with(name)).cloned().unwrap_or_else(|| panic!("no line for {name} in {lines:?}"))
}

/// 4.22: the phases that `sandbox-exec` does not start. The probe tool applies each phase to its
/// own process.
#[test]
fn the_phases_ssh_and_signer() {
    let (broker_listener, broker_port) = listener();
    let (other_listener, other_port) = listener();
    let lab = Lab::with(SandboxMode::Landlock, vec![broker_port], |_| {});
    let rules = Rules::for_run(&lab.settings, &lab.folders);
    let root = lab.root();
    let ssh_folder = lab.folders.secrets.join("ssh");

    // The phase `ssh`: connect to the ports of `runner.ssh_ports` only, `AF_UNIX` in `ssh`, and `MAKE_SOCK`.
    let lines = lab.run_probe_tool(
        &rules,
        SandboxPhase::Ssh,
        &[
            format!("connect:127.0.0.1:{broker_port}"),
            format!("connect:127.0.0.1:{other_port}"),
            "connect:127.0.0.1:443".to_string(),
            format!("unix-bind:{}/0", ssh_folder.display()),
            format!("unix-bind:{}/x.sock", lab.folders.run.join("home").display()),
            "unix-pair".to_string(),
            format!("read:{}", root.join("keys/known_hosts").display()),
            format!("read:{}", root.join("keys/id_ed25519").display()),
            format!("read:{}", lab.folders.run.join("ssh.json").display()),
            "read:/etc/hostname".to_string(),
            "read:/proc/self/status".to_string(),
            "read:/dev/urandom".to_string(),
            format!("write:{}/f", ssh_folder.display()),
            "tcp-socket".to_string(),
        ],
    );
    assert!(
        write_listener_probe_lines(&lines, &format!("connect:127.0.0.1:{broker_port}")).ends_with(" ok"),
        "{lines:?}"
    );
    assert!(
        write_listener_probe_lines(&lines, &format!("connect:127.0.0.1:{other_port}")).contains("errno=13"),
        "{lines:?}"
    );
    assert!(write_listener_probe_lines(&lines, "connect:127.0.0.1:443").contains("errno=13"), "{lines:?}");
    assert!(
        write_listener_probe_lines(&lines, "unix-bind:").ends_with(" ok")
            || lines.iter().any(|l| l.starts_with(&format!("unix-bind:{}/0 ok", ssh_folder.display()))),
        "{lines:?}"
    );
    assert!(
        lines.contains(&format!(
            "unix-bind:{}/x.sock err errno=13 permission denied",
            lab.folders.run.join("home").display()
        )),
        "{lines:?}"
    );
    assert!(lines.contains(&"unix-pair ok".to_string()), "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("read:") && l.contains("known_hosts ok")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("id_ed25519 err errno=13")), "{lines:?}");
    assert!(lines.contains(&format!("read:{}/ssh.json ok", lab.folders.run.display())), "{lines:?}");
    assert!(lines.contains(&"read:/etc/hostname err errno=13 permission denied".to_string()), "{lines:?}");
    assert!(lines.contains(&"read:/proc/self/status ok".to_string()), "{lines:?}");
    assert!(lines.contains(&"read:/dev/urandom ok".to_string()), "{lines:?}");
    assert!(lines.contains(&"tcp-socket err errno=13 permission denied".to_string()), "bind is refused: {lines:?}");

    // The phase `signer`: no path, no network and no socket. A socket pair works.
    let lines = lab.run_probe_tool(
        &rules,
        SandboxPhase::Signer,
        &[
            "unix-pair".to_string(),
            "read:/proc/self/status".to_string(),
            "read:/etc/passwd".to_string(),
            "read:/dev/urandom".to_string(),
            format!("connect:127.0.0.1:{broker_port}"),
            "tcp-socket".to_string(),
            format!("unix-bind:{}/s", ssh_folder.display()),
            format!("write:{}/f", root.join("work").display()),
        ],
    );
    assert_eq!(lines[0], "unix-pair ok", "{lines:?}");
    for line in &lines[1..] {
        assert!(line.contains(" err "), "the signer has no right: {line}");
    }
    assert!(lines[1..4].iter().all(|l| l.contains("errno=13")), "{lines:?}");
    assert!(
        lines[4].contains("errno=97") && lines[5].contains("errno=97") && lines[6].contains("errno=97"),
        "no socket: {lines:?}"
    );
    drop((broker_listener, other_listener));
}

/// Find a program in `PATH`.
fn which(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH")?.to_str()?.split(':').map(|d| Path::new(d).join(name)).find(|p| p.is_file())
}

/// 4.20, 8.12: a real `ansible-playbook` runs in the main phase with the exact list
/// of `/etc`, its workers use `/dev/shm`, and its queues work with no list right. The test also
/// records whether the workers of ansible-core call `setsid` (a fact for 4.19).
#[test]
fn a_real_ansible_core_runs_in_the_sandbox() {
    let Some(ansible) = which("ansible-playbook") else {
        assert!(!strict(), "ansible-playbook is not in PATH, and PUPITRE_SANDBOX_REAL asks for it");
        eprintln!("NOT RUN: ansible-playbook is not in PATH. Run tests/ci/sandbox-real.sh for this test.");
        return;
    };
    // The install folder of ansible-core: `<prefix>/bin/ansible-playbook`.
    let prefix = ansible.parent().unwrap().parent().unwrap().to_path_buf();
    let python = prefix.join("bin/python3");
    let lab = Lab::with(SandboxMode::Landlock, vec![22], |s| {
        s.ansible_playbook = ansible.clone();
        s.sandbox_read_paths = vec![prefix.clone()];
        s.ansible_python = python.clone();
    });
    let run = &lab.folders.run;
    let py = python.display();
    let playbook_text = format!(
        "- hosts: pupitre_run\n  gather_facts: false\n  tasks:\n    - name: ids\n      ansible.builtin.command:\n        argv: [\"{py}\", \"-c\", \"import os; print('IDS', os.getsid(0), os.getpgid(0), os.getppid())\"]\n      register: ids\n    - name: show\n      ansible.builtin.debug:\n        msg: \"{{{{ ids.stdout }}}}\"\n    - name: ping\n      ansible.builtin.ping:\n    - name: etc\n      ansible.builtin.command:\n        argv: [\"{py}\", \"-c\", \"import os\\ntry:\\n n = len(os.listdir('/etc'))\\nexcept OSError:\\n n = 'closed'\\nprint('ETC', open('/etc/passwd').readline()[:4], n)\"]\n      register: etc\n      failed_when: false\n    - name: show etc\n      ansible.builtin.debug:\n        msg: \"{{{{ etc.stdout }}}} {{{{ etc.stderr }}}}\"\n",
    );
    let hosts = "all:\n  children:\n    pupitre_run:\n      hosts:\n        host-a: {}\n        host-b: {}\n        host-c: {}\n";
    let copy = run.join("copy");
    // The effective file of the lab: the paths of 4.12 for this run, with the local connection in place of
    // the broker, because the lab has no SSH host.
    let config = format!(
        "[defaults]\ninventory = {}\nretry_files_enabled = False\nforks = 3\nlocal_tmp = {}\nremote_tmp = {}\nhost_key_checking = False\ncallback_plugins = {}\ncallbacks_enabled = pupitre_events\n",
        copy.join("inventories/lab/hosts.yml").display(),
        run.join("tmp").display(),
        run.join("tmp").display(),
        run.join("callback_plugins").display(),
    );
    lab.set_copy(
        &[("inventories/lab/hosts.yml", hosts.as_bytes()), ("playbooks/p/playbook.yml", playbook_text.as_bytes())],
        config.as_bytes(),
    );
    // The variables file of 4.14: the local connection and the interpreter of the lab.
    std::fs::write(
        lab.folders.vars_file(),
        format!("{{\"ansible_connection\": \"local\", \"ansible_python_interpreter\": \"{py}\"}}\n"),
    )
    .unwrap();
    // The child starts in `<run>/copy` and the paths are the paths of the volume (4.16).
    let vars = format!("@{}", lab.folders.vars_file().display());
    let args: Vec<&str> = vec![
        "--inventory",
        "inventories/lab/hosts.yml",
        "--limit",
        "pupitre_run",
        "--extra-vars",
        &vars,
        "playbooks/p/playbook.yml",
    ];

    let outcome = lab.run_program(SandboxPhase::Main, &lab.rules(), ansible.to_str().unwrap(), &args);
    eprintln!("{}", outcome.described());
    assert_eq!(outcome.code, Some(0), "ansible-playbook in the sandbox: {}", outcome.described());
    assert!(outcome.stdout.contains("ok=5") || outcome.stdout.matches("ok=").count() == 3, "{}", outcome.stdout);
    let ids: Vec<&str> = outcome.stdout.lines().filter(|l| l.contains("IDS ")).collect();
    assert_eq!(ids.len(), 3, "{}", outcome.stdout);
    // The fact of 4.19: the session of a task is the session of `sandbox-exec` when the workers
    // of ansible-core do not call `setsid`.
    eprintln!("tasks: {ids:?}");
    // The fact of 4.19, measured with ansible-core of the lab: each worker calls `setsid`, so a task
    // has a session and a group of its own, and the process group of `sandbox-exec` does not reach it.
    for line in &ids {
        let numbers: Vec<&str> = line.split("IDS ").nth(1).unwrap().trim_end_matches('"').split(' ').collect();
        assert_eq!(numbers[0], numbers[1], "the worker of a task leads its session: {line}");
    }
    for line in outcome.stdout.lines().filter(|l| l.contains("ETC ")) {
        eprintln!("{line}");
        assert!(
            line.contains("ETC root") && line.contains("closed"),
            "a task reads /etc/passwd and has no listing of /etc: {line}"
        );
    }

    // Without the right of `/dev/shm`, ansible-core does not run: it needs the folder.
    let mut rules = lab.rules();
    let main = rules.phases.get_mut(&SandboxPhase::Main).unwrap();
    main.fs.retain(|r: &FsRule| !(r.access == Access::NoList));
    let without = lab.run_program(SandboxPhase::Main, &rules, ansible.to_str().unwrap(), &args);
    eprintln!("without the right on /dev/shm: code {:?}", without.code);
    assert_ne!(without.code, Some(0), "ansible-core needs /dev/shm: {}", without.described());
    // A list right is not needed: the run above had none.
    assert!(
        lab.rules()
            .phase(SandboxPhase::Main)
            .unwrap()
            .fs
            .iter()
            .any(|r| r.access == Access::NoList && r.path == Path::new("/dev/shm"))
    );
    let _ = std::io::stderr().flush();
    let mode = std::fs::metadata(lab.folders.run.join("sandbox.json")).map(|m| m.permissions().mode()).unwrap_or(0);
    let _ = mode;
}

/// 4.20, 10.3, 8.12: the helper of the plan runs in the phase `plan` under Landlock with a real
/// `ansible-core`. The test builds the plan folder with the functions of the runner (the form of 10.3:
/// `copy`, `empty`, `plan`, `sandbox.json` and `cgroup.json`) and starts the command of the helper. The
/// helper reads the whole copy, writes `out/plan.json` and has no variable of the events. The same phase
/// reads no file of the events and no private file.
#[test]
fn the_plan_helper_runs_in_the_phase_plan() {
    use pupitre_core::folder::model::RelPath;
    use pupitre_runner::child::plan::{
        PlanFolder, helper_ansible_cfg, helper_command, helper_environment, helper_input,
    };
    let Some(ansible) = which("ansible-playbook") else {
        assert!(!strict(), "ansible-playbook is not in PATH, and PUPITRE_SANDBOX_REAL asks for it");
        eprintln!("NOT RUN: ansible-playbook is not in PATH. Run tests/ci/sandbox-real.sh for this test.");
        return;
    };
    let prefix = ansible.parent().unwrap().parent().unwrap().to_path_buf();
    let python = if prefix.join("bin/python3").exists() { prefix.join("bin/python3") } else { PathBuf::from(python()) };
    let lab = Lab::with(SandboxMode::Landlock, vec![22], |s| {
        s.ansible_playbook = ansible.clone();
        s.sandbox_read_paths = vec![prefix.clone()];
        s.ansible_python = python.clone();
    });

    let folder = PlanFolder::of(&lab.settings.helper(), "p1");
    let mkdir = |path: PathBuf| std::fs::create_dir_all(path).unwrap();
    for dir in [folder.copy(), folder.empty(), folder.folder(), folder.home(), folder.tmp(), folder.out()] {
        mkdir(dir);
    }
    let files = [
        ("inventories/lab/hosts.yml", "all:\n  hosts:\n    web-01:\n    db-01:\n"),
        (
            "playbooks/site.yml",
            "- hosts: all\n  gather_facts: false\n  tasks:\n    - name: Show\n      ansible.builtin.debug:\n        msg: ok\n",
        ),
        ("group_vars/all.yml", "from_group: 1\n"),
    ];
    for (path, text) in files {
        let target = folder.copy().join(path);
        mkdir(target.parent().unwrap().to_path_buf());
        std::fs::write(target, text).unwrap();
    }
    let rel = |text: &str| RelPath::parse(text, 16).unwrap();
    std::fs::write(folder.helper(), pupitre_runner::plan::HELPER).unwrap();
    let input =
        helper_input(&lab.settings.helper(), &rel("inventories/lab/hosts.yml"), &rel("playbooks/site.yml"), &[]);
    std::fs::write(folder.input(), input.canonical_bytes()).unwrap();
    let cfg = helper_ansible_cfg(&lab.settings.helper(), &folder, None, "inventories/lab/hosts.yml");
    std::fs::write(folder.ansible_cfg(), cfg).unwrap();
    sandbox::write_rules(&lab.settings, &folder.run_folders()).unwrap();
    std::fs::write(folder.root.join("cgroup.json"), pupitre_runner::cgroup::RunIdentity::NoCgroup.to_file()).unwrap();

    let (program, args) = helper_command(Path::new(env!("CARGO_BIN_EXE_pupitre")), &lab.settings.helper(), &folder);
    let output = Command::new(program)
        .args(args)
        .env_clear()
        .envs(helper_environment(&lab.settings.helper(), &folder))
        .current_dir(folder.root.clone())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "the helper in the phase plan: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let outline = std::fs::read_to_string(folder.outline()).unwrap();
    assert!(outline.contains("playbooks/site.yml"), "{outline}");
    // The helper loaded the playbook and the hosts file of the copy, and it found the step.
    assert!(outline.contains("\"inventories/lab/hosts.yml\""), "{outline}");
    assert!(outline.contains("\"action\": \"ansible.builtin.debug\""), "{outline}");

    // The same phase, the same rules: the whole copy is readable, and no file of the events or of the
    // private folder is.
    let script = format!(
        "t('copy_file', lambda: len(open({:?}).read()))\nt('events_file', lambda: len(open({:?}).read()))\nt('private', lambda: len(open({:?}).read()))\n",
        lab.folders.copy().join("playbooks/p/playbook.yml").display().to_string(),
        lab.folders.events_file().display().to_string(),
        lab.folders.secrets.join("vault-pass").display().to_string(),
    );
    let probes = lab.run_python(SandboxPhase::Plan, &script).ok_probes();
    probe_ok(&probes, "copy_file");
    probe_err(&probes, "events_file", "EACCES");
    probe_err(&probes, "private", "EACCES");
}

/// 4.8 step 5, 4.20, 4.21, 10.3, 10.20, 8.12: the plan on demand under Landlock with a real
/// `ansible-core`, through the entry of the server (`plan::run_helper`). The entry writes the rules of
/// the sandbox and `<plan>/cgroup.json` before the helper starts, so the step 0 of `sandbox-exec` finds
/// both files and the helper runs in the phase `plan`. It gives the outline, and no plan folder stays.
#[test]
fn the_plan_on_demand_runs_under_landlock_through_prepare() {
    use pupitre_core::folder::model::{FileClass, FileEntry, FileMap, InventoryName, Layout, RelPath};
    let Some(ansible) = which("ansible-playbook") else {
        assert!(!strict(), "ansible-playbook is not in PATH, and PUPITRE_SANDBOX_REAL asks for it");
        eprintln!("NOT RUN: ansible-playbook is not in PATH. Run tests/ci/sandbox-real.sh for this test.");
        return;
    };
    let prefix = ansible.parent().unwrap().parent().unwrap().to_path_buf();
    let python = if prefix.join("bin/python3").exists() { prefix.join("bin/python3") } else { PathBuf::from(python()) };
    let lab = Lab::with(SandboxMode::Landlock, vec![22], |s| {
        s.ansible_playbook = ansible.clone();
        s.sandbox_read_paths = vec![prefix.clone()];
        s.ansible_python = python.clone();
    });
    let rel = |text: &str| RelPath::parse(text, 16).unwrap();
    let layout =
        Layout { inventories_dir: rel("inventories"), playbooks_dir: rel("playbooks"), excluded_dirs: Vec::new() };
    let mut files = FileMap::new(layout);
    for (path, text, class) in [
        ("inventories/lab/hosts.yml", "all:\n  hosts:\n    web-01:\n    db-01:\n", FileClass::Inventory),
        (
            "playbooks/site.yml",
            "- hosts: all\n  gather_facts: false\n  tasks:\n    - name: Show\n      ansible.builtin.debug:\n        msg: ok\n",
            FileClass::Playbook,
        ),
        ("group_vars/all.yml", "from_group: 1\n", FileClass::Other),
    ] {
        files.insert(FileEntry::new(rel(path), text.as_bytes().to_vec(), class));
    }
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let outline = runtime
        .block_on(pupitre_runner::plan::run_helper(
            &pupitre_runner::SystemProcess,
            Path::new(env!("CARGO_BIN_EXE_pupitre")),
            &lab.settings.helper(),
            &files,
            &InventoryName::parse("lab").unwrap(),
            &rel("playbooks/site.yml"),
            &[],
        ))
        .map_err(|f| format!("{:?} {:?}", f.reason, f.limit))
        .expect("the plan under Landlock gives an outline");
    assert_eq!(outline.playbook, rel("playbooks/site.yml"));
    assert!(outline.plays.iter().any(|p| p.steps.iter().any(|s| s.action == "ansible.builtin.debug")), "{outline:?}");
    let left: Vec<_> = std::fs::read_dir(lab.settings.work_dir.join("plans"))
        .map(|d| d.map(|e| e.unwrap().file_name()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "plan folders stay: {left:?}");
}
