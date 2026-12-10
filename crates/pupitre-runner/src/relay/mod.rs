// SPDX-License-Identifier: MIT OR Apache-2.0
//! The relay between the runner node and the page (4.24). The relay carries the sign requests of
//! a run to the page and the signatures back.
//!
//! The store already holds the relay in both profiles (2.25). The profile `volume` keeps the rows
//! in the memory of the process, and the profile `postgres` keeps them in the table
//! `sign_requests`, each row with a MAC. So there is one relay: [`Relay`] calls the methods of the
//! store, and the runner node and the signer route use the same type.
//!
//! | File | Content |
//! | --- | --- |
//! | `mod.rs` | [`Relay`]: the calls of the store, and the state of the relay |
//! | `node.rs` | The task of the runner node: the counter `n`, the states and the loss of the page |
//! | `kex.rs` | The rule of 4.22 for the method of each host |

use std::sync::Arc;
use std::time::Duration;

use pupitre_core::ids::RunId;
use pupitre_store::StoreError;
use pupitre_store::store::{AnyRunStore, RunStore};
use pupitre_store::types::{Fence, SignReply, SignRequestRow};

pub mod kex;
pub mod node;

pub use crate::signer::protocol::RelayState;

/// The relay is `attached` when the last poll of the page is less than this old (4.24).
pub const ATTACHED_WITHIN: Duration = Duration::from_secs(40);

/// The page and the runner node poll the rows of the relay at this period (4.24).
pub const POLL_PERIOD: Duration = Duration::from_millis(200);

/// The most open requests that one answer of the signer route gives (the store holds 200 at most).
pub const MAX_REQUESTS_PER_ANSWER: usize = 200;

/// The relay of a run in the store of the profile that the configuration selects (2.25, 4.24).
#[derive(Debug, Clone)]
pub struct Relay {
    store: Arc<AnyRunStore>,
}

impl Relay {
    /// A relay on the run store.
    pub fn new(store: Arc<AnyRunStore>) -> Relay {
        Relay { store }
    }

    /// The store that holds the rows.
    pub fn store(&self) -> &AnyRunStore {
        &self.store
    }

    /// Add a sign request of a run. The deadline is `ttl` after the call. The write is fenced when
    /// the caller holds a lease (2.21). The store refuses more than 200 open requests, and the signer
    /// refuses more than 2 x `runner.forks` before (4.24).
    pub async fn put_request(
        &self,
        run: &RunId,
        request: &SignRequestRow,
        ttl: Duration,
        fence: Option<&Fence>,
    ) -> Result<(), StoreError> {
        self.store.put_sign_request(run, request, ttl, fence).await
    }

    /// Read the open request of the run with the lowest `n` above `after`, or `None`. A request that
    /// has a reply is not open.
    pub async fn next_request(&self, run: &RunId, after: u64) -> Result<Option<SignRequestRow>, StoreError> {
        self.store.next_sign_request(run, after).await
    }

    /// Read the open requests above `after` in rising `n`, at most [`MAX_REQUESTS_PER_ANSWER`].
    pub async fn open_requests(&self, run: &RunId, after: u64) -> Result<Vec<SignRequestRow>, StoreError> {
        let mut rows = Vec::new();
        let mut last = after;
        while rows.len() < MAX_REQUESTS_PER_ANSWER {
            match self.next_request(run, last).await? {
                Some(row) => {
                    last = row.n;
                    rows.push(row);
                }
                None => break,
            }
        }
        Ok(rows)
    }

    /// Write the reply of the page to a request (5.22).
    pub async fn put_reply(&self, run: &RunId, n: u64, reply: &SignReply) -> Result<(), StoreError> {
        self.store.put_sign_reply(run, n, reply).await
    }

    /// Give the reply to a request to the runner node one time, or `None` (4.24).
    pub async fn take_reply(&self, run: &RunId, n: u64) -> Result<Option<SignReply>, StoreError> {
        self.store.take_sign_reply(run, n).await
    }

    /// Write the time of a poll of the page (5.22).
    pub async fn mark_poll(&self, run: &RunId) -> Result<(), StoreError> {
        self.store.mark_relay_poll(run).await
    }

    /// The state of the relay: `attached` when the last poll is less than 40 s old, else
    /// `detached` (4.24). The state `done` is for a run that ended: the caller gives `ended`.
    pub async fn state(&self, run: &RunId, ended: bool) -> Result<RelayState, StoreError> {
        if ended {
            return Ok(RelayState::Done);
        }
        Ok(match self.store.read_relay_poll(run).await? {
            Some(age) if age < ATTACHED_WITHIN => RelayState::Attached,
            _ => RelayState::Detached,
        })
    }
}
