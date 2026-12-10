// SPDX-License-Identifier: MIT OR Apache-2.0
//! The `RunStore` of the profile `volume`: the SQLite file (2.18) and the memory of the process (2.21, 2.22, 2.25).
//!
//! The runs, the output and the events, the manifests, the plans and the outlines are in `runs.rs`, `output.rs`
//! and `blobs.rs`. The memory of `memory_state.rs` holds the seal key of the runner and the Stop marks. The stored
//! keys are in `keys.rs`. The sealed inputs and the relay are in `memory.rs`.
//!
//! Each call runs on the blocking pool of the runtime. A call holds the writer connection for the time of one
//! transaction, so the calls of one process write in turn.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pupitre_core::folder::model::StoredKeyName;
use pupitre_core::ids::RunId;
use pupitre_core::run::{RunRecord, RunStatus};
use pupitre_core::time::UtcMillis;

use crate::mac::{DerivedKeys, SecretKey};
use crate::store::RunStore;
use crate::types::{
    EventLine, Fence, Holds, HostLocks, KeyPolicy, LeaseOutcome, NewStoredKey, OutputChunk, RunFilter, SealKey,
    SealedInput, SignReply, SignRequestRow, StoreError, StoredKey, StoredKeyInfo,
};

mod blobs;
mod db;
mod keys;
mod memory;
mod memory_state;
mod output;
mod runs;
mod schema;

use blobs::Kind;
use db::Db;
use memory::Relay;
use memory_state::{Clock, Memory};

pub use keys::{MAX_BLOB_BYTES, MAX_FINGERPRINT_CHARS, MAX_PUBLIC_KEY_CHARS};
pub use memory::{
    MAX_INPUT_ROWS, MAX_KEY_ID_BYTES, MAX_OPEN_SIGN_REQUESTS, MAX_RELAY_RUNS, MAX_SEALED_BYTES, MAX_SIGN_DATA_BYTES,
    MAX_SIGNATURE_BYTES,
};
pub use schema::{APPLICATION_ID, STORE_SCHEMA};

/// The settings of the store of the profile `volume`: the keys of the block `storage.sqlite` (6.10) and
/// `storage.secret_key` (2.27). The configuration reader checks the ranges. The store checks the file.
#[derive(Debug, Clone)]
pub struct SqliteSettings {
    /// `storage.sqlite.path`: the SQLite file. The folder of the file must exist (2.18).
    pub path: PathBuf,
    /// `storage.sqlite.max_bytes`: the size at which `create_run` gives `store_over_limit` (2.18).
    pub max_bytes: u64,
    /// `storage.secret_key` (2.27).
    pub secret_key: SecretKey,
}

/// The parts of the open store.
#[derive(Debug)]
struct Inner {
    path: PathBuf,
    db: Db,
    keys: DerivedKeys,
    memory: Memory,
    relay: Relay,
    clock: Clock,
}

/// The run state of the profile `volume`.
#[derive(Debug, Clone)]
pub struct SqliteRunStore {
    inner: Arc<Inner>,
}

impl SqliteRunStore {
    /// Open the store. The file gets the mode 0600 when it is new. An empty file gets the base schema (2.28). A
    /// store of another schema, a file with another `application_id`, and a key that does not match the key
    /// check stop the open (2.27, 2.28). The call blocks, so the start of the program calls it before the
    /// server runs.
    pub fn open(settings: &SqliteSettings) -> Result<SqliteRunStore, StoreError> {
        let keys = DerivedKeys::derive(&settings.secret_key);
        let db = Db::open(&settings.path, settings.max_bytes, &keys)?;
        Ok(SqliteRunStore {
            inner: Arc::new(Inner {
                path: settings.path.clone(),
                db,
                keys,
                memory: Memory::default(),
                relay: Relay::default(),
                clock: Clock::default(),
            }),
        })
    }

