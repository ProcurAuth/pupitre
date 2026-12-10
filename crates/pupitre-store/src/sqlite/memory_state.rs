// SPDX-License-Identifier: MIT OR Apache-2.0
//! The state of the profile `volume` that lives in the memory of the process: the seal key of the runner,
//! the marks of the Stop requests (2.22), and the clock of the store. The relay and the sealed inputs of
//! 2.25 are not here.
//!
//! The profile `volume` has no lease (2.21): the one process is the runner node. So there is no end time and
//! no other holder. The `generation` and the seal key still follow the rules of the lease, so the runner and the
//! server use the same calls in both profiles.

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use pupitre_core::ids::RunId;

use crate::types::{Fence, LeaseOutcome, SealKey, StoreError};

/// The most run ids that the store keeps for `take_skipped_runs`.
const MAX_SKIPPED: usize = 64;

/// The clock of the store: the system clock, and a move that a test adds (2.31).
#[derive(Debug, Default)]
pub struct Clock {
    moved_us: AtomicU64,
}

impl Clock {
    /// The time in microseconds since the Unix epoch (2.18).
    pub fn now_micros(&self) -> i64 {
        let system = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros());
        let total = system.saturating_add(u128::from(self.moved_us.load(Ordering::Relaxed)));
        i64::try_from(total).unwrap_or(i64::MAX)
    }

    /// Move the clock forward. Only a test calls it.
    #[cfg(any(test, feature = "conformance"))]
    pub fn advance(&self, by: std::time::Duration) {
        let us = u64::try_from(by.as_micros()).unwrap_or(u64::MAX);
        self.moved_us.fetch_add(us, Ordering::Relaxed);
    }
}

/// The lease of the one process: the holder, the `generation` and the seal key.
#[derive(Debug, Default)]
struct Lease {
    generation: u64,
    holder: Option<String>,
    seal: Option<SealKey>,
}

/// The memory of the process (2.22, 2.21).
#[derive(Debug, Default)]
pub struct Memory {
    lease: Mutex<Lease>,
    stops: Mutex<BTreeSet<RunId>>,
    skipped: Mutex<Vec<RunId>>,
}

fn poisoned() -> StoreError {
    StoreError::Unavailable("the memory of the store failed in another call".to_string())
}

impl Memory {
    /// Take the lease. Each call makes `generation` grow by 1 and keeps the seal key (2.21). The profile `volume`
    /// has no other holder and no end time, so the call always gives the lease.
    pub fn acquire(&self, holder: &str, seal: &SealKey) -> Result<LeaseOutcome, StoreError> {
        let mut lease = self.lease.lock().map_err(|_| poisoned())?;
        lease.generation = lease.generation.saturating_add(1);
        lease.holder = Some(holder.to_string());
        lease.seal = Some(seal.clone());
        Ok(LeaseOutcome::Acquired { generation: lease.generation })
    }

    /// Check that the holder and the generation are the lease. Else the answer is `Lost` (2.21).
    pub fn renew(&self, holder: &str, generation: u64) -> Result<(), StoreError> {
        let lease = self.lease.lock().map_err(|_| poisoned())?;
        if lease.holder.as_deref() == Some(holder) && lease.generation == generation {
            Ok(())
        } else {
            Err(StoreError::Lost)
        }
    }

    /// Remove the lease when the holder and the generation are the same. The `generation` counter stays.
    pub fn release(&self, holder: &str, generation: u64) -> Result<(), StoreError> {
        let mut lease = self.lease.lock().map_err(|_| poisoned())?;
        if lease.holder.as_deref() == Some(holder) && lease.generation == generation {
            lease.holder = None;
            lease.seal = None;
        }
        Ok(())
    }

    /// The seal key of the lease, or `None` when nobody holds it.
    pub fn seal_key(&self) -> Result<Option<SealKey>, StoreError> {
        Ok(self.lease.lock().map_err(|_| poisoned())?.seal.clone())
    }

    /// Check a fence against the lease (2.21). The profile `volume` passes `None` and is never checked. A fence
    /// that does not name the lease gives `Lost`.
    pub fn check_fence(&self, fence: Option<&Fence>) -> Result<(), StoreError> {
        match fence {
            None => Ok(()),
            Some(f) => self.renew(&f.holder, f.generation),
        }
    }

    /// Add a Stop mark. `true` for a new mark, `false` when the run has one (2.22).
    pub fn mark_stop(&self, id: RunId) -> Result<bool, StoreError> {
        Ok(self.stops.lock().map_err(|_| poisoned())?.insert(id))
    }

    /// The runs that have a Stop mark, in the order of the ids.
    pub fn stops(&self) -> Result<Vec<RunId>, StoreError> {
        Ok(self.stops.lock().map_err(|_| poisoned())?.iter().copied().collect())
    }

    /// Remove the Stop mark of a run that is final or removed.
    pub fn clear_stop(&self, id: &RunId) {
        if let Ok(mut stops) = self.stops.lock() {
            stops.remove(id);
        }
    }

    /// Note the ids of runs that `list_runs` left out because their columns are not their record (2.22).
    pub fn note_skipped(&self, ids: impl IntoIterator<Item = RunId>) {
        if let Ok(mut skipped) = self.skipped.lock() {
            for id in ids {
                if skipped.len() < MAX_SKIPPED && !skipped.contains(&id) {
                    skipped.push(id);
                }
            }
        }
    }

    /// Give and forget the noted ids.
    pub fn take_skipped(&self) -> Vec<RunId> {
        self.skipped.lock().map(|mut s| std::mem::take(&mut *s)).unwrap_or_default()
    }
}
