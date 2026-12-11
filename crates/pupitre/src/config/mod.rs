// SPDX-License-Identifier: MIT OR Apache-2.0
//! The configuration of Pupitre (part 6): the table of keys, the three stages of checks and the
//! typed `Config`.
//!
//! This module is the only code that uses the engine `hclconf` (6.2, rule 4). It parses the
//! file one time at start into one typed structure. The rest of the code reads only this
//! structure.

mod build;
mod ca;
mod checks;
mod contradictions;
pub mod hosts;
mod keys;
mod model;
pub mod reach;
mod render;
mod url;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub use hclconf::env::CapturedEnvironment;
use hclconf::{Checked, ResolvedKey, Value};
pub use hclconf::{ConfigError, Secret};

pub use keys::{SCHEMA, Scope, scope_of};
pub use model::{
    AccessConfig, AuthzenConfig, CheckFilesConfig, CheckFilesTarget, Config, LimitsConfig, LogLevel, PlaybooksConfig,
    PostgresConfig, PostgresTls, RunnerConfig, RunnerEnabled, RunnerInstance, RunnerNode, ServerConfig, StorageBackend,
    StorageConfig, StorageProfile, TelemetryConfig, VolumeBackend, VolumeConfig,
};
pub use render::{ReferenceFormat, render_print_config, render_reference};
pub use url::HttpUrl;

/// A warning (6.17). It never stops the start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    /// The event of the log line, for example `access.mode_open`.
    pub event: &'static str,
    /// The message.
    pub message: String,
}

/// One line of the effective configuration (6.22).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveEntry {
    /// The key path, for example `storage.volume "web".path`.
    pub key: String,
    /// The value in the form of `print-config`; `<hidden>` for a secret, `<not read>` for a
    /// value that the read mode did not read.
    pub value: String,
    /// The source: `file`, `env:VAR`, `file:/path` or `default`. The lines `storage.profile` and
    /// the derived `storage.postgres.server_name` have the source `derived`.
    pub source: String,
}

/// The source of the lines that Pupitre derives and that have no source in the file: `storage.profile`, and
/// `storage.postgres.server_name` when the key is absent (6.22).
pub const DERIVED_SOURCE: &str = "derived";

/// Which `_env` and `_file` values a load reads (6.20).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadMode {
    /// Each value. The mode of `serve`, `check-config` and `print-config`.
    All,
    /// The values of the block `storage` only. The mode of `import-volume` and `export-volume`.
    Storage,
    /// No value. The mode of `check-files`.
    None,
}

impl ReadMode {
    fn engine(self) -> hclconf::ReadMode<'static> {
        match self {
            ReadMode::All => hclconf::ReadMode::All,
            ReadMode::Storage => hclconf::ReadMode::Blocks(&["storage"]),
            ReadMode::None => hclconf::ReadMode::None,
        }
    }
}

/// The result of a load in the mode All.
#[derive(Debug, Clone)]
pub struct LoadedConfig {
    /// The typed configuration.
    pub config: Config,
    /// The warnings of 6.17.
    pub warnings: Vec<Warning>,
    /// The effective configuration, in the order of the table of keys (6.22).
    pub effective: Vec<EffectiveEntry>,
    /// The path of the configuration file, as the command line gave it.
    pub config_file: PathBuf,
}

/// The result of a load in the mode Storage (6.20). The other blocks hold values that the mode
/// does not read, so this result has the block `storage` only.
#[derive(Debug, Clone)]
pub struct LoadedStorage {
    /// The typed block `storage`.
    pub storage: StorageConfig,
    /// The typed block `limits`. Its keys have no `_env` and no `_file` form, so the mode reads them.
    pub limits: LimitsConfig,
    /// The warnings of 6.17.
    pub warnings: Vec<Warning>,
    /// The effective configuration. A value that the mode does not read shows as `<not read>`.
    pub effective: Vec<EffectiveEntry>,
    /// The path of the configuration file, as the command line gave it.
    pub config_file: PathBuf,
}

/// The result of a load in the mode None (6.20), for `check-files` (6.33). The mode reads no `_env` value and no
/// `_file` value.
#[derive(Debug, Clone)]
pub struct LoadedCheckFiles {
    /// The typed part that `check-files` reads: the layout, the folder, the limits and the lists of the playbooks.
    pub config: CheckFilesConfig,
    /// The warnings of 6.17.
    pub warnings: Vec<Warning>,
    /// The effective configuration. A value that the mode does not read shows as `<not read>`.
    pub effective: Vec<EffectiveEntry>,
    /// The path of the configuration file, as the command line gave it.
    pub config_file: PathBuf,
}

/// The text that stands for a secret in `print-config` (6.22).
pub const HIDDEN_VALUE: &str = "<hidden>";

