// SPDX-License-Identifier: MIT OR Apache-2.0
//! The shared state of the server: the typed settings, the two stores, the access layer, the
//! runner handle, the folder model, the log and the metrics. Each request reads this state and
//! nothing else.
//!
//! The configuration module builds the settings one time at start (6.2, rule 4). The rest of the
//! server reads only these values.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use http::header::HeaderName;
use pupitre_core::analysis::AnalysisConfig;
use pupitre_core::folder::model::{FileMap, FolderLimits, InventoryName, Layout, RelPath};
use pupitre_core::plan::types::Outline;
use pupitre_core::run::KeyType;
use pupitre_runner::{HelperSettings, PlanFailure, RunnerHandle, Wake};
use pupitre_store::mac::DerivedKey;
use pupitre_store::{AnyFileStore, AnyRunStore};
use tokio::sync::Semaphore;

use super::log::Logger;
use super::metrics::Metrics;
use super::telemetry::Telemetry;
use super::volume::Volume;
use crate::access::AnyAccess;
use crate::config::hosts::HostPattern;
use crate::config::{AccessConfig, Config, RunnerConfig, StorageBackend, StorageProfile};

/// The access mode, with the keys that the server reads (3.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModeSettings {
    /// The mode `open`.
    Open,
    /// The mode `authzen`.
    Authzen {
        /// The header of the identity token (3.4).
        header: HeaderName,
        /// `access.options_max_questions` (3.15)
        options_max_questions: u32,
        /// `access.options_page_items` (3.16)
        options_page_items: u32,
    },
}

/// The keys of the block `runner` that each instance has, for the routes and the session (5.8).
/// It exists exactly when `runner.enabled = true`, also on an instance with `runner.execute =
/// false`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerFacts {
    /// The value of `runner.execute` of this instance.
    pub execute: bool,
    /// `runner.allow_apply_in_open_mode`. `false` in the mode `authzen`, where the key does not exist.
    pub allow_apply_in_open_mode: bool,
    /// `runner.max_hosts`
    pub max_hosts: u32,
    /// `runner.forks`
    pub forks: u32,
    /// `runner.run_timeout` in seconds
    pub run_timeout_s: u64,
    /// `runner.ssh_sign_timeout` in seconds
    pub ssh_sign_timeout_s: u64,
    /// `runner.signer_lost_grace` in seconds
    pub signer_lost_grace_s: u64,
    /// `runner.key_types`
    pub key_types: Vec<KeyType>,
    /// `runner.key_rsa_min_bits`
    pub key_rsa_min_bits: Option<u32>,
    /// `runner.key_require_passphrase`
    pub key_require_passphrase: bool,
    /// `runner.key_min_kdf_rounds`
    pub key_min_kdf_rounds: u32,
    /// `runner.server_key_store`
    pub server_key_store: bool,
    /// `runner.browser_key_store`
    pub browser_key_store: bool,
    /// `runner.stored_key_max_age` in seconds
    pub stored_key_max_age_s: Option<u64>,
}

/// What a test puts in place of the helper: it gets the copy, the inventory and the playbook.
pub type TestHelper = Arc<dyn Fn(&FileMap, &InventoryName, &RelPath) -> Result<Outline, PlanFailure> + Send + Sync>;

/// The helper of the plan on an instance with `runner.enabled = true` (6.12, 10.20). Each such instance runs it,
/// also with `runner.execute = false`.
#[derive(Clone)]
pub enum PlanHelper {
    /// The helper of the runner crate, with the keys of the instance.
    Runner(HelperSettings),
    /// A function in place of the helper. The test binary of an integration test cannot run the real helper,
    /// because the helper is a child of the program `pupitre`. A production build never makes this value.
    #[doc(hidden)]
    Func(TestHelper),
}

impl std::fmt::Debug for PlanHelper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanHelper::Runner(settings) => f.debug_tuple("Runner").field(settings).finish(),
            PlanHelper::Func(_) => f.write_str("Func(..)"),
        }
    }
}

