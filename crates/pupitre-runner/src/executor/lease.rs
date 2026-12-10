// SPDX-License-Identifier: MIT OR Apache-2.0
//! The runner lease (4.7, 2.21): the take, the renew at `runner.lease_ttl / 3`, and the loss.
//!
//! The profile `volume` has no end time. The store holds the lease in memory, and the take at start
//! is the only step. The profile `postgres` renews. A renew that the store refuses with `Lost` or
//! `Conflict`, or that fails for `runner.lease_ttl`, ends the term: each child stops (4.29) and the
//! loop goes back to polling the lease.

use std::sync::Arc;
use std::time::Duration;

use pupitre_core::log_event::LogEvent;
use pupitre_store::store::RunStore;
use pupitre_store::types::{Fence, LeaseOutcome, StoreError};
use tokio::time::Instant;

use super::parts::RunParts;
use super::shared::{Lease, Shared};
use crate::process::ProcessControl;

/// The time to live that the store gets when `runner.lease_ttl` is absent. The memory lease of the
/// profile `volume` has no end time, so the store does not use it.
const NO_TTL: Duration = Duration::from_secs(30);

/// Take the lease. The node makes its seal key before the take (4.7). The answer is the fence of
/// the new term, or `None` when another node holds the lease or the store did not answer.
pub(crate) async fn take<P: ProcessControl, X: RunParts>(sh: &Shared<P, X>) -> Option<Fence> {
    let key = sh.parts.new_seal_key();
    let ttl = sh.lease_ttl().unwrap_or(NO_TTL);
    match sh.runs().acquire_lease(&sh.node_id, ttl, &key).await {
        Ok(LeaseOutcome::Acquired { generation }) => {
            let now = Instant::now();
            let fence = Fence { holder: sh.node_id.clone(), generation };
            if let Ok(mut slot) = sh.lease.lock() {
                *slot = Some(Lease { fence: fence.clone(), last_ok: now });
            }
            if let Ok(mut id) = sh.seal_key_id.lock() {
                *id = Some(key.key_id.clone());
            }
            // 6.30: the profile `volume` has no lease time. Its memory lease is no event.
            if sh.lease_ttl().is_some() {
                sh.log().emit(LogEvent::RunnerLeaseTaken { generation });
            }
            sh.log().emit(LogEvent::RunnerSealKey { seal_key_id: key.key_id });
            Some(fence)
        }
        Ok(LeaseOutcome::Held { .. }) => None,
        Err(e) => {
            sh.log().store_error("acquire_lease", &e);
            None
        }
    }
}

/// End the term: forget the lease, stop each child at once, and tell the loop (4.7). The children
/// of the term write no more to the store.
pub(crate) fn lose<P: ProcessControl, X: RunParts>(sh: &Shared<P, X>, generation: u64) {
    let held = match sh.lease.lock() {
        Ok(mut slot) => match slot.as_ref() {
            Some(l) if l.fence.generation == generation => slot.take().is_some(),
            _ => false,
        },
        Err(_) => false,
    };
    if !held {
        return;
    }
    for (_, active) in sh.active_runs() {
        active.mark_lost();
    }
    sh.log().emit(LogEvent::RunnerLeaseLost { generation });
    sh.wake.wake();
}

/// The task that renews the lease. It ends when the term ends or the node stops.
pub(crate) async fn keep<P: ProcessControl, X: RunParts>(sh: Arc<Shared<P, X>>, fence: Fence) {
    let Some(ttl) = sh.lease_ttl() else { return };
    let every = ttl / 3;
    loop {
        tokio::select! {
            () = sh.stop.wait() => return,
            () = tokio::time::sleep(every) => {}
        }
        if sh.is_stopping() {
            return;
        }
        let call = sh.runs().renew_lease(&fence.holder, fence.generation, ttl);
        let result = match tokio::time::timeout(every, call).await {
            Ok(result) => result,
            Err(_) => Err(StoreError::Unavailable("the renew did not answer in time".to_string())),
        };
        match result {
            Ok(()) => {
                if let Ok(mut slot) = sh.lease.lock() {
                    match slot.as_mut() {
                        Some(l) if l.fence.generation == fence.generation => l.last_ok = Instant::now(),
                        _ => return,
                    }
                }
            }
            Err(StoreError::Lost | StoreError::Conflict { .. } | StoreError::NotFound) => {
                lose(&sh, fence.generation);
                return;
            }
            Err(e) => {
                sh.log().store_error("renew_lease", &e);
                let last_ok = sh.current_lease().map(|l| l.last_ok);
                match last_ok {
                    // 4.7: a renew that fails for `runner.lease_ttl` ends the term.
                    Some(t) if t.elapsed() >= ttl => {
                        lose(&sh, fence.generation);
                        return;
                    }
                    Some(_) => {}
                    None => return,
                }
            }
        }
    }
}

/// Give the lease back at the stop of the node. The row stays and the generation never goes back
/// (2.21). A failure is only logged: the lease ends by its time.
pub(crate) async fn release<P: ProcessControl, X: RunParts>(sh: &Shared<P, X>) {
    let taken = sh.lease.lock().ok().and_then(|mut slot| slot.take());
    if let Some(lease) = taken
        && let Err(e) = sh.runs().release_lease(&lease.fence.holder, lease.fence.generation).await
    {
        sh.log().store_error("release_lease", &e);
    }
}