    /// The path of the SQLite file.
    pub fn path(&self) -> &Path {
        &self.inner.path
    }

    /// The three keys that come from `storage.secret_key` (2.27). The server needs the cursor key, and the
    /// runner node needs the run key to check a record.
    pub fn keys(&self) -> &DerivedKeys {
        &self.inner.keys
    }

    /// Give the ids of the runs that `list_runs` left out since the last call, because their columns are not
    /// their record (2.22). The caller writes one log event for each. The store holds at most 64 ids.
    pub fn take_skipped_runs(&self) -> Vec<RunId> {
        self.inner.memory.take_skipped()
    }

    /// Move the clock of the store forward (2.31). Only the tests use it.
    #[cfg(any(test, feature = "conformance"))]
    pub fn advance_clock(&self, by: Duration) {
        self.inner.clock.advance(by);
    }

    /// The count of sealed inputs and the count of relays that the memory holds (2.25). Only the tests use it.
    #[cfg(any(test, feature = "conformance"))]
    pub fn memory_rows(&self) -> (usize, usize) {
        (self.inner.relay.input_rows(), self.inner.relay.relay_runs())
    }

    async fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Inner) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, StoreError> {
        let inner = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || f(&inner))
            .await
            .map_err(|_| StoreError::Unavailable("a call of the store did not finish".to_string()))?
    }
}

impl RunStore for SqliteRunStore {
    async fn create_run(
        &self,
        record: &RunRecord,
        holds: &Holds,
        inputs: Option<&SealedInput>,
    ) -> Result<(), StoreError> {
        let (record, holds, inputs) = (record.clone(), holds.clone(), inputs.cloned());
        self.run(move |s| {
            // The inputs go to the memory before the run is visible: no reader sees the run with no inputs (2.25).
            // A call that fails takes them out again. A call that finds inputs of this run does not touch them.
            if let Some(inputs) = &inputs {
                s.relay.add_inputs(&record.id, inputs)?;
            }
            let created = runs::create_run(&s.db, &s.keys, &record, &holds);
            if created.is_err() && inputs.is_some() {
                let _ = s.relay.delete_inputs(&record.id);
            }
            created
        })
        .await
    }

    async fn get_run(&self, id: &RunId) -> Result<RunRecord, StoreError> {
        let id = *id;
        self.run(move |s| runs::get_run(&s.db, &id)).await
    }

    async fn list_runs(&self, filter: &RunFilter) -> Result<Vec<RunRecord>, StoreError> {
        let filter = filter.clone();
        self.run(move |s| {
            let (records, skipped) = runs::list_runs(&s.db, &filter)?;
            s.memory.note_skipped(skipped);
            Ok(records)
        })
        .await
    }

    async fn update_run(
        &self,
        expected: RunStatus,
        record: &RunRecord,
        fence: Option<&Fence>,
    ) -> Result<RunRecord, StoreError> {
        let (record, fence) = (record.clone(), fence.cloned());
        self.run(move |s| {
            let stored = runs::update_run(&s.db, &s.keys, &s.memory, expected, &record, fence.as_ref())?;
            // A run that ended loses its sealed inputs and its relay (2.25).
            if stored.status.is_final() {
                s.relay.end_run(&stored.id);
            }
            Ok(stored)
        })
        .await
    }

    async fn prune_runs(&self, keep: u32) -> Result<u64, StoreError> {
        self.run(move |s| runs::prune_runs(&s.db, &s.memory, keep)).await
    }

    async fn request_stop(&self, id: &RunId) -> Result<bool, StoreError> {
        let id = *id;
        self.run(move |s| runs::request_stop(&s.db, &s.memory, &id)).await
    }

    async fn read_stop_requests(&self) -> Result<Vec<RunId>, StoreError> {
        self.run(move |s| runs::read_stop_requests(&s.db, &s.memory)).await
    }

