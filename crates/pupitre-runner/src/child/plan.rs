// SPDX-License-Identifier: MIT OR Apache-2.0
//! The command line, the environment, the `ansible.cfg` and the input of the helper of the plan
//! (10.3, 10.4), and the folders of one plan.
//!
//! These functions are pure: they build paths, texts and lists, and they start nothing. The module
//! `crate::plan` writes the files and starts the process.
//!
//! The folders of a plan (4.11, 10.3). The plan has the shape of a run folder, so the rules of the
//! sandbox phase `plan` (4.20) apply with no change:
//!
//! ```text
//! <runner.work_dir>/plans/<name>/     mode 0700, removed when the helper ends
//!   copy/                             the copy of the files of the volume (10.4)
//!   empty/                            an empty folder for the paths of the plugins
//!   sandbox.json                      the rules of the sandbox
//!   plan/
//!     pupitre_plan.py                 the helper of the binary
//!     input.json                      the input of 10.4
//!     ansible.cfg                     the options of ansible-core for the helper (10.3)
//!     home/  tmp/                     HOME, TMPDIR and ANSIBLE_LOCAL_TEMP
//!     out/                            the helper writes plan.json here
//!     helper.log                      the standard output and the standard error of the helper
//! ```

use std::path::{Path, PathBuf};

use pupitre_core::folder::model::{FileEntry, RelPath};
use pupitre_core::options::{CfgError, ForcedInputs, RunPaths, effective_bytes};
use pupitre_core::plan::input::{COPY_PREFIX, HelperInput, InputLimits};

use super::RunFolders;
use super::sandbox::sandbox_exec_command;
use crate::settings::HelperSettings;

/// The folders of one plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanFolder {
    /// `<runner.work_dir>/plans/<name>`: the run folder of the sandbox rules.
    pub root: PathBuf,
}

impl PlanFolder {
    /// The folder of a plan name below `runner.work_dir`.
    pub fn of(settings: &HelperSettings, name: &str) -> PlanFolder {
        PlanFolder { root: settings.work_dir.join("plans").join(name) }
    }

    /// The parent of the folders of the plans: `<runner.work_dir>/plans`.
    pub fn parent(settings: &HelperSettings) -> PathBuf {
        settings.work_dir.join("plans")
    }

    /// The folders that `Rules::for_run` and `write_rules` read. The plan has no private folder:
    /// the name `private` is a place that no phase `plan` rule uses.
    pub fn run_folders(&self) -> RunFolders {
        RunFolders { run: self.root.clone(), secrets: self.root.join("private") }
    }

    /// `<plan>/copy`: the copy of the volume. The paths of the outline are relative to it.
    pub fn copy(&self) -> PathBuf {
        self.root.join("copy")
    }

    /// `<plan>/empty`
    pub fn empty(&self) -> PathBuf {
        self.root.join("empty")
    }

    /// `<plan>/sandbox.json`
    pub fn rules(&self) -> PathBuf {
        self.root.join("sandbox.json")
    }

    /// `<plan>/plan`: the folder of the files of the helper.
    pub fn folder(&self) -> PathBuf {
        self.root.join("plan")
    }

    /// `<plan>/plan/pupitre_plan.py`
    pub fn helper(&self) -> PathBuf {
        self.folder().join("pupitre_plan.py")
    }

    /// `<plan>/plan/input.json`
    pub fn input(&self) -> PathBuf {
        self.folder().join("input.json")
    }

    /// `<plan>/plan/ansible.cfg`: the value of `ANSIBLE_CONFIG`.
    pub fn ansible_cfg(&self) -> PathBuf {
        self.folder().join("ansible.cfg")
    }

    /// `<plan>/plan/out`: the only folder with a write right, with `home` and `tmp`.
    pub fn out(&self) -> PathBuf {
        self.folder().join("out")
    }

    /// `<plan>/plan/home`: the value of `HOME`.
    pub fn home(&self) -> PathBuf {
        self.folder().join("home")
    }

    /// `<plan>/plan/tmp`: the value of `TMPDIR` and of `ANSIBLE_LOCAL_TEMP`.
    pub fn tmp(&self) -> PathBuf {
        self.folder().join("tmp")
    }

    /// `<plan>/plan/helper.log`: the standard output and the standard error of the helper. The
    /// server opens it before the sandbox starts. It never copies a line of it to a log or an answer.
    pub fn log(&self) -> PathBuf {
        self.folder().join("helper.log")
    }

    /// `<plan>/plan/out/plan.json`: the file that the helper writes.
    pub fn outline(&self) -> PathBuf {
        self.out().join("plan.json")
    }
}

/// The arguments of `runner.ansible_python` (10.3), as separate items: `-I -B <plan>/pupitre_plan.py
/// <plan>/input.json <plan>/out`. They hold paths and flags only, never a value, a name of a
/// variable, a host or a secret.
pub fn helper_args(folder: &PlanFolder) -> Vec<String> {
    let p = |path: PathBuf| path.to_string_lossy().into_owned();
    vec!["-I".to_string(), "-B".to_string(), p(folder.helper()), p(folder.input()), p(folder.out())]
}

/// The command line that starts the helper (10.3): the runner starts its own binary `exe` with the
/// command `sandbox-exec` and the rules `<plan>/sandbox.json` (4.20). The process reads the phase
/// `plan` from the environment, because the helper has no variable of the events. Then it becomes
/// `runner.ansible_python` with the arguments of [`helper_args`].
pub fn helper_command(exe: &Path, settings: &HelperSettings, folder: &PlanFolder) -> (PathBuf, Vec<String>) {
    sandbox_exec_command(exe, &folder.rules(), &settings.ansible_python, &helper_args(folder))
}

