// SPDX-License-Identifier: MIT OR Apache-2.0
//! The checks of the runner node at start (7.8, 6.13) and its node id (4.7).

use std::fs;
use std::io::Read;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::ExecutorError;
use crate::child::plan::{PlanFolder, helper_environment};
use crate::child::sandbox::{sandbox_exec_command, write_plan_rules};
use crate::executor::shared::OWN_BINARY;
use crate::settings::{HelperSettings, SandboxMode, Settings};

/// The folder of the shared memory. A runner node keeps no secret below it (6.15, 4.20): each phase of the child
/// has the right `no_list` on it, so a child can read a file below it when it knows the name.
const SHM_FOLDER: &str = "/dev/shm";

/// The folder of the user managers of systemd (6.15, 7.2 rule 11).
const USER_MANAGER_ROOT: &str = "/run/user";

/// The magic numbers of `statfs` for `tmpfs` and `ramfs` (4.18).
const TMPFS_MAGIC: i128 = 0x0102_1994;
const RAMFS_MAGIC: i128 = 0x8584_58f6;

/// The oldest `ansible-core` that Pupitre supports (7.3, 7.8). Before 2.19 the tag `!unsafe` is lost
/// when a playbook reads a value through `hostvars`, so a filter can make the value active.
const MIN_CORE: (u64, u64) = (2, 19);

/// The first `ansible-core` that the sandbox `landlock` does not accept (7.8). From 2.21, each start of `ansible-playbook` binds a Unix socket with a path below
/// `TMPDIR` (a local RPC host), and the sandbox gives no phase of the child the right to make a
/// socket (4.18a). The versions 2.19 and 2.20 stay supported until a test proves 2.21 inside the
/// sandbox.
const LANDLOCK_REFUSES_FROM: (u64, u64) = (2, 21);

/// The check of a version of `ansible-core` with the sandbox of the runner node (7.8): with
/// `landlock`, 2.21 and later stop the start. The text names the key, the version and the reason.
fn sandbox_accepts(sandbox: SandboxMode, core: (u64, u64), version: &str) -> Result<(), String> {
    if sandbox == SandboxMode::Landlock && core >= LANDLOCK_REFUSES_FROM {
        return Err(format!(
            "runner.sandbox: ansible-core {version} is not accepted with \"landlock\": ansible-core 2.21 and later make a Unix socket below TMPDIR, which the sandbox refuses (7.8); use ansible-core 2.19 or 2.20"
        ));
    }
    Ok(())
}

/// The time that `ansible-playbook --version` has to end.
const VERSION_TIMEOUT: Duration = Duration::from_secs(60);

/// The most bytes that the check reads from each output of `--version`.
const VERSION_OUTPUT_MAX: u64 = 64 * 1024;

fn fail<T>(key: &str, path: &Path, cause: impl std::fmt::Display) -> Result<T, ExecutorError> {
    Err(ExecutorError(format!("{key}: {cause} (path {})", path.display())))
}

fn mode_of(meta: &fs::Metadata) -> u32 {
    meta.permissions().mode() & 0o777
}

/// A regular file of the user of the process (7.8).
fn own_regular_file(key: &str, path: &Path) -> Result<fs::Metadata, ExecutorError> {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return fail(key, path, format!("expected a regular file that the process can read, found: {e}")),
    };
    if !meta.is_file() {
        return fail(key, path, "expected a regular file");
    }
    Ok(meta)
}

/// Make a folder with the mode 0700 when it is absent. Then check that it is a folder of the
/// user of the process.
fn private_folder(key: &str, path: &Path) -> Result<fs::Metadata, ExecutorError> {
    if !path.exists()
        && let Err(e) = fs::DirBuilder::new().mode(0o700).create(path)
    {
        return fail(key, path, format!("expected a folder, and it cannot be made: {e}"));
    }
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return fail(key, path, format!("expected a folder, found: {e}")),
    };
    if !meta.is_dir() {
        return fail(key, path, "expected a folder");
    }
    if meta.uid() != rustix::process::geteuid().as_raw() {
        return fail(key, path, format!("expected a folder of the user of the process, found the user {}", meta.uid()));
    }
    Ok(meta)
}

/// 6.15, 7.2 rule 11: the user of Pupitre has no user manager of systemd. A task could ask such a manager for
/// a transient unit, and the unit runs with no sandbox. The function checks `<root>/<uid>/bus` and
/// `<root>/<uid>/systemd/private`. The root is `/run/user` outside the tests. A path that exists, also a broken
/// link, stops the start. A path that the process cannot check stops it too: the check fails closed.
pub fn check_user_manager(root: &Path, uid: u32) -> Result<(), ExecutorError> {
    let base = root.join(uid.to_string());
    for relative in ["bus", "systemd/private"] {
        let path = base.join(relative);
        match fs::symlink_metadata(&path) {
            Ok(_) => {
                return fail(
                    "runner.sandbox",
                    &path,
                    "expected no socket of a user manager of systemd for this user (7.2 rule 11)",
                );
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return fail(
                    "runner.sandbox",
                    &path,
                    format!("expected a path that the process can check, to find no user manager of systemd: {e}"),
                );
            }
        }
    }
    Ok(())
}

/// The check of `check_user_manager` for the effective user of the process, below `/run/user`. The start of the runner node
/// and the command `sandbox-exec` call it (4.18a).
pub fn check_user_manager_of_process() -> Result<(), ExecutorError> {
    check_user_manager(Path::new(USER_MANAGER_ROOT), rustix::process::geteuid().as_raw())
}

/// The value of a line `<name>:\t<hex>` of `/proc/<pid>/status`, or `None`.
fn status_capability<'a>(status: &'a str, name: &str) -> Option<&'a str> {
    status.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':').map(str::trim))
}

/// The name of a group in the text of `/etc/group`, or `None`.
fn group_name(table: &str, gid: u32) -> Option<&str> {
    table.lines().find_map(|line| {
        let mut parts = line.split(':');
        let name = parts.next()?;
        let _password = parts.next()?;
        (parts.next()?.parse::<u32>().ok()? == gid).then_some(name)
    })
}

/// The group of the user with the number `uid` in the text of `/etc/passwd`: the fourth field of the first line with
/// this number, as `getpwuid` reads it. A line that is not valid does not count.
fn passwd_group(table: &str, uid: u32) -> Option<u32> {
    table.lines().find_map(|line| {
        let mut parts = line.split(':');
        let _name = parts.next()?;
        let _password = parts.next()?;
        (parts.next()?.parse::<u32>().ok()? == uid).then_some(())?;
        parts.next()?.parse::<u32>().ok()
    })
}

