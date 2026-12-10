// SPDX-License-Identifier: MIT OR Apache-2.0
//! The state that the loop, the lease task and the supervisors of runs share.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pupitre_core::ids::RunId;
use pupitre_core::log_event::LogEvent;
use pupitre_core::run::{RunMode, RunRecord, RunStatus};
use pupitre_store::mac::DerivedKeys;
use pupitre_store::store::AnyRunStore;
use pupitre_store::types::{Fence, StoreError};
use tokio::sync::Notify;
use tokio::time::Instant;

use super::log::LogSink;
use super::parts::RunParts;
use crate::process::{ProcessControl, ProcessIdentity};
use crate::settings::Settings;
use crate::{Stores, Wake};

/// The periods of the runner node. The defaults are the periods of the specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// The period of the pump: at most one chunk of output and one chunk of events (4.27).
    pub pump: Duration,
    /// The period of the check that an adopted child still runs (4.31).
    pub probe: Duration,
    /// The period of the poll of the store, when no wake comes (4.7). It is the default of
    /// `storage.postgres.poll_interval` (6.10), which `Settings` does not carry.
    pub poll: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing { pump: Duration::from_secs(1), probe: Duration::from_secs(1), poll: Duration::from_secs(5) }
    }
}

/// The program of `sandbox-exec` of a runner node: its own binary (4.34). The link `/proc/self/exe`
/// names the binary of the running process, also after a new file replaces it on the disk.
pub const OWN_BINARY: &str = "/proc/self/exe";

/// What the runner node tells the metrics of the server (6.31). The runner counts nothing itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MetricEvent {
    /// A run reached a final status on this node, and its event `run.finished` was written: `pupitre_runs_total`.
    RunFinished {
        /// The mode of the run.
        mode: RunMode,
        /// The final status.
        status: RunStatus,
    },
    /// The plan of a run ended (4.8 step 5): `pupitre_plans_total` and `pupitre_plan_seconds`.
    Plan {
        /// `complete`, `partial` or `failed` (10.8, 10.20).
        status: &'static str,
        /// The time from the start of the helper to the end of the resolution.
        elapsed: Duration,
    },
}

/// The function that takes the [`MetricEvent`] of the runner node. The server gives its own function (6.31). With no
/// function, the runner node tells nothing.
#[derive(Clone, Default)]
pub struct MetricsHook(Option<Arc<dyn Fn(MetricEvent) + Send + Sync>>);

impl MetricsHook {
    /// A hook that calls `func` for each event.
    pub fn new(func: impl Fn(MetricEvent) + Send + Sync + 'static) -> MetricsHook {
        MetricsHook(Some(Arc::new(func)))
    }

    /// Give one event to the function. A hook with no function ignores it.
    pub fn emit(&self, event: MetricEvent) {
        if let Some(func) = &self.0 {
            func(event);
        }
    }
}

impl std::fmt::Debug for MetricsHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "MetricsHook(function)" } else { "MetricsHook(none)" })
    }
}

/// The options of the loop that the specification does not make keys of the configuration.
#[derive(Debug, Clone)]
pub struct Options {
    /// The periods.
    pub timing: Timing,
    /// `playbooks.modules` (6.13): the modules that a task can use (4.25). With an empty list the
    /// runner stops each run at its first task.
    pub modules: Vec<String>,
    /// The only program that the runner starts for a run (4.34): its own binary, [`OWN_BINARY`]. A
    /// test gives a program that plays it.
    pub own_binary: PathBuf,
    /// The folder of the shared memory, `/dev/shm`. A phase of a run can write there (4.20), and the
    /// runner removes the entries of its user when no run is active (4.33).
    pub shm_dir: PathBuf,
    /// Where the log events go.
    pub log: LogSink,
    /// Where the counts of the metrics go (6.31): the runs that reach a final status and the plans of the runs.
    pub metrics: MetricsHook,
    /// The code points that `str.isprintable()` of `runner.ansible_python` refuses, as sorted disjoint ranges (4.26).
    /// The scrubber escapes them as `repr` does. `start_executor` and `start_executor_configured` read them at the start.
    /// With `None` the scrubber knows the controls, the no-break space and the soft hyphen only.
    pub unprintable: Option<Vec<(u32, u32)>>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            timing: Timing::default(),
            modules: Vec::new(),
            own_binary: PathBuf::from(OWN_BINARY),
            shm_dir: PathBuf::from("/dev/shm"),
            log: LogSink::default(),
            metrics: MetricsHook::default(),
            unprintable: None,
        }
    }
}

/// The flag that stops the loop. The handle of the runner and the tasks share it.
#[derive(Debug, Default)]
pub(crate) struct StopFlag {
    flag: AtomicBool,
    notify: Notify,
}

