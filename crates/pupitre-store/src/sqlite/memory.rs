// SPDX-License-Identifier: MIT OR Apache-2.0
//! The sealed inputs and the relay of the profile `volume` (2.25, 4.9, 4.24). The data lives in the memory of
//! the one process. It never reaches SQLite, and a restart loses it.
//!
//! The memory has three parts. Each part has a cap, because the spec gives the memory no other bound:
//!
//! - The sealed inputs: one blob for each run that waits for its start. The profile `volume` has no
//!   `runner.input_ttl` (6.12, C10). So a blob has no end time. It stays until the runner node takes it or
//!   deletes it, or until the run ends.
//! - The sign requests: at most `MAX_OPEN_SIGN_REQUESTS` for each run. Each request has the deadline that
//!   `put_sign_request` gives. The reply waits in the slot of its request.
//! - The time of the last poll of the signer route for each run.
//!
//! The clock of the store gives each time, so a test can move it. A row that is past its deadline is never read.
//! A call removes the rows of the run that it names when it finds them past the deadline.
//!
//! A sign request in memory has no MAC: no other writer can reach the memory (2.25). So the memory has no row
//! with a wrong MAC.
//!
//! Only a live run has a relay. A call for a run that the store does not hold gives `NotFound`. The end of a run
//! calls `end_run`, which deletes all rows of the run. Each call that makes a row holds the lock of the memory
//! while it reads the status of the run. So no row of a run lives on after `end_run`.

use std::collections::BTreeMap;
use std::ops::Bound;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use pupitre_core::ids::RunId;
use pupitre_core::run::RunStatus;
use rusqlite::{OptionalExtension, params};

use super::db::Db;
use super::schema::db_error;
use crate::types::{SealedInput, SignReply, SignRequestRow, StoreError};

/// The bytes of one sealed blob at most. The blob holds one vault password (11.11).
pub const MAX_SEALED_BYTES: usize = 8192;
/// The bytes of the key id of a sealed blob at most: the SHA-256 of the seal public key as 64 hexadecimal
/// characters (2.20, 4.7).
pub const MAX_KEY_ID_BYTES: usize = 64;
/// The sealed inputs that the memory holds at most. `runner.max_parallel` is 64 at most (6.12), and a run
/// that ends gives its blob back. The cap is twice this value, for the calls that run at the same time.
pub const MAX_INPUT_ROWS: usize = 128;
/// The runs that have a relay at the same time, at most. The value is the cap of the sealed inputs.
pub const MAX_RELAY_RUNS: usize = 128;
/// The sign requests of one run that the memory holds at most: 2 x the largest value of `runner.forks`
/// (6.12). The store has no access to the value of the configuration, and the signer already refuses
/// the requests above 2 x `runner.forks` (4.24).
pub const MAX_OPEN_SIGN_REQUESTS: usize = 200;
/// The bytes of the data of one sign request at most: the cap of the column of 2.20.
pub const MAX_SIGN_DATA_BYTES: usize = 8192;
/// The bytes of one signature at most (2.25).
pub const MAX_SIGNATURE_BYTES: usize = 4096;

/// The relay of one sign request: the row, the deadline, and the reply when the page wrote it.
#[derive(Debug)]
struct Slot {
    row: SignRequestRow,
    expires_at: i64,
    reply: Option<SignReply>,
}

/// The relay of one run.
#[derive(Debug, Default)]
struct RunRelay {
    polled_at: Option<i64>,
    requests: BTreeMap<u64, Slot>,
}

impl RunRelay {
    /// Remove the requests that are past their deadline.
    fn purge(&mut self, now: i64) {
        self.requests.retain(|_, slot| slot.expires_at > now);
    }

    fn is_empty(&self) -> bool {
        self.polled_at.is_none() && self.requests.is_empty()
    }
}

#[derive(Debug, Default)]
struct State {
    inputs: BTreeMap<RunId, SealedInput>,
    runs: BTreeMap<RunId, RunRelay>,
}

/// The sealed inputs and the relay of the process (2.25).
#[derive(Debug, Default)]
pub struct Relay {
    state: Mutex<State>,
}

fn lock(mutex: &Mutex<State>) -> Result<MutexGuard<'_, State>, StoreError> {
    mutex.lock().map_err(|_| StoreError::Unavailable("the relay of the store failed in another call".to_string()))
}

/// The status of a run, or `None` when the store does not hold it.
fn status_of(db: &Db, id: &RunId) -> Result<Option<RunStatus>, StoreError> {
    let text: Option<String> = db.read(|conn| {
        conn.prepare_cached("SELECT status FROM runs WHERE id = ?1")
            .map_err(|e| db_error(&e))?
            .query_row(params![id.to_string()], |r| r.get(0))
            .optional()
            .map_err(|e| db_error(&e))
    })?;
    match text {
        None => Ok(None),
        Some(t) => RunStatus::from_name(&t)
            .map(Some)
            .ok_or_else(|| StoreError::Corrupt(format!("runs.status of the run {id}: {t} is not a status"))),
    }
}

