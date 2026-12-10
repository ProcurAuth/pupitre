// SPDX-License-Identifier: MIT OR Apache-2.0
//! The life of one run on the runner node: the start (4.8, in `start.rs`), the follow of the child
//! (4.27), the end and its reasons (4.28), Stop (4.29), the timeout (4.30) and the adoption (4.31,
//! in `adopt.rs`). One task of the loop runs one `Supervisor`.
//!
//! Each write of the state of a run carries the fence of the lease term of the claim (2.21). A write
//! that the store refuses with `Lost` or `Conflict` stops the child at once (4.7): the supervisor then
//! writes no more to the record, and it cleans the processes and the folders of this machine.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use pupitre_core::log_event::LogEvent;
use pupitre_core::manifest::RunHash;
use pupitre_core::run::{HostStats, KexMethod, RunReason, RunRecord, RunStatus};
use pupitre_core::time::UtcMillis;
use pupitre_store::store::RunStore;
use pupitre_store::types::StoreError;
use tokio::time::Instant;

use super::parts::{Failure, Helpers, RunParts};
use super::pidfile;
use super::pump::{Progress, Pump, PumpLimits, Resume, scan_stats};
use super::shared::{ActiveRun, Shared};
use crate::cgroup::{self, CgroupError};
use crate::child::RunFolders;
use crate::events::stats_line_bound;
use crate::process::{Child, Exit, Probe, ProcessControl, ProcessIdentity, StopSignal};
use crate::relay::kex;
use crate::scrub::Scrubber;
use crate::settings::{HelperSettings, Settings};
use crate::vault::VaultPassword;

/// The exit codes of `sandbox-exec` (4.20): 125 for a step of the sandbox that fails, 126 and 127 for a
/// program that does not start. No exit code of `ansible-playbook` has these values.
const EXIT_SANDBOX: u8 = crate::child::sandbox::EXIT_STEP_FAILED;
const EXIT_NOT_STARTED: u8 = 126;
const EXIT_NOT_FOUND: u8 = 127;

/// The record gets the member `kex` at most one time each this period while it changes, and at the end
/// of the run (4.22 "The method of each host").
pub(crate) const KEX_WRITE_PERIOD: Duration = Duration::from_secs(1);

/// What the supervisor of an adopted run needs (4.31). Its `Debug` form hides the values (7.9).
#[derive(Clone)]
pub(crate) struct Adopted {
    /// The child that lives.
    pub identity: ProcessIdentity,
    /// The place of the pump at the last flush.
    pub progress: Option<Progress>,
    /// The vault password for the scrubber, from `<private>/vault-pass`.
    pub scrub_values: Vec<VaultPassword>,
}

impl std::fmt::Debug for Adopted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Adopted")
            .field("identity", &self.identity)
            .field("progress", &self.progress)
            .field("scrub_values", &format_args!("<{} hidden>", self.scrub_values.len()))
            .finish()
    }
}

/// How a supervisor starts.
pub(crate) enum Start {
    /// A run with the status `starting` (4.8).
    Fresh,
    /// A run that a restart left, with its child alive (4.31).
    Adopted(Adopted),
}

/// The final state of a run, to write in the record (4.28).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub status: RunStatus,
    pub reason: Option<RunReason>,
    pub exit_code: Option<i64>,
    pub stats: Option<BTreeMap<String, HostStats>>,
    /// The lines for the output of the run, with no line end.
    pub lines: Vec<String>,
    /// The bounds of 4.27: `output_truncated` and `events_truncated`.
    pub marks: (bool, bool),
}

impl Outcome {
    pub(crate) fn new(status: RunStatus, reason: Option<RunReason>) -> Outcome {
        Outcome { status, reason, exit_code: None, stats: None, lines: Vec::new(), marks: (false, false) }
    }

    pub(crate) fn failed(reason: RunReason) -> Outcome {
        Outcome::new(RunStatus::Failed, Some(reason))
    }

    pub(crate) fn of_failure(failure: Failure) -> Outcome {
        Outcome { lines: failure.lines, ..Outcome::failed(failure.reason) }
    }
}

