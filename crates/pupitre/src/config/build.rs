// SPDX-License-Identifier: MIT OR Apache-2.0
//! The build of the typed configuration from the keys that the three stages checked (6.2,
//! rule 4). A key with a default gets its default here. A key that the table makes necessary
//! and that is missing is an internal error: the stages before this one make sure that it
//! cannot happen.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use hclconf::{ConfigError, Ref, Secret, Value};
use pupitre_core::run::KeyType;
use pupitre_runner::settings::{CgroupMode, KexPolicy, PlanLimits, SandboxMode};

use super::checks::Stage2;
use super::keys::{DEFAULT_KEYS, SCHEMA};
use super::model::{
    AccessConfig, AuthzenConfig, CheckFilesConfig, CheckFilesTarget, Config, LimitsConfig, LogLevel, PlaybooksConfig,
    PostgresConfig, PostgresTls, RunnerConfig, RunnerEnabled, RunnerInstance, RunnerNode, ServerConfig, StorageBackend,
    StorageConfig, TelemetryConfig, VolumeBackend, VolumeConfig,
};
use super::{View, allowed_hosts};

/// The reference value of a key with a default (6.7).
fn default_ref(path: &str) -> Option<Ref> {
    DEFAULT_KEYS.contains(&path).then(|| SCHEMA.key(path).map(|k| k.doc_ref))?
}

struct Build<'a, 'v> {
    v: &'a View<'v>,
    errors: Vec<ConfigError>,
}

impl Build<'_, '_> {
    fn missing(&mut self, path: &str) {
        self.errors.push(ConfigError::new(path, "internal error: the checked configuration has no value", None));
    }

    fn text(&mut self, path: &str) -> String {
        match self.v.text(path) {
            Some(t) => t.to_string(),
            None => {
                self.missing(path);
                String::new()
            }
        }
    }

    fn path(&mut self, path: &str) -> PathBuf {
        PathBuf::from(self.text(path))
    }

    fn int(&mut self, path: &str) -> u64 {
        if let Some(n) = self.v.int(path) {
            return n;
        }
        if let Some(Ref::Int(n)) = default_ref(path) {
            return n;
        }
        self.missing(path);
        0
    }

    fn u32(&mut self, path: &str) -> u32 {
        let n = self.int(path);
        u32::try_from(n).unwrap_or_else(|_| {
            self.errors.push(ConfigError::new(path, format!("internal error: {n} does not fit in 32 bits"), None));
            0
        })
    }

    fn dur(&mut self, path: &str) -> Duration {
        if let Some(d) = self.v.duration(path) {
            return d;
        }
        if let Some(Ref::Str(s)) = default_ref(path)
            && let Some(ms) = hclconf::value::parse_duration(s)
        {
            return Duration::from_millis(ms);
        }
        self.missing(path);
        Duration::ZERO
    }

    fn bool(&mut self, path: &str) -> bool {
        match self.v.bool(path) {
            Some(b) => b,
            None => {
                self.missing(path);
                false
            }
        }
    }

    fn texts(&mut self, path: &str) -> Vec<String> {
        if let Some(Value::List(items)) = self.v.value(path) {
            return items
                .iter()
                .filter_map(|i| match i {
                    Value::Str(s) => Some(s.clone()),
                    _ => None,
                })
                .collect();
        }
        if let Some(Ref::StrList(items)) = default_ref(path) {
            return items.iter().map(|s| (*s).to_string()).collect();
        }
        self.missing(path);
        Vec::new()
    }

    fn ints(&mut self, path: &str) -> Vec<u64> {
        if let Some(Value::List(items)) = self.v.value(path) {
            return items
                .iter()
                .filter_map(|i| match i {
                    Value::Int(n) => Some(*n),
                    _ => None,
                })
                .collect();
        }
        if let Some(Ref::IntList(items)) = default_ref(path) {
            return items.to_vec();
        }
        self.missing(path);
        Vec::new()
    }

    fn secret(&mut self, path: &str) -> Secret {
        Secret::new(self.text(path))
    }
}

/// The path of an optional key, or `None` when the file has no such key.
fn opt_path(v: &View<'_>, path: &str) -> Option<PathBuf> {
    v.text(path).map(PathBuf::from)
}

/// The block `storage.volume "<id>"` (6.10). `history_keep` is present with `storage.read_only = false` only (C18).
fn volume_block(b: &mut Build<'_, '_>, read_only: bool) -> VolumeConfig {
    let label = b.v.checked.labels("storage.volume").first().map(|l| (*l).to_string()).unwrap_or_default();
    VolumeConfig {
        id: label,
        inventories_dir: b.text("storage.volume.inventories_dir"),
        playbooks_dir: b.text("storage.volume.playbooks_dir"),
        excluded_dirs: b.texts("storage.volume.excluded_dirs"),
        history_keep: (!read_only).then(|| b.u32("storage.volume.history_keep")),
    }
}

