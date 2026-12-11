// SPDX-License-Identifier: MIT OR Apache-2.0
//! The start order of `serve`: the seed folder (read and checked before any store opens), the stores, the
//! empty read-only store check, the seed, the first load of the model, the access layer, the listeners, then the
//! poll. A failure stops the start with the cause, before the server serves (6.2, rule 2). An instance with `runner.enabled = true` also checks its work folder and its
//! sandbox, reads the version of ansible-core, and writes the event `runner.sandbox`. An instance with
//! `runner.execute = true` then starts the runner loop (4.7).

use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use pupitre_core::folder::model::{FolderError, VolumeId};
use pupitre_core::log_event::LogEvent;
use pupitre_runner::executor::{
    LogSink, MetricEvent, MetricsHook, Options, Policy, Timing, check_helper_instance, start_executor_configured,
};
use pupitre_runner::settings::{KexPolicy, SandboxMode};
use pupitre_runner::{RunnerHandle, Stores, Wake};
use pupitre_store::RunStore;
use pupitre_store::mac::{DerivedKeys, SecretKey};
use pupitre_store::postgres::files::PgFilesSettings;
use pupitre_store::postgres::{PgPassword, PgTls, PostgresSettings};
use pupitre_store::sqlite::SqliteSettings;
use pupitre_store::types::KeyPolicy;
use pupitre_store::types::NewFileBytes;
use pupitre_store::{
    AnyFileStore, AnyRunStore, FileStore, PgFileStore, PgRunStore, SqliteRunStore, VolumeFileStore, VolumeSettings,
};
use tokio::net::TcpListener;

use super::log::Logger;
use super::state::{Parts, PlanHelper, RunEnv, Settings, State};
use super::telemetry::Telemetry;
use super::{Running, ServeError};
use crate::access::{AnyAccess, AuthzenAccess, DocumentFacts, OpenAccess};
use crate::config::{
    AccessConfig, Config, LoadedConfig, PostgresTls, RunnerConfig, RunnerEnabled, StorageBackend, StorageProfile,
    TelemetryConfig,
};
use crate::seed;

fn start_error(step: &str, cause: impl std::fmt::Display) -> ServeError {
    ServeError::Start(format!("{step}: {cause}"))
}

/// The value of `storage.volume.history_keep` for the settings of a store (2.15, 2.32). The configuration module keeps
/// the key with `storage.read_only = false` and drops it with `true` (C18). A read-only store keeps no version, and it
/// never reads the value, so the call gives 0 there. The two other cases break C18: the call gives an error, and the
/// configuration module has stopped the start before.
pub fn store_history_keep(read_only: bool, history_keep: Option<u32>) -> Result<u32, String> {
    match (read_only, history_keep) {
        (false, Some(keep)) => Ok(keep),
        (true, None) => Ok(0),
        (false, None) => {
            Err("expected an integer from 1 to 10000, necessary with storage.read_only = false".to_string())
        }
        (true, Some(keep)) => Err(format!(
            "not permitted with storage.read_only = true (a read-only store keeps no version), found {keep}"
        )),
    }
}

/// The secret key of the configuration as 32 bytes (2.27). The configuration reader checked the
/// form, so a failure here stops the start with the name of the key and no value.
fn secret_key(config: &Config) -> Result<SecretKey, ServeError> {
    SecretKey::parse_hex(config.storage.secret_key.expose())
        .ok_or_else(|| start_error("storage.secret_key", "expected 64 lower-case hexadecimal characters"))
}

/// The time that the store of the profile `postgres` keeps sealed inputs when `runner.enabled = false`. No run exists on
/// such an instance, so no row of inputs exists and the time does not apply. The value is the default of `runner.input_ttl`
/// (6.12).
const NO_RUNNER_INPUT_TTL: Duration = Duration::from_secs(120);