/// 6.15: with `landlock`, the process has no supplementary group, and its real, effective and saved groups are all the
/// group of its user in `/etc/passwd`. A rule of Landlock grants a path to the process, and a file with the right of a
/// group of the user is open to a child that the rules refuse for the others. A unit with `Group=` gives the process
/// another group in the four values of the line `Gid:`, and the child can then reach the socket of a service of this
/// group. The text is `/proc/self/status`. The effective group is not a supplementary group. The function fails
/// closed: a line that is absent or not a list of numbers stops the start, and so does a text of `/etc/passwd` with no
/// line for the effective user. `names` is the text of `/etc/group`, or `None`. `passwd` is the text of `/etc/passwd`,
/// or `None`.
pub(crate) fn check_groups(status: &str, names: Option<&str>, passwd: Option<&str>) -> Result<(), ExecutorError> {
    let path = Path::new("/proc/self/status");
    let Some(groups) = status_capability(status, "Groups") else {
        return fail(
            "runner.sandbox",
            path,
            "expected a line Groups to check that the process has no supplementary group, found none",
        );
    };
    let Some(gids) = status_capability(status, "Gid") else {
        return fail(
            "runner.sandbox",
            path,
            "expected a line Gid with the groups of the process to check them, found none",
        );
    };
    let mut values: Vec<u32> = Vec::new();
    for word in gids.split_whitespace() {
        let Ok(group) = word.parse::<u32>() else {
            return fail(
                "runner.sandbox",
                path,
                format!("expected the groups to be numbers, found {}", describe(word)),
            );
        };
        values.push(group);
    }
    let &[real, effective, saved, filesystem] = values.as_slice() else {
        return fail("runner.sandbox", path, format!("expected 4 groups in the line Gid, found {}", describe(gids)));
    };
    let shown = |group: u32| match names.and_then(|table| group_name(table, group)) {
        Some(name) => format!("{group} ({name})"),
        None => group.to_string(),
    };
    for word in groups.split_whitespace() {
        let Ok(group) = word.parse::<u32>() else {
            return fail(
                "runner.sandbox",
                path,
                format!("expected the groups to be numbers, found {}", describe(word)),
            );
        };
        if group != effective {
            return Err(ExecutorError(format!(
                "runner.sandbox: expected no supplementary group of the process with \"landlock\", found the group {}",
                shown(group)
            )));
        }
    }
    let Some(uid) = status_capability(status, "Uid").and_then(|line| line.split_whitespace().nth(1)) else {
        return fail(
            "runner.sandbox",
            path,
            "expected a line Uid with the effective user to find the group of the user, found none",
        );
    };
    let Ok(uid) = uid.parse::<u32>() else {
        return fail(
            "runner.sandbox",
            path,
            format!("expected the effective user to be a number, found {}", describe(uid)),
        );
    };
    let Some(home) = passwd.and_then(|table| passwd_group(table, uid)) else {
        return fail(
            "runner.sandbox",
            Path::new("/etc/passwd"),
            format!("expected a line for the user {uid} to find its group, found none"),
        );
    };
    for (kind, group) in [("real", real), ("effective", effective), ("saved", saved), ("file system", filesystem)] {
        if group != home {
            return Err(ExecutorError(format!(
                "runner.sandbox: expected the {kind} group of the process with \"landlock\" to be the group {} of its user in /etc/passwd, found the group {}",
                shown(home),
                shown(group)
            )));
        }
    }
    Ok(())
}

/// 6.15: with `landlock`, the user of Pupitre is not root, and the process has no capability in its effective,
/// permitted or ambient set. The seccomp filter of 4.20 assumes a process with no capability: with one, a child can
/// call `reboot`, `settimeofday` or `sethostname`. The arguments are the effective user and the text of
/// `/proc/self/status`. The function fails closed: a line that is absent or that is not hexadecimal stops the start.
pub(crate) fn check_privileges(sandbox: SandboxMode, euid: u32, status: &str) -> Result<(), ExecutorError> {
    if sandbox != SandboxMode::Landlock {
        return Ok(());
    }
    if euid == 0 {
        return Err(ExecutorError(
            "runner.sandbox: expected a user of Pupitre that is not root with \"landlock\", found the user root (user id 0)"
                .to_string(),
        ));
    }
    for name in ["CapEff", "CapPrm", "CapAmb"] {
        let Some(text) = status_capability(status, name) else {
            return fail(
                "runner.sandbox",
                Path::new("/proc/self/status"),
                format!("expected a line {name} to check that the process has no capability, found none"),
            );
        };
        match u64::from_str_radix(text, 16) {
            Ok(0) => {}
            Ok(_) => {
                return Err(ExecutorError(format!(
                    "runner.sandbox: expected no capability in {name} with \"landlock\", found {name} = {text}"
                )));
            }
            Err(_) => {
                return fail(
                    "runner.sandbox",
                    Path::new("/proc/self/status"),
                    format!("expected {name} to be a hexadecimal number, found {}", describe(text)),
                );
            }
        }
    }
    Ok(())
}

/// The most bytes of the test child that an error shows.
const PROBE_LINE_MAX: usize = 300;

/// 6.15: the test child of the sandbox. A seccomp filter cannot be removed, so the test runs in a child. The
/// function makes `<runner.work_dir>/probe-<pid>/` with the shape of a plan folder, writes the rules of the phase
/// `plan` and the file `cgroup.json` of the mode `none`, and starts `<exe> sandbox-exec` with `runner.ansible_python`
/// and an empty script (`-c ""`). The child has no variable of the events, so its phase is `plan`. A child that
/// does not end with the code 0 stops the start. The error holds the line `sandbox-exec:` of its standard error.
/// The function removes the folder.
pub(crate) fn probe_child(settings: &HelperSettings, exe: &Path) -> Result<(), ExecutorError> {
    let folder = PlanFolder { root: settings.work_dir.join(format!("probe-{}", std::process::id())) };
    let _ = fs::remove_dir_all(&folder.root);
    let result = make_probe_folder(settings, &folder).and_then(|()| run_probe_child(settings, exe, &folder));
    let _ = fs::remove_dir_all(&folder.root);
    result
}

/// The folder of the test child, with the shape of a plan folder (10.3): the folders, the empty files and the two
/// files of the run identity and of the rules.
fn make_probe_folder(settings: &HelperSettings, folder: &PlanFolder) -> Result<(), ExecutorError> {
    let key = "runner.sandbox";
    for dir in
        [folder.root.clone(), folder.copy(), folder.empty(), folder.folder(), folder.home(), folder.tmp(), folder.out()]
    {
        if let Err(e) = fs::DirBuilder::new().mode(0o700).create(&dir) {
            return fail(key, &dir, format!("expected a folder for the test child that the process can make: {e}"));
        }
    }
    for file in [folder.input(), folder.helper(), folder.ansible_cfg()] {
        if let Err(e) = fs::write(&file, b"") {
            return fail(key, &file, format!("expected a file for the test child that the process can write: {e}"));
        }
    }
    let identity = folder.root.join("cgroup.json");
    if let Err(e) = fs::write(&identity, crate::cgroup::RunIdentity::NoCgroup.to_file()) {
        return fail(key, &identity, format!("expected a file for the test child that the process can write: {e}"));
    }
    if let Err(e) = write_plan_rules(settings, &folder.run_folders()) {
        return fail(key, &folder.rules(), format!("expected a file of rules that the process can write: {e}"));
    }
    Ok(())
}

