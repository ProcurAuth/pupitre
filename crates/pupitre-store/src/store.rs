// SPDX-License-Identifier: MIT OR Apache-2.0
//! The two store contracts (2.11): `FileStore` and `RunStore`, and the enums that
//! dispatch to the implementation of the profile. The enums replace `dyn` trait objects (1.5).
//! Each method is async and its future is `Send`. The rules of each method are in the section
//! that its doc comment names.

use std::future::Future;
use std::time::Duration;

use pupitre_core::edit::EditRequest;
use pupitre_core::folder::model::{RelPath, StoredKeyName};
use pupitre_core::ids::RunId;
use pupitre_core::run::{RunRecord, RunStatus};
use pupitre_core::time::UtcMillis;

use crate::postgres::PgRunStore;
use crate::postgres::files::PgFileStore;
use crate::sqlite::SqliteRunStore;
use crate::types::{
    Changes, EditResult, EventLine, Fence, Holds, HostLocks, ImportReport, KeyPolicy, LeaseOutcome, Loaded, Marks,
    NewFileBytes, NewStoredKey, OutputChunk, Precondition, RunFilter, SealKey, SealedInput, SeedOutcome, SeedReport,
    SignReply, SignRequestRow, StoreError, StoredFile, StoredKey, StoredKeyInfo, StoredVersion, VersionInfo, Written,
};
use crate::volume::VolumeFileStore;

/// The files of the volume (2.11): files, versions and transfer.
pub trait FileStore: Send + Sync {
    /// Give each current file with its path, bytes and etag, and the marks of this state (2.11).
    fn load(&self) -> impl Future<Output = Result<Loaded, StoreError>> + Send;

    /// Give the files that changed since the marks. A poll never misses a write that ended before the poll started (2.11).
    fn poll(&self, marks: &Marks) -> impl Future<Output = Result<Changes, StoreError>> + Send;

    /// Read one current file (2.11). A path with no file gives `NotFound`.
    fn get(&self, path: &RelPath) -> impl Future<Output = Result<StoredFile, StoreError>> + Send;

    /// Replace the bytes of one file with one precondition (2.12).
    fn put(
        &self,
        path: &RelPath,
        bytes: &[u8],
        precondition: &Precondition,
    ) -> impl Future<Output = Result<Written, StoreError>> + Send;

    /// Change one value of a file with the compare and set of 2.13.
    fn edit(
        &self,
        path: &RelPath,
        request: &EditRequest,
    ) -> impl Future<Output = Result<EditResult, StoreError>> + Send;

    /// Create 1 or more files, all or none (2.14).
    fn create_files(&self, files: &[NewFileBytes]) -> impl Future<Output = Result<Vec<Written>, StoreError>> + Send;

    /// List the versions of a path, oldest first (2.15).
    fn history(&self, path: &RelPath) -> impl Future<Output = Result<Vec<VersionInfo>, StoreError>> + Send;

    /// Read one version of a path (2.15).
    fn version(&self, path: &RelPath, version: u64) -> impl Future<Output = Result<StoredVersion, StoreError>> + Send;

    /// Write a folder as versions of kind `import` and `delete`, in one transaction (2.29). The profile `volume` gives `Unsupported`.
    fn import_volume(&self, files: &[NewFileBytes]) -> impl Future<Output = Result<ImportReport, StoreError>> + Send;

    /// Read the current files in one transaction (2.29). The profile `volume` gives `Unsupported`.
    fn export_volume(&self) -> impl Future<Output = Result<Vec<StoredFile>, StoreError>> + Send;

    /// Seed one path (2.29): create it with a version of kind `create` when the store never held it, else count it
    /// `unchanged`, `kept` or `deleted` and write nothing. One transaction does it. With `storage.read_only = true`
    /// the call gives `ReadOnly`. The profile `volume` gives `Unsupported`.
    fn seed_file(&self, path: &RelPath, bytes: &[u8]) -> impl Future<Output = Result<SeedOutcome, StoreError>> + Send;

    /// Seed a list of files that the caller checked (2.29). The call classifies the held paths from one read, stops
    /// with `LimitExceeded` before it writes when the new files do not fit, then seeds each other path in the byte
    /// order of the paths, one transaction each. With `storage.read_only = true` the call gives `ReadOnly`. The
    /// profile `volume` gives `Unsupported`.
    fn seed_files(&self, files: &[NewFileBytes]) -> impl Future<Output = Result<SeedReport, StoreError>> + Send;