    async fn list_run_hosts(&self, id: &RunId) -> Result<Vec<HostLocks>, StoreError> {
        let id = *id;
        self.run(move |s| runs::list_run_hosts(&s.db, &id)).await
    }

    async fn put_manifest(&self, id: &RunId, manifest: &[u8], fence: Option<&Fence>) -> Result<(), StoreError> {
        let (id, manifest, fence) = (*id, manifest.to_vec(), fence.cloned());
        self.run(move |s| blobs::put(&s.db, &s.memory, Kind::Manifest, &id, &manifest, fence.as_ref())).await
    }

    async fn get_manifest(&self, id: &RunId) -> Result<Vec<u8>, StoreError> {
        let id = *id;
        self.run(move |s| blobs::get(&s.db, Kind::Manifest, &id)).await
    }

    async fn append_output(
        &self,
        id: &RunId,
        offset: u64,
        bytes: &[u8],
        fence: Option<&Fence>,
    ) -> Result<u64, StoreError> {
        let (id, bytes, fence) = (*id, bytes.to_vec(), fence.cloned());
        self.run(move |s| output::append_output(&s.db, &s.memory, &id, offset, &bytes, fence.as_ref())).await
    }

    async fn read_output(&self, id: &RunId, offset: u64, max: u32) -> Result<OutputChunk, StoreError> {
        let id = *id;
        self.run(move |s| output::read_output(&s.db, &id, offset, max)).await
    }

    async fn append_events(
        &self,
        id: &RunId,
        first_seq: u64,
        lines: &[Vec<u8>],
        fence: Option<&Fence>,
    ) -> Result<(), StoreError> {
        let (id, lines, fence) = (*id, lines.to_vec(), fence.cloned());
        self.run(move |s| output::append_events(&s.db, &s.memory, &id, first_seq, &lines, fence.as_ref())).await
    }

    async fn read_events(&self, id: &RunId, after: u64, limit: u32) -> Result<Vec<EventLine>, StoreError> {
        let id = *id;
        self.run(move |s| output::read_events(&s.db, &id, after, limit)).await
    }

    async fn put_plan(&self, id: &RunId, plan: &[u8], fence: Option<&Fence>) -> Result<(), StoreError> {
        let (id, plan, fence) = (*id, plan.to_vec(), fence.cloned());
        self.run(move |s| blobs::put(&s.db, &s.memory, Kind::Plan, &id, &plan, fence.as_ref())).await
    }

    async fn get_plan(&self, id: &RunId) -> Result<Vec<u8>, StoreError> {
        let id = *id;
        self.run(move |s| blobs::get(&s.db, Kind::Plan, &id)).await
    }

    async fn put_outline(&self, hash: &[u8; 32], outline: &[u8]) -> Result<(), StoreError> {
        let (hash, outline) = (*hash, outline.to_vec());
        self.run(move |s| blobs::put_outline(&s.db, &s.clock, &hash, &outline)).await
    }

    async fn get_outline(&self, hash: &[u8; 32]) -> Result<Option<Vec<u8>>, StoreError> {
        let hash = *hash;
        self.run(move |s| blobs::get_outline(&s.db, &hash)).await
    }

    async fn acquire_lease(&self, holder: &str, _ttl: Duration, seal: &SealKey) -> Result<LeaseOutcome, StoreError> {
        let (holder, seal) = (holder.to_string(), seal.clone());
        self.run(move |s| s.memory.acquire(&holder, &seal)).await
    }

    async fn renew_lease(&self, holder: &str, generation: u64, _ttl: Duration) -> Result<(), StoreError> {
        let holder = holder.to_string();
        self.run(move |s| s.memory.renew(&holder, generation)).await
    }

    async fn release_lease(&self, holder: &str, generation: u64) -> Result<(), StoreError> {
        let holder = holder.to_string();
        self.run(move |s| s.memory.release(&holder, generation)).await
    }

    async fn read_seal_key(&self) -> Result<Option<SealKey>, StoreError> {
        self.run(move |s| s.memory.seal_key()).await
    }