/// Open the stores of the profile (2.11): the files of the volume and the run state.
pub async fn open_stores(config: &Config) -> Result<(AnyFileStore, AnyRunStore), ServeError> {
    let key = secret_key(config)?;
    let settings = Settings::from_config(config, "000000000000").map_err(|e| start_error("storage.volume", e))?;
    let history_keep = store_history_keep(config.storage.read_only, config.storage.volume.history_keep)
        .map_err(|e| start_error("storage.volume.history_keep", e))?;
    match &config.storage.backend {
        StorageBackend::Volume(b) => {
            let files_settings = VolumeSettings {
                path: b.path.clone(),
                sqlite_path: b.sqlite_path.clone(),
                layout: settings.layout.clone(),
                limits: settings.folder_limits,
                history_keep,
                read_only: config.storage.read_only,
            };
            let files = tokio::task::spawn_blocking(move || VolumeFileStore::open(&files_settings))
                .await
                .map_err(|e| start_error("storage.volume", e))?
                .map_err(|e| start_error("storage.volume", e))?;
            let runs = SqliteRunStore::open(&SqliteSettings {
                path: b.sqlite_path.clone(),
                max_bytes: b.sqlite_max_bytes,
                secret_key: key,
            })
            .map_err(|e| start_error("storage.sqlite", e))?;
            Ok((AnyFileStore::Volume(files), AnyRunStore::Sqlite(runs)))
        }
        StorageBackend::Postgres(p) => {
            let input_ttl = match config.runner.enabled() {
                // The profile `postgres` always has `runner.input_ttl` (6.12): the configuration module gave it.
                Some(r) => r.instance.input_ttl.ok_or_else(|| {
                    start_error(
                        "runner.input_ttl",
                        "expected a duration of 10s to 1h with storage.postgres, found none",
                    )
                })?,
                None => NO_RUNNER_INPUT_TTL,
            };
            let runs = PgRunStore::open(&PostgresSettings {
                host: p.host.clone(),
                port: p.port,
                database: p.database.clone(),
                user: p.user.clone(),
                password: PgPassword::new(p.password.expose().to_string()),
                tls: match &p.tls {
                    PostgresTls::Disable => PgTls::Disable,
                    PostgresTls::VerifyFull { ca_pem, server_name } => {
                        PgTls::VerifyFull { ca_pem: ca_pem.clone(), server_name: server_name.clone() }
                    }
                },
                max_connections: p.max_connections,
                connect_timeout: p.connect_timeout,
                statement_timeout: p.statement_timeout,
                poll_interval: p.poll_interval,
                input_ttl,
                secret_key: key,
            })
            .await
            .map_err(|e| start_error("storage.postgres", e))?;
            let volume = VolumeId::parse(&config.storage.volume.id).map_err(|e| start_error("storage.volume", e))?;
            let files = PgFileStore::open(
                runs.shared(),
                &PgFilesSettings {
                    volume,
                    layout: settings.layout.clone(),
                    limits: settings.folder_limits,
                    history_keep,
                    read_only: config.storage.read_only,
                },
            )
            .await
            .map_err(|e| start_error("storage.volume", e))?;
            Ok((AnyFileStore::Postgres(files), AnyRunStore::Postgres(runs)))
        }
    }
}

/// Build the access layer of the configuration (3.2). The mode `authzen` builds the action
/// document of 3.12 one time, at start.
pub fn build_access(config: &Config) -> Result<AnyAccess, ServeError> {
    match &config.access {
        AccessConfig::Open => Ok(AnyAccess::Open(OpenAccess)),
        AccessConfig::Authzen { link, options_max_questions, .. } => {
            let (runner_enabled, server_key_store, max_hosts) = match &config.runner {
                RunnerConfig::Enabled(r) => (true, r.instance.server_key_store, u64::from(r.instance.max_hosts)),
                RunnerConfig::Disabled => (false, false, 1),
            };
            let facts =
                DocumentFacts { runner_enabled, server_key_store, max_hosts, read_only: config.storage.read_only };
            AuthzenAccess::new(link, facts, *options_max_questions)
                .map(|a| AnyAccess::Authzen(Box::new(a)))
                .map_err(|e| start_error("access", e))
        }
    }
}

/// The period of the poll of the model: `storage.volume.rescan_interval` or
/// `storage.postgres.poll_interval` (2.17, 2.19).
pub fn poll_interval(config: &Config) -> Duration {
    match &config.storage.backend {
        StorageBackend::Volume(b) => b.rescan_interval,
        StorageBackend::Postgres(p) => p.poll_interval,
    }
}