/// The status of a run that must be live for a write of the relay. A run that is not in the store gives
/// `NotFound`. A run that ended gives `Conflict`.
fn require_live(db: &Db, id: &RunId) -> Result<(), StoreError> {
    match status_of(db, id)? {
        None => Err(StoreError::NotFound),
        Some(status) if status.is_live() => Ok(()),
        Some(_) => Err(StoreError::Conflict { current: None }),
    }
}

/// The deadline of a request: now plus the time to live, in microseconds. The sum never wraps.
fn deadline(now: i64, ttl: Duration) -> i64 {
    now.saturating_add(i64::try_from(ttl.as_micros()).unwrap_or(i64::MAX))
}

impl Relay {
    /// Keep the sealed inputs of a run in memory (2.25). Call it before the run is visible, so no reader sees
    /// the run with no inputs. A run that has inputs gives `AlreadyExists`. A blob over the cap gives
    /// `LimitExceeded`.
    pub fn add_inputs(&self, id: &RunId, inputs: &SealedInput) -> Result<(), StoreError> {
        if inputs.sealed.is_empty() || inputs.key_id.is_empty() {
            return Err(StoreError::Corrupt("sealed inputs: the key id and the blob must not be empty".to_string()));
        }
        if inputs.sealed.len() > MAX_SEALED_BYTES {
            return Err(StoreError::LimitExceeded { limit: "sealed input bytes", max: MAX_SEALED_BYTES as u64 });
        }
        if inputs.key_id.len() > MAX_KEY_ID_BYTES {
            return Err(StoreError::LimitExceeded { limit: "sealed input key id bytes", max: MAX_KEY_ID_BYTES as u64 });
        }
        let mut state = lock(&self.state)?;
        if state.inputs.contains_key(id) {
            return Err(StoreError::AlreadyExists);
        }
        if state.inputs.len() >= MAX_INPUT_ROWS {
            return Err(StoreError::LimitExceeded { limit: "sealed inputs in memory", max: MAX_INPUT_ROWS as u64 });
        }
        state.inputs.insert(*id, inputs.clone());
        Ok(())
    }

    /// Delete the sealed inputs of a run. The call is silent when the run has none.
    pub fn delete_inputs(&self, id: &RunId) -> Result<(), StoreError> {
        lock(&self.state)?.inputs.remove(id);
        Ok(())
    }

    /// Give the sealed inputs of a run and delete them (2.25, 4.9). A second call gives `None`.
    pub fn take_inputs(&self, id: &RunId) -> Result<Option<SealedInput>, StoreError> {
        Ok(lock(&self.state)?.inputs.remove(id))
    }

    /// Delete all rows of a run: the sealed inputs, the sign requests and the time of the last poll. The status
    /// change of the run to a final status calls it (2.25).
    pub fn end_run(&self, id: &RunId) {
        if let Ok(mut state) = self.state.lock() {
            state.inputs.remove(id);
            state.runs.remove(id);
        }
    }

    /// The count of runs that have a relay. A test reads it.
    #[cfg(any(test, feature = "conformance"))]
    pub fn relay_runs(&self) -> usize {
        self.state.lock().map_or(0, |s| s.runs.len())
    }

    /// The count of sealed inputs. A test reads it.
    #[cfg(any(test, feature = "conformance"))]
    pub fn input_rows(&self) -> usize {
        self.state.lock().map_or(0, |s| s.inputs.len())
    }