/// What the run routes need of the runner on each instance with `runner.enabled = true`: the keys
/// of the block `runner` of the instance. The instance that runs no run (`runner.execute = false`) has the
/// keys of the node at neutral values: the routes never read them. The version of ansible-core is in
/// [`State::ansible_version`].
#[derive(Debug, Clone)]
pub struct RunEnv {
    /// The keys of the runner.
    pub runner: pupitre_runner::Settings,
}

/// The facts of the volume that the tree and the session give (5.8, 5.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeFacts {
    /// The id of the volume (2.1).
    pub id: String,
    /// `storage.volume.path`, in the profile `volume` only.
    pub path: Option<String>,
    /// `storage.volume.rescan_interval` in seconds, in the profile `volume` only.
    pub rescan_interval_s: Option<u64>,
    /// `storage.volume.history_keep`. `None` with `storage.read_only = true` (6.10).
    pub history_keep: Option<u32>,
    /// `storage.volume.inventories_dir`
    pub inventories_dir: String,
    /// `storage.volume.playbooks_dir`
    pub playbooks_dir: String,
}

/// The keys of the block `limits` that the session gives (5.8) and the routes read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitFacts {
    /// `limits.max_file_bytes`
    pub max_file_bytes: u64,
    /// `limits.max_run_vars`
    pub max_run_vars: u32,
    /// `limits.max_run_value_bytes`
    pub max_run_value_bytes: u64,
    /// `limits.max_run_vars_bytes`
    pub max_run_vars_bytes: u64,
    /// `limits.max_stored_keys`. `None` unless the server key store is on.
    pub max_stored_keys: Option<u32>,
    /// `limits.max_signatures_per_host`
    pub max_signatures_per_host: u32,
}

/// The typed keys that the server reads.
#[derive(Debug, Clone)]
pub struct Settings {
    /// `server.base_path` (5.2)
    pub base_path: String,
    /// `server.allowed_hosts`, or its default (7.4)
    pub allowed_hosts: Vec<HostPattern>,
    /// `server.max_request_bytes` (7.10)
    pub max_request_bytes: u64,
    /// `server.max_inflight_bodies` (7.10)
    pub max_inflight_bodies: u32,
    /// `server.max_page_items` (5.6)
    pub max_page_items: u32,
    /// The access mode.
    pub mode: ModeSettings,
    /// The keys of the block `runner` for the runner loop (6.12), or `None` on an instance that
    /// does not execute.
    pub runner: Option<pupitre_runner::Settings>,
    /// The limits of the folder (2.30, 6.14).
    pub folder_limits: FolderLimits,
    /// The version of the binary (5.8).
    pub version: &'static str,
    /// The build id of the static files: 12 hexadecimal characters (5.28).
    pub build: String,
    /// `server.max_connections` (7.10)
    pub max_connections: u32,
    /// `server.idle_timeout` (7.10)
    pub idle_timeout: Duration,
    /// `server.header_read_timeout` (7.10)
    pub header_read_timeout: Duration,
    /// `server.body_read_timeout` (7.10)
    pub body_read_timeout: Duration,
    /// `server.shutdown_grace` (7.10)
    pub shutdown_grace: Duration,
    /// The storage profile (1.3).
    pub profile: StorageProfile,
    /// `storage.read_only` (2.32).
    pub read_only: bool,
    /// The facts of the volume.
    pub volume: VolumeFacts,
    /// The keys of the block `limits` that the session gives.
    pub limits: LimitFacts,
    /// The keys of the block `runner` of each instance, or `None` with `runner.enabled = false`.
    pub runner_facts: Option<RunnerFacts>,
    /// The configuration of the analysis of part 9 (9.13).
    pub analysis: AnalysisConfig,
    /// The layout keys of the volume (2.2, 6.10).
    pub layout: Layout,
}