fn run_probe_child(settings: &HelperSettings, exe: &Path, folder: &PlanFolder) -> Result<(), ExecutorError> {
    let (program, args) =
        sandbox_exec_command(exe, &folder.rules(), &settings.ansible_python, &["-c".to_string(), String::new()]);
    let mut command = Command::new(program);
    command.args(args).env_clear().envs(helper_environment(settings, folder)).current_dir(folder.folder());
    let output = match run_output(command) {
        Ok(output) => output,
        Err(cause) => {
            return fail(
                "runner.sandbox",
                exe,
                format!("expected a test child of sandbox-exec that starts and ends, found: {cause}"),
            );
        }
    };
    if output.code == Some(0) {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let line = stderr.lines().find(|l| l.starts_with("sandbox-exec:")).or_else(|| stderr.lines().next()).map_or_else(
        || "no output".to_string(),
        |l| l.chars().take(PROBE_LINE_MAX).flat_map(char::escape_default).collect(),
    );
    let ended = output.code.map_or_else(|| "a signal".to_string(), |c| format!("the code {c}"));
    fail(
        "runner.sandbox",
        &settings.ansible_python,
        format!("expected the test child of the phase plan to end with the code 0, found {ended}: {line}"),
    )
}

/// The checks of an instance, with the binary that runs `sandbox-exec`. [`check_instance`] gives
/// `/proc/self/exe`. A test gives the binary `pupitre` or a script.
#[doc(hidden)]
pub fn check_instance_with_exe(settings: &HelperSettings, exe: &Path) -> Result<(), ExecutorError> {
    // The work folder.
    let work = &settings.work_dir;
    let meta = private_folder("runner.work_dir", work)?;
    if mode_of(&meta) & 0o022 != 0 {
        return fail(
            "runner.work_dir",
            work,
            format!("expected no write right for the group and the others, found {:04o}", mode_of(&meta)),
        );
    }
    if let Err(e) = fs::create_dir_all(work.join("runs")) {
        return fail(
            "runner.work_dir",
            work,
            format!("expected a folder where the process can make the folder runs, found: {e}"),
        );
    }

    // With `delegated`, the node can make a leaf cgroup with the controllers `pids` and `memory` (4.21, 6.13).
    if let Err(e) = crate::cgroup::check_node(settings) {
        let path = e.path.clone().unwrap_or_else(|| std::path::PathBuf::from(crate::cgroup::MOUNT));
        return fail(
            "runner.cgroup",
            &path,
            format!("expected a delegated cgroup subtree with the controllers pids and memory: {}", e.cause),
        );
    }

    // No user manager of systemd for this user, with any sandbox mode (7.2 rule 11).
    check_user_manager_of_process()?;

    // With `landlock`: a test rule set of ABI 6 (4.18a, 6.13), a user with no right, and a test child with the
    // rules of the phase `plan`. The first error gives the key, the ABI that the sandbox needs and the ABI that
    // the kernel gives.
    if settings.sandbox == SandboxMode::Landlock {
        if let Err(e) = crate::child::sandbox::probe() {
            return Err(ExecutorError(e.to_string()));
        }
        let status = fs::read_to_string("/proc/self/status").map_err(|e| {
            ExecutorError(format!("runner.sandbox: expected to read /proc/self/status to check the capabilities: {e}"))
        })?;
        check_privileges(settings.sandbox, rustix::process::geteuid().as_raw(), &status)?;
        check_groups(
            &status,
            fs::read_to_string("/etc/group").ok().as_deref(),
            fs::read_to_string("/etc/passwd").ok().as_deref(),
        )?;
        probe_child(settings, exe)?;
    }
    Ok(())
}

/// 6.15: `runner.secrets_dir` is not `/dev/shm` and is not below it, after `realpath`. Each phase of the child
/// has the right `no_list` on `/dev/shm`: a child reads and writes the files of the private folders of the other
/// runs there, when it knows the names. The second argument is the folder of the shared memory, `/dev/shm`
/// outside the tests. The test also covers a link that leads into the folder.
pub(crate) fn check_outside_shm(secrets: &Path, shm: &Path) -> Result<(), ExecutorError> {
    let real = fs::canonicalize(secrets).unwrap_or_else(|_| secrets.to_path_buf());
    let real_shm = fs::canonicalize(shm).unwrap_or_else(|_| shm.to_path_buf());
    if real.starts_with(&real_shm) || real.starts_with(shm) || secrets.starts_with(shm) {
        return fail("runner.secrets_dir", secrets, "expected a folder on tmpfs or ramfs outside /dev/shm");
    }
    Ok(())
}

/// The start checks of each instance with `runner.enabled = true` (6.15): the work folder, the
/// delegated cgroup, the user manager of systemd and the sandbox. An instance runs the helper of the plan (10.3),
/// also with `runner.execute = false`, so it needs these. The first failure gives the key and the cause.
/// `check_runner_node` calls this function. The server calls it alone for an instance that runs no run.
pub fn check_instance(settings: &HelperSettings) -> Result<(), ExecutorError> {
    check_instance_with_exe(settings, Path::new(OWN_BINARY))
}

/// The start checks of an instance with `runner.execute = false` (6.15): the checks of [`check_instance`], then
/// the start of `runner.ansible_python` with `-c` and the import of `ansible.release`. A version below 2.19, or
/// a version that the sandbox does not accept (7.8), stops the start. The result is the version of ansible-core.
/// The first failure gives the key and the cause.
pub fn check_helper_instance(settings: &HelperSettings) -> Result<String, ExecutorError> {
    check_helper_instance_with_exe(settings, Path::new(OWN_BINARY))
}

/// [`check_helper_instance`] with the binary that runs `sandbox-exec` in the test child of the sandbox.
#[doc(hidden)]
pub fn check_helper_instance_with_exe(settings: &HelperSettings, exe: &Path) -> Result<String, ExecutorError> {
    check_instance_with_exe(settings, exe)?;
    let key = "runner.ansible_python";
    let python = &settings.ansible_python;
    let mut command = Command::new(python);
    command
        .args(["-c", "import ansible.release as r; print(r.__version__)"])
        .env_clear()
        .env("PATH", &settings.path)
        .env("HOME", &settings.work_dir)
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .current_dir("/");
    let output = match run_capture(command) {
        Ok(text) => text,
        Err(cause) => {
            return fail(
                key,
                python,
                format!(
                    "expected a program that prints the version of ansible-core with the import of ansible.release, found: {cause}"
                ),
            );
        }
    };
    let version = output.trim().to_string();
    match major_minor(&version) {
        Some((major, minor)) if (major, minor) >= MIN_CORE => {
            sandbox_accepts(settings.sandbox, (major, minor), &version).map_err(ExecutorError)?;
            Ok(version)
        }
        Some(_) => {
            fail(key, python, format!("expected ansible-core {}.{} or later, found {version}", MIN_CORE.0, MIN_CORE.1))
        }
        None => fail(
            key,
            python,
            "expected the import of ansible.release to print a version, found another output".to_string(),
        ),
    }
}

/// The major and the minor number of a version text such as `2.20.0rc1`.
fn major_minor(text: &str) -> Option<(u64, u64)> {
    let mut parts = text.split('.');
    let number = |part: Option<&str>| -> Option<u64> {
        let digits: String = part?.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    Some((number(parts.next())?, number(parts.next())?))
}

/// Check the runner node (7.8, 6.13). The checks cover the known hosts file, the program
/// `ansible-playbook`, the checks of an instance ([`check_instance`]: the work folder, the delegated
/// cgroup and the sandbox), the folder of the secrets on `tmpfs`, the version of ansible-core and the
/// interpreter that Ansible reports (6.15). The result is the version `X.Y.Z` of the line
/// `ansible-playbook [core X.Y.Z]`. The first failure gives the key and the cause.
pub fn check_runner_node(settings: &Settings) -> Result<String, ExecutorError> {
    check_runner_node_with_exe(settings, Path::new(OWN_BINARY))
}

/// [`check_runner_node`] with the binary that runs `sandbox-exec` in the test child of the sandbox.
#[doc(hidden)]
pub fn check_runner_node_with_exe(settings: &Settings, exe: &Path) -> Result<String, ExecutorError> {
    // The known hosts file: a regular file with one or more lines.
    let known = &settings.known_hosts_file;
    own_regular_file("runner.known_hosts_file", known)?;
    match fs::read(known) {
        Ok(bytes) if bytes.split(|b| *b == b'\n').any(|l| !l.iter().all(u8::is_ascii_whitespace)) => {}
        Ok(_) => return fail("runner.known_hosts_file", known, "expected one or more lines, found none"),
        Err(e) => {
            return fail(
                "runner.known_hosts_file",
                known,
                format!("expected a file that the process can read, found: {e}"),
            );
        }
    }

    // The program: a regular file that the user can run.
    let program = &settings.ansible_playbook;
    let meta = own_regular_file("runner.ansible_playbook", program)?;
    if mode_of(&meta) & 0o111 == 0 {
        return fail(
            "runner.ansible_playbook",
            program,
            format!("expected an executable file, found the mode {:04o}", mode_of(&meta)),
        );
    }

    check_instance_with_exe(&settings.helper(), exe)?;

    // The folder of the secrets: mode 0700, on `tmpfs` or `ramfs`, and outside `/dev/shm`.
    let secrets = &settings.secrets_dir;
    let meta = private_folder("runner.secrets_dir", secrets)?;
    if mode_of(&meta) != 0o700 {
        return fail("runner.secrets_dir", secrets, format!("expected the mode 0700, found {:04o}", mode_of(&meta)));
    }
    check_outside_shm(secrets, Path::new(SHM_FOLDER))?;
    match rustix::fs::statfs(secrets) {
        Ok(stat) => {
            let kind = i128::from(stat.f_type);
            if kind != TMPFS_MAGIC && kind != RAMFS_MAGIC {
                return fail("runner.secrets_dir", secrets, "expected a folder on tmpfs or ramfs");
            }
        }
        Err(e) => {
            return fail(
                "runner.secrets_dir",
                secrets,
                format!("expected a folder whose file system is known, found: {e}"),
            );
        }
    }

    // The version of ansible-core, after the folders: the program runs with a private folder.
    check_ansible_version(settings)
}

/// Parse the line `ansible-playbook [core X.Y.Z]` of the output of `--version`. The result is
/// the major and the minor number and the full version text. `None` means that no line has the
/// form, or that a number is absent.
pub fn parse_core_version(output: &str) -> Option<(u64, u64, String)> {
    for line in output.lines() {
        let Some(rest) = line.strip_prefix("ansible-playbook [core ") else { continue };
        let Some(version) = rest.split(']').next().filter(|_| rest.contains(']')) else { continue };
        let mut parts = version.split('.');
        let number = |part: Option<&str>| -> Option<u64> {
            let digits: String = part?.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        };
        let (Some(major), Some(minor)) = (number(parts.next()), number(parts.next())) else { continue };
        return Some((major, minor, version.to_string()));
    }
    None
}

/// Run the program with `--version` and check that it is `ansible-core` 2.19 or later (7.3,
/// 7.8). The program starts with no shell and with an explicit environment, as a run does
/// (4.17, 4.18), and a private folder for its home and its temporary files.
fn check_ansible_version(settings: &Settings) -> Result<String, ExecutorError> {
    let key = "runner.ansible_playbook";
    let program = &settings.ansible_playbook;
    let scratch = settings.work_dir.join(format!("version-check-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    for folder in [scratch.clone(), scratch.join("home"), scratch.join("tmp")] {
        if let Err(e) = fs::DirBuilder::new().mode(0o700).create(&folder) {
            return fail(key, &folder, format!("expected a folder that the process can make, found: {e}"));
        }
    }
    let config = scratch.join("ansible.cfg");
    if let Err(e) = fs::write(&config, "") {
        return fail(key, &config, format!("expected a file that the process can write, found: {e}"));
    }
    let result = run_version(settings, &scratch, &config);
    let _ = fs::remove_dir_all(&scratch);
    let output = match result {
        Ok(text) => text,
        Err(cause) => {
            return fail(
                key,
                program,
                format!("expected a program that prints its version with --version, found: {cause}"),
            );
        }
    };
    match parse_core_version(&output) {
        Some((major, minor, version)) if (major, minor) >= MIN_CORE => {
            sandbox_accepts(settings.sandbox, (major, minor), &version).map_err(ExecutorError)?;
            check_python_path(settings, &output)?;
            Ok(version)
        }
        Some((_, _, version)) => fail(
            key,
            program,
            format!("expected ansible-core {}.{} or later, found core {version}", MIN_CORE.0, MIN_CORE.1),
        ),
        None => fail(
            key,
            program,
            format!(
                "expected a line \"ansible-playbook [core X.Y.Z]\" (ansible-core {}.{} or later) in the output of --version, found {}",
                MIN_CORE.0,
                MIN_CORE.1,
                describe(&output)
            ),
        ),
    }
}

/// The interpreter that the line `python version = ... (<path>)` of the output of `--version` names (6.15).
/// `None` when no line has the form.
pub fn python_path_of(output: &str) -> Option<&str> {
    for line in output.lines() {
        let Some(rest) = line.trim_start().strip_prefix("python version = ") else { continue };
        let rest = rest.trim_end().strip_suffix(')')?;
        let (_, path) = rest.rsplit_once(" (")?;
        return Some(path);
    }
    None
}

/// 6.15: `runner.ansible_python` MUST be the interpreter that `ansible-playbook --version` names. The helper
/// runs with the interpreter of the key, so another interpreter has another set of modules than the runs.
fn check_python_path(settings: &Settings, output: &str) -> Result<(), ExecutorError> {
    let key = "runner.ansible_python";
    let configured = &settings.ansible_python;
    match python_path_of(output) {
        Some(path) if Path::new(path) == configured => Ok(()),
        Some(path) => fail(
            key,
            configured,
            format!(
                "expected the interpreter that ansible-playbook --version gives as python version, found the path {path}"
            ),
        ),
        None => fail(
            key,
            configured,
            "expected a line \"python version = ... (<path>)\" in the output of --version, found no such line"
                .to_string(),
        ),
    }
}

/// The first line of an output, with the control characters escaped and at most 80 characters.
fn describe(output: &str) -> String {
    let line = output.lines().next().unwrap_or("");
    if line.is_empty() {
        return "no output".to_string();
    }
    let shown: String = line.chars().take(80).flat_map(char::escape_default).collect();
    format!("\"{shown}\"")
}

/// Start `<program> --version` and return its standard output. The environment is the one of 4.19,
/// without `PUPITRE_EVENTS_FILE`, and `ANSIBLE_CONFIG` names an empty file.
fn run_version(settings: &Settings, scratch: &Path, config: &Path) -> Result<String, String> {
    let p = |path: &Path| path.to_string_lossy().into_owned();
    let mut command = Command::new(&settings.ansible_playbook);
    command
        .arg("--version")
        .env_clear()
        .env("PATH", &settings.path)
        .env("HOME", p(&scratch.join("home")))
        .env("TMPDIR", p(&scratch.join("tmp")))
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("ANSIBLE_CONFIG", p(config))
        .env("ANSIBLE_LOCAL_TEMP", p(&scratch.join("tmp")))
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env("PYTHONSAFEPATH", "1")
        .current_dir(scratch);
    run_capture(command)
}

/// The end of a command of the start checks.
struct Captured {
    /// The exit code, or `None` after a signal.
    code: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    /// The text of the exit status, for an error.
    status: String,
}

/// Start a prepared command with no standard input and wait for it. Each output has at most
/// [`VERSION_OUTPUT_MAX`] bytes, and the command has [`VERSION_TIMEOUT`] to end. An error means that the command
/// did not start, did not end in time or could not be waited for.
fn run_output(mut command: Command) -> Result<Captured, String> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut busy = 0;
    let mut child = loop {
        match command.spawn() {
            Ok(child) => break child,
            // The file was written a moment ago by a package tool: wait a little.
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && busy < 10 => {
                busy += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("the program cannot start: {e}")),
        }
    };
    let read = |stream: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = Vec::new();
            if let Some(stream) = stream {
                let _ = stream.take(VERSION_OUTPUT_MAX).read_to_end(&mut text);
            }
            text
        })
    };
    let out = read(child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let deadline = Instant::now() + VERSION_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("the program did not end in {} seconds", VERSION_TIMEOUT.as_secs()));
            }
            Err(e) => return Err(format!("the program cannot be waited for: {e}")),
        }
    };
    Ok(Captured {
        code: status.code(),
        stdout: out.join().unwrap_or_default(),
        stderr: err.join().unwrap_or_default(),
        status: status.to_string(),
    })
}