async fn wait_for_signal() -> &'static str {
    use tokio::signal::unix::{SignalKind, signal};
    let (Ok(mut term), Ok(mut int)) = (signal(SignalKind::terminate()), signal(SignalKind::interrupt())) else {
        // No handler: the process waits for a kill.
        std::future::pending::<()>().await;
        return "none";
    };
    tokio::select! {
        _ = term.recv() => "SIGTERM",
        _ = int.recv() => "SIGINT",
    }
}

/// The keys of the runner of an instance (6.12). An instance with `runner.execute = true` has all the keys. An
/// instance with `runner.execute = false` has the keys of each instance. The keys of the runner node have
/// neutral values there: the helper of the plan and the checks of the instance never read them (6.15).
fn instance_settings(runner: &RunnerEnabled) -> pupitre_runner::Settings {
    if let Some(settings) = runner.settings() {
        return settings;
    }
    let i = &runner.instance;
    pupitre_runner::Settings {
        enabled: true,
        execute: false,
        allow_apply_in_open_mode: runner.allow_apply_in_open_mode.unwrap_or(false),
        max_hosts: i.max_hosts,
        max_parallel: i.max_parallel,
        runs_keep: 0,
        work_dir: i.work_dir.clone(),
        secrets_dir: std::path::PathBuf::new(),
        ansible_playbook: std::path::PathBuf::new(),
        ansible_python: i.ansible_python.clone(),
        path: i.path.clone(),
        known_hosts_file: std::path::PathBuf::new(),
        run_timeout: i.run_timeout,
        forks: i.forks,
        cancel_grace: Duration::ZERO,
        lease_ttl: None,
        input_ttl: i.input_ttl,
        max_log_bytes: 0,
        max_events: 0,
        max_event_bytes: 0,
        sandbox: i.sandbox,
        sandbox_read_paths: i.sandbox_read_paths.clone(),
        cgroup: i.cgroup,
        run_max_pids: i.run_max_pids,
        run_max_memory: i.run_max_memory,
        ssh_ports: i.ssh_ports.clone(),
        ssh_connect_timeout: Duration::ZERO,
        ssh_kex_policy: KexPolicy::Prefer,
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
    }
}

/// The policy of the runner: the analysis, the limits of the folder and the layout, and the cap of signatures
/// of one host in one run from `limits.max_signatures_per_host` (6.14, 4.23).
pub fn policy_of(settings: &Settings) -> Policy {
    Policy {
        analysis: settings.analysis.clone(),
        limits: settings.folder_limits,
        layout: settings.layout.clone(),
        max_signatures_per_host: settings.limits.max_signatures_per_host,
    }
}

/// The link between the metrics hook of the runner and the metrics of the state (6.31). The runner starts before the state
/// exists, and the adoption of the runs at the start can end a run at once. The link keeps these events and gives them to
/// the metrics when `connect` sets the state. It holds a weak pointer: the runner does not keep the state alive.
#[derive(Default)]
struct MetricLink {
    state: OnceLock<Weak<State>>,
    early: Mutex<Vec<MetricEvent>>,
}

impl MetricLink {
    /// Give one event to the metrics, or keep it until the state exists.
    fn give(&self, event: MetricEvent) {
        let mut early = self.early.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match self.state.get().and_then(Weak::upgrade) {
            Some(state) => count(&state, event),
            None => early.push(event),
        }
    }

    /// Set the state, and give the kept events to its metrics in their order.
    fn connect(&self, state: &Arc<State>) {
        let mut early = self.early.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = self.state.set(Arc::downgrade(state));
        for event in early.drain(..) {
            count(state, event);
        }
    }
}

/// Count one event of the runner in the metrics of the state (6.31).
fn count(state: &State, event: MetricEvent) {
    match event {
        MetricEvent::RunFinished { mode, status } => state.metrics.run_status(mode.name(), status.name()),
        MetricEvent::Plan { status, elapsed } => state.metrics.plan(status, elapsed),
    }
}

/// What the start of the runner gives: the handle of the runner loop (`runner.execute = true` only), the keys,
/// the helper of the plan and the version of ansible-core (6.15).
struct Started {
    handle: Option<RunnerHandle>,
    env: RunEnv,
    helper: PlanHelper,
    ansible: String,
}

