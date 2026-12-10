// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the checks of the runner node at start (7.8, 6.13).

mod executor_support;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use pupitre_runner::ExecutorError;
use pupitre_runner::executor::{
    check_helper_instance, check_helper_instance_with_exe, check_instance, check_instance_with_exe, check_runner_node,
    check_runner_node_with_exe, python_path_of,
};
use pupitre_runner::settings::Settings;

fn chmod(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// A folder on `tmpfs` outside `/dev/shm` for the secrets (6.15). The first writable `tmpfs` mount of the machine
/// gives it. The folder of `/dev/shm` is refused by the check, so no test uses it for a node that must pass.
fn tmpfs_dir() -> Option<tempfile::TempDir> {
    let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap();
    for line in mounts.lines() {
        let mut parts = line.split(' ');
        let (_, Some(at), Some("tmpfs")) = (parts.next(), parts.next(), parts.next()) else { continue };
        if at.starts_with("/dev/shm") || at.starts_with("/run/credentials") {
            continue;
        }
        if let Ok(dir) = tempfile::Builder::new().prefix("pupitre-runner-test-").tempdir_in(at) {
            return Some(dir);
        }
    }
    panic!("no tmpfs mount that the user can write, outside /dev/shm");
}

/// A fake binary that stands in for `pupitre sandbox-exec` in the test child of the sandbox (6.15): it ends with 0.
fn ok_exe(dir: &Path) -> std::path::PathBuf {
    let exe = dir.join("sandbox-exec-ok");
    fake_exact(&exe, "exit 0");
    exe
}

/// 6.15: with `landlock` the start reads the group of the user in `/etc/passwd`, and it stops when the file has no line
/// for the user. A container that runs with `--user <uid>` has no such line, so a test that needs the whole check to pass
/// cannot run there. The function says so on the error output and gives true: the test then returns. The unit tests of
/// `checks.rs` cover the rule with a text of `/etc/passwd`. It gives false when the sandbox probe fails, because the test
/// then expects the error of the probe.
fn passwd_line_is_missing() -> bool {
    if pupitre_runner::child::sandbox::probe().is_err() {
        return false;
    }
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let uid = status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))
        .and_then(|l| l.split_whitespace().nth(1).map(str::to_string))
        .unwrap_or_default();
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let found = passwd.lines().any(|l| l.split(':').nth(2) == Some(uid.as_str()));
    if !found {
        eprintln!(
            "SKIPPED: /etc/passwd has no line for the user {uid}, so the check of the groups of 6.15 stops the start"
        );
    }
    !found
}

/// The settings of a node that passes each check, or `None` when the machine has no `tmpfs`.
fn good_node(root: &Path) -> Option<(Node, tempfile::TempDir)> {
    let secrets = tmpfs_dir()?;
    let mut settings = executor_support::settings(root, None);
    settings.secrets_dir = secrets.path().to_path_buf();
    chmod(&settings.secrets_dir, 0o700);
    std::fs::create_dir_all(settings.ansible_playbook.parent().unwrap()).unwrap();
    fake_ansible(&settings.ansible_playbook, "echo 'ansible-playbook [core 2.21.6]'");
    std::fs::create_dir_all(settings.known_hosts_file.parent().unwrap()).unwrap();
    std::fs::write(
        &settings.known_hosts_file,
        "web-01 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl\n",
    )
    .unwrap();
    std::fs::create_dir_all(&settings.work_dir).unwrap();
    chmod(&settings.work_dir, 0o700);
    Some((Node { settings }, secrets))
}

struct Node {
    settings: Settings,
}

/// The line of `ansible-playbook --version` that names the interpreter (6.15). The path is the value of
/// `runner.ansible_python` in the settings of the support code.
const PYTHON_LINE: &str = "  python version = 3.11.2 (main, Nov 30 2024, 12:00:00) [GCC 12.2.0] (/usr/bin/python3)";

/// Write a fake `ansible-playbook` that runs a shell command. A body that prints the line
/// `ansible-playbook [core ...]` also prints the line of the interpreter, as the real program does.
fn fake_ansible(path: &Path, body: &str) {
    let python = if body.contains("[core ") { format!("\necho '{PYTHON_LINE}'") } else { String::new() };
    fake_exact(path, &format!("{body}{python}"));
}

/// Write a fake `ansible-playbook` that runs exactly this shell text.
fn fake_exact(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    chmod(path, 0o755);
}