    /// True when the store holds no file (2.32). The profile `volume` counts a refused file as a file. The profile
    /// `postgres` has no file when the table `files` has no row. A store above a limit of 2.30 is not empty.
    fn holds_no_file(&self) -> impl Future<Output = Result<bool, StoreError>> + Send;
}

/// The run state (2.11): runs, hosts and manifests, output and events, plans and outlines, the
/// lease, stored keys, and the sealed inputs and relay. In the profile `volume`, the methods of the
/// group Inputs and relay act on memory only (2.25). A fenced write names the lease in `fence`
/// (2.21). The profile `volume` has no lease and passes `None`.
pub trait RunStore: Send + Sync {
    /// Check the host holds and the cap, then insert the run, its hosts and its inputs in one step (2.22, 4.5, 4.6). The record has the status `starting`. The store writes `mac`.
    fn create_run(
        &self,
        record: &RunRecord,
        holds: &Holds,
        inputs: Option<&SealedInput>,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// The time of the store, to the millisecond: the clock of the database in the profile `postgres`, and the clock of the
    /// process in the profile `volume`. The runner node reads it for the bound of the claim of a run (4.8 step 1).
    fn now(&self) -> impl Future<Output = Result<UtcMillis, StoreError>> + Send;

    /// Read one run record. A row whose columns are not the members of its record gives `Corrupt` (2.22).
    fn get_run(&self, id: &RunId) -> impl Future<Output = Result<RunRecord, StoreError>> + Send;

    /// List runs in the order of the id, newest first. A row with columns that are not its record is left out (2.22).
    fn list_runs(&self, filter: &RunFilter) -> impl Future<Output = Result<Vec<RunRecord>, StoreError>> + Send;

    /// Replace the record when the stored status is `expected` (2.22). The new status is `expected` or a status that 4.36 permits after it. A final `expected` and a change of the immutable part (4.35) give `BadTransition`. The call gives the stored record with its `mac`.
    fn update_run(
        &self,
        expected: RunStatus,
        record: &RunRecord,
        fence: Option<&Fence>,
    ) -> impl Future<Output = Result<RunRecord, StoreError>> + Send;

    /// Remove the oldest final runs above `keep`, with their rows. A live run is never removed. The answer is the count removed (2.22).
    fn prune_runs(&self, keep: u32) -> impl Future<Output = Result<u64, StoreError>> + Send;

    /// Mark a Stop request on a run with the status `starting` or `running` (2.22, 4.29). `true` for a new mark, `false` when the run has a mark already. A final run gives `Conflict { current: None }`; an unknown run gives `NotFound`. Each instance can call it. It is not a fenced write (2.21).
    fn request_stop(&self, id: &RunId) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// The ids of the runs with the status `starting` or `running` and a Stop request, in the order of the ids (2.22). The runner node reads them at step 1 of 4.7.
    fn read_stop_requests(&self) -> impl Future<Output = Result<Vec<RunId>, StoreError>> + Send;

    /// List the hosts of a run with their lock keys (2.18, 4.5).
    fn list_run_hosts(&self, id: &RunId) -> impl Future<Output = Result<Vec<HostLocks>, StoreError>> + Send;

    /// Store the canonical bytes of the manifest of a run (2.20, 4.17). A fenced write (2.21).
    fn put_manifest(
        &self,
        id: &RunId,
        manifest: &[u8],
        fence: Option<&Fence>,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Read the manifest of a run (2.20).
    fn get_manifest(&self, id: &RunId) -> impl Future<Output = Result<Vec<u8>, StoreError>> + Send;

    /// Add bytes at `offset`. `offset` MUST be the current length, else `Conflict` (2.23). The answer is the new length. A fenced write (2.21).
    fn append_output(
        &self,
        id: &RunId,
        offset: u64,
        bytes: &[u8],
        fence: Option<&Fence>,
    ) -> impl Future<Output = Result<u64, StoreError>> + Send;

    /// Read the bytes from `offset`, at most `max` bytes, and the current length (2.23).
    fn read_output(
        &self,
        id: &RunId,
        offset: u64,
        max: u32,
    ) -> impl Future<Output = Result<OutputChunk, StoreError>> + Send;

    /// Add event lines with the numbers from `first_seq`. `first_seq` MUST be the next number, else `Conflict` (2.23). A fenced write (2.21).
    fn append_events(
        &self,
        id: &RunId,
        first_seq: u64,
        lines: &[Vec<u8>],
        fence: Option<&Fence>,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Read the lines with a number above `after`, at most `limit` lines (2.23).
    fn read_events(
        &self,
        id: &RunId,
        after: u64,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<EventLine>, StoreError>> + Send;

    /// Store the plan of a run. A second call gives `Conflict` (2.26). A fenced write (2.21).
    fn put_plan(
        &self,
        id: &RunId,
        plan: &[u8],
        fence: Option<&Fence>,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Read the plan of a run (2.26).
    fn get_plan(&self, id: &RunId) -> impl Future<Output = Result<Vec<u8>, StoreError>> + Send;

    /// Store an outline in the cache by the SHA-256 of the input of the helper. The cache holds 1024 outlines at most (2.26).
    fn put_outline(&self, hash: &[u8; 32], outline: &[u8]) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Read a cached outline, or `None` (2.26).
    fn get_outline(&self, hash: &[u8; 32]) -> impl Future<Output = Result<Option<Vec<u8>>, StoreError>> + Send;

    /// Take the runner lease when it has no row, when its end time is past, or when the holder is the same (2.21). Each acquire makes `generation` grow by 1.
    fn acquire_lease(
        &self,
        holder: &str,
        ttl: Duration,
        seal: &SealKey,
    ) -> impl Future<Output = Result<LeaseOutcome, StoreError>> + Send;

    /// Move the end time of the lease. A holder or a generation that does not match, or an end time that is past, gives `Lost` (2.21).
    fn renew_lease(
        &self,
        holder: &str,
        generation: u64,
        ttl: Duration,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Remove the lease row when the holder and the generation are the same (2.21).
    fn release_lease(&self, holder: &str, generation: u64) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Read the seal key of the lease. A lease that has ended, or a row with a wrong `seal_key_mac`, gives `None` (2.21).
    fn read_seal_key(&self) -> impl Future<Output = Result<Option<SealKey>, StoreError>> + Send;

    /// List the stored keys. A key older than the maximum age is deleted first (2.24).
    fn list_keys(&self, policy: &KeyPolicy) -> impl Future<Output = Result<Vec<StoredKeyInfo>, StoreError>> + Send;

    /// Read one stored key with its blob (2.24).
    fn get_key(
        &self,
        name: &StoredKeyName,
        policy: &KeyPolicy,
    ) -> impl Future<Output = Result<StoredKey, StoreError>> + Send;

    /// Create a stored key. A name that exists gives `AlreadyExists`. A key over the cap gives `LimitExceeded` (2.24).
    fn put_key(&self, key: &NewStoredKey, policy: &KeyPolicy) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Delete a stored key (2.24).
    fn delete_key(&self, name: &StoredKeyName) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Read the sealed inputs of a run and delete them. A row past `expires_at` is never read (2.25). A fenced write (2.21).
    fn take_inputs(
        &self,
        id: &RunId,
        fence: Option<&Fence>,
    ) -> impl Future<Output = Result<Option<SealedInput>, StoreError>> + Send;

    /// Delete the sealed inputs of a run (2.25). A fenced write (2.21).
    fn delete_inputs(&self, id: &RunId, fence: Option<&Fence>) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Delete the sealed inputs that are past `expires_at` (2.25). The answer is the count of deleted rows. The runner node
    /// calls it at each poll period of its loop (4.7). The profile `volume` has no end time for a blob: it deletes nothing.
    fn purge_inputs(&self) -> impl Future<Output = Result<u64, StoreError>> + Send;

    /// Insert a sign request with the deadline `ttl` (2.25, 4.24). A run has at most 2 x `runner.forks` open requests. A fenced write (2.21).
    fn put_sign_request(
        &self,
        id: &RunId,
        request: &SignRequestRow,
        ttl: Duration,
        fence: Option<&Fence>,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Read the open sign request with the lowest `n` above `after`. A row past `expires_at` or with a wrong MAC is never given (2.25).
    fn next_sign_request(
        &self,
        id: &RunId,
        after: u64,
    ) -> impl Future<Output = Result<Option<SignRequestRow>, StoreError>> + Send;

    /// Write the reply or the refusal of the page to a sign request (2.25).
    fn put_sign_reply(
        &self,
        id: &RunId,
        n: u64,
        reply: &SignReply,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Give the reply of a request to the runner node one time (2.25, 4.24).
    fn take_sign_reply(&self, id: &RunId, n: u64)
    -> impl Future<Output = Result<Option<SignReply>, StoreError>> + Send;

    /// Write the time of a poll of the signer route, by the clock of the store (2.25).
    fn mark_relay_poll(&self, id: &RunId) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Read the age of the last poll of the signer route, by the clock of the store. `None` when no poll came (2.25, 4.24).
    fn read_relay_poll(&self, id: &RunId) -> impl Future<Output = Result<Option<Duration>, StoreError>> + Send;
}

/// The `FileStore` of the profile that the configuration selects.
#[derive(Debug)]
pub enum AnyFileStore {
    /// The profile `volume`: the folder on disk (2.16).
    Volume(VolumeFileStore),
    /// The profile `postgres`: the rows of PostgreSQL (2.19).
    Postgres(PgFileStore),
}

impl FileStore for AnyFileStore {
    async fn load(&self) -> Result<Loaded, StoreError> {
        match self {
            AnyFileStore::Volume(store) => store.load().await,
            AnyFileStore::Postgres(store) => store.load().await,
        }
    }

    async fn poll(&self, marks: &Marks) -> Result<Changes, StoreError> {
        match self {
            AnyFileStore::Volume(store) => store.poll(marks).await,
            AnyFileStore::Postgres(store) => store.poll(marks).await,
        }
    }

    async fn get(&self, path: &RelPath) -> Result<StoredFile, StoreError> {
        match self {
            AnyFileStore::Volume(store) => store.get(path).await,
            AnyFileStore::Postgres(store) => store.get(path).await,
        }
    }

    async fn put(&self, path: &RelPath, bytes: &[u8], precondition: &Precondition) -> Result<Written, StoreError> {
        match self {
            AnyFileStore::Volume(store) => store.put(path, bytes, precondition).await,
            AnyFileStore::Postgres(store) => store.put(path, bytes, precondition).await,
        }
    }

    async fn edit(&self, path: &RelPath, request: &EditRequest) -> Result<EditResult, StoreError> {
        match self {
            AnyFileStore::Volume(store) => store.edit(path, request).await,
            AnyFileStore::Postgres(store) => store.edit(path, request).await,
        }
    }

    async fn create_files(&self, files: &[NewFileBytes]) -> Result<Vec<Written>, StoreError> {
        match self {
            AnyFileStore::Volume(store) => store.create_files(files).await,
            AnyFileStore::Postgres(store) => store.create_files(files).await,
        }
    }

    async fn history(&self, path: &RelPath) -> Result<Vec<VersionInfo>, StoreError> {
        match self {
            AnyFileStore::Volume(store) => store.history(path).await,
            AnyFileStore::Postgres(store) => store.history(path).await,
        }
    }

    async fn version(&self, path: &RelPath, version: u64) -> Result<StoredVersion, StoreError> {
        match self {
            AnyFileStore::Volume(store) => store.version(path, version).await,
            AnyFileStore::Postgres(store) => store.version(path, version).await,
        }
    }

    async fn import_volume(&self, files: &[NewFileBytes]) -> Result<ImportReport, StoreError> {
        match self {
            AnyFileStore::Volume(store) => store.import_volume(files).await,
            AnyFileStore::Postgres(store) => store.import_volume(files).await,
        }
    }

    async fn export_volume(&self) -> Result<Vec<StoredFile>, StoreError> {
        match self {
            AnyFileStore::Volume(store) => store.export_volume().await,
            AnyFileStore::Postgres(store) => store.export_volume().await,
        }
    }

    async fn seed_file(&self, path: &RelPath, bytes: &[u8]) -> Result<SeedOutcome, StoreError> {
        match self {
            AnyFileStore::Volume(store) => store.seed_file(path, bytes).await,
            AnyFileStore::Postgres(store) => store.seed_file(path, bytes).await,
        }
    }

    async fn seed_files(&self, files: &[NewFileBytes]) -> Result<SeedReport, StoreError> {
        match self {
            AnyFileStore::Volume(store) => store.seed_files(files).await,
            AnyFileStore::Postgres(store) => store.seed_files(files).await,
        }
    }

    async fn holds_no_file(&self) -> Result<bool, StoreError> {
        match self {
            AnyFileStore::Volume(store) => store.holds_no_file().await,
            AnyFileStore::Postgres(store) => store.holds_no_file().await,
        }
    }
}

/// The `RunStore` of the profile that the configuration selects.
#[derive(Debug)]
pub enum AnyRunStore {
    /// The profile `volume`: the SQLite file (2.18).
    Sqlite(SqliteRunStore),
    /// The profile `postgres`: the rows of PostgreSQL (2.20).
    Postgres(PgRunStore),
}

impl RunStore for AnyRunStore {
    async fn create_run(
        &self,
        record: &RunRecord,
        holds: &Holds,
        inputs: Option<&SealedInput>,
    ) -> Result<(), StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.create_run(record, holds, inputs).await,
            AnyRunStore::Postgres(store) => store.create_run(record, holds, inputs).await,
        }
    }

    async fn get_run(&self, id: &RunId) -> Result<RunRecord, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.get_run(id).await,
            AnyRunStore::Postgres(store) => store.get_run(id).await,
        }
    }

    async fn list_runs(&self, filter: &RunFilter) -> Result<Vec<RunRecord>, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.list_runs(filter).await,
            AnyRunStore::Postgres(store) => store.list_runs(filter).await,
        }
    }

    async fn update_run(
        &self,
        expected: RunStatus,
        record: &RunRecord,
        fence: Option<&Fence>,
    ) -> Result<RunRecord, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.update_run(expected, record, fence).await,
            AnyRunStore::Postgres(store) => store.update_run(expected, record, fence).await,
        }
    }