    /// Give the relay of a live run. The state must be locked. The cap of the runs applies to a new relay.
    fn run_relay<'a>(state: &'a mut State, id: &RunId) -> Result<&'a mut RunRelay, StoreError> {
        if !state.runs.contains_key(id) && state.runs.len() >= MAX_RELAY_RUNS {
            return Err(StoreError::LimitExceeded { limit: "relays in memory", max: MAX_RELAY_RUNS as u64 });
        }
        Ok(state.runs.entry(*id).or_default())
    }

    /// Insert a sign request with the deadline `now + ttl` (2.25). A run that is not in the store gives
    /// `NotFound`. A run that ended gives `Conflict`. A number that exists gives `Conflict`. The run holds at
    /// most `MAX_OPEN_SIGN_REQUESTS` requests. Above this cap the call gives `LimitExceeded`.
    pub fn put_sign_request(
        &self,
        db: &Db,
        now: i64,
        id: &RunId,
        request: &SignRequestRow,
        ttl: Duration,
    ) -> Result<(), StoreError> {
        if request.data.len() > MAX_SIGN_DATA_BYTES {
            return Err(StoreError::LimitExceeded {
                limit: "sign request data bytes",
                max: MAX_SIGN_DATA_BYTES as u64,
            });
        }
        let mut state = lock(&self.state)?;
        require_live(db, id)?;
        let relay = Self::run_relay(&mut state, id)?;
        relay.purge(now);
        if relay.requests.contains_key(&request.n) {
            return Err(StoreError::Conflict { current: None });
        }
        if relay.requests.len() >= MAX_OPEN_SIGN_REQUESTS {
            return Err(StoreError::LimitExceeded { limit: "open sign requests", max: MAX_OPEN_SIGN_REQUESTS as u64 });
        }
        relay.requests.insert(request.n, Slot { row: request.clone(), expires_at: deadline(now, ttl), reply: None });
        Ok(())
    }

    /// Give the request with the lowest `n` above `after` that has no reply and is not past its deadline.
    pub fn next_sign_request(&self, now: i64, id: &RunId, after: u64) -> Result<Option<SignRequestRow>, StoreError> {
        let mut state = lock(&self.state)?;
        let Some(relay) = state.runs.get_mut(id) else {
            return Ok(None);
        };
        relay.purge(now);
        let next = relay
            .requests
            .range((Bound::Excluded(after), Bound::Unbounded))
            .find(|(_, slot)| slot.reply.is_none())
            .map(|(_, slot)| slot.row.clone());
        if relay.is_empty() {
            state.runs.remove(id);
        }
        Ok(next)
    }

    /// Write the reply of the page to a request. A request that is absent or past its deadline gives
    /// `NotFound`. The same reply a second time is silent. Another reply gives `Conflict`, and the first reply
    /// stays. A signature of more than `MAX_SIGNATURE_BYTES` bytes gives `LimitExceeded`.
    pub fn put_sign_reply(&self, now: i64, id: &RunId, n: u64, reply: &SignReply) -> Result<(), StoreError> {
        if let SignReply::Signature(bytes) = reply {
            if bytes.is_empty() {
                return Err(StoreError::Corrupt("sign reply: the signature is empty".to_string()));
            }
            if bytes.len() > MAX_SIGNATURE_BYTES {
                return Err(StoreError::LimitExceeded { limit: "signature bytes", max: MAX_SIGNATURE_BYTES as u64 });
            }
        }
        let mut state = lock(&self.state)?;
        let Some(relay) = state.runs.get_mut(id) else {
            return Err(StoreError::NotFound);
        };
        relay.purge(now);
        let result = match relay.requests.get_mut(&n) {
            None => Err(StoreError::NotFound),
            Some(slot) => match &slot.reply {
                None => {
                    slot.reply = Some(reply.clone());
                    Ok(())
                }
                Some(first) if first == reply => Ok(()),
                Some(_) => Err(StoreError::Conflict { current: None }),
            },
        };
        if relay.is_empty() {
            state.runs.remove(id);
        }
        result
    }

    /// Give the reply of a request and delete the request. A second call gives `None`. A request with no
    /// reply, or past its deadline, gives `None`.
    pub fn take_sign_reply(&self, now: i64, id: &RunId, n: u64) -> Result<Option<SignReply>, StoreError> {
        let mut state = lock(&self.state)?;
        let Some(relay) = state.runs.get_mut(id) else {
            return Ok(None);
        };
        relay.purge(now);
        let reply = match relay.requests.get(&n) {
            Some(slot) if slot.reply.is_some() => relay.requests.remove(&n).and_then(|slot| slot.reply),
            _ => None,
        };
        if relay.is_empty() {
            state.runs.remove(id);
        }
        Ok(reply)
    }

    /// Write the time of a poll of the signer route (2.25). A run that is not in the store gives `NotFound`. A
    /// run that ended keeps no time: the call does nothing.
    pub fn mark_relay_poll(&self, db: &Db, now: i64, id: &RunId) -> Result<(), StoreError> {
        let mut state = lock(&self.state)?;
        match status_of(db, id)? {
            None => Err(StoreError::NotFound),
            Some(status) if status.is_final() => Ok(()),
            Some(_) => {
                Self::run_relay(&mut state, id)?.polled_at = Some(now);
                Ok(())
            }
        }
    }

    /// Give the age of the last poll, or `None` when no poll came (2.25, 4.24).
    pub fn read_relay_poll(&self, now: i64, id: &RunId) -> Result<Option<Duration>, StoreError> {
        let state = lock(&self.state)?;
        Ok(state
            .runs
            .get(id)
            .and_then(|relay| relay.polled_at)
            .map(|at| Duration::from_micros(u64::try_from(now.saturating_sub(at)).unwrap_or(0))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2.25: in the profile `volume`, the memory has the caps of the columns of 2.20: 8192 bytes for the data of
    /// a sign request and 64 bytes for a key id.
    #[test]
    fn p2_25_the_caps_of_the_memory_are_the_caps_of_the_columns() {
        assert_eq!(MAX_SIGN_DATA_BYTES, 8192);
        assert_eq!(MAX_KEY_ID_BYTES, 64);
        assert_eq!(MAX_SEALED_BYTES, 8192);
        assert_eq!(MAX_SIGNATURE_BYTES, 4096);
    }
}
