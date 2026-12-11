// SPDX-License-Identifier: MIT OR Apache-2.0
//! The typed configuration (6.2, rule 4). `load` builds it one time at start. The rest of the
//! code reads only these types.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use hclconf::Secret;
use pupitre_core::folder::model::FolderLimits;
use pupitre_core::run::KeyType;
use pupitre_runner::settings::{CgroupMode, HelperSettings, KexPolicy, PlanLimits, SandboxMode, Settings};

use super::hosts;

/// The typed configuration (6.2, rule 4).
#[derive(Debug, Clone)]
pub struct Config {
    /// The block `server`.
    pub server: ServerConfig,
    /// The key `log.level`.
    pub log_level: LogLevel,
    /// The block `telemetry`.
    pub telemetry: TelemetryConfig,
    /// The block `storage`.
    pub storage: StorageConfig,
    /// The block `access`.
    pub access: AccessConfig,
    /// The block `runner`, with the block `playbooks`.
    pub runner: RunnerConfig,
    /// The block `limits`.
    pub limits: LimitsConfig,
}

/// The block `server` (6.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    /// The main listener.
    pub listen: SocketAddr,
    /// The ops listener.
    pub ops_listen: SocketAddr,
    /// The prefix of the routes of the main listener.
    pub base_path: String,
    /// The values of the header `Host` that the main listener serves (7.4).
    pub allowed_hosts: Vec<hosts::HostPattern>,
    /// The most open connections.
    pub max_connections: u32,
    /// The idle time of a kept connection.
    pub idle_timeout: Duration,
    /// The longest graceful stop.
    pub shutdown_grace: Duration,
    /// The longest read of the request line and the headers.
    pub header_read_timeout: Duration,
    /// The longest read of a body.
    pub body_read_timeout: Duration,
    /// The largest request body.
    pub max_request_bytes: u64,
    /// The most request bodies in flight.
    pub max_inflight_bodies: u32,
    /// The most items of a list page.
    pub max_page_items: u32,
}

/// The log level (6.9, 6.29).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    /// Errors only.
    Error,
    /// Warnings and errors.
    Warn,
    /// Information, warnings and errors.
    Info,
    /// All levels.
    Debug,
}

/// The block `telemetry` (6.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TelemetryConfig {
    /// `enabled = false`
    Disabled,
    /// `enabled = true`
    Enabled {
        /// The OTLP endpoint.
        otlp_endpoint: String,
        /// The bytes of the CA file of an `https` endpoint.
        ca_pem: Option<Vec<u8>>,
        /// `service.name`
        service_name: String,
        /// The period of the export.
        export_interval: Duration,
        /// The most spans that wait.
        max_queued_spans: u32,
    },
}

/// The profile of the storage (6.10): the block `storage.sqlite` gives `Volume`, and the block
/// `storage.postgres` gives `Postgres`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageProfile {
    /// The files in the Ansible folder, the run state in SQLite. One instance.
    Volume,
    /// The files and the run state in PostgreSQL. Several instances.
    Postgres,
}

impl StorageProfile {
    /// The name of the profile, as `print-config` and `--profile` write it.
    pub fn name(self) -> &'static str {
        match self {
            StorageProfile::Volume => "volume",
            StorageProfile::Postgres => "postgres",
        }
    }
}

/// The block `storage` (6.10).
#[derive(Debug, Clone)]
pub struct StorageConfig {
    /// `storage.secret_key`: 64 lower-case hexadecimal characters (2.27).
    pub secret_key: Secret,
    /// `storage.read_only`: the store accepts no write of a file (2.32).
    pub read_only: bool,
    /// The one block `storage.volume "<id>"`.
    pub volume: VolumeConfig,
    /// The profile and its blocks.
    pub backend: StorageBackend,
}

impl StorageConfig {
    /// The profile of the storage.
    pub fn profile(&self) -> StorageProfile {
        match self.backend {
            StorageBackend::Volume(_) => StorageProfile::Volume,
            StorageBackend::Postgres(_) => StorageProfile::Postgres,
        }
    }
}

/// The block `storage.volume "<id>"`: the keys of both profiles (6.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeConfig {
    /// The label of the block: the id of the volume (2.1).
    pub id: String,
    /// `inventories_dir`: a relative path (6.6).
    pub inventories_dir: String,
    /// `playbooks_dir`: a relative path (6.6).
    pub playbooks_dir: String,
    /// `excluded_dirs`: relative paths (6.6).
    pub excluded_dirs: Vec<String>,
    /// `history_keep`: `None` with `storage.read_only = true` (C18).
    pub history_keep: Option<u32>,
}