/// Build the block `storage` (6.10). `ca` is the bytes of `storage.postgres.ca_file`.
pub(super) fn build_storage(v: &View<'_>, ca: Option<&[u8]>) -> Result<StorageConfig, Vec<ConfigError>> {
    let mut b = Build { v, errors: Vec::new() };
    let storage = storage(&mut b, ca);
    if b.errors.is_empty() { Ok(storage) } else { Err(b.errors) }
}

fn storage(b: &mut Build<'_, '_>, ca: Option<&[u8]>) -> StorageConfig {
    let read_only = b.bool("storage.read_only");
    let volume = volume_block(b, read_only);
    let backend = if b.v.has_block("storage.postgres") {
        let tls = if b.text("storage.postgres.tls_mode") == "verify-full" {
            // Without the key, the name that the certificate holds is the host (6.10).
            let server_name = match b.v.text("storage.postgres.server_name") {
                Some(name) => name.to_string(),
                None => b.text("storage.postgres.host"),
            };
            PostgresTls::VerifyFull { ca_pem: ca.map(<[u8]>::to_vec).unwrap_or_default(), server_name }
        } else {
            PostgresTls::Disable
        };
        let port = u16::try_from(b.int("storage.postgres.port")).unwrap_or_default();
        StorageBackend::Postgres(Box::new(PostgresConfig {
            host: b.text("storage.postgres.host"),
            port,
            database: b.text("storage.postgres.database"),
            user: b.text("storage.postgres.user"),
            password: b.secret("storage.postgres.password"),
            tls,
            max_connections: b.u32("storage.postgres.max_connections"),
            connect_timeout: b.dur("storage.postgres.connect_timeout"),
            statement_timeout: b.dur("storage.postgres.statement_timeout"),
            poll_interval: b.dur("storage.postgres.poll_interval"),
            seed_path: opt_path(b.v, "storage.postgres.seed_path"),
        }))
    } else {
        StorageBackend::Volume(Box::new(VolumeBackend {
            path: b.path("storage.volume.path"),
            rescan_interval: b.dur("storage.volume.rescan_interval"),
            sqlite_path: b.path("storage.sqlite.path"),
            sqlite_max_bytes: b.int("storage.sqlite.max_bytes"),
        }))
    };
    StorageConfig { secret_key: b.secret("storage.secret_key"), read_only, volume, backend }
}

/// Build the typed part that `check-files` reads (6.33), in the read mode None (6.20). The mode reads no `_env`
/// and no `_file` value, so this part holds no secret, no user and no CA bytes.
pub(super) fn build_check_files(v: &View<'_>) -> Result<CheckFilesConfig, Vec<ConfigError>> {
    let mut b = Build { v, errors: Vec::new() };
    let read_only = b.bool("storage.read_only");
    let volume = volume_block(&mut b, read_only);
    let target = if b.v.has_block("storage.postgres") {
        CheckFilesTarget::Seed { path: opt_path(v, "storage.postgres.seed_path") }
    } else {
        CheckFilesTarget::Volume { path: b.path("storage.volume.path") }
    };
    let limits = limits(&mut b);
    let playbooks = PlaybooksConfig {
        modules: texts_or_empty(v, "playbooks.modules"),
        lookups: texts_or_empty(v, "playbooks.lookups"),
    };
    // The cap of `forks` is the one that `serve` gives to the seed reader (rule A17): `runner.forks` with a runner,
    // no cap without one.
    let max_forks = if b.v.bool("runner.enabled") == Some(true) { b.u32("runner.forks") } else { u32::MAX };
    if b.errors.is_empty() {
        Ok(CheckFilesConfig { read_only, volume, target, limits, playbooks, max_forks })
    } else {
        Err(b.errors)
    }
}

/// The items of a list of texts, or an empty list when the block `playbooks` is absent (`runner.enabled = false`).
fn texts_or_empty(v: &View<'_>, path: &str) -> Vec<String> {
    v.texts(path).map(|items| items.into_iter().map(str::to_string).collect()).unwrap_or_default()
}

/// Build the block `limits` in the read mode Storage (6.20). The keys of this block have no `_env` and no
/// `_file` form, so the mode reads each of them. `import-volume` needs the limits of the folder (2.29).
pub(super) fn build_storage_limits(v: &View<'_>) -> Result<LimitsConfig, Vec<ConfigError>> {
    let mut b = Build { v, errors: Vec::new() };
    let l = limits(&mut b);
    if b.errors.is_empty() { Ok(l) } else { Err(b.errors) }
}