/// The end of the life of a run on this node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ending {
    /// Write this state to the record.
    Finished(Outcome),
    /// The record has to stay as it is: the lease is lost, or the record changed under the run. The
    /// supervisor cleans this machine only.
    Gone,
    /// The node stops: the child and the files stay alone for the adoption after the restart (4.21).
    Detached,
}

/// The child that a supervisor follows.
pub(crate) enum Handle<C> {
    Own(C),
    Adopted(ProcessIdentity),
}

/// The end of a child.
enum Ended {
    Exit(Exit),
    /// The child of an adopted run is gone: its exit code is not readable (4.31).
    Unknown,
}

impl<C: Child> Handle<C> {
    fn identity(&self) -> ProcessIdentity {
        match self {
            Handle::Own(c) => c.identity().clone(),
            Handle::Adopted(i) => i.clone(),
        }
    }

    async fn wait<P: ProcessControl<Child = C>>(&mut self, process: &P, period: Duration) -> Ended {
        match self {
            Handle::Own(child) => match child.wait().await {
                Ok(exit) => Ended::Exit(exit),
                Err(_) => Ended::Unknown,
            },
            Handle::Adopted(identity) => loop {
                // The check of 4.31: the same pid with the same start time.
                if process.probe(identity) == Probe::Gone {
                    return Ended::Unknown;
                }
                tokio::time::sleep(period).await;
            },
        }
    }
}

/// The end of the follow of a child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Exited(Exit),
    Unknown,
    Canceled,
    TimedOut,
    SignerLost,
    /// A task used a module outside `playbooks.modules` (4.25).
    Refused,
    /// The lease is lost, or the store refused a write with `Conflict`: no more writes.
    Gone,
    /// The node stops.
    Detached,
}

/// A fenced write that the store refused for good: `Lost`, `Conflict`, or a record that changed or
/// went away (4.7).
#[derive(Debug)]
pub(crate) struct Refused;

pub(crate) struct Supervisor<P: ProcessControl, X: RunParts> {
    pub sh: Arc<Shared<P, X>>,
    pub active: Arc<ActiveRun>,
    pub run: RunRecord,
    pub folders: RunFolders,
    /// The status that the store holds for the next write (`starting`, then `running`).
    pub status: RunStatus,
    pub deadline: Instant,
    pub helpers: Option<X::Helpers>,
    /// The methods of the key exchanges that the record does not hold yet (4.22): one writer, this one.
    pub kex_pending: BTreeMap<String, KexMethod>,
    /// The time of the last write of `kex`.
    pub kex_written: Option<Instant>,
    /// The sealed inputs were not taken: the end deletes them (4.29).
    pub inputs_pending: bool,
}

/// Remove a run from the active runs when its task ends, also after a panic.
struct Forget<P: ProcessControl, X: RunParts> {
    sh: Arc<Shared<P, X>>,
    id: pupitre_core::ids::RunId,
}

impl<P: ProcessControl, X: RunParts> Drop for Forget<P, X> {
    fn drop(&mut self) {
        if let Ok(mut map) = self.sh.active.lock() {
            map.remove(&self.id);
        }
    }
}

/// Start the task of one run. A supervisor can call the adoption (4.31), and the adoption starts a supervisor: this
/// plain function ends the cycle of the two futures.
pub(crate) fn spawn_supervisor<P, X>(sh: Arc<Shared<P, X>>, active: Arc<ActiveRun>, run: RunRecord, start: Start)
where
    P: ProcessControl + 'static,
    P::Child: 'static,
    X: RunParts,
{
    tokio::spawn(supervise(sh, active, run, start));
}

/// The task of one run: its supervisor, from the claim or the adoption to the end.
pub(crate) async fn supervise<P, X>(sh: Arc<Shared<P, X>>, active: Arc<ActiveRun>, run: RunRecord, start: Start)
where
    P: ProcessControl + 'static,
    P::Child: 'static,
    X: RunParts,
{
    let _forget = Forget { sh: sh.clone(), id: run.id };
    let folders = RunFolders::of(&sh.settings, &run.id.to_string());
    let status = run.status;
    let mut sup = Supervisor {
        sh: sh.clone(),
        active,
        run,
        folders,
        status,
        deadline: Instant::now() + sh.settings.run_timeout,
        helpers: None,
        kex_pending: BTreeMap::new(),
        kex_written: None,
        inputs_pending: false,
    };
    let ending = match start {
        Start::Fresh => sup.fresh().await,
        Start::Adopted(adopted) => sup.adopted(adopted).await,
    };
    sup.end(ending).await;
}