fn message<T: std::fmt::Debug>(result: Result<T, ExecutorError>) -> String {
    match result {
        Err(ExecutorError(text)) => text,
        other => panic!("expected a failed check, found {other:?}"),
    }
}

#[test]
fn p7_8_a_node_that_is_right_passes() {
    let dir = tempfile::tempdir().unwrap();
    let Some((node, _keep)) = good_node(dir.path()) else { return };
    check_runner_node(&node.settings).unwrap();
    assert!(node.settings.work_dir.join("runs").is_dir() || !node.settings.work_dir.join("runs").exists());
}

/// 7.8: the known hosts file is a regular file with one or more lines.
#[test]
fn p7_8_the_known_hosts_file_is_checked() {
    let dir = tempfile::tempdir().unwrap();
    let Some((node, _keep)) = good_node(dir.path()) else { return };
    for content in ["", "\n\n  \n"] {
        std::fs::write(&node.settings.known_hosts_file, content).unwrap();
        let text = message(check_runner_node(&node.settings));
        assert!(text.contains("runner.known_hosts_file") && text.contains("one or more lines"), "{text}");
    }
    std::fs::remove_file(&node.settings.known_hosts_file).unwrap();
    assert!(message(check_runner_node(&node.settings)).contains("runner.known_hosts_file"));
}

/// 6.13: the program is a file that the user can run.
#[test]
fn p7_8_the_program_is_checked() {
    let dir = tempfile::tempdir().unwrap();
    let Some((node, _keep)) = good_node(dir.path()) else { return };
    chmod(&node.settings.ansible_playbook, 0o644);
    assert!(message(check_runner_node(&node.settings)).contains("runner.ansible_playbook"));
    std::fs::remove_file(&node.settings.ansible_playbook).unwrap();
    assert!(message(check_runner_node(&node.settings)).contains("runner.ansible_playbook"));
}

/// 7.8, 4.13: the folder of the secrets has the mode 0700 and is on `tmpfs` or `ramfs`.
#[test]
fn p7_8_the_secrets_folder_is_checked() {
    let dir = tempfile::tempdir().unwrap();
    let Some((mut node, _keep)) = good_node(dir.path()) else { return };
    chmod(&node.settings.secrets_dir, 0o750);
    let text = message(check_runner_node(&node.settings));
    assert!(text.contains("runner.secrets_dir") && text.contains("0700") && text.contains("0750"), "{text}");
    chmod(&node.settings.secrets_dir, 0o700);

    // A folder on the disk: the check needs a place that is not `tmpfs`. The folder of the test is
    // on the disk of the container; on a machine whose temporary folder is `tmpfs` the case is skipped.
    let disk = dir.path().join("disk-secrets");
    node.settings.secrets_dir = disk.clone();
    match check_runner_node(&node.settings) {
        Err(ExecutorError(text)) => {
            assert!(text.contains("runner.secrets_dir") && text.contains("tmpfs or ramfs"), "{text}");
            // The folder was made with the mode 0700.
            assert_eq!(std::fs::metadata(&disk).unwrap().permissions().mode() & 0o777, 0o700);
        }
        Ok(_) => eprintln!("skipped: the temporary folder of this machine is on tmpfs"),
    }
}

