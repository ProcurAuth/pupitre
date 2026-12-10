// SPDX-License-Identifier: MIT OR Apache-2.0
//! The child of a run: its folders, its environment, its command line, its private files and its pid
//! file (4.11, 4.12, 4.14, 4.15, 4.16, 4.18, 4.19, 4.21, 4.25).
//!
//! The functions that build a text or a list are pure and start nothing. The functions
//! `make_folders`, `write_plugin`, `write_private_files` and `write_pid_file` write files and say so.
//! The step order of 4.8 is the business of the loop of the runner node. This module gives its parts:
//!
//! | Step of 4.8 | Function |
//! | --- | --- |
//! | before step 4 | [`make_folders`] |
//! | 4 | [`effective_config`], then `run_copy::write_copy` with the effective file |
//! | 8 | [`write_private_files`], [`write_plugin`] |
//! | 9 | [`spawn_spec`], then [`write_pid_file`] |

use std::fs::DirBuilder;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use pupitre_core::cmdline::{self, CommandInput, pupitre_file_bytes, vars_file_bytes};
use pupitre_core::folder::model::{FileClass, FileEntry, RelPath};
use pupitre_core::json::{self, Json, Members, ReadLimits};
use pupitre_core::options::{CfgError, ForcedInputs, RunPaths, effective_bytes};
use pupitre_core::run::{RunMode, RunRecord};

use super::RunFolders;
use super::sandbox::{SandboxPhase, sandbox_exec_command};
use crate::disk;
use crate::plan::EVENTS_PLUGIN;
use crate::process::{ProcessIdentity, SpawnSpec};
use crate::settings::Settings;

/// The name of the plugin file in `<run>/callback_plugins` (4.25).
pub const PLUGIN_FILE: &str = "pupitre_events.py";

/// The environment of the child (4.19): exactly these variables, and no other. The child gets no
/// variable of the process of Pupitre and no `SSH_AUTH_SOCK`.
pub fn child_environment(settings: &Settings, folders: &RunFolders) -> Vec<(String, String)> {
    let p = |path: PathBuf| path.to_string_lossy().into_owned();
    vec![
        ("PATH".to_string(), settings.path.clone()),
        ("HOME".to_string(), p(folders.home())),
        ("TMPDIR".to_string(), p(folders.tmp())),
        ("LANG".to_string(), "C.UTF-8".to_string()),
        ("LC_ALL".to_string(), "C.UTF-8".to_string()),
        ("ANSIBLE_CONFIG".to_string(), p(folders.ansible_cfg())),
        ("ANSIBLE_LOCAL_TEMP".to_string(), p(folders.tmp())),
        ("PYTHONDONTWRITEBYTECODE".to_string(), "1".to_string()),
        // Python 3.11 and later then adds neither the current folder nor the script folder to `sys.path`.
        // It is a second barrier: rule F6 refuses a `.py` file next to a playbook (9.11).
        ("PYTHONSAFEPATH".to_string(), "1".to_string()),
        ("PUPITRE_EVENTS_FILE".to_string(), p(folders.events_file())),
    ]
}

/// The two forms of the command line of a run (4.16): the argv of `runner.ansible_playbook` and
/// the display form. The paths are the paths of the volume, because the current folder of the child
/// is `<run>/copy`. The files `vars.json` and `pupitre.json` are in the private folder (4.14).
pub fn command(record: &RunRecord, folders: &RunFolders) -> cmdline::Command {
    let private = folders.secrets.to_string_lossy().into_owned();
    cmdline::build(&CommandInput {
        mode: record.mode,
        inventory_path: &record.inventory_path,
        hosts: &record.hosts,
        vars: &record.vars,
        playbook: &record.playbook,
        private_dir: &private,
    })
}

/// The command line that starts the child (4.20, 4.21): the runner starts its own binary `exe` with
/// the command `sandbox-exec` and the rules `<run>/sandbox.json`. That process becomes
/// `runner.ansible_playbook` with the argv of [`command`].
pub fn child_command(
    exe: &Path,
    settings: &Settings,
    record: &RunRecord,
    folders: &RunFolders,
) -> (PathBuf, Vec<String>) {
    sandbox_exec_command(exe, &folders.rules(), &settings.ansible_playbook, &command(record, folders).argv)
}

/// What the runner starts for the child (4.21). The current folder is `<run>/copy` (4.16). The
/// standard output and the standard error go to `<run>/output.log`. The program starts its own
/// session in the step 1 of `sandbox-exec` (4.20), so the spawn makes no process group.
pub fn spawn_spec(exe: &Path, settings: &Settings, record: &RunRecord, folders: &RunFolders) -> SpawnSpec {
    let (program, args) = child_command(exe, settings, record, folders);
    SpawnSpec {
        program,
        args,
        env: child_environment(settings, folders),
        cwd: folders.copy(),
        output: folders.output_log(),
        own_session: true,
    }
}