/// The part of the configuration that `check-files` reads (6.33). The read mode is None (6.20), so the part holds no
/// value of an `_env` or `_file` key.
#[derive(Debug, Clone)]
pub struct CheckFilesConfig {
    /// `storage.read_only`
    pub read_only: bool,
    /// The block `storage.volume "<id>"`: the layout keys.
    pub volume: VolumeConfig,
    /// The folder that the command reads.
    pub target: CheckFilesTarget,
    /// The block `limits`, with the defaults.
    pub limits: LimitsConfig,
    /// The lists of the block `playbooks`. Both lists are empty when the block is absent (`runner.enabled = false`).
    pub playbooks: PlaybooksConfig,
    /// The cap of `forks` that the rule A17 applies: `runner.forks` with `runner.enabled = true`, else `u32::MAX`.
    pub max_forks: u32,
}

/// The folder that `check-files` reads (6.33).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckFilesTarget {
    /// The profile `volume`: `storage.volume.path`.
    Volume {
        /// `storage.volume.path`
        path: PathBuf,
    },
    /// The profile `postgres`: `storage.postgres.seed_path`.
    Seed {
        /// `storage.postgres.seed_path`, or `None` when the file has no such key.
        path: Option<PathBuf>,
    },
}

/// The blocks of one profile (6.10).
#[derive(Debug, Clone)]
pub enum StorageBackend {
    /// The profile `volume`.
    Volume(Box<VolumeBackend>),
    /// The profile `postgres`.
    Postgres(Box<PostgresConfig>),
}

/// The keys of the profile `volume`: `storage.volume.path`, `rescan_interval` and the block
/// `storage.sqlite`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeBackend {
    /// `storage.volume.path`
    pub path: PathBuf,
    /// `storage.volume.rescan_interval`
    pub rescan_interval: Duration,
    /// `storage.sqlite.path`
    pub sqlite_path: PathBuf,
    /// `storage.sqlite.max_bytes`
    pub sqlite_max_bytes: u64,
}

/// The block `storage.postgres` (6.10).
#[derive(Debug, Clone)]
pub struct PostgresConfig {
    /// `host`
    pub host: String,
    /// `port`
    pub port: u16,
    /// `database`
    pub database: String,
    /// `user`
    pub user: String,
    /// `password`
    pub password: Secret,
    /// `tls_mode`, `ca_file` and `server_name`.
    pub tls: PostgresTls,
    /// `max_connections`
    pub max_connections: u32,
    /// `connect_timeout`
    pub connect_timeout: Duration,
    /// `statement_timeout`
    pub statement_timeout: Duration,
    /// `poll_interval`
    pub poll_interval: Duration,
    /// `seed_path`: the folder of the seed, or `None` for a store with no seed (2.29).
    pub seed_path: Option<PathBuf>,
}

/// `storage.postgres.tls_mode` with `ca_file` and `server_name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostgresTls {
    /// `disable`
    Disable,
    /// `verify-full`
    VerifyFull {
        /// The bytes of `storage.postgres.ca_file`.
        ca_pem: Vec<u8>,
        /// `storage.postgres.server_name`, or `storage.postgres.host` when the key is absent (6.10).
        server_name: String,
    },
}

/// The block `access` (6.11).
#[derive(Debug, Clone)]
pub enum AccessConfig {
    /// The mode `open`.
    Open,
    /// The mode `authzen`.
    Authzen {
        /// The identity token and the link to the PDP.
        link: Box<AuthzenConfig>,
        /// `access.options_max_questions`
        options_max_questions: u32,
        /// `access.options_page_items`
        options_page_items: u32,
    },
}

/// The blocks `access.identity` and `access.pdp` of the mode `authzen` (6.11).
#[derive(Debug, Clone)]
pub struct AuthzenConfig {
    /// `access.identity.header`
    pub header: String,
    /// `access.identity.issuer`
    pub issuer: String,
    /// `access.identity.audience`: the service id.
    pub audience: String,
    /// `access.identity.public_keys`: PEM text or a JWK Set.
    pub public_keys: String,
    /// `access.identity.max_age`
    pub max_age: Duration,
    /// `access.identity.clock_skew`
    pub clock_skew: Duration,
    /// `access.pdp.url`
    pub pdp_url: String,
    /// `access.pdp.token`
    pub pdp_token: Secret,
    /// `access.pdp.plain_http`
    pub plain_http: bool,
    /// The bytes of `access.pdp.ca_file`, with `plain_http = false`.
    pub pdp_ca_pem: Option<Vec<u8>>,
    /// `access.pdp.timeout`
    pub pdp_timeout: Duration,
    /// `access.pdp.cache_ttl`
    pub cache_ttl: Duration,
    /// `access.pdp.max_connections`
    pub pdp_max_connections: u32,
    /// `access.pdp.cache_entries`
    pub cache_entries: u32,
}

