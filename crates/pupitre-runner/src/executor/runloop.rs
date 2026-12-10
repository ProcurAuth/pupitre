// SPDX-License-Identifier: MIT OR Apache-2.0
//! The loop of the runner node (4.7): the lease, the Stop requests, the claim of the new runs and
//! the runs of another node.

use std::collections::BTreeSet;
use std::sync::Arc;

use pupitre_core::ids::RunId;
use pupitre_core::log_event::LogEvent;
use pupitre_core::run::RunStatus;
use pupitre_store::AnyRunStore;
use pupitre_store::postgres::RejectedRow;
use pupitre_store::store::RunStore;
use pupitre_store::types::Fence;

use super::adopt::{adopt_runs, list_with_status, sweep_other_nodes};
use super::cleanup;
use super::lease;
use super::parts::RunParts;
use super::shared::{ActiveRun, Shared};
use super::supervise::{Start, supervise};
use crate::child::RunFolders;
use crate::process::ProcessControl;

/// The state of one lease term in the loop.
pub(crate) struct Term {
    fence: Fence,
    taken: tokio::time::Instant,
    /// True after the sweep of 4.32 ended for this term.
    swept: bool,
    keeper: tokio::task::JoinHandle<()>,
}

impl Drop for Term {
    fn drop(&mut self) {
        self.keeper.abort();
    }
}

pub(crate) struct Runner<P: ProcessControl, X: RunParts> {
    pub sh: Arc<Shared<P, X>>,
    term: Option<Term>,
    first_take: bool,
    /// The time of the last purge of the expired inputs.
    last_purge: Option<tokio::time::Instant>,
}

impl<P, X> Runner<P, X>
where
    P: ProcessControl + 'static,
    P::Child: 'static,
    X: RunParts,
{
    pub(crate) fn new(sh: Arc<Shared<P, X>>) -> Runner<P, X> {
        Runner { sh, term: None, first_take: true, last_purge: None }
    }

    /// Take the lease when none is held. A new term starts with the adoption (4.31); the first term
    /// of the process also starts with the cleanup (4.33).
    pub(crate) async fn ensure_lease(&mut self) {
        let sh = self.sh.clone();
        // The old term ended when the store refused a renew.
        if self.term.is_some() && sh.current_lease().is_none() {
            self.term = None;
        }
        if self.term.is_some() {
            return;
        }
        let Some(fence) = lease::take(&sh).await else { return };
        let keeper = tokio::spawn(lease::keep(sh.clone(), fence.clone()));
        self.term = Some(Term { fence: fence.clone(), taken: tokio::time::Instant::now(), swept: false, keeper });
        let adopted: BTreeSet<RunId> = adopt_runs(&sh, &fence).await;
        if self.first_take {
            self.first_take = false;
            cleanup::at_start(&sh, &adopted).await;
        }
    }

    /// One pass of the steps of 4.7.
    pub(crate) async fn step(&mut self) {
        self.ensure_lease().await;
        self.log_rejected_rows();
        self.purge_inputs().await;
        let Some(term) = self.term.as_ref() else { return };
        let fence = term.fence.clone();
        let stops = self.read_stop_requests().await;
        self.claim(&fence, &stops).await;
        self.sweep(&fence).await;
    }

    /// 2.25: delete the sealed inputs that are past `expires_at`, at each poll period. A node with no lease also does it: the
    /// call needs no lease, and the rows of a run that no node takes would stay otherwise.
    async fn purge_inputs(&mut self) {
        let sh = self.sh.clone();
        let poll = sh.options.timing.poll;
        if self.last_purge.is_some_and(|at| at.elapsed() < poll) {
            return;
        }
        self.last_purge = Some(tokio::time::Instant::now());
        match sh.call("purge_inputs", || sh.runs().purge_inputs()).await {
            Some(Ok(_)) | None => {}
            Some(Err(e)) => sh.log().store_error("purge_inputs", &e),
        }
    }

    /// 4.7 step 1: read the Stop requests of the runs of this node and tell the supervisors.
    async fn read_stop_requests(&self) -> BTreeSet<RunId> {
        let sh = &self.sh;
        let ids = match sh.call("read_stop_requests", || sh.runs().read_stop_requests()).await {
            Some(Ok(ids)) => ids,
            Some(Err(e)) => {
                sh.log().store_error("read_stop_requests", &e);
                return BTreeSet::new();
            }
            None => return BTreeSet::new(),
        };
        let mut set = BTreeSet::new();
        for id in ids {
            // The event `run.cancel` comes from the route of the Stop (6.30): one line for one Stop.
            if let Some(active) = sh.active_run(&id)
                && !active.is_canceled()
            {
                active.request_cancel();
            }
            set.insert(id);
        }
        set
    }

    /// 4.7 steps 2 and 3: take each run with the status `starting` that has no member `node`, or that
    /// has this node id and no file `<run>/pid`, in the order of the run ids, and start it.
    async fn claim(&self, fence: &Fence, stops: &BTreeSet<RunId>) {
        let sh = &self.sh;
        if sh.is_stopping() {
            return;
        }
        let Some(list) = list_with_status(sh, RunStatus::Starting).await else { return };
        for run in list {
            if sh.is_stopping() {
                return;
            }
            let own = run.node.as_deref() == Some(sh.node_id.as_str());
            let free = run.node.is_none();
            let folders = RunFolders::of(&sh.settings, &run.id.to_string());
            if !(free || (own && !folders.run.join("pid").exists())) || sh.active_run(&run.id).is_some() {
                continue;
            }
            let active = Arc::new(ActiveRun::new(fence.clone()));
            if stops.contains(&run.id) {
                active.request_cancel();
            }
            match sh.active.lock() {
                Ok(mut map) => {
                    map.insert(run.id, active.clone());
                }
                Err(_) => continue,
            }
            tokio::spawn(supervise(sh.clone(), active, run, Start::Fresh));
        }
    }

    /// 4.32: after `runner.lease_ttl` plus `runner.cancel_grace` from the take, a run of another node ends
    /// `lost`.
    async fn sweep(&mut self, fence: &Fence) {
        let sh = self.sh.clone();
        let Some(term) = self.term.as_mut() else { return };
        if term.swept {
            return;
        }
        let grace = sh.lease_ttl().unwrap_or_default() + sh.settings.cancel_grace;
        if term.taken.elapsed() < grace {
            return;
        }
        if sweep_other_nodes(&sh, fence).await {
            term.swept = true;
        }
    }

    /// 2.21, 2.25: one log event for each row that the store dropped because of a wrong MAC.
    fn log_rejected_rows(&self) {
        let AnyRunStore::Postgres(store) = self.sh.stores.runs.as_ref() else { return };
        for row in store.take_rejected_rows() {
            match row {
                RejectedRow::LeaseSealKey { generation } => {
                    self.sh.log().emit(LogEvent::LeaseSealKeyRefused { generation });
                }
                RejectedRow::SignRequest { run, n } => self.sh.log().emit(LogEvent::RelayMacRefused { run, n }),
            }
        }
    }

    /// Wait for a wake, the poll period or the stop.
    pub(crate) async fn idle(&self) {
        let sh = &self.sh;
        tokio::select! {
            () = sh.stop.wait() => {}
            () = sh.wake.woken() => {}
            () = tokio::time::sleep(sh.options.timing.poll) => {}
        }
    }

    pub(crate) async fn run(mut self) {
        while !self.sh.is_stopping() {
            self.step().await;
            if self.sh.is_stopping() {
                break;
            }
            self.idle().await;
        }
        // The children stay alone (4.21). The lease goes back.
        self.term = None;
        lease::release(&self.sh).await;
    }
}