/// The bytes of the effective `ansible.cfg` of a run (4.12): the rows of the folder file with the
/// forced options set over them. `folder_cfg` is the `ansible.cfg` of the folder, or `None`. A
/// refused file, a vault file and a `forks` above `runner.forks` are errors: the run does not start
/// (4.8, 9.3).
pub fn effective_config(
    settings: &Settings,
    record: &RunRecord,
    folders: &RunFolders,
    folder_cfg: Option<&[u8]>,
) -> Result<Vec<u8>, CfgError> {
    let p = |path: PathBuf| path.to_string_lossy().into_owned();
    let run = p(folders.run.clone());
    let private = p(folders.secrets.clone());
    let inventory = p(folders.copy().join(record.inventory_path.as_str()));
    let roles = p(folders.copy().join("roles"));
    let collections: Vec<String> = settings.collections_paths.iter().map(|c| p(c.clone())).collect();
    let paths = RunPaths {
        run: &run,
        private: &private,
        inventory: &inventory,
        roles: &roles,
        collections_paths: &collections,
        sealed: record.vault,
    };
    let entry = folder_cfg.and_then(|bytes| {
        // The path is the fixed name of 2.2: it always parses.
        RelPath::parse("ansible.cfg", 1).ok().map(|path| FileEntry::new(path, bytes.to_vec(), FileClass::AnsibleCfg))
    });
    effective_bytes(entry.as_ref(), &ForcedInputs { forks: settings.forks }, &paths)
}

/// Make the folders of a run that a process needs before it starts (4.11, 4.18). The run folder, the
/// private folder and their folders `home`, `tmp`, `render` and `ssh` get the mode 0700. The folder
/// `empty` gets 0500. The file `events.jsonl` is empty with the mode 0600, because the sandbox gives
/// the right of append on a file that exists. A folder or a file that exists stays as it is. The
/// folder `copy` is not made here (`run_copy`).
pub fn make_folders(folders: &RunFolders) -> io::Result<()> {
    for dir in [&folders.run, &folders.secrets] {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    for dir in [
        folders.home(),
        folders.tmp(),
        folders.callback_plugins(),
        folders.render(),
        folders.ssh_dir(),
        folders.empty(),
    ] {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    std::fs::set_permissions(folders.empty(), std::os::unix::fs::PermissionsExt::from_mode(0o500))?;
    disk::touch_file(&folders.events_file(), 0o600)
}

/// Write the callback plugin into `<run>/callback_plugins/pupitre_events.py` (4.25). The file has
/// the mode 0400 and the folder has 0500, so the child cannot change them.
pub fn write_plugin(folders: &RunFolders) -> io::Result<()> {
    let dir = folders.callback_plugins();
    let path = dir.join(PLUGIN_FILE);
    disk::write_file(&path, EVENTS_PLUGIN.as_bytes(), 0o400)?;
    std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o500))
}

/// Write the files of the private folder (4.14, 4.15, 4.18), each with the mode 0600. `vars.json`
/// exists when the run has a Run variable. `pupitre.json` always exists. `vault-pass` exists when
/// `vault` has the password of the run. The folder `render` is empty (4.11). The password goes to
/// no other place, and the function never logs it.
pub fn write_private_files(folders: &RunFolders, record: &RunRecord, vault: Option<&[u8]>) -> io::Result<()> {
    if let Some(bytes) = vars_file_bytes(&record.vars) {
        disk::write_file(&folders.vars_file(), &bytes, 0o600)?;
    }
    let render = folders.render().to_string_lossy().into_owned();
    let check = record.mode == RunMode::Check;
    disk::write_file(&folders.pupitre_file(), &pupitre_file_bytes(check, &record.id.to_string(), &render), 0o600)?;
    if let Some(password) = vault {
        disk::write_file(&folders.vault_pass(), password, 0o600)?;
    }
    Ok(())
}

/// The bytes of `<run>/pid`, `<run>/broker.pid` and `<run>/signer.pid` (4.21, 4.22): a canonical
/// object with `boot_id`, `phase`, `pid` and `start_time`. The phase is `main` for the child,
/// `ssh` for the broker and `signer` for the signer.
pub fn pid_file_bytes(identity: &ProcessIdentity, phase: SandboxPhase) -> Vec<u8> {
    json::to_canonical(&Json::object([
        ("boot_id", Json::str(identity.boot_id.clone())),
        ("phase", Json::str(phase.name())),
        ("pid", Json::Int(i64::from(identity.pid))),
        ("start_time", Json::Int(i64::try_from(identity.start_time).unwrap_or(json::MAX_SAFE_INTEGER))),
    ]))
}

/// Read the bytes of a pid file with a closed schema. `None` for each other form: an unknown
/// member, a missing member, a wrong type and an unknown phase. The answer holds the phase.
pub fn read_pid_file(bytes: &[u8]) -> Option<(ProcessIdentity, SandboxPhase)> {
    let value = json::parse(bytes, ReadLimits::bytes(4096)).ok()?;
    let mut m = Members::of(&value).ok()?;
    let Json::Str(boot_id) = m.take("boot_id")? else { return None };
    let Json::Str(phase) = m.take("phase")? else { return None };
    let phase = SandboxPhase::from_name(&phase)?;
    let pid = m.take("pid")?.as_u64()?;
    let start_time = m.take("start_time")?.as_u64()?;
    if !m.finish().is_empty() {
        return None;
    }
    Some((ProcessIdentity { pid: u32::try_from(pid).ok()?, start_time, boot_id }, phase))
}

/// Write `<run>/pid` (4.21) with the mode 0600 as soon as the child has started (4.8). The file
/// names the phase `main`.
pub fn write_pid_file(folders: &RunFolders, identity: &ProcessIdentity) -> io::Result<()> {
    disk::write_file(&folders.pid_file(), &pid_file_bytes(identity, SandboxPhase::Main), 0o600)
}