/// The block `runner` and the block `playbooks` (6.12, 6.13).
#[derive(Debug, Clone)]
pub enum RunnerConfig {
    /// `runner.enabled = false`: no run.
    Disabled,
    /// `runner.enabled = true`.
    Enabled(Box<RunnerEnabled>),
}

impl RunnerConfig {
    /// The keys of the runner, or `None` when `runner.enabled = false`.
    pub fn enabled(&self) -> Option<&RunnerEnabled> {
        match self {
            RunnerConfig::Disabled => None,
            RunnerConfig::Enabled(r) => Some(r),
        }
    }
}

/// The keys of an instance with `runner.enabled = true` (6.12).
#[derive(Debug, Clone)]
pub struct RunnerEnabled {
    /// `runner.allow_apply_in_open_mode`. `Some` in the mode `open`, `None` in the mode `authzen`
    /// (3.22).
    pub allow_apply_in_open_mode: Option<bool>,
    /// The keys that each instance has.
    pub instance: RunnerInstance,
    /// The keys of the runner node. `Some` exactly when `runner.execute = true`.
    pub node: Option<RunnerNode>,
    /// The block `playbooks` (6.13).
    pub playbooks: PlaybooksConfig,
}

impl RunnerEnabled {
    /// The value of `runner.execute`.
    pub fn execute(&self) -> bool {
        self.node.is_some()
    }

    /// The keys that the helper of the plan needs (10.3). Each instance with `runner.enabled = true` has them,
    /// also with `runner.execute = false` (6.12).
    pub fn helper_settings(&self) -> HelperSettings {
        let i = &self.instance;
        HelperSettings {
            work_dir: i.work_dir.clone(),
            ansible_python: i.ansible_python.clone(),
            path: i.path.clone(),
            sandbox: i.sandbox,
            sandbox_read_paths: i.sandbox_read_paths.clone(),
            collections_paths: i.collections_paths.clone(),
            cgroup: i.cgroup,
            run_max_pids: i.run_max_pids,
            run_max_memory: i.run_max_memory,
            plan: i.plan,
        }
    }

    /// The settings of the runner. `None` on an instance with `runner.execute = false`:
    /// the keys of the runner node do not exist there.
    ///
    /// `Settings.allow_apply_in_open_mode` is `false` in the mode `authzen`, where the key does
    /// not exist and the PDP decides (3.22).
    pub fn settings(&self) -> Option<Settings> {
        let node = self.node.as_ref()?;
        let i = &self.instance;
        Some(Settings {
            enabled: true,
            execute: true,
            allow_apply_in_open_mode: self.allow_apply_in_open_mode.unwrap_or(false),
            max_hosts: i.max_hosts,
            max_parallel: i.max_parallel,
            runs_keep: node.runs_keep,
            work_dir: i.work_dir.clone(),
            secrets_dir: node.secrets_dir.clone(),
            ansible_playbook: node.ansible_playbook.clone(),
            ansible_python: i.ansible_python.clone(),
            path: i.path.clone(),
            known_hosts_file: node.known_hosts_file.clone(),
            run_timeout: i.run_timeout,
            forks: i.forks,
            cancel_grace: node.cancel_grace,
            lease_ttl: node.lease_ttl,
            input_ttl: i.input_ttl,
            max_log_bytes: node.max_log_bytes,
            max_events: node.max_events,
            max_event_bytes: node.max_event_bytes,
            sandbox: i.sandbox,
            sandbox_read_paths: i.sandbox_read_paths.clone(),
            cgroup: i.cgroup,
            run_max_pids: i.run_max_pids,
            run_max_memory: i.run_max_memory,
            ssh_ports: i.ssh_ports.clone(),
            ssh_connect_timeout: node.ssh_connect_timeout,
            ssh_kex_policy: node.ssh_kex_policy,
            ssh_sign_timeout: i.ssh_sign_timeout,
            signer_lost_grace: i.signer_lost_grace,
            collections_paths: i.collections_paths.clone(),
            key_types: i.key_types.clone(),
            key_rsa_min_bits: i.key_rsa_min_bits,
            stored_key_max_age: i.stored_key_max_age,
            key_require_passphrase: i.key_require_passphrase,
            key_min_kdf_rounds: i.key_min_kdf_rounds,
            server_key_store: i.server_key_store,
            browser_key_store: i.browser_key_store,
            plan: i.plan,
        })
    }
}

