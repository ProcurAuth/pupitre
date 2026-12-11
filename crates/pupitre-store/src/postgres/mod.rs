// SPDX-License-Identifier: MIT OR Apache-2.0
//! The PostgreSQL store (2.19, 2.20). This file holds the settings, the open and the `RunStore`. The `FileStore`
//! is in `files.rs`. Both use one `PgShared`: the pool of connections and the keys of 2.27.
//!
//! The base schema is in `crates/pupitre-store/schema/`. The runs and the host holds are in `runs.rs`, the
//! lease and the fence in `lease.rs`, the output and the plans in `output.rs`, the stored keys in `keys.rs`,
//! and the sealed inputs and the relay in `relay.rs`.
//!
//! Each call takes one connection of the pool. A call that needs one step takes one transaction. The clock of
//! the database decides each time (2.21, 2.25).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use deadpool_postgres::{Object, Pool};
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

mod conn;
pub mod files;
mod keys;
mod lease;
mod output;
mod relay;
mod runs;
mod schema;
#[cfg(feature = "conformance")]
pub mod testing;

use output::Kind;

pub use output::MAX_OUTLINES;
pub use relay::{MAX_KEY_ID_BYTES, MAX_OPEN_SIGN_REQUESTS, MAX_SEALED_BYTES, MAX_SIGN_DATA_BYTES, MAX_SIGNATURE_BYTES};
pub use schema::STORE_SCHEMA;

/// The advisory lock of the check of the host holds, the check of the cap and the insert of the run (2.20).
pub(crate) const HOLD_LOCK: i64 = 0x5075_7069_7472_6333;
/// The advisory lock of the take of the lease. The spec does not give this key.
pub(crate) const LEASE_LOCK: i64 = 0x5075_7069_7472_6335;
/// The advisory lock of the insert and the trim of the outline cache. The spec does not give this key.
pub(crate) const OUTLINE_LOCK: i64 = 0x5075_7069_7472_6336;
/// The advisory lock of the check of the count and the insert of a stored key. The spec does not give this key.
pub(crate) const KEYS_LOCK: i64 = 0x5075_7069_7472_6337;

/// The most rows that the store notes for the log between two calls of `take_rejected_rows` or of
/// `take_skipped_runs`. A call of `next_sign_request` deletes at most `MAX_OPEN_SIGN_REQUESTS` bad rows, so the
/// notes of one call fit (6.30).
const MAX_REJECTED: usize = 200;

/// The password of the account. `Debug` never shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct PgPassword(String);

impl PgPassword {
    /// Make a password from its text.
    pub fn new(text: String) -> PgPassword {
        PgPassword(text)
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for PgPassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PgPassword(<hidden>)")
    }
}

/// The TLS setting of the link (6.19): `tls_mode = "disable"`, or `tls_mode = "verify-full"` with `ca_file` and
/// `server_name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PgTls {
    /// `tls_mode = "disable"`.
    Disable,
    /// `tls_mode = "verify-full"`.
    VerifyFull {
        /// The PEM text of the CA certificates (`storage.postgres.ca_file`).
        ca_pem: Vec<u8>,
        /// The name that the certificate MUST hold (`storage.postgres.server_name`).
        server_name: String,
    },
}

/// The settings of the store of the profile `postgres`: the keys of the block `storage.postgres` (6.19),
/// `storage.secret_key` (2.27) and `runner.input_ttl` (2.25). The configuration reader checks the ranges. The
/// store checks the database.
#[derive(Debug, Clone)]
pub struct PostgresSettings {
    /// `storage.postgres.host`.
    pub host: String,
    /// `storage.postgres.port`.
    pub port: u16,
    /// `storage.postgres.database`.
    pub database: String,
    /// `storage.postgres.user`.
    pub user: String,
    /// `storage.postgres.password`.
    pub password: PgPassword,
    /// `storage.postgres.tls_mode`, `ca_file` and `server_name`.
    pub tls: PgTls,
    /// `storage.postgres.max_connections`: the size of the pool (2.19).
    pub max_connections: u32,
    /// `storage.postgres.connect_timeout`: the longest wait for a connection (2.19).
    pub connect_timeout: Duration,
    /// `storage.postgres.statement_timeout`: the longest statement (2.19).
    pub statement_timeout: Duration,
    /// `storage.postgres.poll_interval`: the period of the poll for changes of the files (2.19).
    pub poll_interval: Duration,
    /// `runner.input_ttl`: the longest time that sealed inputs wait for the runner node (2.25).
    pub input_ttl: Duration,
    /// `storage.secret_key` (2.27).
    pub secret_key: SecretKey,
}