pub(crate) fn pump_limits<P: ProcessControl, X: RunParts>(sh: &Shared<P, X>) -> PumpLimits {
    PumpLimits {
        modules: Arc::new(sh.options.modules.clone()),
        max_log_bytes: sh.settings.max_log_bytes,
        max_events: sh.settings.max_events,
        max_event_bytes: usize::try_from(sh.settings.max_event_bytes).unwrap_or(usize::MAX),
        max_stats_bytes: usize::try_from(stats_line_bound(sh.settings.max_hosts)).unwrap_or(usize::MAX),
    }
}

impl<P, X> Supervisor<P, X>
where
    P: ProcessControl + 'static,
    P::Child: 'static,
    X: RunParts,
{
    /// A fresh run (4.8), then its child to the end.
    async fn fresh(&mut self) -> Ending {
        let ready = match self.start_steps().await {
            Ok(ready) => ready,
            Err(ending) => return ending,
        };
        let scrub = Scrubber::with_unprintable(
            ready.vault.iter().map(VaultPassword::as_bytes),
            self.sh.options.unprintable.as_deref(),
        );
        let mut pump = Pump::fresh(
            self.sh.stores.runs.clone(),
            self.active.fence.clone(),
            self.run.id,
            &self.folders.run,
            scrub,
            pump_limits(&self.sh),
            ready.stored_output,
        );
        self.helpers = ready.helpers;
        self.follow_run(Handle::Own(ready.child), &mut pump).await
    }

    /// An adopted run (4.31): its pump starts again from the offsets that the store holds.
    async fn adopted(&mut self, adopted: Adopted) -> Ending {
        let left = self.sh.settings.run_timeout;
        let spent = self.run.started_at.map_or(0, |t| UtcMillis::now().since(t));
        self.deadline = Instant::now() + left.saturating_sub(Duration::from_millis(spent));
        self.active.set_identity(Some(adopted.identity.clone()));
        if self.status == RunStatus::Starting {
            // A restart between the start of the child and the write of `running`: say it now. The run hash is final
            // at step 4 of 4.8 (4.17), so it comes from the manifest of the run folder.
            let hash =
                std::fs::read(self.folders.manifest()).ok().map(|bytes| pupitre_core::manifest::hash_of_bytes(&bytes));
            if self.mark_running(hash).await.is_err() {
                return Ending::Gone;
            }
        }
        let scrub = Scrubber::with_unprintable(
            adopted.scrub_values.iter().map(VaultPassword::as_bytes),
            self.sh.options.unprintable.as_deref(),
        );
        let marks = (self.run.output_truncated.unwrap_or(false), self.run.events_truncated.unwrap_or(false));
        let resumed = self
            .sh
            .call("read_output", || {
                Pump::resume(
                    self.sh.stores.runs.clone(),
                    self.active.fence.clone(),
                    self.run.id,
                    &self.folders.run,
                    scrub.clone(),
                    pump_limits(&self.sh),
                    Resume { progress: adopted.progress, marks },
                )
            })
            .await;
        let mut pump = match resumed {
            Some(Ok(pump)) => pump,
            Some(Err(e)) => {
                self.sh.log().store_error("adopt", &e);
                return Ending::Gone;
            }
            None => return Ending::Gone,
        };
        self.follow_run(Handle::Adopted(adopted.identity), &mut pump).await
    }

    /// Follow the child, add the rest of the output and the events, and decide the end.
    async fn follow_run(&mut self, handle: Handle<P::Child>, pump: &mut Pump) -> Ending {
        let end = self.follow(handle, pump).await;
        match end {
            End::Gone => return Ending::Gone,
            End::Detached => return Ending::Detached,
            _ => {}
        }
        // The child is gone: its output and its events are complete up to their lengths now (4.27). A process that
        // stays after the child cannot keep the run `running` with more bytes.
        pump.child_ended();
        if self.drain(pump).await.is_err() {
            return Ending::Gone;
        }
        // An adopted child with no readable exit code and no `stats` in the pump: the file tells (4.28, 4.31). The read goes
        // through `spawn_blocking` and stops at the length that `child_ended` noted.
        let scanned = if matches!(end, End::Unknown) && pump.stats().is_none() {
            self.scan_adopted_stats(pump).await
        } else {
            None
        };
        let mut outcome = self.decide(end, pump, scanned);
        // The marks of the bounds (4.27) join the final write.
        outcome.marks = (pump.output_truncated(), pump.events_truncated());
        Ending::Finished(outcome)
    }

    /// Follow a child until its end, a Stop, the timeout, the loss of the page or the loss of the
    /// lease. The pump ticks while the child runs (4.27).
    async fn follow(&mut self, handle: Handle<P::Child>, pump: &mut Pump) -> End {
        let mut helpers = self.helpers.take();
        let end = self.follow_loop(handle, pump, &mut helpers).await;
        self.helpers = helpers;
        end
    }

    async fn follow_loop(
        &mut self,
        mut handle: Handle<P::Child>,
        pump: &mut Pump,
        helpers: &mut Option<X::Helpers>,
    ) -> End {
        let sh = self.sh.clone();
        let active = self.active.clone();
        let identity = handle.identity();
        let run_id = self.run.id;
        let timing = sh.options.timing;
        let wait = handle.wait(&sh.process, timing.probe);
        tokio::pin!(wait);
        let mut ticker = tokio::time::interval(timing.pump);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut marks = (self.run.output_truncated.unwrap_or(false), self.run.events_truncated.unwrap_or(false));
        loop {
            if active.is_lost() {
                stop_child(&sh, &run_id, &identity, wait.as_mut()).await;
                break End::Gone;
            }
            if active.is_canceled() {
                stop_child(&sh, &run_id, &identity, wait.as_mut()).await;
                break End::Canceled;
            }
            tokio::select! {
                ended = &mut wait => {
                    break match ended {
                        Ended::Exit(exit) => End::Exited(exit),
                        Ended::Unknown => End::Unknown,
                    };
                }
                () = sh.stop.wait() => break End::Detached,
                () = active.cancel.notified() => {}
                () = active.lost.notified() => {}
                () = tokio::time::sleep_until(self.deadline) => {
                    stop_child(&sh, &run_id, &identity, wait.as_mut()).await;
                    break End::TimedOut;
                }
                () = async {
                    match helpers.as_mut() {
                        Some(h) => h.signer_lost().await,
                        None => std::future::pending::<()>().await,
                    }
                } => {
                    stop_child(&sh, &run_id, &identity, wait.as_mut()).await;
                    break End::SignerLost;
                }
                _ = ticker.tick() => {
                    match pump.tick().await {
                        Ok(()) => {}
                        Err(e @ (StoreError::Lost | StoreError::Conflict { .. } | StoreError::NotFound)) => {
                            // The store refused a fenced write: stop the child at once (4.7).
                            if e == StoreError::Lost {
                                super::lease::lose(&sh, active.fence.generation);
                            }
                            active.mark_lost();
                        }
                        Err(e) => sh.log().store_error("add output or events", &e),
                    }
                    // 4.22: the methods of the key exchanges go to the record at most one time each second.
                    if let Some(h) = helpers.as_mut() {
                        kex::merge_all(&mut self.kex_pending, &h.take_kex());
                    }
                    if !self.kex_pending.is_empty()
                        && self.kex_written.is_none_or(|at| at.elapsed() >= KEX_WRITE_PERIOD)
                        && self.write_kex().await.is_err()
                    {
                        active.mark_lost();
                    }
                    // 4.25: a module outside `playbooks.modules` stops the run at once.
                    if pump.refused_module().is_some() {
                        stop_child(&sh, &run_id, &identity, wait.as_mut()).await;
                        break End::Refused;
                    }
                    let now = (pump.output_truncated(), pump.events_truncated());
                    if now != marks {
                        marks = now;
                        let status = self.status;
                        let write = self
                            .update_record(status, move |r| {
                                if now.0 {
                                    r.output_truncated = Some(true);
                                }
                                if now.1 {
                                    r.events_truncated = Some(true);
                                }
                            })
                            .await;
                        if write.is_err() {
                            active.mark_lost();
                        }
                    }
                }
            }
        }
    }

    /// Add all that remains of the output and the events (4.27).
    async fn drain(&mut self, pump: &mut Pump) -> Result<(), Refused> {
        loop {
            match pump.drain().await {
                Ok(()) => return Ok(()),
                Err(StoreError::Lost | StoreError::Conflict { .. } | StoreError::NotFound) => return Err(Refused),
                Err(e) => {
                    self.sh.log().store_error("add output or events", &e);
                    if self.sh.is_stopping() {
                        return Err(Refused);
                    }
                    tokio::time::sleep(self.sh.options.timing.poll).await;
                }
            }
        }
    }

    /// The last event `stats` of `events.jsonl`, read from the start up to the length that the pump noted at the end of
    /// the child (4.31). The blocking read runs on a thread of the blocking pool.
    async fn scan_adopted_stats(&self, pump: &Pump) -> Option<BTreeMap<String, HostStats>> {
        let path = self.folders.run.join("events.jsonl");
        let max_event = usize::try_from(self.sh.settings.max_event_bytes).unwrap_or(usize::MAX);
        let max_stats = usize::try_from(stats_line_bound(self.sh.settings.max_hosts)).unwrap_or(usize::MAX);
        let end = pump.events_end().unwrap_or(0);
        tokio::task::spawn_blocking(move || scan_stats(&path, max_event, max_stats, end)).await.ok().flatten()
    }

    /// The state of a run after the end of its child (4.28). `scanned` is the event `stats` that the read of the file
    /// found, for an adopted child.
    fn decide(&self, end: End, pump: &Pump, scanned: Option<BTreeMap<String, HostStats>>) -> Outcome {
        let mut outcome = self.decide_cause(end, pump, scanned);
        if outcome.stats.is_none() {
            outcome.stats = pump.stats().cloned();
        }
        // 4.25: a task with a module outside the list ends the run with `module_refused`, also when the
        // child ended before the runner read the event. A Stop and the timeout come first.
        if !matches!(end, End::Canceled | End::TimedOut)
            && let Some(refusal) = pump.refused_module()
        {
            self.sh.log().emit(LogEvent::RunModuleRefused { run: self.run.id, action: refusal.action() });
            let mut o = Outcome::failed(RunReason::ModuleRefused);
            o.lines = vec![refusal.output_line()];
            o.stats = outcome.stats;
            return o;
        }
        outcome
    }

    fn decide_cause(&self, end: End, pump: &Pump, scanned: Option<BTreeMap<String, HostStats>>) -> Outcome {
        match end {
            End::Canceled => Outcome::new(RunStatus::Canceled, None),
            End::TimedOut => Outcome::failed(RunReason::Timeout),
            End::SignerLost => {
                self.sh.log().emit(LogEvent::RunSignerLost {
                    run: self.run.id,
                    grace: super::log::duration_text(self.sh.settings.signer_lost_grace),
                });
                Outcome::new(RunStatus::Canceled, Some(RunReason::SignerLost))
            }
            End::Refused | End::Gone | End::Detached => Outcome::failed(RunReason::ModuleRefused),
            End::Exited(Exit::Code(0)) => {
                let mut o = Outcome::new(RunStatus::Passed, None);
                o.exit_code = Some(0);
                o
            }
            End::Exited(Exit::Code(code)) => {
                let reason = match code {
                    EXIT_SANDBOX => RunReason::SandboxFailed,
                    EXIT_NOT_STARTED | EXIT_NOT_FOUND => RunReason::SpawnFailed,
                    _ => RunReason::ExitCode,
                };
                let mut o = Outcome::failed(reason);
                o.exit_code = Some(i64::from(code));
                o
            }
            End::Exited(Exit::Signal(_)) => Outcome::failed(RunReason::ExitCode),
            End::Unknown => {
                // The exit code of an adopted child is not readable: the event `stats` tells (4.28).
                let stats = pump.stats().cloned().or(scanned);
                match stats {
                    None => Outcome::failed(RunReason::LostExit),
                    Some(stats) => {
                        let bad = stats.values().any(|s| s.failed > 0 || s.unreachable > 0);
                        let mut o = if bad {
                            Outcome::failed(RunReason::HostFailed)
                        } else {
                            Outcome::new(RunStatus::Passed, None)
                        };
                        o.stats = Some(stats);
                        o
                    }
                }
            }
        }
    }

    // The record (4.35) and the end (4.28).

    /// Change the record of the run: read it again, change it, and write it with a compare and set of
    /// the status and the fence (2.21, 2.22). A transient error starts the call again. A refusal of
    /// the store for good gives `Refused`.
    pub(crate) async fn update_record<F>(&mut self, expected: RunStatus, change: F) -> Result<RunRecord, Refused>
    where
        F: Fn(&mut RunRecord),
    {
        let sh = self.sh.clone();
        let id = self.run.id;
        let fence = self.active.fence.clone();
        let result = sh
            .call("update_run", || async {
                let mut record = sh.runs().get_run(&id).await?;
                change(&mut record);
                sh.runs().update_run(expected, &record, Some(&fence)).await
            })
            .await;
        match result {
            Some(Ok(record)) => {
                self.status = record.status;
                self.run = record.clone();
                Ok(record)
            }
            Some(Err(e)) => {
                if e == StoreError::Lost {
                    super::lease::lose(&sh, self.active.fence.generation);
                } else {
                    sh.log().store_error("update_run", &e);
                }
                self.active.mark_lost();
                Err(Refused)
            }
            None => {
                // The node stops, or the lease is lost (4.7). With a lost lease the supervisor stops the child.
                if !sh.is_stopping() {
                    self.active.mark_lost();
                }
                Err(Refused)
            }
        }
    }

    /// Write the methods of the key exchanges that wait into the member `kex` of the record (4.22, 4.35). A
    /// host keeps its first method, and a classical method replaces a post-quantum one.
    async fn write_kex(&mut self) -> Result<(), Refused> {
        let pending = std::mem::take(&mut self.kex_pending);
        let status = self.status;
        let more = pending.clone();
        let written = self
            .update_record(status, move |r| {
                kex::merge_all(r.kex.get_or_insert_with(BTreeMap::new), &more);
            })
            .await;
        self.kex_written = Some(Instant::now());
        if written.is_err() {
            self.kex_pending = pending;
        }
        written.map(|_| ())
    }

    /// Write the status `running` (4.8): the start time, the run hash and the node.
    pub(crate) async fn mark_running(&mut self, hash: Option<RunHash>) -> Result<(), Refused> {
        let now = UtcMillis::now();
        let node = self.sh.node_id.clone();
        let text = hash.map(|h| h.to_string());
        self.update_record(RunStatus::Starting, move |r| {
            r.status = RunStatus::Running;
            r.started_at = Some(now);
            r.node = Some(node.clone());
            if text.is_some() {
                r.run_hash = text.clone();
            }
        })
        .await?;
        self.sh.log().emit(LogEvent::RunStarted {
            run: self.run.id,
            mode: self.run.mode,
            node: self.sh.node_id.clone(),
            hosts: self.run.hosts.len() as u64,
        });
        Ok(())
    }

    /// Add lines of text to the output of a run before its child or after its end. The answer is the
    /// length of the output that the store holds after the write.
    pub(crate) async fn append_lines(&self, lines: &[String]) -> Result<u64, Refused> {
        let sh = &self.sh;
        let id = self.run.id;
        let fence = self.active.fence.clone();
        let mut text = String::new();
        for line in lines {
            text.push_str("pupitre: ");
            text.push_str(line);
            text.push('\n');
        }
        let result = sh
            .call("append_output", || async {
                let length = sh.runs().read_output(&id, 0, 0).await?.length;
                if text.is_empty() {
                    return Ok(length);
                }
                sh.runs().append_output(&id, length, text.as_bytes(), Some(&fence)).await
            })
            .await;
        match result {
            Some(Ok(length)) => Ok(length),
            Some(Err(StoreError::Lost)) => {
                super::lease::lose(sh, self.active.fence.generation);
                self.active.mark_lost();
                Err(Refused)
            }
            Some(Err(e)) => {
                sh.log().store_error("append_output", &e);
                Ok(sh.runs().read_output(&id, 0, 0).await.map_or(0, |c| c.length))
            }
            None => {
                if !sh.is_stopping() {
                    self.active.mark_lost();
                }
                Err(Refused)
            }
        }
    }

    /// Write the end of the run and clean (4.28, 4.33).
    async fn end(&mut self, ending: Ending) {
        if ending == Ending::Detached {
            // The node stops: nothing changes, the children stay alone (4.21).
            return;
        }
        // The last methods of the key exchanges join the final write (4.22). The helpers go with the processes.
        if let Some(h) = self.helpers.as_mut() {
            kex::merge_all(&mut self.kex_pending, &h.take_kex());
        }
        // The processes and the folders of this machine go first, whatever the ending.
        self.stop_processes().await;
        self.cleanup_machine().await;
        let sh = self.sh.clone();
        let gone = ending == Ending::Gone;
        match ending {
            Ending::Gone | Ending::Detached => {}
            Ending::Finished(outcome) => {
                if !outcome.lines.is_empty() && self.append_lines(&outcome.lines).await.is_err() {
                    self.finish_cleanup().await;
                    return;
                }
                if self.inputs_pending {
                    let _ = sh.runs().delete_inputs(&self.run.id, Some(&self.active.fence)).await;
                }
                let now = UtcMillis::now();
                let o = outcome.clone();
                let pending = std::mem::take(&mut self.kex_pending);
                let expected = self.status;
                let written = self
                    .update_record(expected, move |r| {
                        r.status = o.status;
                        r.reason = o.reason;
                        r.exit_code = o.exit_code;
                        r.finished_at = Some(now);
                        if o.stats.is_some() {
                            r.stats = o.stats.clone();
                        }
                        if o.marks.0 {
                            r.output_truncated = Some(true);
                        }
                        if o.marks.1 {
                            r.events_truncated = Some(true);
                        }
                        if !pending.is_empty() {
                            kex::merge_all(r.kex.get_or_insert_with(BTreeMap::new), &pending);
                        }
                    })
                    .await;
                if let Ok(record) = written {
                    sh.run_finished(&record);
                }
            }
        }
        self.finish_cleanup().await;
        if gone {
            self.check_again().await;
        }
    }

    /// 4.31 for a run that this supervisor left: the lease of this term is lost. When the node holds a lease of
    /// a newer generation, the adoption of that term skipped this run, because it was active. Run the check now: the
    /// child is stopped, so the run ends `lost`.
    async fn check_again(&self) {
        let sh = self.sh.clone();
        let Some(lease) = sh.current_lease() else { return };
        if sh.is_stopping() || lease.fence.generation <= self.active.fence.generation {
            return;
        }
        match sh.runs().get_run(&self.run.id).await {
            Ok(run) if matches!(run.status, RunStatus::Running | RunStatus::Starting) => {
                super::adopt::adopt_one(&sh, &lease.fence, run).await;
            }
            Ok(_) | Err(StoreError::NotFound) => {}
            Err(e) => sh.log().store_error("get_run", &e),
        }
    }

    async fn finish_cleanup(&mut self) {
        let sh = self.sh.clone();
        if let Ok(mut map) = sh.active.lock() {
            map.remove(&self.run.id);
        }
        // The next run can start at once, and the cleanup of 4.33 runs.
        sh.wake.wake();
        super::cleanup::after_run(&sh).await;
    }

    /// Stop the broker, the signer and the child that this task still holds (4.29), and end the
    /// cgroup of the run.
    async fn stop_processes(&mut self) {
        self.helpers = None;
        let grace = self.sh.settings.cancel_grace;
        stop_recorded(&self.sh.process, &self.folders, grace).await;
        if let Some(identity) = self.active.identity() {
            if self.sh.process.probe(&identity) == Probe::Alive {
                stop_unfollowed_child(&self.sh, &self.run.id, &identity).await;
            }
            self.active.set_identity(None);
        }
        if let Err(e) = cgroup_step(&self.sh.settings, &self.run.id.to_string(), cgroup::finish).await {
            self.sh.log().store_error("end the cgroup of the run", &e);
        }
    }

    /// Remove the private folder of the run (4.18): it holds the vault password file (4.15).
    async fn cleanup_machine(&self) {
        let secrets = self.folders.secrets.clone();
        if let Err(e) = tokio::task::spawn_blocking(move || crate::disk::remove_tree(&secrets)).await.unwrap_or(Ok(()))
        {
            self.sh.log().store_error("remove the private folder", &e);
        }
    }
}