/// The checks and the start of the runner of this instance (6.15, 4.7). The instance with `runner.execute = true`
/// starts the runner loop, and gets the version of ansible-core from the check of the node. The other instance
/// runs the checks of an instance and reads the version with `runner.ansible_python`. Each instance writes the
/// event `runner.sandbox` after its checks.
async fn start_runner(
    runner: &RunnerEnabled,
    config: &Config,
    settings: &Settings,
    stores: Stores,
    wake: Wake,
    log: &Logger,
    link: &Arc<MetricLink>,
) -> Result<Started, ServeError> {
    let rs = instance_settings(runner);
    let helper_settings = runner.helper_settings();
    // 7.13: the process holds the vault password, the seal key and the run key in memory. A process of the same user
    // cannot read this memory with `ptrace` or `/proc/<pid>/mem` after this call. It comes before each check and each
    // child, on every instance with `runner.enabled = true`, also when `runner.execute = false`.
    pupitre_runner::process::forbid_inspection().map_err(|e| start_error("runner.enabled", e))?;
    let (handle, ansible) = if runner.execute() {
        let poll = match &config.storage.backend {
            StorageBackend::Postgres(p) => p.poll_interval,
            StorageBackend::Volume(_) => Timing::default().poll,
        };
        let sink_log = log.clone();
        let metric_link = link.clone();
        let options = Options {
            timing: Timing { poll, ..Timing::default() },
            modules: settings.analysis.modules.clone(),
            log: LogSink::Func(Arc::new(move |event| sink_log.log(&event, None))),
            metrics: MetricsHook::new(move |event| metric_link.give(event)),
            ..Options::default()
        };
        let policy = policy_of(settings);
        let handle = start_executor_configured(rs.clone(), stores, wake, policy, options)
            .await
            .map_err(|e| ServeError::Start(e.to_string()))?;
        let ansible = handle.ansible_version().to_string();
        (Some(handle), ansible)
    } else {
        let ansible = check_helper_instance(&helper_settings).map_err(|e| ServeError::Start(e.to_string()))?;
        (None, ansible)
    };
    log.log(
        &LogEvent::RunnerSandbox {
            mode: rs.sandbox.name().to_string(),
            // The ABI is 0 when Landlock is off (6.30).
            abi: match rs.sandbox {
                SandboxMode::Landlock => pupitre_runner::child::sandbox::landlock_abi().to_string(),
                SandboxMode::NoSandbox => "0".to_string(),
            },
        },
        None,
    );
    Ok(Started { handle, env: RunEnv { runner: rs }, helper: PlanHelper::Runner(helper_settings), ansible })
}

