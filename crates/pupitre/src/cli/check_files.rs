// SPDX-License-Identifier: MIT OR Apache-2.0
//! The command `check-files` (6.33): read the folder that `serve` reads and print each fault.
//!
//! The command runs the three stages of 6.21 in the read mode None (6.20). It reads no `_env` value and no `_file`
//! value, opens no database and no SQLite file, binds no port, takes no lock and writes nothing. In the profile
//! `volume` it checks `storage.volume.path`. In the profile `postgres` it checks `storage.postgres.seed_path`, with the
//! reader and the stops of the seed (2.29).

use std::io::Write;
use std::path::Path;

use pupitre_core::analysis::AnalysisConfig;
use pupitre_core::folder::model::{Layout, RelPath};

use super::{EXIT_FAILURE, EXIT_OK};
use crate::config::{self, CheckFilesConfig, CheckFilesTarget};
use crate::seed::{self, Fault, Options, SEED_KEY, Setup, VOLUME_KEY};

/// The most fault lines that the command writes before the line `and N more faults` (6.33).
const MAX_FAULT_LINES: usize = seed::walk::FAULTS_KEPT;

/// Run the command. The answer is the exit code.
pub(super) fn run(config: &Path) -> u8 {
    execute(config, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())
}

/// The layout keys of the block `storage.volume` as paths (2.2). The configuration module checked their form, so a
/// failure here is a defect and gives the error text.
fn layout_of(config: &CheckFilesConfig) -> Result<Layout, String> {
    let depth = usize::try_from(config.limits.max_file_depth).unwrap_or(usize::MAX);
    let rel = |key: &str, text: &str| {
        RelPath::parse(text, depth)
            .map_err(|e| format!("storage.volume.{key}: expected a relative path, found {text:?}: {e}"))
    };
    Ok(Layout {
        inventories_dir: rel("inventories_dir", &config.volume.inventories_dir)?,
        playbooks_dir: rel("playbooks_dir", &config.volume.playbooks_dir)?,
        excluded_dirs: config
            .volume
            .excluded_dirs
            .iter()
            .map(|d| rel("excluded_dirs", d))
            .collect::<Result<Vec<_>, _>>()?,
    })
}

/// The faults of the two folders that the profile `volume` needs inside the volume (6.15): the folder of the inventories
/// and the folder of the playbooks. A message of `serve` names the key of the folder, so the fault does too.
fn layout_faults(root: &Path, layout: &Layout) -> Vec<Fault> {
    let mut faults = Vec::new();
    for (key, dir) in [("inventories_dir", &layout.inventories_dir), ("playbooks_dir", &layout.playbooks_dir)] {
        let found = std::fs::symlink_metadata(root.join(dir.as_str()));
        let words = match found {
            Ok(meta) if meta.is_dir() => continue,
            Ok(meta) if meta.file_type().is_symlink() => "a symbolic link",
            Ok(_) => "a file",
            Err(_) => "nothing",
        };
        faults.push(Fault {
            path: dir.as_str().to_string(),
            cause: format!("expected a folder in the volume (storage.volume.{key}), found {words}"),
            ends_read: false,
        });
    }
    faults
}

/// Run the command with the two streams that the caller gives.
fn execute(config_file: &Path, out: &mut impl Write, err: &mut impl Write) -> u8 {
    let loaded = match config::load_for_check_files(config_file) {
        Ok(loaded) => loaded,
        Err(errors) => {
            for e in errors {
                let _ = writeln!(err, "{e}");
            }
            return EXIT_FAILURE;
        }
    };
    let config = &loaded.config;
    let (key, root, check_owner, count_folders, require_file) = match &config.target {
        CheckFilesTarget::Volume { path } => (VOLUME_KEY, path.clone(), false, true, config.read_only),
        CheckFilesTarget::Seed { path: Some(path) } => (SEED_KEY, path.clone(), true, false, true),
        CheckFilesTarget::Seed { path: None } => {
            let _ = writeln!(err, "{SEED_KEY}: absent, so check-files has no folder to check");
            return EXIT_FAILURE;
        }
    };
    let layout = match layout_of(config) {
        Ok(layout) => layout,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return EXIT_FAILURE;
        }
    };
    let limits = config.limits.folder_limits();
    let analysis = AnalysisConfig {
        modules: config.playbooks.modules.clone(),
        lookups: config.playbooks.lookups.clone(),
        max_role_depth: config.limits.max_role_depth,
        max_forks: config.max_forks,
    };
    let setup = Setup { layout: &layout, limits: &limits, analysis: &analysis };
    let mut checked =
        seed::check_folder(&root, &setup, Options { check_owner, count_folders, collect: true, require_file });
    if matches!(config.target, CheckFilesTarget::Volume { .. })
        && std::fs::symlink_metadata(&root).is_ok_and(|meta| meta.is_dir())
    {
        checked.faults.extend(layout_faults(&root, &layout));
        seed::walk::sort_faults(&mut checked.faults);
    }
    for w in &loaded.warnings {
        let _ = writeln!(err, "warning: {}: {}", w.event, w.message);
    }
    if checked.faults.is_empty() {
        let _ = writeln!(out, "ok: {} files", checked.regular_seen);
        return EXIT_OK;
    }
    // The fault of a limit ends the read, so it is the last line. It stays after the line `and N more faults`.
    let limit = checked.faults.last().filter(|f| f.ends_read);
    let others = &checked.faults[..checked.faults.len() - usize::from(limit.is_some())];
    for fault in others.iter().take(MAX_FAULT_LINES) {
        let _ = writeln!(err, "{}", seed::fault_line(key, fault));
    }
    let more = others.len().saturating_sub(MAX_FAULT_LINES) as u64 + checked.faults_dropped;
    if more > 0 {
        let _ = writeln!(err, "and {more} more faults");
    }
    if let Some(fault) = limit {
        let _ = writeln!(err, "{}", seed::fault_line(key, fault));
    }
    EXIT_FAILURE
}