/// Stop a child (4.21, 4.29): `SIGTERM` to the process group, then `SIGKILL` after
/// `runner.cancel_grace`.
async fn stop_child<P, X, F>(
    sh: &Shared<P, X>,
    run: &pupitre_core::ids::RunId,
    identity: &ProcessIdentity,
    mut wait: Pin<&mut F>,
) where
    P: ProcessControl,
    X: RunParts,
    F: Future<Output = Ended>,
{
    if let Err(e) = sh.process.signal(identity, StopSignal::Term) {
        sh.log().store_error("send SIGTERM", &e);
    }
    if tokio::time::timeout(sh.settings.cancel_grace, wait.as_mut()).await.is_err() {
        // Each other process of the run ends too (4.21). The step comes first: with `none` it reads the
        // tree of the child, and the tree is gone after `SIGKILL` to the child.
        if let Err(e) = cgroup_stop(&sh.settings, run, identity).await {
            sh.log().store_error("stop the processes of the run", &e);
        }
        if let Err(e) = sh.process.signal(identity, StopSignal::Kill) {
            sh.log().store_error("send SIGKILL", &e);
        }
        wait.await;
    }
}

/// Stop a child that no `wait` follows (4.21): `SIGTERM` to the process group, then `SIGKILL` after
/// `runner.cancel_grace`. The probe tells when the child is gone.
pub(crate) async fn stop_unfollowed_child<P: ProcessControl, X: RunParts>(
    sh: &Shared<P, X>,
    run: &pupitre_core::ids::RunId,
    identity: &ProcessIdentity,
) {
    if let Err(e) = sh.process.signal(identity, StopSignal::Term) {
        sh.log().store_error("send SIGTERM", &e);
    }
    let end = Instant::now() + sh.settings.cancel_grace;
    while Instant::now() < end && sh.process.probe(identity) == Probe::Alive {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    if sh.process.probe(identity) == Probe::Alive {
        if let Err(e) = cgroup_stop(&sh.settings, run, identity).await {
            sh.log().store_error("stop the processes of the run", &e);
        }
        if let Err(e) = sh.process.signal(identity, StopSignal::Kill) {
            sh.log().store_error("send SIGKILL", &e);
        }
    }
}

/// Stop the broker and the signer of a run from their pid files, when their start times match
/// (4.29, 4.31). The processes get `SIGTERM`, then `SIGKILL` after `grace`.
pub(crate) async fn stop_recorded<P: ProcessControl>(process: &P, folders: &RunFolders, grace: Duration) {
    let found: Vec<ProcessIdentity> = ["broker.pid", "signer.pid"]
        .iter()
        .filter_map(|name| pidfile::read(&folders.run.join(name)))
        .filter(|id| process.probe(id) == Probe::Alive)
        .collect();
    for identity in &found {
        let _ = process.signal(identity, StopSignal::Term);
    }
    let end = Instant::now() + grace;
    while Instant::now() < end && found.iter().any(|id| process.probe(id) == Probe::Alive) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    for identity in found.iter().filter(|id| process.probe(id) == Probe::Alive) {
        let _ = process.signal(identity, StopSignal::Kill);
    }
}

/// Run a step of the module `cgroup` off the threads of the loop: the steps write files and wait for
/// the kernel.
pub(crate) async fn cgroup_step<T, F>(settings: &Settings, run: &str, step: F) -> Result<T, CgroupError>
where
    T: Send + 'static,
    F: FnOnce(&HelperSettings, &str) -> Result<T, CgroupError> + Send + 'static,
{
    let settings = settings.helper();
    let id = run.to_string();
    tokio::task::spawn_blocking(move || step(&settings, &id))
        .await
        .unwrap_or_else(|e| Err(CgroupError { cause: format!("the step ended with no result: {e}"), path: None }))
}

/// The stop of each process of a run after the end of `runner.cancel_grace` (4.21).
async fn cgroup_stop(
    settings: &Settings,
    run: &pupitre_core::ids::RunId,
    child: &ProcessIdentity,
) -> Result<(), CgroupError> {
    let child = child.clone();
    cgroup_step(settings, &run.to_string(), move |s, id| cgroup::stop(s, id, &child)).await
}