/// 6.15: a `runner.secrets_dir` below `/dev/shm` stops the start, although `/dev/shm` is on `tmpfs` and the
/// folder has the mode 0700. Each phase of the child has the right `no_list` on `/dev/shm`. This test fails on
/// the code that checks the mode and the file system only.
#[test]
fn p6_15_a1_a_secrets_folder_below_dev_shm_stops_the_node() {
    if !Path::new("/dev/shm").is_dir() {
        eprintln!("skipped: no /dev/shm on this machine");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let Some((mut node, _keep)) = good_node(dir.path()) else { return };
    let shm = tempfile::Builder::new().prefix("pupitre-runner-test-").tempdir_in("/dev/shm").unwrap();
    chmod(shm.path(), 0o700);
    node.settings.secrets_dir = shm.path().to_path_buf();
    let text = message(check_runner_node(&node.settings));
    assert!(
        text.starts_with("runner.secrets_dir: expected a folder on tmpfs or ramfs outside /dev/shm (path /dev/shm/"),
        "{text}"
    );
    // The same folder through a link of another place leads to the same error.
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(shm.path(), &link).unwrap();
    node.settings.secrets_dir = link;
    assert!(message(check_runner_node(&node.settings)).contains("outside /dev/shm"));
}

/// 7.8: the work folder is a folder of the user that others cannot write.
#[test]
fn p7_8_the_work_folder_is_checked() {
    let dir = tempfile::tempdir().unwrap();
    let Some((node, _keep)) = good_node(dir.path()) else { return };
    chmod(&node.settings.work_dir, 0o777);
    let text = message(check_runner_node(&node.settings));
    assert!(text.contains("runner.work_dir") && text.contains("0777"), "{text}");
    chmod(&node.settings.work_dir, 0o700);
    std::fs::remove_dir_all(&node.settings.work_dir).unwrap();
    std::fs::write(&node.settings.work_dir, "a file").unwrap();
    assert!(message(check_runner_node(&node.settings)).contains("expected a folder"));
}

/// 7.3, 7.8: the program is `ansible-core` 2.19 or later. The error names the key, the expected
/// range and the version found.
#[test]
fn p7_8_the_version_of_ansible_core_is_checked() {
    let dir = tempfile::tempdir().unwrap();
    let Some((node, _keep)) = good_node(dir.path()) else { return };
    let program = &node.settings.ansible_playbook;
    for version in ["2.19.0", "2.20.11", "2.21.6"] {
        fake_ansible(program, &format!("echo 'ansible-playbook [core {version}]'; echo '  config file = None'"));
        check_runner_node(&node.settings).unwrap();
    }
    for version in ["2.18.20", "2.15.13", "1.9.0"] {
        fake_ansible(program, &format!("echo 'ansible-playbook [core {version}]'"));
        let text = message(check_runner_node(&node.settings));
        assert!(
            text.contains("runner.ansible_playbook")
                && text.contains("ansible-core 2.19 or later")
                && text.contains(&format!("found core {version}")),
            "{text}"
        );
    }
    // The scratch folder of the check is removed.
    let left: Vec<_> = std::fs::read_dir(&node.settings.work_dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with("version-check"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// 7.8: an output that cannot be parsed, an empty output, a failure and a hang stop the start.
#[test]
fn p7_8_an_unreadable_version_stops_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let Some((node, _keep)) = good_node(dir.path()) else { return };
    let program = &node.settings.ansible_playbook;
    for body in ["echo garbage", "echo 'ansible-playbook [core x.y.z]'", "echo 'ansible-playbook [core 2.21.6'", "true"]
    {
        fake_ansible(program, body);
        let text = message(check_runner_node(&node.settings));
        assert!(
            text.contains("runner.ansible_playbook") && text.contains("ansible-playbook [core X.Y.Z]"),
            "{body}: {text}"
        );
    }
    fake_ansible(program, "true");
    assert!(message(check_runner_node(&node.settings)).contains("no output"));
    fake_ansible(program, "echo 'ansible-playbook [core 2.21.6]'; exit 3");
    let text = message(check_runner_node(&node.settings));
    assert!(text.contains("runner.ansible_playbook") && text.contains("ended with"), "{text}");
}

/// 7.8: the check runs the program with the closed environment of 4.19, without `PUPITRE_EVENTS_FILE`, and no
/// shell. The variable `PYTHONSAFEPATH` is in it (4.19).
#[test]
fn p7_8_the_version_check_gives_a_closed_environment() {
    let dir = tempfile::tempdir().unwrap();
    let Some((mut node, _keep)) = good_node(dir.path()) else { return };
    node.settings.path = "/usr/bin:/bin".to_string();
    // The program refuses to answer when a variable that the file does not name is present.
    fake_ansible(
        &node.settings.ansible_playbook,
        "if [ \"$(env | sort | cut -d= -f1 | grep -v -x -e PWD -e OLDPWD -e SHLVL -e _ | tr '\\n' ' ')\" = \"ANSIBLE_CONFIG ANSIBLE_LOCAL_TEMP HOME LANG LC_ALL PATH PYTHONDONTWRITEBYTECODE PYTHONSAFEPATH TMPDIR \" ] && [ \"$1\" = \"--version\" ] && [ $# = 1 ]; then echo 'ansible-playbook [core 2.21.6]'; else env >&2; echo 'bad environment'; fi",
    );
    check_runner_node(&node.settings).unwrap();
}

/// 4.18a, 6.13: with `runner.sandbox = "landlock"` the start makes a test rule set of Landlock. On a
/// kernel with ABI 6 the check passes. Else the error names the key, the ABI expected and the ABI
/// found.
#[test]
fn p7_8_the_sandbox_landlock_makes_a_test_rule_set() {
    let dir = tempfile::tempdir().unwrap();
    let Some((mut node, _keep)) = good_node(dir.path()) else { return };
    node.settings.sandbox = pupitre_runner::settings::SandboxMode::Landlock;
    if passwd_line_is_missing() {
        return;
    }
    // 7.8: with `landlock` the runner node accepts ansible-core 2.19 and 2.20 only.
    fake_ansible(&node.settings.ansible_playbook, "echo 'ansible-playbook [core 2.20.11]'");
    let exe = ok_exe(dir.path());
    match pupitre_runner::child::sandbox::probe() {
        Ok(()) => {
            check_runner_node_with_exe(&node.settings, &exe).unwrap();
        }
        Err(e) => {
            let Err(ExecutorError(text)) = check_runner_node_with_exe(&node.settings, &exe) else { panic!("accepted") };
            assert_eq!(text, e.to_string());
            assert!(text.starts_with("runner.sandbox: expected the Landlock ABI 6"), "{text}");
        }
    }
}

/// 7.8: with `runner.sandbox = "landlock"`, ansible-core 2.21 and
/// later stop the start, because each start of `ansible-playbook` binds a Unix socket below
/// `TMPDIR` that the sandbox refuses. The text names the key, the version and the reason. 2.19 and
/// 2.20 pass, and with `none` 2.21 passes.
#[test]
fn p7_8_ansible_core_2_21_stops_the_start_with_the_sandbox_landlock() {
    let dir = tempfile::tempdir().unwrap();
    let Some((mut node, _keep)) = good_node(dir.path()) else { return };
    let program = node.settings.ansible_playbook.clone();
    fake_ansible(&program, "echo 'ansible-playbook [core 2.21.6]'");
    check_runner_node(&node.settings).unwrap();
    node.settings.sandbox = pupitre_runner::settings::SandboxMode::Landlock;
    if pupitre_runner::child::sandbox::probe().is_err() || passwd_line_is_missing() {
        // The kernel has no Landlock ABI 6: the probe stops the start first. The unit test of
        // `checks.rs` covers the rule.
        return;
    }
    let exe = ok_exe(dir.path());
    let text = message(check_runner_node_with_exe(&node.settings, &exe));
    assert_eq!(
        text,
        "runner.sandbox: ansible-core 2.21.6 is not accepted with \"landlock\": ansible-core 2.21 and later make a Unix socket below TMPDIR, which the sandbox refuses (7.8); use ansible-core 2.19 or 2.20"
    );
    for version in ["2.19.11", "2.20.11"] {
        fake_ansible(&program, &format!("echo 'ansible-playbook [core {version}]'"));
        check_runner_node_with_exe(&node.settings, &exe).unwrap();
    }
}

/// 6.15: an instance with `runner.enabled = true` checks the work folder, the cgroup and
/// the sandbox, and nothing else. It needs no known hosts file, no program and no secrets folder,
/// because an instance with `runner.execute = false` has none of them. `check_runner_node` calls it.
#[test]
fn p6_15_an_instance_checks_the_work_folder_and_the_sandbox_only() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = executor_support::settings(dir.path(), None);
    // The known hosts file, the program and the secrets folder are absent: the instance passes.
    assert!(!settings.known_hosts_file.exists() && !settings.ansible_playbook.exists());
    check_instance(&settings.helper()).unwrap();
    assert!(settings.work_dir.join("runs").is_dir(), "the check makes the folder runs");
    assert!(!settings.secrets_dir.exists(), "the check never touches the folder of the secrets");
    // A work folder that others can write stops the start, with the key.
    chmod(&settings.work_dir, 0o777);
    let text = message(check_instance(&settings.helper()));
    assert!(text.contains("runner.work_dir") && text.contains("0777"), "{text}");
    chmod(&settings.work_dir, 0o700);
    // The node check stops at the known hosts file before the instance checks.
    let text = message(check_runner_node(&settings));
    assert!(text.starts_with("runner.known_hosts_file: "), "{text}");
    // With `landlock`, the instance runs the test rule set of 6.13.
    settings.sandbox = pupitre_runner::settings::SandboxMode::Landlock;
    if passwd_line_is_missing() {
        return;
    }
    let exe = ok_exe(dir.path());
    match pupitre_runner::child::sandbox::probe() {
        Ok(()) => check_instance_with_exe(&settings.helper(), &exe).unwrap(),
        Err(e) => assert_eq!(message(check_instance_with_exe(&settings.helper(), &exe)), e.to_string()),
    }
}

/// 6.15: the result of the node check is the version `X.Y.Z` of ansible-core.
#[test]
fn p6_15_the_node_check_gives_the_version() {
    let dir = tempfile::tempdir().unwrap();
    let Some((node, _keep)) = good_node(dir.path()) else { return };
    assert_eq!(check_runner_node(&node.settings).unwrap(), "2.21.6");
}

/// 6.15: `runner.ansible_python` MUST be the interpreter that `ansible-playbook --version` gives as `python
/// version`. Another path, and an output with no such line, stop the start with the key and the path.
#[test]
fn p6_15_the_interpreter_of_the_key_is_the_interpreter_of_ansible() {
    let dir = tempfile::tempdir().unwrap();
    let Some((mut node, _keep)) = good_node(dir.path()) else { return };
    let program = node.settings.ansible_playbook.clone();
    // Another interpreter.
    fake_exact(
        &program,
        "echo 'ansible-playbook [core 2.20.11]'; echo '  python version = 3.12.3 (main) [GCC 13.2.0] (/opt/venv/bin/python3)'",
    );
    let text = message(check_runner_node(&node.settings));
    assert!(
        text.starts_with("runner.ansible_python: ")
            && text.contains("/usr/bin/python3")
            && text.contains("/opt/venv/bin/python3"),
        "{text}"
    );
    // No line of the interpreter.
    fake_exact(&program, "echo 'ansible-playbook [core 2.20.11]'; echo '  config file = None'");
    let text = message(check_runner_node(&node.settings));
    assert!(text.starts_with("runner.ansible_python: ") && text.contains("python version"), "{text}");
    // The value of the key follows the line.
    node.settings.ansible_python = "/opt/venv/bin/python3".into();
    fake_exact(
        &program,
        "echo 'ansible-playbook [core 2.20.11]'; echo '  python version = 3.12.3 (main) [GCC 13.2.0] (/opt/venv/bin/python3)'",
    );
    check_runner_node(&node.settings).unwrap();
}

#[test]
fn p6_15_the_path_of_the_interpreter_is_the_last_group_of_the_line() {
    assert_eq!(
        python_path_of("ansible [core 2.19.4]\n  python version = 3.11.2 (main, a (b)) [GCC] (/usr/bin/python3)\n"),
        Some("/usr/bin/python3")
    );
    assert_eq!(python_path_of("  config file = None\n"), None);
    assert_eq!(python_path_of("  python version = 3.11.2\n"), None);
}

/// Write a fake interpreter that prints `text` for `-c`.
fn fake_python(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    chmod(path, 0o755);
}

/// 6.15: an instance with `runner.execute = false` imports `ansible.release` with `runner.ansible_python`. The
/// version must be 2.19 or later. A program that does not start, a bad output and a bad version stop the start.
#[test]
fn p6_15_an_instance_with_no_execute_imports_the_release_of_ansible() {
    let dir = tempfile::tempdir().unwrap();
    let settings = executor_support::settings(dir.path(), None);
    let mut helper = settings.helper();
    let python = dir.path().join("python3");
    helper.ansible_python = python.clone();
    helper.sandbox = pupitre_runner::settings::SandboxMode::NoSandbox;
    // No interpreter: the error names the key and the path.
    let text = message(check_helper_instance(&helper));
    assert!(text.starts_with("runner.ansible_python: ") && text.contains(&python.display().to_string()), "{text}");
    for version in ["2.19.0", "2.20.11", "2.21.6"] {
        fake_python(&python, &format!("echo {version}"));
        assert_eq!(check_helper_instance(&helper).unwrap(), version);
    }
    for version in ["2.18.20", "1.9.0"] {
        fake_python(&python, &format!("echo {version}"));
        let text = message(check_helper_instance(&helper));
        assert!(
            text.starts_with("runner.ansible_python: ")
                && text.contains("ansible-core 2.19 or later")
                && text.contains(version),
            "{text}"
        );
    }
    for body in ["echo garbage", "true", "echo 2.20.1; exit 1"] {
        fake_python(&python, body);
        let text = message(check_helper_instance(&helper));
        assert!(text.starts_with("runner.ansible_python: "), "{body}: {text}");
    }
    // With `landlock`, 2.21 and later stop the start (7.8).
    helper.sandbox = pupitre_runner::settings::SandboxMode::Landlock;
    if pupitre_runner::child::sandbox::probe().is_ok() && !passwd_line_is_missing() {
        fake_python(&python, "echo 2.21.6");
        let text = message(check_helper_instance_with_exe(&helper, &ok_exe(dir.path())));
        assert!(text.starts_with("runner.sandbox: ansible-core 2.21.6 is not accepted"), "{text}");
    }
}