/// A row that the store did not give to a caller because its MAC is wrong (2.21, 2.25). The caller writes one
/// log event for each (6.30).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RejectedRow {
    /// The seal key of the lease row.
    LeaseSealKey {
        /// The generation that the row holds (2.21).
        generation: u64,
    },
    /// A sign request row.
    SignRequest {
        /// The run.
        run: RunId,
        /// The number of the request.
        n: u64,
    },
}

#[derive(Debug)]
struct SharedInner {
    pool: Pool,
    keys: DerivedKeys,
    input_ttl: Duration,
    poll_interval: Duration,
    skipped: Mutex<Vec<RunId>>,
    rejected: Mutex<Vec<RejectedRow>>,
}

/// The pool of connections and the keys of one open store. The `RunStore` and the `FileStore` of the profile
/// share it. A clone is cheap.
#[derive(Debug, Clone)]
pub struct PgShared {
    inner: Arc<SharedInner>,
}

impl PgShared {
    /// Take one connection of the pool. A call that waits longer than `storage.postgres.connect_timeout` gives
    /// `Unavailable` (2.19).
    pub async fn conn(&self) -> Result<Object, StoreError> {
        Ok(self.inner.pool.get().await?)
    }

    /// The three keys that come from `storage.secret_key` (2.27).
    pub fn keys(&self) -> &DerivedKeys {
        &self.inner.keys
    }

    /// `runner.input_ttl` (2.25).
    pub fn input_ttl(&self) -> Duration {
        self.inner.input_ttl
    }

    /// `storage.postgres.poll_interval` (2.19).
    pub fn poll_interval(&self) -> Duration {
        self.inner.poll_interval
    }

    fn note_skipped(&self, ids: impl IntoIterator<Item = RunId>) {
        if let Ok(mut skipped) = self.inner.skipped.lock() {
            for id in ids {
                if skipped.len() < MAX_REJECTED && !skipped.contains(&id) {
                    skipped.push(id);
                }
            }
        }
    }

    pub(crate) fn note_rejected(&self, row: RejectedRow) {
        if let Ok(mut rejected) = self.inner.rejected.lock()
            && rejected.len() < MAX_REJECTED
            && !rejected.contains(&row)
        {
            rejected.push(row);
        }
    }
}

/// The run state of the profile `postgres`.
#[derive(Debug, Clone)]
pub struct PgRunStore {
    shared: PgShared,
}

impl PgRunStore {
    /// Open the store. An empty store gets the base schema (2.28). A store of another schema, and a key that
    /// does not match the key check, stop the open (2.27, 2.28). The call needs the database, so it fails with
    /// `Unavailable` when the database does not answer within `storage.postgres.connect_timeout`.
    pub async fn open(settings: &PostgresSettings) -> Result<PgRunStore, StoreError> {
        let keys = DerivedKeys::derive(&settings.secret_key);
        let tls = conn::build_tls(settings)?;
        let pool = conn::build_pool(settings, &tls)?;
        let shared = PgShared {
            inner: Arc::new(SharedInner {
                pool,
                keys,
                input_ttl: settings.input_ttl,
                poll_interval: settings.poll_interval,
                skipped: Mutex::new(Vec::new()),
                rejected: Mutex::new(Vec::new()),
            }),
        };
        {
            let mut client = shared.conn().await?;
            schema::open_schema(&mut client, shared.keys()).await?;
        }
        Ok(PgRunStore { shared })
    }

