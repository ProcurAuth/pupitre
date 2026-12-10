// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the folders, the files, the environment and the command line of the child (4.11, 4.12,
//! 4.14, 4.15, 4.16, 4.18, 4.19, 4.21, 4.25).

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use pupitre_core::json::Json;
use pupitre_core::run::{RunMode, RunVarValue};
use pupitre_runner::child::RunFolders;
use pupitre_runner::child::run::{
    child_environment, command, effective_config, make_folders, pid_file_bytes, read_pid_file, spawn_spec,
    write_pid_file, write_plugin, write_private_files,
};
use pupitre_runner::child::sandbox::{Access, Rules, SandboxPhase};
use pupitre_runner::process::ProcessIdentity;

use support::{record, settings};

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn folders(work: &Path) -> RunFolders {
    RunFolders::of(&settings(work), "01234567-89ab-7cde-8f01-23456789abcd")
}

/// 4.19: the child gets exactly these variables and no other one.
#[test]
fn p4_19_the_environment_has_exactly_the_listed_variables() {
    let work = Path::new("/var/lib/pupitre-test");
    let f = folders(work);
    let env = child_environment(&settings(work), &f);
    let run = f.run.to_string_lossy().into_owned();
    let expected = [
        ("PATH", "/usr/local/bin:/usr/bin:/bin".to_string()),
        ("HOME", format!("{run}/home")),
        ("TMPDIR", format!("{run}/tmp")),
        ("LANG", "C.UTF-8".to_string()),
        ("LC_ALL", "C.UTF-8".to_string()),
        ("ANSIBLE_CONFIG", format!("{run}/copy/ansible.cfg")),
        ("ANSIBLE_LOCAL_TEMP", format!("{run}/tmp")),
        ("PYTHONDONTWRITEBYTECODE", "1".to_string()),
        ("PYTHONSAFEPATH", "1".to_string()),
        ("PUPITRE_EVENTS_FILE", format!("{run}/events.jsonl")),
    ];
    let got: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let want: Vec<(&str, &str)> = expected.iter().map(|(k, v)| (*k, v.as_str())).collect();
    assert_eq!(got, want);
    assert!(env.iter().all(|(k, _)| k != "SSH_AUTH_SOCK" && k != "PUPITRE_EVENTS_PHASE"));
}

/// 4.16, 4.21: the child starts in `<run>/copy`, through `sandbox-exec`, with the output in
/// `<run>/output.log`.
#[test]
fn p4_21_the_spawn_spec_starts_sandbox_exec_in_the_copy() {
    let work = Path::new("/var/lib/pupitre-test");
    let f = folders(work);
    let exe = PathBuf::from("/usr/bin/pupitre");
    let spec = spawn_spec(&exe, &settings(work), &record(), &f);
    assert_eq!(spec.program, exe);
    let rules = f.rules().to_string_lossy().into_owned();
    assert_eq!(&spec.args[..5], ["sandbox-exec", "--rules", rules.as_str(), "--", "/opt/ansible/bin/ansible-playbook"]);
    // The arguments of ansible-playbook come from the command line of 4.16.
    let argv = command(&record(), &f).argv;
    assert_eq!(spec.args[5..], argv[..]);
    assert!(argv.iter().any(|a| a == "inventories/production/hosts.yml" || a.ends_with("hosts.yml")), "{argv:?}");
    assert_eq!(spec.cwd, f.copy());
    assert_eq!(spec.output, f.run.join("output.log"));
    assert!(spec.own_session);
    assert_eq!(spec.env, child_environment(&settings(work), &f));
    // The arguments hold no secret: the private folder only holds the names of files.
    assert!(spec.args.iter().all(|a| !a.contains("password")));
}

/// 4.11, 4.18: the folders and the empty event file.
#[test]
fn p4_11_the_folders_are_made_with_their_modes() {
    let work = tempfile::tempdir().unwrap();
    let f = folders(work.path());
    make_folders(&f).unwrap();
    for dir in [&f.run, &f.secrets] {
        assert_eq!(mode(dir), 0o700, "{dir:?}");
    }
    for dir in [f.home(), f.tmp(), f.render(), f.ssh_dir(), f.callback_plugins()] {
        assert_eq!(mode(&dir), 0o700, "{dir:?}");
    }
    assert_eq!(mode(&f.empty()), 0o500);
    assert_eq!(fs::read(f.events_file()).unwrap(), b"");
    assert_eq!(mode(&f.events_file()), 0o600);
    assert!(fs::read_dir(f.empty()).unwrap().next().is_none());
    assert!(fs::read_dir(f.render()).unwrap().next().is_none());
    // A second call changes nothing and keeps the bytes of the event file.
    fs::write(f.events_file(), b"{}\n").unwrap();
    make_folders(&f).unwrap();
    assert_eq!(fs::read(f.events_file()).unwrap(), b"{}\n");
}