/// The Python program of the probe of the characters that `str.isprintable()` refuses. It prints one line for each
/// range of code points: the first and the last, in decimal, with a space between them (4.26).
const UNPRINTABLE_SCRIPT: &str = concat!(
    "start = None\n",
    "for c in range(0x110000):\n",
    "    if not chr(c).isprintable():\n",
    "        if start is None:\n",
    "            start = c\n",
    "    elif start is not None:\n",
    "        print(start, c - 1)\n",
    "        start = None\n",
    "if start is not None:\n",
    "    print(start, 0x10FFFF)\n",
);

/// The most ranges that the probe accepts. Python 3.13 has about 700. A longer answer is not from `isprintable`.
const UNPRINTABLE_MAX_RANGES: usize = 4096;

/// Ask `runner.ansible_python` which code points `str.isprintable()` refuses (4.26). The scrubber escapes these
/// characters as `repr` does, so it needs the table of the interpreter that writes the output of the run. The answer is a
/// sorted list of disjoint ranges. A start that cannot read the table stops the start of the runner node.
pub fn probe_unprintable(settings: &HelperSettings) -> Result<Vec<(u32, u32)>, ExecutorError> {
    let key = "runner.ansible_python";
    let python = &settings.ansible_python;
    let shown = python.display();
    let mut command = Command::new(python);
    command
        .args(["-c", UNPRINTABLE_SCRIPT])
        .env_clear()
        .env("PATH", &settings.path)
        .env("HOME", &settings.work_dir)
        .env("LANG", "C.UTF-8")
        .env("LC_ALL", "C.UTF-8")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .current_dir("/");
    let text = run_capture(command).map_err(|cause| {
        ExecutorError(format!(
            "{key}: {shown}: expected a program that lists the characters that str.isprintable() refuses, found: {cause}"
        ))
    })?;
    parse_unprintable(&text).map_err(|cause| ExecutorError(format!("{key}: {shown}: {cause}")))
}