    /// The pool and the keys of this store. The `FileStore` of the same profile uses them.
    pub fn shared(&self) -> &PgShared {
        &self.shared
    }

    /// The three keys that come from `storage.secret_key` (2.27). The server needs the cursor key, and the
    /// runner node needs the run key to check a record.
    pub fn keys(&self) -> &DerivedKeys {
        self.shared.keys()
    }

    /// Give the ids of the runs that `list_runs` left out since the last call, because their columns are not
    /// their record (2.22). The caller writes one log event for each. The store holds at most 200 ids.
    pub fn take_skipped_runs(&self) -> Vec<RunId> {
        self.shared.inner.skipped.lock().map(|mut s| std::mem::take(&mut *s)).unwrap_or_default()
    }

    /// Give the rows that the store did not give to a caller because their MAC is wrong, since the last call
    /// (2.21, 2.25). The caller writes one log event for each (6.30). The store holds at most 200 rows.
    pub fn take_rejected_rows(&self) -> Vec<RejectedRow> {
        self.shared.inner.rejected.lock().map(|mut r| std::mem::take(&mut *r)).unwrap_or_default()
    }
}

impl RunStore for PgRunStore {
    async fn create_run(
        &self,
        record: &RunRecord,
        holds: &Holds,
        inputs: Option<&SealedInput>,
    ) -> Result<(), StoreError> {
        runs::create_run(&self.shared, record, holds, inputs).await
    }

    async fn get_run(&self, id: &RunId) -> Result<RunRecord, StoreError> {
        runs::get_run(&self.shared, id).await
    }

    async fn list_runs(&self, filter: &RunFilter) -> Result<Vec<RunRecord>, StoreError> {
        let (records, skipped) = runs::list_runs(&self.shared, filter).await?;
        self.shared.note_skipped(skipped);
        Ok(records)
    }

    async fn update_run(
        &self,
        expected: RunStatus,
        record: &RunRecord,
        fence: Option<&Fence>,
    ) -> Result<RunRecord, StoreError> {
        runs::update_run(&self.shared, expected, record, fence).await
    }

    async fn prune_runs(&self, keep: u32) -> Result<u64, StoreError> {
        runs::prune_runs(&self.shared, keep).await
    }

    async fn request_stop(&self, id: &RunId) -> Result<bool, StoreError> {
        runs::request_stop(&self.shared, id).await
    }

    async fn read_stop_requests(&self) -> Result<Vec<RunId>, StoreError> {
        runs::read_stop_requests(&self.shared).await
    }

    async fn list_run_hosts(&self, id: &RunId) -> Result<Vec<HostLocks>, StoreError> {
        runs::list_run_hosts(&self.shared, id).await
    }

    async fn put_manifest(&self, id: &RunId, manifest: &[u8], fence: Option<&Fence>) -> Result<(), StoreError> {
        output::put_blob(&self.shared, Kind::Manifest, id, manifest, fence).await
    }

    async fn get_manifest(&self, id: &RunId) -> Result<Vec<u8>, StoreError> {
        output::get_blob(&self.shared, Kind::Manifest, id).await
    }

    async fn append_output(
        &self,
        id: &RunId,
        offset: u64,
        bytes: &[u8],
        fence: Option<&Fence>,
    ) -> Result<u64, StoreError> {
        output::append_output(&self.shared, id, offset, bytes, fence).await
    }

    async fn read_output(&self, id: &RunId, offset: u64, max: u32) -> Result<OutputChunk, StoreError> {
        output::read_output(&self.shared, id, offset, max).await
    }

    async fn append_events(
        &self,
        id: &RunId,
        first_seq: u64,
        lines: &[Vec<u8>],
        fence: Option<&Fence>,
    ) -> Result<(), StoreError> {
        output::append_events(&self.shared, id, first_seq, lines, fence).await
    }

    async fn read_events(&self, id: &RunId, after: u64, limit: u32) -> Result<Vec<EventLine>, StoreError> {
        output::read_events(&self.shared, id, after, limit).await
    }