impl StopFlag {
    pub(crate) fn is_set(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    pub(crate) fn set(&self) {
        self.flag.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    /// Wait for `set`.
    pub(crate) async fn wait(&self) {
        let notified = self.notify.notified();
        tokio::pin!(notified);
        // Register before the check, so a `set` between the two is not lost.
        notified.as_mut().enable();
        if !self.is_set() {
            notified.await;
        }
    }
}

/// A run that this process follows.
#[derive(Debug)]
pub(crate) struct ActiveRun {
    /// The lease term of the claim: each write of this run carries it (2.21).
    pub fence: Fence,
    /// True after the loop read a Stop request (4.29).
    pub cancel_requested: AtomicBool,
    /// Wakes the supervisor after a Stop request.
    pub cancel: Notify,
    /// True after the lease of this term is lost, or a fenced write is refused (4.7).
    pub lease_lost: AtomicBool,
    /// Wakes the supervisor after the loss of the lease.
    pub lost: Notify,
    /// The child of the run, when it runs.
    pub identity: Mutex<Option<ProcessIdentity>>,
    /// A wall time before the first process of the run: a process of the run makes or changes a
    /// file only after it. An adopted run has the start time of its record.
    pub since: std::time::SystemTime,
}

impl ActiveRun {
    pub(crate) fn new(fence: Fence) -> ActiveRun {
        ActiveRun::since(fence, std::time::SystemTime::now())
    }

    pub(crate) fn since(fence: Fence, since: std::time::SystemTime) -> ActiveRun {
        ActiveRun {
            fence,
            cancel_requested: AtomicBool::new(false),
            cancel: Notify::new(),
            lease_lost: AtomicBool::new(false),
            lost: Notify::new(),
            identity: Mutex::new(None),
            since,
        }
    }

    pub(crate) fn request_cancel(&self) {
        self.cancel_requested.store(true, Ordering::SeqCst);
        self.cancel.notify_one();
    }

    pub(crate) fn is_canceled(&self) -> bool {
        self.cancel_requested.load(Ordering::SeqCst)
    }

    pub(crate) fn mark_lost(&self) {
        self.lease_lost.store(true, Ordering::SeqCst);
        self.lost.notify_one();
    }

    pub(crate) fn is_lost(&self) -> bool {
        self.lease_lost.load(Ordering::SeqCst)
    }

    pub(crate) fn identity(&self) -> Option<ProcessIdentity> {
        self.identity.lock().ok().and_then(|g| g.clone())
    }

    pub(crate) fn set_identity(&self, identity: Option<ProcessIdentity>) {
        if let Ok(mut g) = self.identity.lock() {
            *g = identity;
        }
    }
}

/// The lease term that this node holds (4.7).
#[derive(Debug, Clone)]
pub(crate) struct Lease {
    pub fence: Fence,
    /// The monotonic time of the last good renew.
    pub last_ok: Instant,
}

pub(crate) struct Shared<P: ProcessControl, X: RunParts> {
    pub settings: Settings,
    pub stores: Stores,
    pub process: P,
    pub parts: X,
    pub node_id: String,
    pub options: Options,
    pub wake: Wake,
    pub active: Mutex<BTreeMap<RunId, Arc<ActiveRun>>>,
    pub stop: Arc<StopFlag>,
    pub lease: Mutex<Option<Lease>>,
    /// The id of the current seal key, for the log.
    pub seal_key_id: Mutex<Option<String>>,
}

impl<P: ProcessControl, X: RunParts> Shared<P, X> {
    pub(crate) fn runs(&self) -> &AnyRunStore {
        &self.stores.runs
    }

    pub(crate) fn keys(&self) -> &DerivedKeys {
        match self.stores.runs.as_ref() {
            AnyRunStore::Sqlite(s) => s.keys(),
            AnyRunStore::Postgres(s) => s.keys(),
        }
    }

    pub(crate) fn log(&self) -> &LogSink {
        &self.options.log
    }

    pub(crate) fn is_stopping(&self) -> bool {
        self.stop.is_set()
    }

    /// Write the events of the end of a run (6.30) after the store holds its final record, and count it for the
    /// metrics (6.31). One place for the end of a run that a supervisor follows and for the end of a run that no
    /// supervisor follows.
    pub(crate) fn run_finished(&self, record: &RunRecord) {
        self.log().emit(LogEvent::RunFinished {
            run: record.id,
            mode: record.mode,
            node: Some(self.node_id.clone()),
            hosts: record.hosts.len() as u64,
            status: record.status,
            reason: record.reason,
            run_hash: record.run_hash.clone(),
        });
        if record.status == RunStatus::Lost
            && let Some(reason) = record.reason
        {
            self.log().emit(LogEvent::RunLost { run: record.id, reason });
        }
        self.options.metrics.emit(MetricEvent::RunFinished { mode: record.mode, status: record.status });
    }

    /// The profile `postgres` has a lease with an end time. The profile `volume` has `None`.
    pub(crate) fn lease_ttl(&self) -> Option<Duration> {
        self.settings.lease_ttl
    }

    pub(crate) fn active_runs(&self) -> Vec<(RunId, Arc<ActiveRun>)> {
        self.active.lock().map(|g| g.iter().map(|(k, v)| (*k, v.clone())).collect()).unwrap_or_default()
    }

    pub(crate) fn active_run(&self, id: &RunId) -> Option<Arc<ActiveRun>> {
        self.active.lock().ok().and_then(|g| g.get(id).cloned())
    }

    /// The lease term that the node holds now, or `None`.
    pub(crate) fn current_lease(&self) -> Option<Lease> {
        self.lease.lock().ok().and_then(|g| g.clone())
    }

    /// True when the node holds the lease and its last good renew is younger than
    /// `runner.lease_ttl / 2` by the monotonic clock (4.7). The profile `volume` has no end time.
    pub(crate) fn lease_fresh(&self) -> bool {
        match (self.current_lease(), self.lease_ttl()) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(lease), Some(ttl)) => lease.last_ok.elapsed() < ttl / 2,
        }
    }