impl Settings {
    /// True with `runner.enabled = true` (3.3). An instance with `runner.execute = false` also
    /// serves the routes of the runner.
    pub fn runner_enabled(&self) -> bool {
        self.runner_facts.is_some()
    }

    /// True with `runner.enabled = true` and `runner.server_key_store = true` (3.3).
    pub fn server_key_store(&self) -> bool {
        self.runner_facts.as_ref().is_some_and(|r| r.server_key_store)
    }

    /// True in the mode `open` (3.2).
    pub fn is_open(&self) -> bool {
        matches!(self.mode, ModeSettings::Open)
    }

    /// The name of the mode: `open` or `authzen` (5.8).
    pub fn mode_name(&self) -> &'static str {
        if self.is_open() { "open" } else { "authzen" }
    }

    /// Read the keys of the server from the typed configuration (6.2, rule 4). `build` is the
    /// build id of the static files.
    pub fn from_config(config: &Config, build: &str) -> Result<Settings, String> {
        let s = &config.server;
        let mode = match &config.access {
            AccessConfig::Open => ModeSettings::Open,
            AccessConfig::Authzen { link, options_max_questions, options_page_items } => ModeSettings::Authzen {
                // The configuration checks that the text is a header name (6.11). A text that fails
                // here cannot happen. The server then reads no token and refuses each request.
                header: HeaderName::from_bytes(link.header.as_bytes())
                    .unwrap_or_else(|_| HeaderName::from_static("x-identity-token-invalid")),
                options_max_questions: *options_max_questions,
                options_page_items: *options_page_items,
            },
        };
        let v = &config.storage.volume;
        let (path, rescan) = match &config.storage.backend {
            StorageBackend::Volume(b) => (Some(b.path.display().to_string()), Some(b.rescan_interval.as_secs())),
            StorageBackend::Postgres(_) => (None, None),
        };
        let runner_facts = config.runner.enabled().map(|r| {
            let i = &r.instance;
            RunnerFacts {
                execute: r.execute(),
                allow_apply_in_open_mode: r.allow_apply_in_open_mode.unwrap_or(false),
                max_hosts: i.max_hosts,
                forks: i.forks,
                run_timeout_s: i.run_timeout.as_secs(),
                ssh_sign_timeout_s: i.ssh_sign_timeout.as_secs(),
                signer_lost_grace_s: i.signer_lost_grace.as_secs(),
                key_types: i.key_types.clone(),
                key_rsa_min_bits: i.key_rsa_min_bits,
                key_require_passphrase: i.key_require_passphrase,
                key_min_kdf_rounds: i.key_min_kdf_rounds,
                server_key_store: i.server_key_store,
                browser_key_store: i.browser_key_store,
                stored_key_max_age_s: i.stored_key_max_age.map(|d| d.as_secs()),
            }
        });
        let l = &config.limits;
        let depth = usize::try_from(l.max_file_depth).unwrap_or(usize::MAX);
        let rel = |key: &str, text: &str| {
            RelPath::parse(text, depth)
                .map_err(|e| format!("storage.volume.{key}: expected a relative path, found {text:?}: {e}"))
        };
        let layout = Layout {
            inventories_dir: rel("inventories_dir", &v.inventories_dir)?,
            playbooks_dir: rel("playbooks_dir", &v.playbooks_dir)?,
            excluded_dirs: v.excluded_dirs.iter().map(|d| rel("excluded_dirs", d)).collect::<Result<Vec<_>, _>>()?,
        };
        // The analysis lists exist with `runner.enabled = true` only (6.13). Without a runner, the
        // lists are empty and the key `runner.forks` has no bound.
        let analysis = match &config.runner {
            RunnerConfig::Enabled(r) => AnalysisConfig {
                modules: r.playbooks.modules.clone(),
                lookups: r.playbooks.lookups.clone(),
                max_role_depth: l.max_role_depth,
                max_forks: r.instance.forks,
            },
            RunnerConfig::Disabled => AnalysisConfig {
                modules: Vec::new(),
                lookups: Vec::new(),
                max_role_depth: l.max_role_depth,
                max_forks: u32::MAX,
            },
        };
        Ok(Settings {
            base_path: s.base_path.clone(),
            allowed_hosts: s.allowed_hosts.clone(),
            max_request_bytes: s.max_request_bytes,
            max_inflight_bodies: s.max_inflight_bodies,
            max_page_items: s.max_page_items,
            mode,
            runner: config.runner.enabled().and_then(crate::config::RunnerEnabled::settings),
            folder_limits: l.folder_limits(),
            version: env!("CARGO_PKG_VERSION"),
            build: build.to_string(),
            max_connections: s.max_connections,
            idle_timeout: s.idle_timeout,
            header_read_timeout: s.header_read_timeout,
            body_read_timeout: s.body_read_timeout,
            shutdown_grace: s.shutdown_grace,
            profile: config.storage.profile(),
            read_only: config.storage.read_only,
            volume: VolumeFacts {
                id: v.id.clone(),
                path,
                rescan_interval_s: rescan,
                history_keep: v.history_keep,
                inventories_dir: v.inventories_dir.clone(),
                playbooks_dir: v.playbooks_dir.clone(),
            },
            limits: LimitFacts {
                max_file_bytes: l.max_file_bytes,
                max_run_vars: l.max_run_vars,
                max_run_value_bytes: l.max_run_value_bytes,
                max_run_vars_bytes: l.max_run_vars_bytes,
                max_stored_keys: l.max_stored_keys,
                max_signatures_per_host: l.max_signatures_per_host,
            },
            runner_facts,
            analysis,
            layout,
        })
    }
}