/// Read the answer of the probe: lines `<first> <last>` in increasing order with no overlap.
fn parse_unprintable(text: &str) -> Result<Vec<(u32, u32)>, String> {
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for line in text.lines() {
        let numbers: Vec<Option<u32>> = line.split(' ').map(|n| n.parse().ok().filter(|n| *n <= 0x10FFFF)).collect();
        let [Some(low), Some(high)] = numbers[..] else {
            return Err(format!("expected a line with two code points, found {line:?}"));
        };
        if low > high || ranges.last().is_some_and(|&(_, last)| low <= last) {
            return Err(format!("expected sorted ranges with no overlap, found {line:?}"));
        }
        ranges.push((low, high));
        if ranges.len() > UNPRINTABLE_MAX_RANGES {
            return Err(format!("expected at most {UNPRINTABLE_MAX_RANGES} ranges, found more"));
        }
    }
    if ranges.is_empty() {
        return Err("expected the ranges of the characters that str.isprintable() refuses, found none".to_string());
    }
    Ok(ranges)
}

/// Start a prepared command and return its standard output. The command has [`VERSION_TIMEOUT`] to end with the
/// status 0.
fn run_capture(command: Command) -> Result<String, String> {
    let output = run_output(command)?;
    if output.code != Some(0) {
        return Err(format!("the program ended with {}", output.status));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Read the node id of `<runner.work_dir>/node-id`, or write a new one with the mode 0600
/// (4.7). A file that is not a UUID stops the start.
pub fn node_id(settings: &Settings) -> Result<String, ExecutorError> {
    let path = settings.work_dir.join("node-id");
    match fs::read_to_string(&path) {
        Ok(text) => {
            let id = text.trim_end_matches('\n');
            if is_uuid(id) {
                Ok(id.to_string())
            } else {
                fail("runner.work_dir", &path, "expected a UUID in the file node-id")
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let id = new_uuid().map_err(|e| ExecutorError(format!("runner.work_dir: no random bytes: {e}")))?;
            let mut file = match fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
                Ok(f) => f,
                Err(e) => {
                    return fail(
                        "runner.work_dir",
                        &path,
                        format!("expected a file node-id that the process can write, found: {e}"),
                    );
                }
            };
            file.write_all(id.as_bytes()).and_then(|()| file.write_all(b"\n")).and_then(|()| file.sync_all()).map_err(
                |e| {
                    ExecutorError(format!(
                        "runner.work_dir: cannot write the file node-id: {e} (path {})",
                        path.display()
                    ))
                },
            )?;
            Ok(id)
        }
        Err(e) => {
            fail("runner.work_dir", &path, format!("expected a file node-id that the process can read, found: {e}"))
        }
    }
}

/// True for the text form of a UUID: 8-4-4-4-12 lower-case hexadecimal characters.
pub fn is_uuid(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) { *c == b'-' } else { c.is_ascii_digit() || (b'a'..=b'f').contains(c) }
        })
}