    async fn list_keys(&self, policy: &KeyPolicy) -> Result<Vec<StoredKeyInfo>, StoreError> {
        let policy = *policy;
        self.run(move |s| keys::list_keys(&s.db, &s.clock, &policy)).await
    }

    async fn get_key(&self, name: &StoredKeyName, policy: &KeyPolicy) -> Result<StoredKey, StoreError> {
        let (name, policy) = (name.clone(), *policy);
        self.run(move |s| keys::get_key(&s.db, &s.clock, &name, &policy)).await
    }

    async fn put_key(&self, key: &NewStoredKey, policy: &KeyPolicy) -> Result<(), StoreError> {
        let (key, policy) = (key.clone(), *policy);
        self.run(move |s| keys::put_key(&s.db, &s.clock, &key, &policy)).await
    }

    async fn delete_key(&self, name: &StoredKeyName) -> Result<(), StoreError> {
        let name = name.clone();
        self.run(move |s| keys::delete_key(&s.db, &name)).await
    }

    async fn take_inputs(&self, id: &RunId, fence: Option<&Fence>) -> Result<Option<SealedInput>, StoreError> {
        let (id, fence) = (*id, fence.cloned());
        self.run(move |s| {
            s.memory.check_fence(fence.as_ref())?;
            s.relay.take_inputs(&id)
        })
        .await
    }

    async fn delete_inputs(&self, id: &RunId, fence: Option<&Fence>) -> Result<(), StoreError> {
        let (id, fence) = (*id, fence.cloned());
        self.run(move |s| {
            s.memory.check_fence(fence.as_ref())?;
            s.relay.delete_inputs(&id)
        })
        .await
    }

    async fn now(&self) -> Result<UtcMillis, StoreError> {
        let micros = self.inner.clock.now_micros();
        Ok(UtcMillis(u64::try_from(micros / 1000).unwrap_or(0)))
    }

    async fn purge_inputs(&self) -> Result<u64, StoreError> {
        // The memory keeps a blob until the run starts or ends (4.9): no blob has an end time in this profile.
        Ok(0)
    }

    async fn put_sign_request(
        &self,
        id: &RunId,
        request: &SignRequestRow,
        ttl: Duration,
        fence: Option<&Fence>,
    ) -> Result<(), StoreError> {
        let (id, request, fence) = (*id, request.clone(), fence.cloned());
        self.run(move |s| {
            s.memory.check_fence(fence.as_ref())?;
            s.relay.put_sign_request(&s.db, s.clock.now_micros(), &id, &request, ttl)
        })
        .await
    }

    async fn next_sign_request(&self, id: &RunId, after: u64) -> Result<Option<SignRequestRow>, StoreError> {
        let id = *id;
        self.run(move |s| s.relay.next_sign_request(s.clock.now_micros(), &id, after)).await
    }

    async fn put_sign_reply(&self, id: &RunId, n: u64, reply: &SignReply) -> Result<(), StoreError> {
        let (id, reply) = (*id, reply.clone());
        self.run(move |s| s.relay.put_sign_reply(s.clock.now_micros(), &id, n, &reply)).await
    }

    async fn take_sign_reply(&self, id: &RunId, n: u64) -> Result<Option<SignReply>, StoreError> {
        let id = *id;
        self.run(move |s| s.relay.take_sign_reply(s.clock.now_micros(), &id, n)).await
    }

    async fn mark_relay_poll(&self, id: &RunId) -> Result<(), StoreError> {
        let id = *id;
        self.run(move |s| s.relay.mark_relay_poll(&s.db, s.clock.now_micros(), &id)).await
    }

    async fn read_relay_poll(&self, id: &RunId) -> Result<Option<Duration>, StoreError> {
        let id = *id;
        self.run(move |s| s.relay.read_relay_poll(s.clock.now_micros(), &id)).await
    }
}