/// 4.25: the plugin file is the built text, with the mode 0400, in a folder with the mode 0500.
#[test]
fn p4_25_the_plugin_is_the_built_text() {
    let work = tempfile::tempdir().unwrap();
    let f = folders(work.path());
    make_folders(&f).unwrap();
    write_plugin(&f).unwrap();
    let file = f.callback_plugins().join("pupitre_events.py");
    assert_eq!(fs::read_to_string(&file).unwrap(), pupitre_runner::plan::EVENTS_PLUGIN);
    assert_eq!(mode(&file), 0o400);
    assert_eq!(mode(&f.callback_plugins()), 0o500);
    // The step key is in the plugin and the marker line is gone.
    let text = pupitre_runner::plan::EVENTS_PLUGIN;
    assert!(!text.contains("goes here at build time"));
    assert!(text.contains("def "), "the built text holds code");
}

/// 4.14, 4.15, 4.18: the private files have the mode 0600. The vault password goes to `vault-pass`
/// and nowhere else.
#[test]
fn p4_18_the_private_files() {
    let work = tempfile::tempdir().unwrap();
    let f = folders(work.path());
    make_folders(&f).unwrap();
    let mut r = record();
    r.mode = RunMode::Check;
    r.vault = true;
    r.vars = vec![RunVarValue { name: "app_port".to_string(), value: Json::Int(8080) }];
    write_private_files(&f, &r, Some(b"correct horse battery")).unwrap();
    for file in [f.vars_file(), f.pupitre_file(), f.vault_pass()] {
        assert_eq!(mode(&file), 0o600, "{file:?}");
    }
    assert_eq!(fs::read(f.vault_pass()).unwrap(), b"correct horse battery");
    let vars = fs::read_to_string(f.vars_file()).unwrap();
    assert!(vars.contains("app_port") && vars.contains("8080"), "{vars}");
    let pupitre = fs::read_to_string(f.pupitre_file()).unwrap();
    assert!(pupitre.contains("\"pupitre_check\": true"), "{pupitre}");
    assert!(pupitre.contains(&r.id.to_string()), "{pupitre}");
    assert!(pupitre.contains(f.render().to_str().unwrap()), "{pupitre}");
    // No file of the run folder holds the password.
    for entry in walk(&f.run) {
        assert!(!String::from_utf8_lossy(&fs::read(entry).unwrap()).contains("battery"));
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

/// 4.14, 4.15: a run with no Run variable has no `vars.json`, and a run with no password has no
/// `vault-pass`.
#[test]
fn p4_14_no_variable_and_no_password_give_no_file() {
    let work = tempfile::tempdir().unwrap();
    let f = folders(work.path());
    make_folders(&f).unwrap();
    write_private_files(&f, &record(), None).unwrap();
    assert!(!f.vars_file().exists());
    assert!(!f.vault_pass().exists());
    assert!(f.pupitre_file().is_file());
    assert!(fs::read_to_string(f.pupitre_file()).unwrap().contains("\"pupitre_check\": false"));
}

/// 4.21: the pid file is a canonical object with four members, for each phase, and the reader
/// refuses each other form.
#[test]
fn p4_21_the_pid_file_reads_back_and_the_reader_is_closed() {
    let identity =
        ProcessIdentity { pid: 4242, start_time: 99_000, boot_id: "0b1c2d3e-0000-4000-8000-000000000001".to_string() };
    let bytes = pid_file_bytes(&identity, SandboxPhase::Main);
    assert_eq!(
        String::from_utf8(bytes.clone()).unwrap(),
        "{\n  \"boot_id\": \"0b1c2d3e-0000-4000-8000-000000000001\",\n  \"phase\": \"main\",\n  \"pid\": 4242,\n  \"start_time\": 99000\n}\n"
    );
    assert_eq!(read_pid_file(&bytes), Some((identity.clone(), SandboxPhase::Main)));
    for phase in SandboxPhase::ALL {
        assert_eq!(read_pid_file(&pid_file_bytes(&identity, phase)), Some((identity.clone(), phase)));
    }
    let text = String::from_utf8(bytes).unwrap();
    for bad in [
        text.replace("\"main\"", "\"other\""),
        text.replace("\"pid\": 4242,", "\"pid\": 4242, \"extra\": 1,"),
        text.replace("\"pid\": 4242,", ""),
        text.replace("4242", "\"4242\""),
        text.replace("4242", "-1"),
        "[]".to_string(),
        String::new(),
    ] {
        assert_eq!(read_pid_file(bad.as_bytes()), None, "{bad}");
    }
}

/// 4.21: the runner writes `<run>/pid` with the mode 0600.
#[test]
fn p4_21_the_pid_file_is_written() {
    let work = tempfile::tempdir().unwrap();
    let f = folders(work.path());
    make_folders(&f).unwrap();
    let me = pupitre_runner::process::read_stat(std::process::id()).unwrap();
    let identity = ProcessIdentity {
        pid: std::process::id(),
        start_time: me.1,
        boot_id: pupitre_runner::process::boot_id().unwrap_or_default(),
    };
    write_pid_file(&f, &identity).unwrap();
    assert_eq!(mode(&f.pid_file()), 0o600);
    assert_eq!(read_pid_file(&fs::read(f.pid_file()).unwrap()), Some((identity, SandboxPhase::Main)));
}

/// 4.12: the effective file has the forced options with the paths of this run.
#[test]
fn p4_12_the_effective_config_has_the_forced_options() {
    let work = Path::new("/var/lib/pupitre-test");
    let f = folders(work);
    let r = record();
    let bytes = effective_config(
        &settings(work),
        &r,
        &f,
        Some(b"[defaults]\nforks = 3\nremote_user = deploy\ncowpath = /usr/bin/perl\n"),
    )
    .unwrap();
    let text = String::from_utf8(bytes).unwrap();
    let run = f.run.to_string_lossy().into_owned();
    for row in [
        "forks = 3".to_string(),
        "remote_user = deploy".to_string(),
        "host_key_checking = True".to_string(),
        "callbacks_enabled = pupitre_events".to_string(),
        format!("callback_plugins = {run}/callback_plugins"),
        format!("inventory = {run}/copy/inventories/production/hosts.yml"),
        format!("roles_path = {run}/copy/roles"),
        "collections_path = /srv/ansible/collections".to_string(),
        format!("local_tmp = {run}/tmp"),
        "remote_tmp = $HOME/.ansible/tmp".to_string(),
    ] {
        assert!(text.contains(&row), "{row} is not in\n{text}");
    }
    assert!(!text.contains("vault_password_file"), "a run with no seal has no password file");
    assert!(!text.contains("private_key_file"));
    // An option that is neither forced nor permitted never reaches the effective file (4.12).
    assert!(!text.contains("cowpath"), "{text}");
    // A value of `forks` above `runner.forks` stops the run (4.12).
    assert!(effective_config(&settings(work), &r, &f, Some(b"[defaults]\nforks = 6\n")).is_err());
    // With a seal, the row of the password file shows.
    let mut sealed = record();
    sealed.vault = true;
    let text = String::from_utf8(effective_config(&settings(work), &sealed, &f, None).unwrap()).unwrap();
    assert!(text.contains(&format!("vault_password_file = {}/vault-pass", f.secrets.display())), "{text}");
    assert!(text.contains("forks = 5"));
}

/// 4.12 row `remote_tmp`, 4.19, 4.20: a controller play (`connection: local`) makes its temporary folder below
/// `remote_tmp`. ansible-core changes a `~` at the start of the value to `~<user>`, and the shell then gives the
/// passwd home of the user of the runner node, where the sandbox gives no right. So the effective file names
/// `$HOME`, the child gets `HOME = <run>/home`, and the phase `main` can read and write that folder.
#[test]
fn p4_12_the_temporary_folder_of_a_controller_play_is_in_the_run_home() {
    let work = Path::new("/var/lib/pupitre-test");
    let f = folders(work);
    let s = settings(work);
    // A folder file that names the passwd home, as the default of ansible-core does, has no effect.
    let folder_cfg: &[u8] = b"[defaults]\nremote_tmp = ~/.ansible/tmp\n";
    let text = String::from_utf8(effective_config(&s, &record(), &f, Some(folder_cfg)).unwrap()).unwrap();
    let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("remote_tmp")).collect();
    assert_eq!(rows, ["remote_tmp = $HOME/.ansible/tmp"], "{text}");
    let home = f.run.join("home");
    let env = child_environment(&s, &f);
    assert!(env.iter().any(|(k, v)| k == "HOME" && Path::new(v) == home), "{env:?}");
    let rules = Rules::for_run(&s, &f);
    let main = rules.phase(SandboxPhase::Main).expect("the phase main");
    assert!(main.paths_of(Access::ReadWrite).contains(&home.as_path()), "{:?}", main.paths_of(Access::ReadWrite));
}