    /// True when the node holds the lease and its last good renew is younger than `runner.lease_ttl` (4.7). The profile
    /// `volume` has no end time: the lease holds until the node loses it.
    pub(crate) fn lease_valid(&self) -> bool {
        match (self.current_lease(), self.lease_ttl()) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(lease), Some(ttl)) => lease.last_ok.elapsed() < ttl,
        }
    }

    /// Call the store. A transient error (the store did not answer) is logged and the call
    /// starts again after one period of the poll (4.7). Another error goes back to the caller.
    /// `None` means that the runner stops, or that the node lost the lease: its last good renew is older than
    /// `runner.lease_ttl` (4.7). A supervisor that gets `None` while its run is marked lost stops its child.
    pub(crate) async fn call<T, F, Fut>(&self, what: &'static str, f: F) -> Option<Result<T, StoreError>>
    where
        F: Fn() -> Fut,
        Fut: Future<Output = Result<T, StoreError>>,
    {
        retry(self.log(), &self.stop, self.options.timing.poll, what, || self.lease_valid(), f).await
    }
}

/// The loop of [`Shared::call`]: it starts the call again after a transient error, until the call answers, the node
/// stops or `held` gives false.
pub(crate) async fn retry<T, F, Fut>(
    log: &LogSink,
    stop: &StopFlag,
    poll: Duration,
    what: &'static str,
    held: impl Fn() -> bool,
    f: F,
) -> Option<Result<T, StoreError>>
where
    F: Fn() -> Fut,
    Fut: Future<Output = Result<T, StoreError>>,
{
    loop {
        match f().await {
            Ok(v) => return Some(Ok(v)),
            Err(e @ StoreError::Unavailable(_)) => {
                log.store_error(what, &e);
                if stop.is_set() || !held() {
                    return None;
                }
                tokio::time::sleep(poll).await;
                if stop.is_set() || !held() {
                    return None;
                }
            }
            Err(e) => return Some(Err(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    /// 4.7: a store that does not answer must not hold a supervisor forever. The call stops when the node has
    /// no valid lease any more. Before the fix, the loop went on while the store stayed unavailable.
    #[tokio::test]
    async fn p4_7_a_call_that_the_store_does_not_answer_gives_none_when_the_lease_is_lost() {
        let (log, events) = LogSink::memory();
        let stop = StopFlag::default();
        let calls = AtomicUsize::new(0);
        let held = AtomicBool::new(true);
        let result: Option<Result<(), StoreError>> = retry(
            &log,
            &stop,
            Duration::from_millis(5),
            "test",
            || held.load(Ordering::SeqCst),
            || {
                if calls.fetch_add(1, Ordering::SeqCst) == 2 {
                    held.store(false, Ordering::SeqCst);
                }
                async { Err(StoreError::Unavailable("down".to_string())) }
            },
        )
        .await;
        assert!(result.is_none());
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert!(!events.lock().unwrap().is_empty(), "each failure is logged");
        // A node that stops gives `None` too, and another error goes back to the caller.
        stop.set();
        let result: Option<Result<(), StoreError>> = retry(
            &log,
            &stop,
            Duration::from_millis(5),
            "test",
            || true,
            || async { Err(StoreError::Unavailable("down".to_string())) },
        )
        .await;
        assert!(result.is_none());
        let result: Option<Result<(), StoreError>> =
            retry(&log, &stop, Duration::from_millis(5), "test", || true, || async { Err(StoreError::Lost) }).await;
        assert_eq!(result, Some(Err(StoreError::Lost)));
    }
}