/// The parts of a `State` that the start (or a test) gives. The counters and the semaphore of
/// the bodies come from `State::new`.
#[derive(Debug)]
pub struct Parts {
    /// The typed settings.
    pub settings: Settings,
    /// The files of the volume.
    pub files: Arc<AnyFileStore>,
    /// The run state.
    pub runs: Arc<AnyRunStore>,
    /// The access layer.
    pub access: AnyAccess,
    /// The handle of the runner loop.
    pub runner: Option<RunnerHandle>,
    /// The signal to the runner loop.
    pub wake: Wake,
    /// The log writer.
    pub log: Logger,
    /// The span queue.
    pub telemetry: Telemetry,
    /// The cursor key (2.27).
    pub cursor_key: DerivedKey,
    /// The helper of the plan: `None` with `runner.enabled = false`.
    pub plan_helper: Option<PlanHelper>,
    /// The version of ansible-core that the start checks found (6.15). `None` with `runner.enabled = false`, and
    /// for a `PlanHelper::Func` with no version. A cached outline of another version is a miss (2.26).
    pub ansible_version: Option<String>,
}

/// The shared state of the server. A handler gets a reference to it.
#[derive(Debug)]
pub struct State {
    /// The typed settings.
    pub settings: Settings,
    /// The files of the volume (2.11).
    pub files: Arc<AnyFileStore>,
    /// The run state (2.11).
    pub runs: Arc<AnyRunStore>,
    /// The access layer (3.23).
    pub access: AnyAccess,
    /// The handle of the runner loop, on the runner node only (4.7). The stop of the server takes it.
    runner: Mutex<Option<RunnerHandle>>,
    /// The runner keys, set one time at start (6.15).
    run_env: OnceLock<RunEnv>,
    /// The signal to the runner loop (4.7). The server keeps a copy.
    pub wake: Wake,
    /// The log writer (6.29).
    pub log: Logger,
    /// The counters of `/metrics` (6.31).
    pub metrics: Metrics,
    /// The span queue (6.32).
    pub telemetry: Telemetry,
    /// The id of the volume (2.1).
    pub volume_id: String,
    /// The cursor key of the lists and of the options route (2.27). It is `DerivedKeys::cursor`
    /// in both profiles.
    pub cursor_key: DerivedKey,
    /// The helper of the plan: `None` with `runner.enabled = false` (10.20).
    pub plan_helper: Option<PlanHelper>,
    /// The version of ansible-core that the start checks found (6.15).
    pub ansible_version: Option<String>,
    /// The folder model of the server: the last good model of the volume (2.7, 2.17).
    pub volume: Volume,
    /// The places for the bodies in flight (7.10).
    pub bodies: Arc<Semaphore>,
    connections: AtomicU64,
    inflight: AtomicU64,
    store_ok: AtomicBool,
    runner_started: AtomicBool,
}