/// A random UUID, version 4.
fn new_uuid() -> Result<String, ring::error::Unspecified> {
    use ring::rand::SecureRandom;
    let mut b = [0u8; 16];
    ring::rand::SystemRandom::new().fill(&mut b)?;
    b[6] = 0x40 | (b[6] & 0x0f);
    b[8] = 0x80 | (b[8] & 0x3f);
    let hex: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
    let h = hex.concat();
    Ok(format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_line_is_parsed() {
        let ok = |text: &str| parse_core_version(text).map(|(a, b, _)| (a, b));
        assert_eq!(ok("ansible-playbook [core 2.19.0]\n  config file = None\n"), Some((2, 19)));
        assert_eq!(ok("warning\nansible-playbook [core 2.21.6]\n"), Some((2, 21)));
        assert_eq!(ok("ansible-playbook [core 2.20.0rc1]"), Some((2, 20)));
        assert_eq!(ok("ansible-playbook [core 2.18.20]"), Some((2, 18)));
        for bad in [
            "",
            "garbage",
            "ansible-playbook 2.19.0",
            "ansible-playbook [core 2.19.0",
            "ansible-playbook [core x.y]",
            "ansible-playbook [core 2]",
        ] {
            assert_eq!(ok(bad), None, "{bad}");
        }
    }

    /// 7.8: with the sandbox `landlock` the runner node accepts ansible-core 2.19 and 2.20 only.
    #[test]
    fn the_sandbox_landlock_refuses_ansible_core_2_21_and_later() {
        use crate::settings::SandboxMode;
        for core in [(2, 19), (2, 20)] {
            assert_eq!(sandbox_accepts(SandboxMode::Landlock, core, "2.x.y"), Ok(()));
        }
        for (core, version) in [((2, 21), "2.21.6"), ((2, 22), "2.22.0"), ((3, 0), "3.0.0")] {
            assert_eq!(
                sandbox_accepts(SandboxMode::Landlock, core, version),
                Err(format!(
                    "runner.sandbox: ansible-core {version} is not accepted with \"landlock\": ansible-core 2.21 and later make a Unix socket below TMPDIR, which the sandbox refuses (7.8); use ansible-core 2.19 or 2.20"
                ))
            );
            assert_eq!(sandbox_accepts(SandboxMode::NoSandbox, core, version), Ok(()), "{version} with none");
        }
    }

    fn message<T: std::fmt::Debug>(result: Result<T, ExecutorError>) -> String {
        match result {
            Err(ExecutorError(text)) => text,
            other => panic!("expected a failed check, found {other:?}"),
        }
    }

    /// 6.15: a `runner.secrets_dir` that is `/dev/shm`, or below it after `realpath`, stops the start. The
    /// root of the shared memory is a parameter, so the test uses a fake root.
    #[test]
    fn p6_15_a1_secrets_dir_below_dev_shm_stops_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let shm = root.join("shm");
        std::fs::create_dir_all(shm.join("p/run")).unwrap();
        std::fs::create_dir_all(root.join("other")).unwrap();
        for below in [shm.clone(), shm.join("p"), shm.join("p/run")] {
            let text = message(check_outside_shm(&below, &shm));
            assert_eq!(
                text,
                format!(
                    "runner.secrets_dir: expected a folder on tmpfs or ramfs outside /dev/shm (path {})",
                    below.display()
                )
            );
        }
        // A symbolic link that leads into the folder of the shared memory.
        std::os::unix::fs::symlink(shm.join("p"), root.join("link")).unwrap();
        assert!(message(check_outside_shm(&root.join("link"), &shm)).contains("outside /dev/shm"));
        // The same name with other characters is another folder.
        std::fs::create_dir_all(root.join("shmem")).unwrap();
        check_outside_shm(&root.join("shmem"), &shm).unwrap();
        check_outside_shm(&root.join("other"), &shm).unwrap();
        // A root that does not exist holds nothing.
        check_outside_shm(&root.join("other"), &root.join("absent")).unwrap();
    }

    /// 6.15, 7.2 rule 11: `/run/user/<uid>/bus` or `/run/user/<uid>/systemd/private` stops the start, also
    /// with the sandbox `none`. The root of the user managers is a parameter.
    #[test]
    fn p6_15_a2_a_user_manager_of_systemd_stops_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        check_user_manager(root, 1234).unwrap();
        std::fs::create_dir_all(root.join("1234/systemd")).unwrap();
        check_user_manager(root, 1234).unwrap();
        // The manager of another user is not ours.
        std::fs::create_dir_all(root.join("999")).unwrap();
        std::fs::write(root.join("999/bus"), b"").unwrap();
        check_user_manager(root, 1234).unwrap();
        std::fs::write(root.join("1234/bus"), b"").unwrap();
        let text = message(check_user_manager(root, 1234));
        assert_eq!(
            text,
            format!(
                "runner.sandbox: expected no socket of a user manager of systemd for this user (7.2 rule 11) (path {}/1234/bus)",
                root.display()
            )
        );
        std::fs::remove_file(root.join("1234/bus")).unwrap();
        // A broken link counts: the manager can make the socket again.
        std::os::unix::fs::symlink(root.join("absent"), root.join("1234/systemd/private")).unwrap();
        let text = message(check_user_manager(root, 1234));
        assert!(text.contains("runner.sandbox") && text.contains("1234/systemd/private"), "{text}");
    }

    /// 6.15: with `landlock`, root and each capability in the sets stop the start.
    #[test]
    fn p6_15_a6_root_or_a_capability_stops_the_start_with_landlock() {
        let none = "Name:\tpupitre\nCapInh:\t0000000000000000\nCapPrm:\t0000000000000000\nCapEff:\t0000000000000000\nCapBnd:\t000001ffffffffff\nCapAmb:\t0000000000000000\n";
        check_privileges(SandboxMode::Landlock, 1000, none).unwrap();
        // The bounding set and the inheritable set are not checked: they give no capability.
        let text = message(check_privileges(SandboxMode::Landlock, 0, none));
        assert!(text.starts_with("runner.sandbox: ") && text.contains("root"), "{text}");
        for (name, line) in [
            ("CapEff", "CapEff:\t0000000000000001"),
            ("CapPrm", "CapPrm:\t00000000a80425fb"),
            ("CapAmb", "CapAmb:\t0000000000200000"),
        ] {
            let status =
                none.lines().map(|l| if l.starts_with(name) { line } else { l }).collect::<Vec<_>>().join("\n");
            let text = message(check_privileges(SandboxMode::Landlock, 1000, &status));
            assert!(text.starts_with("runner.sandbox: ") && text.contains(name), "{text}");
            assert!(text.contains(line.split_once(':').unwrap().1.trim()), "{text}");
            // With `none`, the check does nothing.
            check_privileges(SandboxMode::NoSandbox, 1000, &status).unwrap();
        }
        check_privileges(SandboxMode::NoSandbox, 0, none).unwrap();
        // A status that the check cannot read fails closed.
        let text = message(check_privileges(SandboxMode::Landlock, 1000, "Name:\tx\n"));
        assert!(text.starts_with("runner.sandbox: ") && text.contains("CapEff"), "{text}");
        let text = message(check_privileges(SandboxMode::Landlock, 1000, "CapEff:\tzz\nCapPrm:\t0\nCapAmb:\t0\n"));
        assert!(text.contains("hexadecimal"), "{text}");
    }

    const PASSWD: &str = "root:x:0:0:root:/root:/bin/bash\npupitre:x:1000:1000::/var/lib/pupitre:/usr/sbin/nologin\n";

    fn group_status(gid: &str, groups: &str) -> String {
        format!("Name:\tpupitre\nUid:\t1000 1000 1000 1000\nGid:\t{gid}\nGroups:\t{groups}\n")
    }

    /// 6.15: with `landlock`, a supplementary group stops the start. The effective group in the list does not count. The
    /// error names `runner.sandbox` and the group, with its name when `/etc/group` has it.
    #[test]
    fn p6_15_a_supplementary_group_stops_the_start_with_landlock() {
        let status = group_status;
        let passwd = Some(PASSWD);
        check_groups(&status("1000 1000 1000 1000", ""), None, passwd).unwrap();
        check_groups(&status("1000 1000 1000 1000", "1000 "), None, passwd).unwrap();
        let table = "root:x:0:\ndocker:x:998:pupitre\nstaff:x:50:\n";
        let text = message(check_groups(&status("1000 1000 1000 1000", "998 1000"), Some(table), passwd));
        assert_eq!(
            text,
            "runner.sandbox: expected no supplementary group of the process with \"landlock\", found the group 998 (docker)"
        );
        let text = message(check_groups(&status("1000 1000 1000 1000", "1000 4242"), Some(table), passwd));
        assert!(text.starts_with("runner.sandbox: ") && text.ends_with("found the group 4242"), "{text}");
        let text = message(check_groups(&status("1000 1000 1000 1000", "1000 4242"), None, passwd));
        assert!(text.contains("4242"), "{text}");
        // A status that the check cannot read fails closed.
        for bad in [
            "Name:\tx\n",
            "Gid:\t1 1 1 1\n",
            "Groups:\t1\n",
            "Gid:\tx y\nGroups:\t\n",
            "Gid:\t1 1 1 1\nGroups:\tzz\n",
            "Gid:\t1 1 1\nGroups:\t\n",
            "Gid:\t1 1 1 1 1\nGroups:\t\n",
            "Gid:\t1 1 1 1\nGroups:\t\n",
            "Uid:\tx x x x\nGid:\t1 1 1 1\nGroups:\t\n",
        ] {
            let text = message(check_groups(bad, None, passwd));
            assert!(text.starts_with("runner.sandbox: "), "{bad:?}: {text}");
        }
    }

    /// 6.15: a unit with `User=pupitre` and `Group=docker` gives `Gid: 998 998 998 998` and `Groups: 998`. Each of
    /// the four values of `Gid:` must be the group of the user in `/etc/passwd`. Before the fix, only the supplementary
    /// groups were compared with the effective group, so this status passed.
    #[test]
    fn p6_15_the_four_groups_are_the_group_of_the_user_in_passwd() {
        let table = "root:x:0:\ndocker:x:998:pupitre\n";
        let passwd = Some(PASSWD);
        let text = message(check_groups(&group_status("998 998 998 998", "998"), Some(table), passwd));
        assert!(text.starts_with("runner.sandbox: ") && text.contains("real group"), "{text}");
        assert!(
            text.contains("the group 1000 of its user in /etc/passwd")
                && text.ends_with("found the group 998 (docker)"),
            "{text}"
        );
        // One value that differs: the real, the effective, the saved and the file system group.
        for (index, kind) in ["real", "effective", "saved", "file system"].into_iter().enumerate() {
            let mut values = ["1000"; 4];
            values[index] = "998";
            let text = message(check_groups(&group_status(&values.join(" "), ""), Some(table), passwd));
            assert!(
                text.contains(&format!("the {kind} group")) && text.ends_with("found the group 998 (docker)"),
                "{text}"
            );
        }
        // No passwd text, or no line for the user: the start stops.
        for none in [None, Some(""), Some("root:x:0:0:root:/root:/bin/bash\n"), Some("pupitre:x:1000:x::/:/bin/sh\n")] {
            let text = message(check_groups(&group_status("1000 1000 1000 1000", ""), None, none));
            assert!(text.starts_with("runner.sandbox: ") && text.contains("a line for the user 1000"), "{text}");
        }
        // The first line of the user wins, as `getpwuid` reads it.
        let twice = "pupitre:x:1000:1000::/:/bin/sh\nother:x:1000:5::/:/bin/sh\n";
        check_groups(&group_status("1000 1000 1000 1000", ""), None, Some(twice)).unwrap();
        // The group of the line, not the user number, is the reference.
        let other = "pupitre:x:1000:2000::/:/bin/sh\n";
        check_groups(&group_status("2000 2000 2000 2000", "2000"), None, Some(other)).unwrap();
        assert!(check_groups(&group_status("1000 1000 1000 1000", ""), None, Some(other)).is_err());
    }

    /// 4.26: the probe gives the ranges of `str.isprintable()` of the interpreter. The expected points come from
    /// Python 3.13: U+0000 to U+001F, U+007F to U+00A0, U+00AD, U+2028 to U+202E, and the last range ends at U+10FFFF.
    #[test]
    fn p4_26_the_probe_gives_the_unprintable_ranges_of_the_interpreter() {
        let work = tempfile::tempdir().unwrap();
        let ranges = probe_unprintable(&helper_in(work.path())).unwrap();
        let has = |c: u32| ranges.iter().any(|&(low, high)| low <= c && c <= high);
        for c in [0, 0x1f, 0x7f, 0x85, 0xa0, 0xad, 0x2028, 0x2029, 0xe0001, 0x10ffff] {
            assert!(has(c), "U+{c:04X}");
        }
        for c in [0x20, 0x41, 0x7e, 0xa1, 0xe9, 0x4e2d] {
            assert!(!has(c), "U+{c:04X}");
        }
        assert!(ranges.windows(2).all(|w| w[0].1 < w[1].0));
        assert_eq!(ranges.last().map(|r| r.1), Some(0x10ffff));
    }

    /// A program that prints no range, a range that is not sorted or a line that is not a pair stops the start.
    #[test]
    fn p4_26_the_probe_refuses_an_answer_that_is_not_a_sorted_list_of_ranges() {
        assert!(parse_unprintable("").is_err());
        assert!(parse_unprintable("5 3\n").is_err());
        assert!(parse_unprintable("10 20\n15 30\n").is_err());
        assert!(parse_unprintable("10 20\n9 9\n").is_err());
        assert!(parse_unprintable("1 2 3\n").is_err());
        assert!(parse_unprintable("a b\n").is_err());
        assert!(parse_unprintable("0 1114112\n").is_err());
        assert_eq!(parse_unprintable("0 31\n127 160\n"), Ok(vec![(0, 31), (127, 160)]));
        let work = tempfile::tempdir().unwrap();
        let fake = work.path().join("python");
        script(&fake, "echo nothing useful");
        let mut settings = helper_in(work.path());
        settings.ansible_python = fake;
        let text = probe_unprintable(&settings).unwrap_err().to_string();
        assert!(text.starts_with("runner.ansible_python: "), "{text}");
    }

    fn helper_in(work: &Path) -> HelperSettings {
        HelperSettings {
            work_dir: work.to_path_buf(),
            ansible_python: "/usr/bin/python3".into(),
            path: "/usr/bin:/bin".into(),
            sandbox: SandboxMode::Landlock,
            sandbox_read_paths: Vec::new(),
            collections_paths: Vec::new(),
            cgroup: crate::settings::CgroupMode::NoCgroup,
            run_max_pids: 1024,
            run_max_memory: 4_294_967_296,
            plan: crate::settings::PlanLimits::default(),
        }
    }

    fn script(path: &Path, body: &str) {
        std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// 6.15: the test child is `<exe> sandbox-exec --rules <probe>/sandbox.json -- <python> -c ""`, with no
    /// variable of the events, on a folder with the shape of a plan folder and a file `cgroup.json`. A code other
    /// than 0 stops the start with the key `runner.sandbox` and the line `sandbox-exec:` of the standard error.
    /// The folder is gone after the test.
    #[test]
    fn p6_15_a7_the_test_child_runs_the_phase_plan_and_its_failure_stops_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        fs::DirBuilder::new().mode(0o700).create(&work).unwrap();
        let settings = helper_in(&work);
        let exe = dir.path().join("exe");
        let seen = dir.path().join("seen");
        // The fake binary checks the shape of the call and of the folder, and records the arguments.
        script(
            &exe,
            &format!(
                "echo \"$@\" > {seen:?}\n\
                 [ \"$1\" = sandbox-exec ] && [ \"$2\" = --rules ] && [ \"$4\" = -- ] || exit 90\n\
                 [ -z \"${{PUPITRE_EVENTS_FILE+x}}\" ] || exit 91\n\
                 run=$(dirname \"$3\")\n\
                 for f in sandbox.json cgroup.json copy empty plan/input.json plan/pupitre_plan.py plan/ansible.cfg plan/home plan/tmp plan/out; do [ -e \"$run/$f\" ] || exit 92; done\n\
                 grep -q '\"mode\": \"landlock\"' \"$3\" || exit 93\n\
                 exit 0"
            ),
        );
        probe_child(&settings, &exe).unwrap();
        let line = fs::read_to_string(&seen).unwrap();
        assert!(line.starts_with("sandbox-exec --rules "), "{line}");
        assert!(
            line.contains(&format!(
                "{}/probe-{}/sandbox.json -- /usr/bin/python3 -c",
                work.display(),
                std::process::id()
            )),
            "{line}"
        );
        assert!(!work.join(format!("probe-{}", std::process::id())).exists(), "the folder is removed");

        // A step of the sandbox that fails: the code 125 and the line of the standard error.
        script(&exe, "echo 'sandbox-exec: sandbox_failed: step 6 (seccomp): refused' >&2\nexit 125");
        let text = message(probe_child(&settings, &exe));
        assert!(
            text.starts_with("runner.sandbox: expected the test child of the phase plan to end with the code 0, found the code 125: sandbox-exec: sandbox_failed: step 6 (seccomp): refused"),
            "{text}"
        );
        assert!(!work.join(format!("probe-{}", std::process::id())).exists(), "the folder is removed after a failure");
        // A signal.
        script(&exe, "kill -9 $$");
        assert!(message(probe_child(&settings, &exe)).contains("a signal"));
        // A binary that does not exist.
        let text = message(probe_child(&settings, &dir.path().join("absent")));
        assert!(text.starts_with("runner.sandbox: ") && text.contains("cannot start"), "{text}");
        // A work folder that cannot hold the probe.
        let text = message(probe_child(&helper_in(&dir.path().join("no/such/work")), &exe));
        assert!(text.starts_with("runner.sandbox: "), "{text}");
    }

    #[test]
    fn uuids_have_the_text_form() {
        let id = new_uuid().unwrap();
        assert!(is_uuid(&id), "{id}");
        assert_eq!(&id[14..15], "4");
        assert!(!is_uuid("not-a-uuid"));
        assert!(!is_uuid("018BCFE5-6801-7101-8101-010101010101"));
    }
}