/// The keys of the block `runner` that each instance has (6.12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerInstance {
    /// `runner.max_hosts`
    pub max_hosts: u32,
    /// `runner.max_parallel`
    pub max_parallel: u32,
    /// `runner.work_dir`
    pub work_dir: PathBuf,
    /// `runner.ansible_python`
    pub ansible_python: PathBuf,
    /// `runner.path`
    pub path: String,
    /// `runner.run_timeout`
    pub run_timeout: Duration,
    /// `runner.forks`
    pub forks: u32,
    /// `runner.input_ttl`. `None` in the profile `volume`.
    pub input_ttl: Option<Duration>,
    /// `runner.sandbox`
    pub sandbox: SandboxMode,
    /// `runner.sandbox_read_paths`
    pub sandbox_read_paths: Vec<PathBuf>,
    /// `runner.cgroup`
    pub cgroup: CgroupMode,
    /// `runner.run_max_pids`
    pub run_max_pids: u32,
    /// `runner.run_max_memory`
    pub run_max_memory: u64,
    /// `runner.ssh_ports`
    pub ssh_ports: Vec<u16>,
    /// `runner.ssh_sign_timeout`
    pub ssh_sign_timeout: Duration,
    /// `runner.signer_lost_grace`
    pub signer_lost_grace: Duration,
    /// `runner.collections_paths`
    pub collections_paths: Vec<PathBuf>,
    /// `runner.key_types`
    pub key_types: Vec<KeyType>,
    /// `runner.key_rsa_min_bits`. `None` when `key_types` has no `rsa`.
    pub key_rsa_min_bits: Option<u32>,
    /// `runner.stored_key_max_age`. `None` when both key stores are off.
    pub stored_key_max_age: Option<Duration>,
    /// `runner.key_require_passphrase`
    pub key_require_passphrase: bool,
    /// `runner.key_min_kdf_rounds`
    pub key_min_kdf_rounds: u32,
    /// `runner.server_key_store`
    pub server_key_store: bool,
    /// `runner.browser_key_store`
    pub browser_key_store: bool,
    /// The block `runner.plan`.
    pub plan: PlanLimits,
}

/// The keys of the block `runner` that only the runner node has (6.12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerNode {
    /// `runner.runs_keep`
    pub runs_keep: u32,
    /// `runner.secrets_dir`
    pub secrets_dir: PathBuf,
    /// `runner.ansible_playbook`
    pub ansible_playbook: PathBuf,
    /// `runner.known_hosts_file`
    pub known_hosts_file: PathBuf,
    /// `runner.cancel_grace`
    pub cancel_grace: Duration,
    /// `runner.lease_ttl`. `None` in the profile `volume`.
    pub lease_ttl: Option<Duration>,
    /// `runner.max_log_bytes`
    pub max_log_bytes: u64,
    /// `runner.max_events`
    pub max_events: u64,
    /// `runner.max_event_bytes`
    pub max_event_bytes: u64,
    /// `runner.ssh_connect_timeout`
    pub ssh_connect_timeout: Duration,
    /// `runner.ssh_kex_policy`
    pub ssh_kex_policy: KexPolicy,
}

/// The block `playbooks` (6.13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybooksConfig {
    /// `playbooks.modules`
    pub modules: Vec<String>,
    /// `playbooks.lookups`
    pub lookups: Vec<String>,
}

/// The block `limits` (6.14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitsConfig {
    /// `limits.max_volume_files`
    pub max_volume_files: u32,
    /// `limits.max_volume_bytes`
    pub max_volume_bytes: u64,
    /// `limits.max_file_bytes`
    pub max_file_bytes: u64,
    /// `limits.max_file_depth`
    pub max_file_depth: u32,
    /// `limits.max_inventories`
    pub max_inventories: u32,
    /// `limits.max_hosts_per_inventory`
    pub max_hosts_per_inventory: u32,
    /// `limits.max_playbooks`
    pub max_playbooks: u32,
    /// `limits.max_yaml_depth`
    pub max_yaml_depth: u32,
    /// `limits.max_role_depth`
    pub max_role_depth: u32,
    /// `limits.max_run_vars`
    pub max_run_vars: u32,
    /// `limits.max_run_value_bytes`
    pub max_run_value_bytes: u64,
    /// `limits.max_run_vars_bytes`
    pub max_run_vars_bytes: u64,
    /// `limits.max_stored_keys`. `None` when `runner.server_key_store` is not `true`.
    pub max_stored_keys: Option<u32>,
    /// `limits.max_signatures_per_host`
    pub max_signatures_per_host: u32,
}

impl LimitsConfig {
    /// The limits of 2.30 for the folder reader.
    pub fn folder_limits(&self) -> FolderLimits {
        FolderLimits {
            max_volume_files: self.max_volume_files,
            max_volume_bytes: self.max_volume_bytes,
            max_file_bytes: self.max_file_bytes,
            max_file_depth: self.max_file_depth,
            max_inventories: self.max_inventories,
            max_hosts_per_inventory: self.max_hosts_per_inventory,
            max_playbooks: self.max_playbooks,
            max_yaml_depth: self.max_yaml_depth,
        }
    }
}