/// Build the whole configuration (mode All).
pub(super) fn build_config(v: &View<'_>, stage2: &Stage2) -> Result<Config, Vec<ConfigError>> {
    let mut b = Build { v, errors: Vec::new() };
    let addr = |b: &mut Build<'_, '_>, p: &str| -> SocketAddr {
        match b.text(p).parse() {
            Ok(a) => a,
            Err(_) => {
                b.missing(p);
                SocketAddr::from(([127, 0, 0, 1], 0))
            }
        }
    };
    let server = ServerConfig {
        listen: addr(&mut b, "server.listen"),
        ops_listen: addr(&mut b, "server.ops_listen"),
        base_path: b.text("server.base_path"),
        allowed_hosts: allowed_hosts(v),
        max_connections: b.u32("server.max_connections"),
        idle_timeout: b.dur("server.idle_timeout"),
        shutdown_grace: b.dur("server.shutdown_grace"),
        header_read_timeout: b.dur("server.header_read_timeout"),
        body_read_timeout: b.dur("server.body_read_timeout"),
        max_request_bytes: b.int("server.max_request_bytes"),
        max_inflight_bodies: b.u32("server.max_inflight_bodies"),
        max_page_items: b.u32("server.max_page_items"),
    };
    let log_level = match b.text("log.level").as_str() {
        "error" => LogLevel::Error,
        "warn" => LogLevel::Warn,
        "info" => LogLevel::Info,
        "debug" => LogLevel::Debug,
        _ => {
            b.missing("log.level");
            LogLevel::Info
        }
    };
    let telemetry = if b.bool("telemetry.enabled") {
        TelemetryConfig::Enabled {
            otlp_endpoint: b.text("telemetry.otlp_endpoint"),
            ca_pem: stage2.telemetry_ca.clone(),
            service_name: b.text("telemetry.service_name"),
            export_interval: b.dur("telemetry.export_interval"),
            max_queued_spans: b.u32("telemetry.max_queued_spans"),
        }
    } else {
        TelemetryConfig::Disabled
    };
    let storage = storage(&mut b, stage2.postgres_ca.as_deref());
    let access = access(&mut b, stage2);
    let runner = runner(&mut b);
    let limits = limits(&mut b);
    if b.errors.is_empty() {
        Ok(Config { server, log_level, telemetry, storage, access, runner, limits })
    } else {
        Err(b.errors)
    }
}

fn access(b: &mut Build<'_, '_>, stage2: &Stage2) -> AccessConfig {
    if b.text("access.mode") != "authzen" {
        return AccessConfig::Open;
    }
    let link = AuthzenConfig {
        header: b.text("access.identity.header"),
        issuer: b.text("access.identity.issuer"),
        audience: b.text("access.identity.audience"),
        public_keys: b.text("access.identity.public_keys"),
        max_age: b.dur("access.identity.max_age"),
        clock_skew: b.dur("access.identity.clock_skew"),
        pdp_url: b.text("access.pdp.url"),
        pdp_token: b.secret("access.pdp.token"),
        plain_http: b.bool("access.pdp.plain_http"),
        pdp_ca_pem: stage2.pdp_ca.clone(),
        pdp_timeout: b.dur("access.pdp.timeout"),
        cache_ttl: b.dur("access.pdp.cache_ttl"),
        pdp_max_connections: b.u32("access.pdp.max_connections"),
        cache_entries: b.u32("access.pdp.cache_entries"),
    };
    AccessConfig::Authzen {
        link: Box::new(link),
        options_max_questions: b.u32("access.options_max_questions"),
        options_page_items: b.u32("access.options_page_items"),
    }
}