/// A view of the keys of stage 1 with typed getters. A key that the engine did not read gives
/// `None`. The labelled block `storage.volume` is the only labelled block, and C4 permits one
/// instance of it, so a path names one key.
pub(crate) struct View<'a> {
    pub(crate) checked: &'a Checked,
}

impl<'a> View<'a> {
    pub(crate) fn key(&self, path: &str) -> Option<&'a ResolvedKey> {
        self.checked.keys().iter().find(|k| k.path == path)
    }

    pub(crate) fn value(&self, path: &str) -> Option<&'a Value> {
        self.key(path).map(|k| &k.value)
    }

    pub(crate) fn text(&self, path: &str) -> Option<&'a str> {
        match self.value(path)? {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn int(&self, path: &str) -> Option<u64> {
        match self.value(path)? {
            Value::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub(crate) fn bool(&self, path: &str) -> Option<bool> {
        match self.value(path)? {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub(crate) fn duration(&self, path: &str) -> Option<Duration> {
        match self.value(path)? {
            Value::DurationMs(ms) => Some(Duration::from_millis(*ms)),
            _ => None,
        }
    }

    pub(crate) fn texts(&self, path: &str) -> Option<Vec<&'a str>> {
        match self.value(path)? {
            Value::List(items) => Some(
                items
                    .iter()
                    .filter_map(|i| match i {
                        Value::Str(s) => Some(s.as_str()),
                        _ => None,
                    })
                    .collect(),
            ),
            _ => None,
        }
    }

    pub(crate) fn has_block(&self, path: &str) -> bool {
        self.checked.blocks().iter().any(|b| b.path == path)
    }
}

/// The result of the three stages.
struct Staged {
    checked: Checked,
    stage2: checks::Stage2,
}

/// Read the file and run the three stages (6.21). A stage runs only when the stage before it
/// has no error.
fn run_stages(path: &Path, env: &CapturedEnvironment, mode: ReadMode) -> Result<Staged, Vec<ConfigError>> {
    let checked = hclconf::check_file_with(path, &keys::SCHEMA, env, mode.engine())?;
    let view = View { checked: &checked };
    // The mode None skips the check of each CA file (6.33).
    let stage2 = checks::stage2(&view, mode != ReadMode::None)?;
    let found = contradictions::contradictions(&view, path);
    if !found.is_empty() {
        return Err(hclconf::error::limit_errors(found));
    }
    Ok(Staged { checked, stage2 })
}

/// Read the file, check it in three stages (6.21) and build the typed configuration. This is the
/// read mode All.
pub fn load(path: &Path, env: &CapturedEnvironment) -> Result<LoadedConfig, Vec<ConfigError>> {
    let staged = run_stages(path, env, ReadMode::All)?;
    let view = View { checked: &staged.checked };
    let config = build::build_config(&view, &staged.stage2)?;
    Ok(LoadedConfig {
        config,
        warnings: contradictions::warnings(&view),
        effective: effective_entries(&view),
        config_file: path.to_path_buf(),
    })
}

/// Like `load`, in the read mode Storage (6.20): it reads the `_env` and `_file` values of the
/// block `storage` only, and it builds that block only.
pub fn load_storage(path: &Path, env: &CapturedEnvironment) -> Result<LoadedStorage, Vec<ConfigError>> {
    let staged = run_stages(path, env, ReadMode::Storage)?;
    let view = View { checked: &staged.checked };
    let storage = build::build_storage(&view, staged.stage2.postgres_ca.as_deref())?;
    let limits = build::build_storage_limits(&view)?;
    Ok(LoadedStorage {
        storage,
        limits,
        warnings: contradictions::warnings(&view),
        effective: effective_entries(&view),
        config_file: path.to_path_buf(),
    })
}

/// Like `load`, in the read mode None (6.20): it reads no `_env` value and no `_file` value, and it skips the check of
/// each CA file. `check-files` calls it (6.33). The three stages run on the complete file (6.21). The result is the
/// typed part that the command reads: it has no secret, no user and no CA bytes. The load reads no environment
/// variable, so the function takes no environment.
pub fn load_for_check_files(path: &Path) -> Result<LoadedCheckFiles, Vec<ConfigError>> {
    let env = CapturedEnvironment::default();
    let staged = run_stages(path, &env, ReadMode::None)?;
    let view = View { checked: &staged.checked };
    let config = build::build_check_files(&view)?;
    Ok(LoadedCheckFiles {
        config,
        warnings: contradictions::warnings(&view),
        effective: effective_entries(&view),
        config_file: path.to_path_buf(),
    })
}

/// The entries of `server.allowed_hosts`, or the default of a loopback listener (7.4). Stage 2
/// checked each entry, and it refused a file that has no key and no loopback listener.
pub(crate) fn allowed_hosts(v: &View<'_>) -> Vec<hosts::HostPattern> {
    if let Some(items) = v.texts("server.allowed_hosts") {
        return items.iter().filter_map(|t| hosts::HostPattern::parse(t).ok()).collect();
    }
    v.text("server.listen")
        .and_then(|t| t.parse::<SocketAddr>().ok())
        .and_then(hosts::default_hosts)
        .unwrap_or_default()
}

/// True when the terms of a key with a default hold: the default then applies (6.7).
fn default_applies(v: &View<'_>, path: &str) -> bool {
    let Some(desc) = keys::SCHEMA.key(path) else { return false };
    let terms_hold = match desc.applies {
        hclconf::Applies::WhenOptional(terms) | hclconf::Applies::When(terms) => terms
            .iter()
            .all(|t| v.key(t.key).and_then(|k| k.value.as_condition_text()).is_some_and(|text| text == t.equals)),
        hclconf::Applies::Always | hclconf::Applies::Manual => true,
    };
    let profile_holds = match scope_of(path) {
        Scope::Both => true,
        Scope::Volume => v.has_block("storage.sqlite"),
        Scope::Postgres => v.has_block("storage.postgres"),
    };
    // C15: the default of `limits.max_stored_keys` applies with a server key store only.
    let stored_keys = path != "limits.max_stored_keys" || v.bool("runner.server_key_store") == Some(true);
    terms_hold && profile_holds && stored_keys
}

/// The key as `print-config` shows it: a key of the block `storage.volume` shows the label.
fn display_of(v: &View<'_>, path: &str) -> String {
    match (path.strip_prefix("storage.volume."), v.checked.labels("storage.volume").first()) {
        (Some(rest), Some(label)) => format!("storage.volume {}.{rest}", hclconf::value::json_string(label)),
        _ => path.to_string(),
    }
}

fn effective_entries(v: &View<'_>) -> Vec<EffectiveEntry> {
    // Two positions for each key: the line `storage.profile` takes the place before the first key
    // of the block `storage`.
    let index = |path: &str| keys::SCHEMA.key_index(path).unwrap_or(usize::MAX / 2).saturating_mul(2) + 1;
    let mut entries: Vec<(usize, EffectiveEntry)> = v
        .checked
        .keys()
        .iter()
        .map(|key| {
            let value = if !key.is_read() || !key.secret { key.value.print() } else { HIDDEN_VALUE.to_string() };
            (index(key.path), EffectiveEntry { key: key.display.clone(), value, source: key.source.text() })
        })
        .collect();
    for path in keys::DEFAULT_KEYS {
        if v.key(path).is_none()
            && default_applies(v, path)
            && let Some(value) = keys::default_print(path)
        {
            entries
                .push((index(path), EffectiveEntry { key: display_of(v, path), value, source: "default".to_string() }));
        }
    }
    // The default of `server.allowed_hosts` comes from `server.listen` (7.4).
    if v.key("server.allowed_hosts").is_none()
        && v.key("server.listen").is_some_and(ResolvedKey::is_read)
        && let Some(listen) = v.text("server.listen").and_then(|t| t.parse::<SocketAddr>().ok())
        && let Some(patterns) = hosts::default_hosts(listen)
    {
        let items: Vec<String> = patterns.iter().map(|p| hclconf::value::json_string(&p.to_string())).collect();
        entries.push((
            index("server.allowed_hosts"),
            EffectiveEntry {
                key: "server.allowed_hosts".to_string(),
                value: format!("[{}]", items.join(", ")),
                source: "default".to_string(),
            },
        ));
    }
    // With `verify-full` and no `server_name`, the host gives the name (6.22).
    if v.key("storage.postgres.server_name").is_none()
        && v.text("storage.postgres.tls_mode") == Some("verify-full")
        && let Some(host) = v.text("storage.postgres.host")
    {
        entries.push((
            index("storage.postgres.server_name"),
            EffectiveEntry {
                key: "storage.postgres.server_name".to_string(),
                value: hclconf::value::json_string(host),
                source: DERIVED_SOURCE.to_string(),
            },
        ));
    }
    // The line `storage.profile` comes before the first key of the block `storage` (6.22).
    let profile = if v.has_block("storage.sqlite") {
        Some("volume")
    } else if v.has_block("storage.postgres") {
        Some("postgres")
    } else {
        None
    };
    if let Some(name) = profile {
        entries.push((
            index("storage.secret_key") - 1,
            EffectiveEntry {
                key: "storage.profile".to_string(),
                value: hclconf::value::json_string(name),
                source: DERIVED_SOURCE.to_string(),
            },
        ));
    }
    // The sort is stable: the keys of one position keep the order of the file.
    entries.sort_by_key(|(i, _)| *i);
    entries.into_iter().map(|(_, e)| e).collect()
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_contradictions;
#[cfg(test)]
mod tests_keys;
#[cfg(test)]
mod tests_reach;
#[cfg(test)]
mod tests_spec;
#[cfg(test)]
mod tests_storage;