/// The check of C6 after `realpath` (6.15, 4.20, 7.2 rule 6): the paths of the four folders, the two lists, the
/// configuration file and the `_file` values are apart from each other and from the fixed paths of the sandbox. With
/// `runner.enabled = false`, the configuration file and the `_file` values are outside the data folder. A
/// symbolic link cannot hide an overlap. Each error names the key, the path and the other path. The check of the
/// name lookup (6.15, 4.20) runs on each instance, also with `runner.enabled = false`.
fn check_reach(loaded: &LoadedConfig) -> Result<(), ServeError> {
    // 6.15, 4.20: each instance resolves host names with the lookup of its libc, with the runner or not.
    crate::config::reach::check_name_sources_of_system(&loaded.config)
        .map_err(|errors| ServeError::Start(errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")))?;
    let fixed: Vec<std::path::PathBuf> =
        pupitre_runner::child::sandbox::fixed_paths().into_iter().map(std::path::PathBuf::from).collect();
    crate::config::reach::check(loaded, &fixed)
        .map_err(|errors| ServeError::Start(errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")))
}

/// The folder of the seed with the files that the reader read (2.29 step 1).
struct SeedInput {
    path: std::path::PathBuf,
    files: Vec<NewFileBytes>,
}

/// Read and check the seed folder (2.29 step 1, 6.15). It runs before any store opens, so a bad folder stops the start
/// with no connection to the database. The read blocks, so it runs on a blocking thread.
async fn read_seed(config: &Config, settings: &Settings) -> Result<Option<SeedInput>, ServeError> {
    let StorageBackend::Postgres(p) = &config.storage.backend else { return Ok(None) };
    let Some(path) = p.seed_path.clone() else { return Ok(None) };
    let (layout, limits, analysis) = (settings.layout.clone(), settings.folder_limits, settings.analysis.clone());
    let root = path.clone();
    let files = tokio::task::spawn_blocking(move || {
        seed::read_seed_folder(&root, &seed::Setup { layout: &layout, limits: &limits, analysis: &analysis })
    })
    .await
    .map_err(|e| start_error(seed::SEED_KEY, e))?
    .map_err(|lines| ServeError::Start(lines.join("\n")))?;
    Ok(Some(SeedInput { path, files }))
}

/// A read-only store that holds no file stops the start (2.32, 6.15): it could never get one.
async fn check_not_empty(config: &Config, files: &AnyFileStore) -> Result<(), ServeError> {
    if !config.storage.read_only {
        return Ok(());
    }
    if files.holds_no_file().await.map_err(|e| start_error("storage", e))? {
        let message = match config.storage.profile() {
            StorageProfile::Volume => {
                format!("storage.volume \"{}\" is a read-only store and holds no file", config.storage.volume.id)
            }
            StorageProfile::Postgres => "storage.postgres is a read-only store and holds no file".to_string(),
        };
        return Err(ServeError::Start(message));
    }
    Ok(())
}

/// Write the files that the store never held and the event `store.seed.done` (2.29 steps 3, 6.30).
async fn run_seed(files: &AnyFileStore, input: &SeedInput, log: &Logger) -> Result<(), ServeError> {
    let seeded = seed::run_seed(files, &input.files, &input.path).await.map_err(ServeError::Start)?;
    log.log(&seed::done_event(&input.path, &seeded), None);
    Ok(())
}

/// Write the event `key.store_ignored` when the server key store is off and the store keeps rows (6.30, 2.24).
/// With the server key store on, list the keys with the real policy. The list deletes the keys that are older
/// than `runner.stored_key_max_age` (2.24, "at start"). A failure writes the event `store.unavailable`, and
/// the start goes on.
async fn report_ignored_keys(state: &State) {
    let Some(facts) = state.settings.runner_facts.as_ref() else { return };
    if facts.server_key_store {
        let (Some(max_stored), Some(max_age_s)) = (state.settings.limits.max_stored_keys, facts.stored_key_max_age_s)
        else {
            return;
        };
        let policy = KeyPolicy { max_stored, max_age: Duration::from_secs(max_age_s) };
        if let Err(e) = state.runs.list_keys(&policy).await {
            state.log.log(&LogEvent::StoreUnavailable { method: "list_keys".to_string(), detail: e.to_string() }, None);
        }
        return;
    }
    // A policy with no cap and no age: the call deletes nothing.
    let policy = KeyPolicy { max_stored: u32::MAX, max_age: Duration::from_secs(100 * 365 * 24 * 3600) };
    if let Ok(rows) = state.runs.list_keys(&policy).await
        && !rows.is_empty()
    {
        state.log.log(&LogEvent::KeyStoreIgnored { count: u64::try_from(rows.len()).unwrap_or(u64::MAX) }, None);
    }
}

/// Make the state and start the listeners (the start order of 6.18). The function returns the
/// running server. A test calls it with its own configuration.
pub async fn start_server(loaded: &LoadedConfig, log: Logger) -> Result<Running, ServeError> {
    let config = &loaded.config;
    log.start_log(&loaded.effective, &loaded.warnings);
    let settings =
        Settings::from_config(config, crate::web_assets::build_id()).map_err(|e| start_error("storage.volume", e))?;
    // 0. The paths of C6 after `realpath` (6.15). No store, no port and no folder of the runner exists yet.
    check_reach(loaded)?;
    // 0b. The seed folder: read and checked before any store opens (2.29 step 1).
    let seed_input = read_seed(config, &settings).await?;
    // 1. The stores. A read-only store with no file stops the start. The seed writes after the start checks of the
    // stores and before the first load of the model (2.29 steps 2 to 4).
    let (files, runs) = open_stores(config).await?;
    check_not_empty(config, &files).await?;
    // The seed takes the input. The bytes of the folder are freed when the seed ends, before the first load of the model.
    if let Some(input) = seed_input {
        run_seed(&files, &input, &log).await?;
    }
    let derived = DerivedKeys::derive(&secret_key(config)?);
    // 2. The access layer.
    let access = build_access(config)?;
    // 3. The span queue.
    let telemetry = match &config.telemetry {
        TelemetryConfig::Disabled => Telemetry::disabled(),
        TelemetryConfig::Enabled { service_name, max_queued_spans, .. } => {
            Telemetry::enabled(service_name, *max_queued_spans)
        }
    };
    let files = Arc::new(files);
    let runs = Arc::new(runs);
    // 4. The runner: the start checks, the version of ansible-core and the runner loop (6.15, 4.7).
    let wake = Wake::new();
    let metric_link = Arc::new(MetricLink::default());
    let (runner, run_env, plan_helper, ansible_version) = match config.runner.enabled() {
        Some(r) => {
            let stores = Stores { files: files.clone(), runs: runs.clone() };
            let started = start_runner(r, config, &settings, stores, wake.clone(), &log, &metric_link).await?;
            (started.handle, Some(started.env), Some(started.helper), Some(started.ansible))
        }
        None => (None, None, None, None),
    };
    let executes = runner.is_some();
    let state = Arc::new(State::new(Parts {
        settings,
        files,
        runs,
        access,
        runner,
        wake,
        log: log.clone(),
        telemetry,
        cursor_key: derived.cursor,
        plan_helper,
        ansible_version,
    }));
    metric_link.connect(&state);
    if let Some(env) = run_env {
        state.set_run_env(env);
    }
    state.set_runner_started(executes);
    match finish_start(&state, config, &log).await {
        Ok(running) => Ok(running),
        Err(e) => {
            // The loop stops before the start gives up. The children of the runs stay alone (4.21).
            if let Some(runner) = state.take_runner() {
                runner.stop(Duration::from_secs(2)).await;
            }
            Err(e)
        }
    }
}

/// The steps after the state exists: the first load of the model, the listeners and the tasks.
async fn finish_start(state: &Arc<State>, config: &Config, log: &Logger) -> Result<Running, ServeError> {
    // 5. The first load of the model (2.30). A folder above a limit stops the start in the profile
    // `volume`. The profile `postgres` goes on with an empty model.
    match state.volume.load(&state.files, log).await {
        Ok(None) => {}
        Ok(Some(error @ FolderError::OverLimit { .. })) => {
            if config.storage.profile() == StorageProfile::Volume {
                return Err(start_error("storage.volume", error));
            }
        }
        Err(e) => return Err(start_error("storage", e)),
    }
    report_ignored_keys(state).await;
    // 6. The listeners.
    let main = TcpListener::bind(config.server.listen).await.map_err(|e| start_error("server.listen", e))?;
    let ops = TcpListener::bind(config.server.ops_listen).await.map_err(|e| start_error("server.ops_listen", e))?;
    let telemetry_config =
        matches!(config.telemetry, TelemetryConfig::Enabled { .. }).then(|| config.telemetry.clone());
    super::start(state.clone(), main, ops, poll_interval(config), telemetry_config).await
}

/// The start order of `serve`: start, wait for a signal, stop. The function returns after a
/// graceful stop.
pub async fn serve(loaded: LoadedConfig) -> Result<(), ServeError> {
    // 6.26: no child of the server gets a descriptor that its parent left open.
    close_fds::set_fds_cloexec(3, &[]);
    let log = Logger::stderr(loaded.config.log_level);
    let running = start_server(&loaded, log).await?;
    let reason = wait_for_signal().await;
    running.stop(reason).await;
    Ok(())
}

/// The command `serve` of the command line (6.26): build the runtime, run `serve`, and give the
/// exit code. A start error is written on the standard error.
pub fn run(loaded: LoadedConfig) -> u8 {
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error: the runtime did not start: {e}");
            return 1;
        }
    };
    match runtime.block_on(serve(loaded)) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}