    async fn put_plan(&self, id: &RunId, plan: &[u8], fence: Option<&Fence>) -> Result<(), StoreError> {
        output::put_blob(&self.shared, Kind::Plan, id, plan, fence).await
    }

    async fn get_plan(&self, id: &RunId) -> Result<Vec<u8>, StoreError> {
        output::get_blob(&self.shared, Kind::Plan, id).await
    }

    async fn put_outline(&self, hash: &[u8; 32], outline: &[u8]) -> Result<(), StoreError> {
        output::put_outline(&self.shared, hash, outline).await
    }

    async fn get_outline(&self, hash: &[u8; 32]) -> Result<Option<Vec<u8>>, StoreError> {
        output::get_outline(&self.shared, hash).await
    }

    async fn acquire_lease(&self, holder: &str, ttl: Duration, seal: &SealKey) -> Result<LeaseOutcome, StoreError> {
        lease::acquire(&self.shared, holder, ttl, seal).await
    }

    async fn renew_lease(&self, holder: &str, generation: u64, ttl: Duration) -> Result<(), StoreError> {
        lease::renew(&self.shared, holder, generation, ttl).await
    }

    async fn release_lease(&self, holder: &str, generation: u64) -> Result<(), StoreError> {
        lease::release(&self.shared, holder, generation).await
    }

    async fn read_seal_key(&self) -> Result<Option<SealKey>, StoreError> {
        lease::read_seal_key(&self.shared).await
    }

    async fn list_keys(&self, policy: &KeyPolicy) -> Result<Vec<StoredKeyInfo>, StoreError> {
        keys::list_keys(&self.shared, policy).await
    }

    async fn get_key(&self, name: &StoredKeyName, policy: &KeyPolicy) -> Result<StoredKey, StoreError> {
        keys::get_key(&self.shared, name, policy).await
    }

    async fn put_key(&self, key: &NewStoredKey, policy: &KeyPolicy) -> Result<(), StoreError> {
        keys::put_key(&self.shared, key, policy).await
    }

    async fn delete_key(&self, name: &StoredKeyName) -> Result<(), StoreError> {
        keys::delete_key(&self.shared, name).await
    }

    async fn take_inputs(&self, id: &RunId, fence: Option<&Fence>) -> Result<Option<SealedInput>, StoreError> {
        relay::take_inputs(&self.shared, id, fence).await
    }

    async fn delete_inputs(&self, id: &RunId, fence: Option<&Fence>) -> Result<(), StoreError> {
        relay::delete_inputs(&self.shared, id, fence).await
    }

    async fn now(&self) -> Result<UtcMillis, StoreError> {
        relay::database_now(&self.shared).await
    }

    async fn purge_inputs(&self) -> Result<u64, StoreError> {
        relay::purge_inputs(&self.shared).await
    }

    async fn put_sign_request(
        &self,
        id: &RunId,
        request: &SignRequestRow,
        ttl: Duration,
        fence: Option<&Fence>,
    ) -> Result<(), StoreError> {
        relay::put_sign_request(&self.shared, id, request, ttl, fence).await
    }

    async fn next_sign_request(&self, id: &RunId, after: u64) -> Result<Option<SignRequestRow>, StoreError> {
        relay::next_sign_request(&self.shared, id, after).await
    }

    async fn put_sign_reply(&self, id: &RunId, n: u64, reply: &SignReply) -> Result<(), StoreError> {
        relay::put_sign_reply(&self.shared, id, n, reply).await
    }

    async fn take_sign_reply(&self, id: &RunId, n: u64) -> Result<Option<SignReply>, StoreError> {
        relay::take_sign_reply(&self.shared, id, n).await
    }

    async fn mark_relay_poll(&self, id: &RunId) -> Result<(), StoreError> {
        relay::mark_relay_poll(&self.shared, id).await
    }

    async fn read_relay_poll(&self, id: &RunId) -> Result<Option<Duration>, StoreError> {
        relay::read_relay_poll(&self.shared, id).await
    }
}