fn runner(b: &mut Build<'_, '_>) -> RunnerConfig {
    if !b.bool("runner.enabled") {
        return RunnerConfig::Disabled;
    }
    let postgres = b.v.has_block("storage.postgres");
    let execute = b.bool("runner.execute");
    let server_key_store = b.bool("runner.server_key_store");
    let browser_key_store = b.bool("runner.browser_key_store");
    let sandbox = match SandboxMode::from_name(&b.text("runner.sandbox")) {
        Some(m) => m,
        None => {
            b.missing("runner.sandbox");
            SandboxMode::NoSandbox
        }
    };
    let cgroup = match CgroupMode::from_name(&b.text("runner.cgroup")) {
        Some(m) => m,
        None => {
            b.missing("runner.cgroup");
            CgroupMode::NoCgroup
        }
    };
    let key_types: Vec<KeyType> = b.texts("runner.key_types").iter().filter_map(|t| KeyType::from_name(t)).collect();
    let ssh_ports: Vec<u16> = b.ints("runner.ssh_ports").into_iter().filter_map(|n| u16::try_from(n).ok()).collect();
    let paths =
        |b: &mut Build<'_, '_>, p: &str| -> Vec<PathBuf> { b.texts(p).into_iter().map(PathBuf::from).collect() };
    let plan = PlanLimits {
        timeout: b.dur("runner.plan.timeout"),
        max_memory: b.int("runner.plan.max_memory"),
        max_bytes: b.int("runner.plan.max_bytes"),
        max_files: b.u32("runner.plan.max_files"),
        max_steps: b.u32("runner.plan.max_steps"),
        max_uses_per_step: b.u32("runner.plan.max_uses_per_step"),
    };
    let instance = RunnerInstance {
        max_hosts: b.u32("runner.max_hosts"),
        max_parallel: b.u32("runner.max_parallel"),
        work_dir: b.path("runner.work_dir"),
        ansible_python: b.path("runner.ansible_python"),
        path: b.text("runner.path"),
        run_timeout: b.dur("runner.run_timeout"),
        forks: b.u32("runner.forks"),
        input_ttl: postgres.then(|| b.dur("runner.input_ttl")),
        sandbox,
        sandbox_read_paths: paths(b, "runner.sandbox_read_paths"),
        cgroup,
        run_max_pids: b.u32("runner.run_max_pids"),
        run_max_memory: b.int("runner.run_max_memory"),
        ssh_ports,
        ssh_sign_timeout: b.dur("runner.ssh_sign_timeout"),
        signer_lost_grace: b.dur("runner.signer_lost_grace"),
        collections_paths: paths(b, "runner.collections_paths"),
        key_types,
        key_rsa_min_bits: b.v.int("runner.key_rsa_min_bits").and_then(|n| u32::try_from(n).ok()),
        stored_key_max_age: b.v.duration("runner.stored_key_max_age"),
        key_require_passphrase: b.bool("runner.key_require_passphrase"),
        key_min_kdf_rounds: b.u32("runner.key_min_kdf_rounds"),
        server_key_store,
        browser_key_store,
        plan,
    };
    let node = execute.then(|| {
        let kex = match KexPolicy::from_name(&b.text("runner.ssh_kex_policy")) {
            Some(k) => k,
            None => {
                b.missing("runner.ssh_kex_policy");
                KexPolicy::Prefer
            }
        };
        RunnerNode {
            runs_keep: b.u32("runner.runs_keep"),
            secrets_dir: b.path("runner.secrets_dir"),
            ansible_playbook: b.path("runner.ansible_playbook"),
            known_hosts_file: b.path("runner.known_hosts_file"),
            cancel_grace: b.dur("runner.cancel_grace"),
            lease_ttl: postgres.then(|| b.dur("runner.lease_ttl")),
            max_log_bytes: b.int("runner.max_log_bytes"),
            max_events: b.int("runner.max_events"),
            max_event_bytes: b.int("runner.max_event_bytes"),
            ssh_connect_timeout: b.dur("runner.ssh_connect_timeout"),
            ssh_kex_policy: kex,
        }
    });
    let playbooks = PlaybooksConfig { modules: b.texts("playbooks.modules"), lookups: b.texts("playbooks.lookups") };
    RunnerConfig::Enabled(Box::new(RunnerEnabled {
        allow_apply_in_open_mode: b.v.bool("runner.allow_apply_in_open_mode"),
        instance,
        node,
        playbooks,
    }))
}

fn limits(b: &mut Build<'_, '_>) -> LimitsConfig {
    let server_key_store = b.v.bool("runner.server_key_store") == Some(true);
    LimitsConfig {
        max_volume_files: b.u32("limits.max_volume_files"),
        max_volume_bytes: b.int("limits.max_volume_bytes"),
        max_file_bytes: b.int("limits.max_file_bytes"),
        max_file_depth: b.u32("limits.max_file_depth"),
        max_inventories: b.u32("limits.max_inventories"),
        max_hosts_per_inventory: b.u32("limits.max_hosts_per_inventory"),
        max_playbooks: b.u32("limits.max_playbooks"),
        max_yaml_depth: b.u32("limits.max_yaml_depth"),
        max_role_depth: b.u32("limits.max_role_depth"),
        max_run_vars: b.u32("limits.max_run_vars"),
        max_run_value_bytes: b.int("limits.max_run_value_bytes"),
        max_run_vars_bytes: b.int("limits.max_run_vars_bytes"),
        max_stored_keys: server_key_store.then(|| b.u32("limits.max_stored_keys")),
        max_signatures_per_host: b.u32("limits.max_signatures_per_host"),
    }
}