/// The environment of the helper (4.19, 10.3): the variables of the child without the two variables
/// of the events, so 8 variables. `HOME`, `TMPDIR`, `ANSIBLE_CONFIG` and `ANSIBLE_LOCAL_TEMP` name a
/// folder or a file of the plan folder.
pub fn helper_environment(settings: &HelperSettings, folder: &PlanFolder) -> Vec<(String, String)> {
    let p = |path: PathBuf| path.to_string_lossy().into_owned();
    vec![
        ("PATH".to_string(), settings.path.clone()),
        ("HOME".to_string(), p(folder.home())),
        ("TMPDIR".to_string(), p(folder.tmp())),
        ("LANG".to_string(), "C.UTF-8".to_string()),
        ("LC_ALL".to_string(), "C.UTF-8".to_string()),
        ("ANSIBLE_CONFIG".to_string(), p(folder.ansible_cfg())),
        ("ANSIBLE_LOCAL_TEMP".to_string(), p(folder.tmp())),
        ("PYTHONDONTWRITEBYTECODE".to_string(), "1".to_string()),
    ]
}

/// The options of the effective file of a run that the helper never gets (10.3): the callback, the
/// keys and the passwords, the transport, the log file, and the options of the strategy.
const DROPPED: [&str; 12] = [
    "callbacks_enabled",
    "callback_plugins",
    "private_key_file",
    "vault_password_file",
    "connection_password_file",
    "become_password_file",
    "log_path",
    "host_key_checking",
    "transport",
    "fact_caching",
    "forks",
    "inventory",
];

/// The sections of the effective file of a run that the helper never gets: all SSH settings.
const DROPPED_SECTIONS: [&str; 1] = ["ssh_connection"];

/// The text of `<plan>/plan/ansible.cfg` (10.3): the effective options of 4.12 with the rows that
/// the helper must not get removed. What stays are the options of the folder file, and the forced
/// options that name a path or a plugin. The file has no callback, no key, no vault password file
/// and no SSH setting.
///
/// `folder_cfg` is the file `ansible.cfg` of the copy, or `None`. A refused file or a vault file
/// is not in the copy (10.5), so it counts as no file.
pub fn helper_ansible_cfg(
    settings: &HelperSettings,
    folder: &PlanFolder,
    folder_cfg: Option<&FileEntry>,
    inventory: &str,
) -> String {
    let p = |path: PathBuf| path.to_string_lossy().into_owned();
    let run = p(folder.root.clone());
    let private = p(folder.root.join("private"));
    let roles = p(folder.copy().join("roles"));
    let inventory = p(folder.copy().join(inventory));
    let collections: Vec<String> = settings.collections_paths.iter().map(|c| p(c.clone())).collect();
    let paths = RunPaths {
        run: &run,
        private: &private,
        inventory: &inventory,
        roles: &roles,
        collections_paths: &collections,
        sealed: false,
    };
    // `forks` is not a limit of a plan: no value of the folder file makes the plan fail.
    let forced = ForcedInputs { forks: u32::MAX };
    let effective = match effective_bytes(folder_cfg, &forced, &paths) {
        Ok(bytes) => bytes,
        Err(CfgError::Refused | CfgError::Vault | CfgError::Forks { .. }) => {
            // The same call with no folder file: the forced options only.
            effective_bytes(None, &forced, &paths).unwrap_or_default()
        }
    };
    let text = String::from_utf8_lossy(&effective).into_owned();
    filter_rows(&text)
}

/// Remove the sections and the rows that the helper never gets. A row can have lines that continue
/// it (four spaces): they go with the row. A section with no row is not written.
fn filter_rows(text: &str) -> String {
    let mut out = String::from("# The ansible.cfg of the helper of the plan. Pupitre wrote this file.\n");
    let mut section = String::new();
    let mut pending: Vec<String> = Vec::new();
    let mut keep_row = false;
    let mut section_open = false;
    let flush = |out: &mut String, section: &str, rows: &mut Vec<String>| {
        if !rows.is_empty() {
            out.push_str(&format!("\n[{section}]\n"));
            for row in rows.drain(..) {
                out.push_str(&row);
                out.push('\n');
            }
        }
    };
    for line in text.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            flush(&mut out, &section, &mut pending);
            section = name.to_string();
            section_open = !DROPPED_SECTIONS.contains(&name);
            keep_row = false;
            continue;
        }
        if line.starts_with("    ") {
            if let Some(last) = pending.last_mut().filter(|_| keep_row) {
                last.push('\n');
                last.push_str(line);
            }
            continue;
        }
        let key = line.split(['=', ':']).next().unwrap_or("").trim();
        keep_row = section_open && !(section == "defaults" && DROPPED.contains(&key));
        if keep_row {
            pending.push(line.to_string());
        }
    }
    flush(&mut out, &section, &mut pending);
    out
}

/// The input of the helper (10.4): the limits of `runner.plan`, the playbook, the hosts file of the
/// inventory, the selected hosts and the typed values. The paths have the prefix `copy/`. The input
/// holds no vault password and no secret.
pub fn helper_input(
    settings: &HelperSettings,
    inventory_file: &RelPath,
    playbook: &RelPath,
    hosts: &[String],
) -> HelperInput {
    let limits = &settings.plan;
    HelperInput {
        hosts: hosts.to_vec(),
        inventory: format!("{COPY_PREFIX}{inventory_file}"),
        limits: InputLimits {
            max_bytes: limits.max_bytes,
            max_files: u64::from(limits.max_files),
            max_memory: limits.max_memory,
            max_steps: u64::from(limits.max_steps),
            max_uses_per_step: u64::from(limits.max_uses_per_step),
        },
        playbook: format!("{COPY_PREFIX}{playbook}"),
        values: Default::default(),
    }
}
