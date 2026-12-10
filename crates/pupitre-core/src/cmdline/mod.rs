// SPDX-License-Identifier: MIT OR Apache-2.0
//! The command line of a run (4.14, 4.16): one function gives the argv and the
//! display form. The module also writes the two variables files of 4.14.

mod json_text;
mod quote;
mod vars_file;

pub use vars_file::{PUPITRE_FILE, VARS_FILE, pupitre_file_bytes, vars_file_bytes};

use crate::folder::model::{HostName, RelPath};
use crate::run::{RunMode, RunVarValue};

/// What the command line needs (4.16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandInput<'a> {
    /// The mode: a Check adds `--check --diff`.
    pub mode: RunMode,
    /// The path of the hosts file in the volume (`-i`).
    pub inventory_path: &'a RelPath,
    /// The selected hosts, in order (`--limit`). The list is never empty.
    pub hosts: &'a [HostName],
    /// The Run variables, in order. A run with no value has no `-e` block.
    pub vars: &'a [RunVarValue],
    /// The path of the playbook.
    pub playbook: &'a RelPath,
    /// The private folder of the run: `vars.json` and `pupitre.json` are in it (4.14). The
    /// display form never shows it.
    pub private_dir: &'a str,
}

/// The two forms of the command line of a run (4.16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// The arguments of the program `runner.ansible_playbook`, as separate items, with the
    /// files `vars.json` and `pupitre.json` in place of the inline JSON. The program is not an
    /// item.
    pub argv: Vec<String>,
    /// The display form that the record keeps in `command` (4.35).
    pub display: String,
}

/// The program name of the display form (4.16).
const PROGRAM: &str = "ansible-playbook";

/// Build the argv and the display form of a run (4.16).
///
/// The caller gives at least one host. The function never changes a value.
pub fn build(input: &CommandInput<'_>) -> Command {
    let hosts = input.hosts.iter().map(HostName::as_str).collect::<Vec<_>>().join(",");
    Command { argv: argv(input, &hosts), display: display(input, &hosts) }
}

/// The argv of 4.16: the files take the place of the inline block, and `pupitre.json` stands
/// before the playbook path.
fn argv(input: &CommandInput<'_>, hosts: &str) -> Vec<String> {
    let mut argv = Vec::new();
    if input.mode == RunMode::Check {
        argv.push("--check".to_string());
        argv.push("--diff".to_string());
    }
    argv.push("-i".to_string());
    argv.push(input.inventory_path.as_str().to_string());
    argv.push("--limit".to_string());
    argv.push(hosts.to_string());
    if !input.vars.is_empty() {
        argv.push("--extra-vars".to_string());
        argv.push(format!("@{}/{VARS_FILE}", input.private_dir));
    }
    argv.push("--extra-vars".to_string());
    argv.push(format!("@{}/{PUPITRE_FILE}", input.private_dir));
    argv.push(input.playbook.as_str().to_string());
    argv
}

/// The display form of 4.16: one argument on each line, the `-e` block with one key on each
/// line, and no final line end.
fn display(input: &CommandInput<'_>, hosts: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let first = match input.mode {
        RunMode::Check => format!("{PROGRAM} --check --diff"),
        RunMode::Apply => PROGRAM.to_string(),
    };
    lines.push(first);
    lines.push(format!("  -i {}", quote::word(input.inventory_path.as_str())));
    lines.push(format!("  --limit {}", quote::word(hosts)));
    if !input.vars.is_empty() {
        lines.push(format!("  -e '{}'", quote::single(&json_text::block(input.vars))));
    }
    lines.push(format!("  {}", quote::word(input.playbook.as_str())));
    let last = lines.len() - 1;
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        out.push_str(line);
        if i < last {
            out.push_str(" \\\n");
        }
    }
    out
}