impl State {
    /// Make the state from its parts.
    pub fn new(parts: Parts) -> State {
        let places =
            usize::try_from(parts.settings.max_inflight_bodies).unwrap_or(usize::MAX).min(Semaphore::MAX_PERMITS);
        let volume = Volume::new(
            &parts.settings.volume.id,
            parts.settings.layout.clone(),
            parts.settings.folder_limits,
            parts.settings.analysis.clone(),
        );
        let volume_id = parts.settings.volume.id.clone();
        State {
            settings: parts.settings,
            files: parts.files,
            runs: parts.runs,
            access: parts.access,
            runner: Mutex::new(parts.runner),
            run_env: OnceLock::new(),
            wake: parts.wake,
            log: parts.log,
            metrics: Metrics::default(),
            telemetry: parts.telemetry,
            volume_id,
            cursor_key: parts.cursor_key,
            plan_helper: parts.plan_helper,
            ansible_version: parts.ansible_version,
            volume,
            bodies: Arc::new(Semaphore::new(places)),
            connections: AtomicU64::new(0),
            inflight: AtomicU64::new(0),
            store_ok: AtomicBool::new(true),
            runner_started: AtomicBool::new(false),
        }
    }

    /// Give the runner keys (6.15). The start calls it one time. A second
    /// call changes nothing.
    pub fn set_run_env(&self, env: RunEnv) {
        let _ = self.run_env.set(env);
    }

    /// The runner keys, or `None` when the instance has no runner (3.3).
    pub fn run_env(&self) -> Option<&RunEnv> {
        self.run_env.get()
    }

    /// Take the handle of the runner loop out of the state, for the stop of the server.
    pub fn take_runner(&self) -> Option<RunnerHandle> {
        self.runner.lock().ok().and_then(|mut handle| handle.take())
    }

    /// Count one open connection of the main listener. The answer is the count after it.
    pub fn connection_opened(&self) -> u64 {
        self.connections.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Count one closed connection.
    pub fn connection_closed(&self) {
        self.connections.fetch_sub(1, Ordering::SeqCst);
    }

    /// The open connections of the main listener.
    pub fn open_connections(&self) -> u64 {
        self.connections.load(Ordering::SeqCst)
    }

    /// Count a request that starts. A request that runs after its client closed the connection
    /// still counts (7.10).
    pub fn request_begun(&self) {
        self.inflight.fetch_add(1, Ordering::SeqCst);
    }

    /// Count a request that ends.
    pub fn request_ended(&self) {
        self.inflight.fetch_sub(1, Ordering::SeqCst);
    }

    /// The requests that run now.
    pub fn inflight_requests(&self) -> u64 {
        self.inflight.load(Ordering::SeqCst)
    }

    /// Set the result of the last poll of the store (5.27, check `store`).
    pub fn set_store_ok(&self, ok: bool) {
        self.store_ok.store(ok, Ordering::SeqCst);
    }

    /// The result of the last poll of the store.
    pub fn store_ok(&self) -> bool {
        self.store_ok.load(Ordering::SeqCst)
    }

    /// Set the flag of the check `runner_lease` of 5.27: `true` after the runner loop starts.
    pub fn set_runner_started(&self, started: bool) {
        self.runner_started.store(started, Ordering::SeqCst);
    }

    /// The flag of the check `runner_lease`.
    pub fn runner_started(&self) -> bool {
        self.runner_started.load(Ordering::SeqCst)
    }
}