    async fn prune_runs(&self, keep: u32) -> Result<u64, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.prune_runs(keep).await,
            AnyRunStore::Postgres(store) => store.prune_runs(keep).await,
        }
    }

    async fn request_stop(&self, id: &RunId) -> Result<bool, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.request_stop(id).await,
            AnyRunStore::Postgres(store) => store.request_stop(id).await,
        }
    }

    async fn read_stop_requests(&self) -> Result<Vec<RunId>, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.read_stop_requests().await,
            AnyRunStore::Postgres(store) => store.read_stop_requests().await,
        }
    }

    async fn list_run_hosts(&self, id: &RunId) -> Result<Vec<HostLocks>, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.list_run_hosts(id).await,
            AnyRunStore::Postgres(store) => store.list_run_hosts(id).await,
        }
    }

    async fn put_manifest(&self, id: &RunId, manifest: &[u8], fence: Option<&Fence>) -> Result<(), StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.put_manifest(id, manifest, fence).await,
            AnyRunStore::Postgres(store) => store.put_manifest(id, manifest, fence).await,
        }
    }

    async fn get_manifest(&self, id: &RunId) -> Result<Vec<u8>, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.get_manifest(id).await,
            AnyRunStore::Postgres(store) => store.get_manifest(id).await,
        }
    }

    async fn append_output(
        &self,
        id: &RunId,
        offset: u64,
        bytes: &[u8],
        fence: Option<&Fence>,
    ) -> Result<u64, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.append_output(id, offset, bytes, fence).await,
            AnyRunStore::Postgres(store) => store.append_output(id, offset, bytes, fence).await,
        }
    }

    async fn read_output(&self, id: &RunId, offset: u64, max: u32) -> Result<OutputChunk, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.read_output(id, offset, max).await,
            AnyRunStore::Postgres(store) => store.read_output(id, offset, max).await,
        }
    }

    async fn append_events(
        &self,
        id: &RunId,
        first_seq: u64,
        lines: &[Vec<u8>],
        fence: Option<&Fence>,
    ) -> Result<(), StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.append_events(id, first_seq, lines, fence).await,
            AnyRunStore::Postgres(store) => store.append_events(id, first_seq, lines, fence).await,
        }
    }

    async fn read_events(&self, id: &RunId, after: u64, limit: u32) -> Result<Vec<EventLine>, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.read_events(id, after, limit).await,
            AnyRunStore::Postgres(store) => store.read_events(id, after, limit).await,
        }
    }

    async fn put_plan(&self, id: &RunId, plan: &[u8], fence: Option<&Fence>) -> Result<(), StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.put_plan(id, plan, fence).await,
            AnyRunStore::Postgres(store) => store.put_plan(id, plan, fence).await,
        }
    }

    async fn get_plan(&self, id: &RunId) -> Result<Vec<u8>, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.get_plan(id).await,
            AnyRunStore::Postgres(store) => store.get_plan(id).await,
        }
    }

    async fn put_outline(&self, hash: &[u8; 32], outline: &[u8]) -> Result<(), StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.put_outline(hash, outline).await,
            AnyRunStore::Postgres(store) => store.put_outline(hash, outline).await,
        }
    }

    async fn get_outline(&self, hash: &[u8; 32]) -> Result<Option<Vec<u8>>, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.get_outline(hash).await,
            AnyRunStore::Postgres(store) => store.get_outline(hash).await,
        }
    }

    async fn acquire_lease(&self, holder: &str, ttl: Duration, seal: &SealKey) -> Result<LeaseOutcome, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.acquire_lease(holder, ttl, seal).await,
            AnyRunStore::Postgres(store) => store.acquire_lease(holder, ttl, seal).await,
        }
    }

    async fn renew_lease(&self, holder: &str, generation: u64, ttl: Duration) -> Result<(), StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.renew_lease(holder, generation, ttl).await,
            AnyRunStore::Postgres(store) => store.renew_lease(holder, generation, ttl).await,
        }
    }

    async fn release_lease(&self, holder: &str, generation: u64) -> Result<(), StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.release_lease(holder, generation).await,
            AnyRunStore::Postgres(store) => store.release_lease(holder, generation).await,
        }
    }

    async fn read_seal_key(&self) -> Result<Option<SealKey>, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.read_seal_key().await,
            AnyRunStore::Postgres(store) => store.read_seal_key().await,
        }
    }

    async fn list_keys(&self, policy: &KeyPolicy) -> Result<Vec<StoredKeyInfo>, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.list_keys(policy).await,
            AnyRunStore::Postgres(store) => store.list_keys(policy).await,
        }
    }

    async fn get_key(&self, name: &StoredKeyName, policy: &KeyPolicy) -> Result<StoredKey, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.get_key(name, policy).await,
            AnyRunStore::Postgres(store) => store.get_key(name, policy).await,
        }
    }

    async fn put_key(&self, key: &NewStoredKey, policy: &KeyPolicy) -> Result<(), StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.put_key(key, policy).await,
            AnyRunStore::Postgres(store) => store.put_key(key, policy).await,
        }
    }

    async fn delete_key(&self, name: &StoredKeyName) -> Result<(), StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.delete_key(name).await,
            AnyRunStore::Postgres(store) => store.delete_key(name).await,
        }
    }

    async fn take_inputs(&self, id: &RunId, fence: Option<&Fence>) -> Result<Option<SealedInput>, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.take_inputs(id, fence).await,
            AnyRunStore::Postgres(store) => store.take_inputs(id, fence).await,
        }
    }

    async fn delete_inputs(&self, id: &RunId, fence: Option<&Fence>) -> Result<(), StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.delete_inputs(id, fence).await,
            AnyRunStore::Postgres(store) => store.delete_inputs(id, fence).await,
        }
    }

    async fn now(&self) -> Result<UtcMillis, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.now().await,
            AnyRunStore::Postgres(store) => store.now().await,
        }
    }

    async fn purge_inputs(&self) -> Result<u64, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.purge_inputs().await,
            AnyRunStore::Postgres(store) => store.purge_inputs().await,
        }
    }

    async fn put_sign_request(
        &self,
        id: &RunId,
        request: &SignRequestRow,
        ttl: Duration,
        fence: Option<&Fence>,
    ) -> Result<(), StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.put_sign_request(id, request, ttl, fence).await,
            AnyRunStore::Postgres(store) => store.put_sign_request(id, request, ttl, fence).await,
        }
    }

    async fn next_sign_request(&self, id: &RunId, after: u64) -> Result<Option<SignRequestRow>, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.next_sign_request(id, after).await,
            AnyRunStore::Postgres(store) => store.next_sign_request(id, after).await,
        }
    }

    async fn put_sign_reply(&self, id: &RunId, n: u64, reply: &SignReply) -> Result<(), StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.put_sign_reply(id, n, reply).await,
            AnyRunStore::Postgres(store) => store.put_sign_reply(id, n, reply).await,
        }
    }

    async fn take_sign_reply(&self, id: &RunId, n: u64) -> Result<Option<SignReply>, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.take_sign_reply(id, n).await,
            AnyRunStore::Postgres(store) => store.take_sign_reply(id, n).await,
        }
    }

    async fn mark_relay_poll(&self, id: &RunId) -> Result<(), StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.mark_relay_poll(id).await,
            AnyRunStore::Postgres(store) => store.mark_relay_poll(id).await,
        }
    }

    async fn read_relay_poll(&self, id: &RunId) -> Result<Option<Duration>, StoreError> {
        match self {
            AnyRunStore::Sqlite(store) => store.read_relay_poll(id).await,
            AnyRunStore::Postgres(store) => store.read_relay_poll(id).await,
        }
    }
}
