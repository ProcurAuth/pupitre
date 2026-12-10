// SPDX-License-Identifier: MIT OR Apache-2.0
//! The child of a run (4.11, 4.18 to 4.21). Each part has one file:
//!
//! | File | Content |
//! | --- | --- |
//! | `run.rs` | The folders of a run, the environment and the command line of the child, the private files and the pid file (4.11, 4.14, 4.15, 4.18, 4.19, 4.21) |
//! | `sandbox.rs` | The prefix `sandbox-exec` and the rules `sandbox.json` of the phases (4.20) |
//! | `broker.rs` | The command lines of the broker and of the signer, and their lines of `ansible.cfg` (4.22) |
//! | `plan.rs` | The command line, the environment, the `ansible.cfg` and the input of the helper of the plan (10.3, 10.4) |
//!
//! The functions that build texts and lists are pure and start nothing. The functions of `run.rs`
//! that write files say so.

use std::path::PathBuf;

use crate::settings::Settings;

pub mod broker;
pub mod plan;
pub mod run;
pub mod sandbox;

/// The folders of one run (4.11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunFolders {
    /// `<runner.work_dir>/runs/<run id>`
    pub run: PathBuf,
    /// `<runner.secrets_dir>/<run id>`
    pub secrets: PathBuf,
}

impl RunFolders {
    /// The folders of a run id.
    pub fn of(settings: &Settings, run_id: &str) -> RunFolders {
        RunFolders { run: settings.work_dir.join("runs").join(run_id), secrets: settings.secrets_dir.join(run_id) }
    }

    /// `<run>/copy`: the run copy. It is the current folder of the child (4.16).
    pub fn copy(&self) -> PathBuf {
        self.run.join("copy")
    }

    /// `<run>/copy/ansible.cfg`: the effective file. It is the value of `ANSIBLE_CONFIG` (4.12, 4.19).
    pub fn ansible_cfg(&self) -> PathBuf {
        self.copy().join("ansible.cfg")
    }

    /// `<run>/callback_plugins`: the folder of the plugin `pupitre_events` (4.25).
    pub fn callback_plugins(&self) -> PathBuf {
        self.run.join("callback_plugins")
    }

    /// `<run>/empty`: an empty folder for the paths of the plugins (4.12).
    pub fn empty(&self) -> PathBuf {
        self.run.join("empty")
    }

    /// `<run>/manifest.json` (4.17).
    pub fn manifest(&self) -> PathBuf {
        self.run.join("manifest.json")
    }

    /// `<run>/sandbox.json`: the rules of the phases (4.20).
    pub fn rules(&self) -> PathBuf {
        self.run.join("sandbox.json")
    }

    /// `<run>/pid` (4.21).
    pub fn pid_file(&self) -> PathBuf {
        self.run.join("pid")
    }

    /// `<run>/output.log`: the standard output and the standard error of the child (4.21).
    pub fn output_log(&self) -> PathBuf {
        self.run.join("output.log")
    }

    /// `<run>/events.jsonl`: the file of the callback plugin (4.25).
    pub fn events_file(&self) -> PathBuf {
        self.run.join("events.jsonl")
    }

    /// `<run>/home`: the value of `HOME` (4.19).
    pub fn home(&self) -> PathBuf {
        self.run.join("home")
    }

    /// `<run>/tmp`: the value of `TMPDIR` and of `ANSIBLE_LOCAL_TEMP` (4.19).
    pub fn tmp(&self) -> PathBuf {
        self.run.join("tmp")
    }

    /// `<private>/vars.json` (4.14).
    pub fn vars_file(&self) -> PathBuf {
        self.secrets.join("vars.json")
    }

    /// `<private>/pupitre.json` (4.14).
    pub fn pupitre_file(&self) -> PathBuf {
        self.secrets.join("pupitre.json")
    }

    /// `<private>/vault-pass` (4.15).
    pub fn vault_pass(&self) -> PathBuf {
        self.secrets.join("vault-pass")
    }

    /// `<private>/render`: the value of `pupitre_render_dir` (4.11, 9.10).
    pub fn render(&self) -> PathBuf {
        self.secrets.join("render")
    }

    /// `<runner.secrets_dir>/<run id>/ssh`: the folder of the sockets of the broker (4.22).
    pub fn ssh_dir(&self) -> PathBuf {
        self.secrets.join("ssh")
    }
}
