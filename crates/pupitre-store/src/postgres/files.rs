// SPDX-License-Identifier: MIT OR Apache-2.0
//! The `FileStore` of the profile `postgres` (2.11, 2.15, 2.19, 2.29): the files of the volume as rows.
//!
//! The tree is a set of paths. A folder has no row. The etag of a file is the SHA-256 of its column `bytes`
//! (2.8). The store never reads the column `etag`, because an outside `UPDATE` can leave it stale.
//!
//! A write is one transaction. It locks the row of its volume, takes the change barrier in shared mode, locks
//! the row of the path, checks its precondition, stores the versions, and writes the row with a new value of
//! `pupitre_change_seq`. The load and the poll take the barrier in exclusive mode. So a poll never skips a row
//! that commits late, and it waits for one write at most (2.19).
//!
//! Each call takes one connection of the pool. The clock of the instance gives `saved_at` (2.15). The caps of
//! the columns are the caps of the DDL (2.19). The limits of 2.30 are the limits of the settings.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
#[cfg(feature = "conformance")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use pupitre_core::edit::{EditError, EditOutcome, EditRequest, edit_value_at};
use pupitre_core::etag::Etag;
use pupitre_core::folder;
use pupitre_core::folder::model::{
    FileClass, FileEntry, FileMap, FolderError, FolderLimits, Layout, MAX_PATH_BYTES, RelPath, VolumeId,
};
use pupitre_core::time::UtcMillis;
use pupitre_core::yaml::text;
use tokio_postgres::Transaction;

use super::PgShared;
use super::conn::is_unique_violation;
use crate::store::FileStore;
use crate::types::{
    Changes, EditResult, ImportReport, Loaded, Marks, NewFileBytes, Precondition, RejectReason, Rejected,
    SEED_KEPT_PATHS_MAX, SeedOutcome, SeedReport, StoreError, StoredFile, StoredVersion, VersionInfo, VersionKind,
    Written,
};

/// The key of the advisory lock of the change barrier (2.19).
pub const BARRIER_LOCK: i64 = 0x5075_7069_7472_6332;

/// The most versions that `storage.volume.history_keep` can name (6.10).
const HISTORY_KEEP_MAX: u32 = 10_000;

/// The most files that one statement of a bulk write carries. The spec does not give this number.
const CHUNK_FILES: usize = 256;

/// The most bytes that one statement of a bulk write carries, unless one file is larger. The spec does not give
/// this number.
const CHUNK_BYTES: usize = 8 * 1024 * 1024;

/// The test of a path against `excluded_dirs`. The parameter `$2` is the list of the folders (2.2).
const NOT_EXCLUDED: &str = "NOT EXISTS (SELECT 1 FROM pg_catalog.unnest($2::text[]) AS x(dir) \
     WHERE files.path = x.dir OR starts_with(files.path, x.dir || '/'))";

/// A transaction of the pool. Its statements are prepared one time for each connection (`prepare_cached`), so a
/// statement that the store sends often costs one round trip, not two.
type PoolTx<'a> = deadpool_postgres::Transaction<'a>;

/// The parameters of a statement.
type Params<'a> = &'a [&'a (dyn tokio_postgres::types::ToSql + Sync)];

async fn cached_query(
    tx: &PoolTx<'_>,
    sql: &str,
    params: Params<'_>,
) -> Result<Vec<tokio_postgres::Row>, tokio_postgres::Error> {
    let statement = tx.prepare_cached(sql).await?;
    tx.query(&statement, params).await
}

async fn cached_execute(tx: &PoolTx<'_>, sql: &str, params: Params<'_>) -> Result<u64, tokio_postgres::Error> {
    let statement = tx.prepare_cached(sql).await?;
    tx.execute(&statement, params).await
}

/// The settings of the files of the profile `postgres`: the layout keys of the block `storage.volume` (6.10),
/// the limits of 2.30 and `history_keep` (2.15).
#[derive(Debug, Clone)]
pub struct PgFilesSettings {
    /// The id of the volume: the label of the block `storage.volume` (2.1).
    pub volume: VolumeId,
    /// `storage.volume.inventories_dir`, `playbooks_dir` and `excluded_dirs` (2.2).
    pub layout: Layout,
    /// The limits of 2.30.
    pub limits: FolderLimits,
    /// `storage.volume.history_keep`: the versions kept for each file (2.15). With `read_only = true` the store
    /// never reads this value: the key is forbidden then (6.10), and the caller gives any value.
    pub history_keep: u32,
    /// `storage.read_only` (2.32). With `true` the store gives `ReadOnly` to each write of a file, before it takes
    /// a connection or a lock. The run tables stay writable.
    pub read_only: bool,
}

/// One file as the transfer commands see it: a path as a text and its bytes. The path can break 2.1, because
/// a folder can hold such a file and the store keeps it as a refused file (2.29).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFile {
    /// The path, relative to the root of the volume, with `/` between the segments.
    pub path: String,
    /// The bytes.
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
struct Inner {
    shared: PgShared,
    volume: String,
    layout: Layout,
    limits: FolderLimits,
    history_keep: u32,
    read_only: bool,
    excluded: Vec<String>,
    #[cfg(feature = "conformance")]
    fail_after_version: AtomicBool,
    /// The files that the next seed writes before it stops with a fault. Only the contract suite sets it.
    #[cfg(feature = "conformance")]
    seed_stop_after: std::sync::atomic::AtomicU64,
    /// The full reads of the counts of 2.30 that this store made. Only the contract suite reads it.
    #[cfg(feature = "conformance")]
    counts_reads: std::sync::atomic::AtomicU64,
    /// The stored rows that the read before a seed hashed. Only the contract suite reads it.
    #[cfg(feature = "conformance")]
    hashed_rows: std::sync::atomic::AtomicU64,
    /// A stop of the next seed between two files, for a test that writes with another instance. Only the contract
    /// suite sets it.
    #[cfg(feature = "conformance")]
    seed_gate: std::sync::Mutex<Option<SeedGate>>,
}

/// The stop of the seed between two files: the seed tells `reached`, then waits for `resume`.
#[cfg(feature = "conformance")]
#[derive(Debug)]
struct SeedGate {
    after: u64,
    reached: Arc<tokio::sync::Notify>,
    resume: Arc<tokio::sync::Notify>,
}

/// The files of the profile `postgres`: the rows of PostgreSQL (2.19). A clone is cheap.
#[derive(Debug, Clone)]
pub struct PgFileStore {
    inner: Arc<Inner>,
}

/// The counts of 2.30 that a write can change.
#[derive(Debug, Default)]
struct Counts {
    files: u64,
    bytes: u64,
    inventories: BTreeSet<String>,
    playbooks: u64,
}

/// What the seed holds between two files: the counts of 2.30 and the highest change number of the table that they
/// are the counts of.
#[derive(Debug)]
struct SeedState {
    counts: Counts,
    mark: i64,
}

/// One row to write: a new content, or a delete when `new` is `None`.
#[derive(Debug)]
struct Item {
    path: String,
    new: Option<Vec<u8>>,
    kind: VersionKind,
    /// The bytes that the live row holds now, for the version `external` (2.15).
    current: Option<Vec<u8>>,
}

/// One row of the read of the files.
#[derive(Debug)]
struct Row {
    path: String,
    bytes: Option<Vec<u8>>,
    len: Option<i64>,
    version: i64,
    change_seq: i64,
}

enum Verdict {
    /// A name that starts with `.` is not a name of the folder model (2.1).
    Skip,
    Reject(RejectReason),
    Valid(RelPath),
}

/// What the seed knows about a path (2.29).
#[derive(Debug)]
enum Held {
    /// The path has no version of any kind and no row.
    Never,
    /// The head version has the kind `delete`.
    Deleted,
    /// The path has versions and the head is not a delete: the SHA-256 of the bytes of its row, if the row has bytes and
    /// the read hashed them (a row of another length than the file of the folder is not hashed).
    Stored(Option<Vec<u8>>),
}

impl Held {
    /// Classify a path from the kind of its head version, the existence of its row and the SHA-256 of its bytes. A
    /// row that has no version at all (an outside writer made it) counts as held: the seed never replaces it.
    fn of(kind: Option<String>, has_row: bool, digest: Option<Vec<u8>>) -> Held {
        match kind {
            Some(kind) if kind == VersionKind::Delete.name() => Held::Deleted,
            Some(_) => Held::Stored(digest),
            None if has_row => Held::Stored(digest),
            None => Held::Never,
        }
    }

    /// The count of a held path, or `None` for a path that the seed creates.
    fn outcome(&self, bytes: &[u8]) -> Option<SeedOutcome> {
        match self {
            Held::Never => None,
            Held::Deleted => Some(SeedOutcome::Deleted),
            Held::Stored(Some(stored)) if stored.as_slice() == &Etag::of(bytes).as_bytes()[..] => {
                Some(SeedOutcome::Unchanged)
            }
            Held::Stored(_) => Some(SeedOutcome::Kept),
        }
    }
}

/// Add one result to the report of the seed.
fn count<'a>(report: &mut SeedReport, kept: &mut Vec<&'a RelPath>, path: &'a RelPath, outcome: SeedOutcome) {
    match outcome {
        SeedOutcome::Created => report.created += 1,
        SeedOutcome::Unchanged => report.unchanged += 1,
        SeedOutcome::Kept => {
            report.kept += 1;
            kept.push(path);
        }
        SeedOutcome::Deleted => report.deleted += 1,
    }
}

fn unavailable(text: impl Into<String>) -> StoreError {
    StoreError::Unavailable(text.into())
}

fn to_i64(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn to_u64(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

/// Check a path that a transfer command gives (2.29). The path breaks no rule that a row cannot keep.
fn check_raw_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.len() > MAX_PATH_BYTES {
        return Err(format!("{path:?}: a path has 1 to {MAX_PATH_BYTES} bytes"));
    }
    if path.contains('\0') {
        return Err(format!("{path:?}: a path has no U+0000"));
    }
    if path.split('/').any(|s| s.is_empty() || s == "." || s == "..") {
        return Err(format!("{path:?}: a path has no empty segment, no `.` and no `..`"));
    }
    if path.split('/').any(|s| s.starts_with('.')) {
        return Err(format!("{path:?}: a name that starts with `.` is not a name of the folder model (2.1)"));
    }
    Ok(())
}

impl PgFileStore {
    /// Open the files of one volume on the pool of an open store. The call makes the row of `volumes` when
    /// the volume has none (2.19). It fails with `Unavailable` when the database does not answer.
    pub async fn open(shared: &PgShared, settings: &PgFilesSettings) -> Result<PgFileStore, StoreError> {
        if !settings.read_only && (settings.history_keep == 0 || settings.history_keep > HISTORY_KEEP_MAX) {
            return Err(unavailable(format!(
                "storage.volume.history_keep: expected 1 to {HISTORY_KEEP_MAX}, found {}",
                settings.history_keep
            )));
        }
        let inner = Inner {
            shared: shared.clone(),
            volume: settings.volume.as_str().to_string(),
            layout: settings.layout.clone(),
            limits: settings.limits,
            history_keep: settings.history_keep,
            read_only: settings.read_only,
            excluded: settings.layout.excluded_dirs.iter().map(|d| d.as_str().to_string()).collect(),
            #[cfg(feature = "conformance")]
            fail_after_version: AtomicBool::new(false),
            #[cfg(feature = "conformance")]
            seed_stop_after: std::sync::atomic::AtomicU64::new(u64::MAX),
            #[cfg(feature = "conformance")]
            counts_reads: std::sync::atomic::AtomicU64::new(0),
            #[cfg(feature = "conformance")]
            hashed_rows: std::sync::atomic::AtomicU64::new(0),
            #[cfg(feature = "conformance")]
            seed_gate: std::sync::Mutex::new(None),
        };
        let mut conn = inner.shared.conn().await?;
        // One transaction under the barrier in exclusive mode: two instances with two volume ids cannot both
        // pass the check below and both insert.
        let tx = conn.transaction().await?;
        tx.execute("SELECT pg_advisory_xact_lock($1)", &[&BARRIER_LOCK]).await?;
        // One database holds one volume (2.19): a row with another id stops the start, and nothing is written.
        if let Some(other) = tx.query_opt("SELECT id FROM volumes WHERE id <> $1 LIMIT 1", &[&inner.volume]).await? {
            let id: String = other.try_get(0)?;
            return Err(unavailable(format!("storage.volume: the database holds the volume {id}")));
        }
        tx.execute(
            "INSERT INTO volumes (id, created_at) VALUES ($1, $2) ON CONFLICT (id) DO NOTHING",
            &[&inner.volume, &SystemTime::now()],
        )
        .await?;
        tx.commit().await?;
        Ok(PgFileStore { inner: Arc::new(inner) })
    }

    /// Make the next write of a file stop after it stored its versions and before it writes the row. The state
    /// is the one that a crash between two steps leaves in the profile `volume`. In the profile `postgres`, an
    /// outside writer can make it (2.15). The failure happens one time. Only the contract suite calls it.
    #[cfg(feature = "conformance")]
    pub fn fail_next_write_after_version(&self) {
        self.inner.fail_after_version.store(true, Ordering::SeqCst);
    }

    /// Make the next `seed_files` stop with a fault after it wrote `files` files. The files stay, as after a crash
    /// (2.29). The fault happens one time. Only the contract suite calls it.
    #[cfg(feature = "conformance")]
    pub fn fail_next_seed_after(&self, files: u64) {
        self.inner.seed_stop_after.store(files, Ordering::SeqCst);
    }

    /// The count of full reads of the counts of 2.30 that this store made. Only the contract suite calls it.
    #[cfg(feature = "conformance")]
    pub fn counts_reads(&self) -> u64 {
        self.inner.counts_reads.load(Ordering::SeqCst)
    }

    /// The count of stored rows that the reads before a seed hashed in this store. A row of another length than the
    /// file of the folder is not hashed. Only the contract suite calls it.
    #[cfg(feature = "conformance")]
    pub fn hashed_rows(&self) -> u64 {
        self.inner.hashed_rows.load(Ordering::SeqCst)
    }

    /// Make the next `seed_files` stop after it wrote `files` files: it notifies `reached` and waits for `resume`.
    /// The stop happens one time. Only the contract suite calls it.
    #[cfg(feature = "conformance")]
    pub fn gate_next_seed_after(
        &self,
        files: u64,
        reached: Arc<tokio::sync::Notify>,
        resume: Arc<tokio::sync::Notify>,
    ) {
        *self.inner.seed_gate.lock().expect("the gate lock") = Some(SeedGate { after: files, reached, resume });
    }

    /// Write a list of files as versions of kind `import`, and each other file of the store as a version of
    /// kind `delete`, in one transaction (2.29). A path can break the name rule of 2.1: the store keeps such a
    /// file, and the model refuses it (2.7).
    pub async fn import_raw(&self, files: &[RawFile]) -> Result<ImportReport, StoreError> {
        self.inner.import_raw(files).await
    }

    /// Read the current files in one read transaction (2.29). A name that starts with `.` and a path of
    /// `excluded_dirs` are not files of the volume, so the answer has none of them. A path that no folder can
    /// hold gives `Corrupt`.
    pub async fn export_raw(&self) -> Result<Vec<RawFile>, StoreError> {
        self.inner.export_raw().await
    }
}

impl Inner {
    /// The check that comes first in each method that writes a file (2.32): no connection, no lock.
    fn deny_write(&self) -> Result<(), StoreError> {
        if self.read_only { Err(StoreError::ReadOnly) } else { Ok(()) }
    }

    fn max_depth(&self) -> usize {
        usize::try_from(self.limits.max_file_depth).unwrap_or(usize::MAX)
    }

    fn excluded(&self, path: &str) -> bool {
        self.excluded.iter().any(|d| path == d || path.strip_prefix(d.as_str()).is_some_and(|r| r.starts_with('/')))
    }

    #[cfg(feature = "conformance")]
    fn take_fault(&self) -> bool {
        self.fail_after_version.swap(false, Ordering::SeqCst)
    }

    #[cfg(not(feature = "conformance"))]
    fn take_fault(&self) -> bool {
        false
    }

    /// Step 1 of 2.12 for the path: it is not in an excluded folder, and it has no more segments than the limit.
    fn check_path(&self, path: &RelPath) -> Result<(), StoreError> {
        if self.excluded(path.as_str()) {
            return Err(StoreError::NotFound);
        }
        if path.depth() as u64 > u64::from(self.limits.max_file_depth) {
            return Err(StoreError::LimitExceeded {
                limit: "limits.max_file_depth",
                max: u64::from(self.limits.max_file_depth),
            });
        }
        Ok(())
    }

    /// Step 1 of 2.12 for the bytes: the size limit and the text rules of 2.4.
    fn check_bytes(&self, bytes: &[u8]) -> Result<(), StoreError> {
        if bytes.len() as u64 > self.limits.max_file_bytes {
            return Err(StoreError::LimitExceeded { limit: "limits.max_file_bytes", max: self.limits.max_file_bytes });
        }
        let text = std::str::from_utf8(bytes)
            .map_err(|e| StoreError::InvalidFile(format!("the file is not valid UTF-8 (byte {})", e.valid_up_to())))?;
        text::check(text).map_err(|problem| StoreError::InvalidFile(problem.to_string()))
    }

    /// A hosts file with more hosts than `limits.max_hosts_per_inventory` gives `limit_exceeded` (2.30).
    fn check_hosts(&self, path: &RelPath, bytes: &[u8]) -> Result<(), StoreError> {
        let class = folder::classify(path, bytes, &self.layout);
        if class != FileClass::Inventory {
            return Ok(());
        }
        let mut map = FileMap::new(self.layout.clone());
        map.insert(FileEntry::new(path.clone(), bytes.to_vec(), class));
        if let Err(FolderError::OverLimit { limit, max, .. }) = folder::read(&map, &self.limits) {
            return Err(StoreError::LimitExceeded { limit, max });
        }
        Ok(())
    }

    /// Judge the path of a row. A row that an outside writer made can hold any text.
    fn judge(&self, text: &str) -> Verdict {
        if text.split('/').any(|s| s.starts_with('.')) {
            return Verdict::Skip;
        }
        match RelPath::parse(text, self.max_depth()) {
            Ok(path) => Verdict::Valid(path),
            Err(_) => match RelPath::parse(text, usize::MAX) {
                Ok(_) => Verdict::Reject(RejectReason::TooDeep),
                Err(_) => Verdict::Reject(RejectReason::BadName),
            },
        }
    }

    /// Begin a write: one transaction that locks the row of the volume, then holds the barrier in shared mode
    /// (2.19). The lock of the row of `volumes` makes two writes of the volume run in turn, so the counts of 2.30
    /// that a write reads stay true until it commits. The row comes first, so a write that waits for the row
    /// holds no barrier, and a poll waits for one write at most. The barrier comes before the first value of the
    /// sequence. Each write takes the same locks in the same order: the volume, the barrier, the paths.
    async fn begin_write<'a>(
        &self,
        conn: &'a mut deadpool_postgres::Object,
    ) -> Result<deadpool_postgres::Transaction<'a>, StoreError> {
        let tx = conn.transaction().await?;
        let volume = tx.query_opt("SELECT 1 FROM volumes WHERE id = $1 FOR UPDATE", &[&self.volume]).await?;
        if volume.is_none() {
            return Err(StoreError::Corrupt("the row of the volume is missing in the table volumes".to_string()));
        }
        tx.execute("SELECT pg_advisory_xact_lock_shared($1)", &[&BARRIER_LOCK]).await?;
        Ok(tx)
    }

    /// Lock the row of a path and read its bytes. A row with no bytes is a deleted file: the answer is `None`.
    async fn lock_current(&self, tx: &Transaction<'_>, path: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let row = tx
            .query_opt("SELECT bytes FROM files WHERE volume = $1 AND path = $2 FOR UPDATE", &[&self.volume, &path])
            .await?;
        let bytes: Option<Vec<u8>> = match row {
            Some(row) => row.try_get(0)?,
            None => None,
        };
        if let Some(bytes) = &bytes
            && bytes.len() as u64 > self.limits.max_file_bytes
        {
            return Err(StoreError::LimitExceeded { limit: "limits.max_file_bytes", max: self.limits.max_file_bytes });
        }
        Ok(bytes)
    }

    /// Read the counts of 2.30 of the live files. The files of `excluded_dirs` are not files of the volume.
    async fn read_counts(&self, tx: &Transaction<'_>) -> Result<Counts, StoreError> {
        #[cfg(feature = "conformance")]
        self.counts_reads.fetch_add(1, Ordering::SeqCst);
        let sql = format!(
            "SELECT count(*)::bigint, COALESCE(sum(octet_length(bytes)), 0)::bigint, \
                    COALESCE(pg_catalog.array_agg(DISTINCT split_part(path, '/', $3::int)) \
                        FILTER (WHERE starts_with(path, $4) AND pg_catalog.array_length(string_to_array(path, '/'), 1) >= $5::int), \
                        '{{}}'::text[]), \
                    count(*) FILTER (WHERE starts_with(path, $6) AND (right(path, 4) = '.yml' OR right(path, 5) = '.yaml'))::bigint \
             FROM files WHERE volume = $1 AND bytes IS NOT NULL AND {NOT_EXCLUDED}"
        );
        let base = self.layout.inventories_dir.depth();
        let inventories_prefix = format!("{}/", self.layout.inventories_dir.as_str());
        let playbooks_prefix = format!("{}/", self.layout.playbooks_dir.as_str());
        let row = tx
            .query_one(
                &sql,
                &[
                    &self.volume,
                    &self.excluded,
                    &i32::try_from(base + 1).unwrap_or(i32::MAX),
                    &inventories_prefix,
                    &i32::try_from(base + 2).unwrap_or(i32::MAX),
                    &playbooks_prefix,
                ],
            )
            .await?;
        let inventories: Vec<String> = row.try_get(2)?;
        Ok(Counts {
            files: to_u64(row.try_get(0)?),
            bytes: to_u64(row.try_get(1)?),
            inventories: inventories.into_iter().collect(),
            playbooks: to_u64(row.try_get(3)?),
        })
    }

    /// A folder above the limit of the files or of the bytes gives `store_over_limit` to each write (2.30).
    fn check_not_over(&self, counts: &Counts) -> Result<(), StoreError> {
        if counts.files > u64::from(self.limits.max_volume_files) || counts.bytes > self.limits.max_volume_bytes {
            return Err(StoreError::StoreOverLimit);
        }
        Ok(())
    }

    /// Check the counts of 2.30 for a list of writes. Each entry is a path, the new size and the size of the
    /// live file that the write replaces. A path that has no live file adds a file.
    fn check_counts(&self, counts: &Counts, planned: &[(&RelPath, u64, Option<u64>)]) -> Result<(), StoreError> {
        self.check_limits(&self.plan_counts(counts, planned))
    }

    /// The counts after the planned writes: a path with `Some(old)` replaces `old` bytes, a path with `None` is new.
    fn plan_counts(&self, counts: &Counts, planned: &[(&RelPath, u64, Option<u64>)]) -> Counts {
        let mut c = Counts {
            files: counts.files,
            bytes: counts.bytes,
            inventories: counts.inventories.clone(),
            playbooks: counts.playbooks,
        };
        let base = self.layout.inventories_dir.depth();
        for (path, len, old) in planned {
            match old {
                Some(old) => c.bytes = c.bytes.saturating_sub(*old).saturating_add(*len),
                None => {
                    c.files += 1;
                    c.bytes = c.bytes.saturating_add(*len);
                    if path.is_under(&self.layout.inventories_dir)
                        && let Some(name) = path.segments().nth(base)
                        && path.depth() >= base + 2
                    {
                        c.inventories.insert(name.to_string());
                    }
                    let file = path.file_name();
                    if path.is_under(&self.layout.playbooks_dir)
                        && *path != &self.layout.playbooks_dir
                        && (file.ends_with(".yml") || file.ends_with(".yaml"))
                    {
                        c.playbooks += 1;
                    }
                }
            }
        }
        c
    }

    /// Compare the counts with the limits of 2.30.
    fn check_limits(&self, c: &Counts) -> Result<(), StoreError> {
        let limits = &self.limits;
        let over = |limit: &'static str, max: u64| Err(StoreError::LimitExceeded { limit, max });
        if c.files > u64::from(limits.max_volume_files) {
            return over("limits.max_volume_files", u64::from(limits.max_volume_files));
        }
        if c.bytes > limits.max_volume_bytes {
            return over("limits.max_volume_bytes", limits.max_volume_bytes);
        }
        if c.inventories.len() as u64 > u64::from(limits.max_inventories) {
            return over("limits.max_inventories", u64::from(limits.max_inventories));
        }
        if c.playbooks > u64::from(limits.max_playbooks) {
            return over("limits.max_playbooks", u64::from(limits.max_playbooks));
        }
        Ok(())
    }

    // -----------------------------------------------------------------------------------------
    // Load and poll (2.11, 2.19).

    /// Read the counts and the top change number, then the rows, in one transaction that holds the barrier in
    /// exclusive mode. The rows come in one statement. The transaction ends before the caller reads a row.
    /// `since` is the change number of the marks. With `all`, each live row has its bytes.
    async fn read_locked(&self, since: i64, all: bool) -> Result<(Counts, i64, Vec<Row>), StoreError> {
        let mut conn = self.shared.conn().await?;
        let tx = conn.transaction().await?;
        tx.execute("SELECT pg_advisory_xact_lock($1)", &[&BARRIER_LOCK]).await?;
        let sql = format!(
            "SELECT count(*) FILTER (WHERE bytes IS NOT NULL AND {NOT_EXCLUDED})::bigint, \
                    COALESCE(sum(octet_length(bytes)) FILTER (WHERE bytes IS NOT NULL AND {NOT_EXCLUDED}), 0)::bigint, \
                    COALESCE(max(change_seq), 0)::bigint \
             FROM files WHERE volume = $1"
        );
        let agg = tx.query_one(&sql, &[&self.volume, &self.excluded]).await?;
        let counts = Counts { files: to_u64(agg.try_get(0)?), bytes: to_u64(agg.try_get(1)?), ..Counts::default() };
        let top: i64 = agg.try_get(2)?;
        // A folder above a limit gives no rows, for the poll and for the load: the model keeps no file (2.30). The
        // caller decides with the counts, so the read never holds the rows of a folder that is too large.
        let rows = if counts.files > u64::from(self.limits.max_volume_files)
            || counts.bytes > self.limits.max_volume_bytes
        {
            Vec::new()
        } else {
            let sql = format!(
                "SELECT path, CASE WHEN ($5 OR change_seq > $4) AND octet_length(bytes)::bigint <= $3 THEN bytes END, \
                        octet_length(bytes)::bigint, version, change_seq \
                 FROM files WHERE volume = $1 AND {NOT_EXCLUDED} AND (bytes IS NOT NULL OR change_seq > $4) \
                 ORDER BY path COLLATE \"C\""
            );
            let max_file_bytes = to_i64(self.limits.max_file_bytes);
            let rows = tx.query(&sql, &[&self.volume, &self.excluded, &max_file_bytes, &since, &all]).await?;
            rows.iter()
                .map(|r| {
                    Ok(Row {
                        path: r.try_get(0)?,
                        bytes: r.try_get(1)?,
                        len: r.try_get(2)?,
                        version: r.try_get(3)?,
                        change_seq: r.try_get(4)?,
                    })
                })
                .collect::<Result<Vec<_>, tokio_postgres::Error>>()?
        };
        tx.commit().await?;
        Ok((counts, top, rows))
    }

    /// Sort the rows of a read: the files that are new or changed, the removed paths and the rejected files.
    fn sort_rows(&self, rows: Vec<Row>, since: i64, all: bool) -> (Vec<StoredFile>, Vec<RelPath>, Vec<Rejected>) {
        let (mut changed, mut removed, mut rejected) = (Vec::new(), Vec::new(), Vec::new());
        for row in rows {
            let verdict = self.judge(&row.path);
            let is_changed = all || row.change_seq > since;
            let Some(len) = row.len else {
                // A deleted row: the poll reports it as a removed path.
                if let (Verdict::Valid(path), true) = (verdict, is_changed) {
                    removed.push(path);
                }
                continue;
            };
            match verdict {
                Verdict::Skip => {}
                Verdict::Reject(reason) => rejected.push(Rejected { path: row.path, reason }),
                Verdict::Valid(path) => {
                    if to_u64(len) > self.limits.max_file_bytes {
                        rejected.push(Rejected { path: row.path, reason: RejectReason::TooLarge });
                    } else if is_changed && let Some(bytes) = row.bytes {
                        let etag = Etag::of(&bytes);
                        changed.push(StoredFile { path, bytes, etag, version: to_u64(row.version) });
                    }
                }
            }
        }
        (changed, removed, rejected)
    }

    /// Read all live files. A folder above the limit of the files or of the bytes gives no file (2.30): the model
    /// keeps no file, and the load reads no row. The marks are then 0, so the poll above the limit gives
    /// `limit_exceeded`, and the first poll after an operator fixed the folder gives each file.
    async fn load(&self) -> Result<Loaded, StoreError> {
        let (counts, top, rows) = self.read_locked(i64::MAX, true).await?;
        if counts.files > u64::from(self.limits.max_volume_files) || counts.bytes > self.limits.max_volume_bytes {
            return Ok(Loaded {
                files: Vec::new(),
                rejected: Vec::new(),
                marks: Marks::Postgres { change_seq: 0 },
                revision: to_u64(top),
            });
        }
        let (files, _removed, rejected) = self.sort_rows(rows, i64::MAX, true);
        Ok(Loaded { files, rejected, marks: Marks::Postgres { change_seq: top }, revision: to_u64(top) })
    }

    async fn poll(&self, marks: &Marks) -> Result<Changes, StoreError> {
        let Marks::Postgres { change_seq } = marks else {
            return Err(StoreError::Unsupported("the marks of the profile volume do not fit the profile postgres"));
        };
        // The read gives all live rows for the list of the rejected files, and the changed bytes.
        let (counts, top, rows) = self.read_locked(*change_seq, false).await?;
        if counts.files > u64::from(self.limits.max_volume_files) {
            return Err(StoreError::LimitExceeded {
                limit: "limits.max_volume_files",
                max: u64::from(self.limits.max_volume_files),
            });
        }
        if counts.bytes > self.limits.max_volume_bytes {
            return Err(StoreError::LimitExceeded {
                limit: "limits.max_volume_bytes",
                max: self.limits.max_volume_bytes,
            });
        }
        let (changed, removed, rejected) = self.sort_rows(rows, *change_seq, false);
        Ok(Changes { changed, removed, rejected, marks: Marks::Postgres { change_seq: top }, revision: to_u64(top) })
    }

    // -----------------------------------------------------------------------------------------
    // Reads of one file and of the versions (2.11, 2.15).

    async fn get(&self, path: &RelPath) -> Result<StoredFile, StoreError> {
        if self.excluded(path.as_str()) {
            return Err(StoreError::NotFound);
        }
        let conn = self.shared.conn().await?;
        let row = conn
            .query_opt(
                "SELECT CASE WHEN octet_length(bytes)::bigint > $3 THEN NULL ELSE bytes END, \
                        octet_length(bytes)::bigint, version \
                 FROM files WHERE volume = $1 AND path = $2 AND bytes IS NOT NULL",
                &[&self.volume, &path.as_str(), &to_i64(self.limits.max_file_bytes)],
            )
            .await?;
        let Some(row) = row else { return Err(StoreError::NotFound) };
        let bytes: Option<Vec<u8>> = row.try_get(0)?;
        let version: i64 = row.try_get(2)?;
        match bytes {
            Some(bytes) => {
                Ok(StoredFile { path: path.clone(), etag: Etag::of(&bytes), bytes, version: to_u64(version) })
            }
            None => Err(StoreError::LimitExceeded { limit: "limits.max_file_bytes", max: self.limits.max_file_bytes }),
        }
    }

    async fn history(&self, path: &RelPath) -> Result<Vec<VersionInfo>, StoreError> {
        if self.excluded(path.as_str()) {
            return Err(StoreError::NotFound);
        }
        let conn = self.shared.conn().await?;
        let rows = conn
            .query(
                "SELECT version, kind, etag, saved_at FROM file_versions WHERE volume = $1 AND path = $2 \
                 ORDER BY version",
                &[&self.volume, &path.as_str()],
            )
            .await?;
        rows.iter().map(|r| info_of(path, r)).collect()
    }

    async fn version(&self, path: &RelPath, version: u64) -> Result<StoredVersion, StoreError> {
        if self.excluded(path.as_str()) {
            return Err(StoreError::NotFound);
        }
        let conn = self.shared.conn().await?;
        let row = conn
            .query_opt(
                "SELECT version, kind, etag, saved_at, bytes FROM file_versions \
                 WHERE volume = $1 AND path = $2 AND version = $3",
                &[&self.volume, &path.as_str(), &to_i64(version)],
            )
            .await?;
        let Some(row) = row else { return Err(StoreError::NotFound) };
        Ok(StoredVersion { info: info_of(path, &row)?, bytes: row.try_get(4)? })
    }

    // -----------------------------------------------------------------------------------------
    // The writes (2.12, 2.13, 2.14).

    async fn put(&self, path: &RelPath, bytes: &[u8], precondition: &Precondition) -> Result<Written, StoreError> {
        self.deny_write()?;
        self.check_path(path)?;
        self.check_bytes(bytes)?;
        let mut conn = self.shared.conn().await?;
        let tx = self.begin_write(&mut conn).await?;
        let counts = self.read_counts(&tx).await?;
        self.check_not_over(&counts)?;
        let current = self.lock_current(&tx, path.as_str()).await?;
        match (precondition, &current) {
            (Precondition::Create, Some(_)) => return Err(StoreError::AlreadyExists),
            (Precondition::Etag(want), Some(cur)) if *want != Etag::of(cur) => {
                return Err(StoreError::Conflict { current: Some(Etag::of(cur)) });
            }
            (Precondition::Etag(_), None) => return Err(StoreError::Conflict { current: None }),
            _ => {}
        }
        let old = current.as_ref().map(|c| c.len() as u64);
        self.check_counts(&counts, &[(path, bytes.len() as u64, old)])?;
        self.check_hosts(path, bytes)?;
        let kind = if current.is_some() { VersionKind::Save } else { VersionKind::Create };
        let item = Item { path: path.as_str().to_string(), new: Some(bytes.to_vec()), kind, current };
        let created = matches!(precondition, Precondition::Create);
        let written = self.finish(tx, vec![item], created).await?;
        Ok(Written { path: path.clone(), version: written[0], etag: Etag::of(bytes) })
    }

    async fn edit(&self, path: &RelPath, request: &EditRequest) -> Result<EditResult, StoreError> {
        self.deny_write()?;
        self.check_path(path)?;
        let mut conn = self.shared.conn().await?;
        let tx = self.begin_write(&mut conn).await?;
        let counts = self.read_counts(&tx).await?;
        self.check_not_over(&counts)?;
        let current = self.lock_current(&tx, path.as_str()).await?;
        let class = folder::classify(path, current.as_deref().unwrap_or(&[]), &self.layout);
        let etag = current.as_deref().map(Etag::of);
        let outcome = edit_value_at(path, current.as_deref(), etag.as_ref(), class, request, &self.limits)?;
        match outcome {
            EditOutcome::Unchanged => match etag {
                Some(etag) => Ok(EditResult::Unchanged { etag }),
                None => Err(StoreError::Edit(EditError::Unsupported {
                    reason: "the edit reported no change for a file that does not exist".to_string(),
                })),
            },
            EditOutcome::Written { bytes, value } => {
                self.check_bytes(&bytes)?;
                let old = current.as_ref().map(|c| c.len() as u64);
                self.check_counts(&counts, &[(path, bytes.len() as u64, old)])?;
                self.check_hosts(path, &bytes)?;
                let item = Item {
                    path: path.as_str().to_string(),
                    new: Some(bytes.clone()),
                    kind: VersionKind::Edit,
                    current,
                };
                let written = self.finish(tx, vec![item], false).await?;
                Ok(EditResult::Written {
                    written: Written { path: path.clone(), version: written[0], etag: Etag::of(&bytes) },
                    value,
                })
            }
        }
    }

    async fn create_files(&self, files: &[NewFileBytes]) -> Result<Vec<Written>, StoreError> {
        self.deny_write()?;
        let mut names = BTreeSet::new();
        for file in files {
            self.check_path(&file.path)?;
            self.check_bytes(&file.bytes)?;
            if !names.insert(file.path.as_str()) {
                return Err(StoreError::InvalidFile(format!("the request names the path {} two times", file.path)));
            }
        }
        let mut conn = self.shared.conn().await?;
        let tx = self.begin_write(&mut conn).await?;
        let counts = self.read_counts(&tx).await?;
        self.check_not_over(&counts)?;
        // The rows are locked in the order of the paths, so two requests never wait for each other in a circle.
        for path in &names {
            if self.lock_current(&tx, path).await?.is_some() {
                return Err(StoreError::AlreadyExists);
            }
        }
        let planned: Vec<(&RelPath, u64, Option<u64>)> =
            files.iter().map(|f| (&f.path, f.bytes.len() as u64, None)).collect();
        self.check_counts(&counts, &planned)?;
        for file in files {
            self.check_hosts(&file.path, &file.bytes)?;
        }
        let items = files
            .iter()
            .map(|f| Item {
                path: f.path.as_str().to_string(),
                new: Some(f.bytes.clone()),
                kind: VersionKind::Create,
                current: None,
            })
            .collect();
        let versions = self.finish(tx, items, true).await?;
        Ok(files
            .iter()
            .zip(versions)
            .map(|(f, version)| Written { path: f.path.clone(), version, etag: Etag::of(&f.bytes) })
            .collect())
    }

    /// Write the items, then end the transaction. A unique key that two writers want gives `AlreadyExists` for
    /// a create and `Conflict` for another write. The test hook can stop after the versions (2.15).
    async fn finish(
        &self,
        tx: deadpool_postgres::Transaction<'_>,
        items: Vec<Item>,
        create: bool,
    ) -> Result<Vec<u64>, StoreError> {
        Ok(self.finish_marked(tx, items, create).await?.0)
    }

    /// `finish`, with the highest change number that the write took (0 when it took none).
    async fn finish_marked(
        &self,
        tx: deadpool_postgres::Transaction<'_>,
        items: Vec<Item>,
        create: bool,
    ) -> Result<(Vec<u64>, i64), StoreError> {
        let stop = self.take_fault();
        let result = self.write_items(&tx, &items, stop).await;
        match result {
            Ok(Some(versions)) => {
                tx.commit().await?;
                Ok(versions)
            }
            Ok(None) => {
                tx.commit().await?;
                Err(unavailable("a fault of the test stopped the write after its versions"))
            }
            Err(StoreError::AlreadyExists) if !create => Err(StoreError::Conflict { current: None }),
            Err(e) => Err(e),
        }
    }

    /// Steps 4 to 6 of 2.12 for a list of items, in chunks: the versions, the rows, and the removal of the
    /// versions above `history_keep` (2.15). It answers the number of the new version of each item.
    async fn write_items(
        &self,
        tx: &PoolTx<'_>,
        items: &[Item],
        stop: bool,
    ) -> Result<Option<(Vec<u64>, i64)>, StoreError> {
        let at = SystemTime::now();
        let mut numbers = Vec::with_capacity(items.len());
        let mut mark = 0i64;
        let mut start = 0;
        while start < items.len() {
            let mut end = start;
            let mut bytes = 0usize;
            while end < items.len()
                && end - start < CHUNK_FILES
                && (end == start || bytes + items[end].new.as_ref().map_or(0, Vec::len) <= CHUNK_BYTES)
            {
                bytes += items[end].new.as_ref().map_or(0, Vec::len);
                end += 1;
            }
            match self.write_chunk(tx, &items[start..end], at, stop).await? {
                Some((chunk, taken)) => {
                    numbers.extend(chunk);
                    mark = mark.max(taken);
                }
                None => return Ok(None),
            }
            start = end;
        }
        Ok(Some((numbers, mark)))
    }

    async fn write_chunk(
        &self,
        tx: &PoolTx<'_>,
        chunk: &[Item],
        at: SystemTime,
        stop: bool,
    ) -> Result<Option<(Vec<u64>, i64)>, StoreError> {
        let paths: Vec<&str> = chunk.iter().map(|i| i.path.as_str()).collect();
        let heads = cached_query(
            tx,
            "SELECT DISTINCT ON (path) path, version, etag FROM file_versions \
             WHERE volume = $1 AND path = ANY($2::text[]) ORDER BY path, version DESC",
            &[&self.volume, &paths],
        )
        .await?;
        let mut head: BTreeMap<String, (i64, Option<Vec<u8>>)> = BTreeMap::new();
        for row in &heads {
            head.insert(row.try_get(0)?, (row.try_get(1)?, row.try_get(2)?));
        }
        // The versions to insert, and the rows to write.
        let (mut v_paths, mut v_numbers, mut v_kinds) = (Vec::new(), Vec::new(), Vec::new());
        let mut v_bytes: Vec<Option<Vec<u8>>> = Vec::new();
        let mut v_etags: Vec<Option<Vec<u8>>> = Vec::new();
        let (mut f_paths, mut f_bytes, mut f_etags, mut f_numbers) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut p_paths, mut p_upto) = (Vec::new(), Vec::new());
        let mut numbers = Vec::with_capacity(chunk.len());
        let keep = i64::from(self.history_keep);
        for item in chunk {
            let known = head.get(&item.path);
            let mut next = known.map_or(0, |h| h.0) + 1;
            let current_etag = item.current.as_deref().map(|b| Etag::of(b).as_bytes().to_vec());
            if item.current.is_some() && known.and_then(|h| h.1.clone()) != current_etag {
                // 2.15: the bytes that this write replaces are not the head version. Keep them first.
                v_paths.push(item.path.as_str());
                v_numbers.push(next);
                v_kinds.push(VersionKind::External.name());
                v_bytes.push(item.current.clone());
                v_etags.push(current_etag);
                next += 1;
            }
            let new_etag = item.new.as_deref().map(|b| Etag::of(b).as_bytes().to_vec());
            v_paths.push(item.path.as_str());
            v_numbers.push(next);
            v_kinds.push(item.kind.name());
            v_bytes.push(item.new.clone());
            v_etags.push(new_etag.clone());
            f_paths.push(item.path.as_str());
            f_bytes.push(item.new.clone());
            f_etags.push(new_etag);
            f_numbers.push(next);
            if next - keep > 0 {
                p_paths.push(item.path.as_str());
                p_upto.push(next - keep);
            }
            numbers.push(to_u64(next));
        }
        let versions_sql = "INSERT INTO file_versions (volume, path, version, kind, bytes, etag, saved_at) \
             SELECT $1, t.path, t.version, t.kind, t.bytes, t.etag, $7 \
             FROM ROWS FROM (pg_catalog.unnest($2::text[]), pg_catalog.unnest($3::bigint[]), pg_catalog.unnest($4::text[]), \
                             pg_catalog.unnest($5::bytea[]), pg_catalog.unnest($6::bytea[])) \
                  AS t(path, version, kind, bytes, etag)";
        let versions_stmt = tx.prepare_cached(versions_sql).await?;
        let versions_args: Params<'_> = &[&self.volume, &v_paths, &v_numbers, &v_kinds, &v_bytes, &v_etags, &at];
        if stop {
            tx.execute(&versions_stmt, versions_args).await.map_err(map_unique)?;
            return Ok(None);
        }
        let files_sql = "INSERT INTO files (volume, path, bytes, etag, version, change_seq, updated_at) \
             SELECT $1, t.path, t.bytes, t.etag, t.version, pg_catalog.nextval('pupitre.pupitre_change_seq'::regclass), $6 \
             FROM ROWS FROM (pg_catalog.unnest($2::text[]), pg_catalog.unnest($3::bytea[]), pg_catalog.unnest($4::bytea[]), \
                             pg_catalog.unnest($5::bigint[])) AS t(path, bytes, etag, version) \
             ORDER BY t.path \
             ON CONFLICT (volume, path) DO UPDATE SET bytes = EXCLUDED.bytes, etag = EXCLUDED.etag, \
                 version = EXCLUDED.version, change_seq = EXCLUDED.change_seq, updated_at = EXCLUDED.updated_at \
             RETURNING change_seq";
        let files_stmt = tx.prepare_cached(files_sql).await?;
        // The two statements go to the server together, after they are prepared. `biased` sends the versions first,
        // so they run in this order. The first fault is the one to report.
        let files_args: Params<'_> = &[&self.volume, &f_paths, &f_bytes, &f_etags, &f_numbers, &at];
        let (versions, rows) =
            tokio::join!(biased; tx.execute(&versions_stmt, versions_args), tx.query(&files_stmt, files_args));
        versions.map_err(map_unique)?;
        let mut mark = 0i64;
        for row in rows.map_err(map_unique)? {
            mark = mark.max(row.try_get::<_, i64>(0)?);
        }
        if !p_paths.is_empty() {
            cached_execute(
                tx,
                "DELETE FROM file_versions v USING ROWS FROM (pg_catalog.unnest($2::text[]), pg_catalog.unnest($3::bigint[])) AS t(path, upto) \
                 WHERE v.volume = $1 AND v.path = t.path AND v.version <= t.upto",
                &[&self.volume, &p_paths, &p_upto],
            )
            .await?;
        }
        Ok(Some((numbers, mark)))
    }

    // -----------------------------------------------------------------------------------------
    // The seed (2.29).

    /// One transaction of the seed (2.29, steps 1 to 5): lock the volume and take the barrier in shared mode, look
    /// for a version of the path, then check the limits and create the file, or count the held path.
    ///
    /// The seed keeps the counts of 2.30 and the highest change number that they hold (`state`). Under the lock of the
    /// volume, no other writer is at work. So the counts are the counts of the table when the highest change number of
    /// the table is the one that the seed holds. Each write of a file takes a new, higher change number, so any other
    /// writer breaks the equality. Then the seed reads the counts again, in this transaction. Else it does not read
    /// them, and the cost of a file does not grow with the count of the files that the store holds.
    ///
    /// The statements of steps 1 to 3 go to the server together, after they are prepared. The server runs them in the
    /// order sent, so the locks come first, in the order of 2.19, and each read runs after them. This saves one round
    /// trip for each statement.
    async fn seed_one(
        &self,
        path: &RelPath,
        bytes: &[u8],
        state: &mut Option<SeedState>,
    ) -> Result<SeedOutcome, StoreError> {
        let mut conn = self.shared.conn().await?;
        let tx = conn.transaction().await?;
        let text = path.as_str();
        // Prepare first: a prepare takes no lock and sends nothing that depends on the others. Then each statement
        // is sent in the order of 2.19, whatever the state of the cache of the connection.
        let lock_volume = tx.prepare_cached("SELECT 1 FROM volumes WHERE id = $1 FOR UPDATE").await?;
        let lock_barrier = tx.prepare_cached("SELECT pg_advisory_xact_lock_shared($1)").await?;
        let read_head = tx
            .prepare_cached(
                "SELECT kind FROM file_versions WHERE volume = $1 AND path = $2 ORDER BY version DESC LIMIT 1",
            )
            .await?;
        let read_row = tx.prepare_cached("SELECT sha256(bytes) FROM files WHERE volume = $1 AND path = $2").await?;
        // No filter on the volume: one database holds one volume (6.15), and the plain maximum is a read of the end
        // of the index, also when the table has no statistics yet.
        let read_mark = tx.prepare_cached("SELECT COALESCE(max(change_seq), 0)::bigint FROM files").await?;
        // `biased` polls the futures in this order, and the first poll of each one writes its statement to the
        // connection. So the volume lock goes first, then the barrier, then the three reads.
        let volume_args: Params<'_> = &[&self.volume];
        let barrier_args: Params<'_> = &[&BARRIER_LOCK];
        let path_args: Params<'_> = &[&self.volume, &text];
        let (volume, barrier, head, row, mark) = tokio::join!(
            biased;
            tx.query_opt(&lock_volume, volume_args),
            tx.execute(&lock_barrier, barrier_args),
            tx.query_opt(&read_head, path_args),
            tx.query_opt(&read_row, path_args),
            tx.query_one(&read_mark, &[]),
        );
        if volume?.is_none() {
            return Err(StoreError::Corrupt("the row of the volume is missing in the table volumes".to_string()));
        }
        barrier?;
        let kind: Option<String> = match head? {
            Some(head) => Some(head.try_get(0)?),
            None => None,
        };
        let held = match row? {
            Some(row) => Held::of(kind, true, row.try_get(0)?),
            None => Held::of(kind, false, None),
        };
        if let Some(outcome) = held.outcome(bytes) {
            return Ok(outcome);
        }
        let mark: i64 = mark?.try_get(0)?;
        let counts = match state.take() {
            Some(held) if held.mark == mark => held.counts,
            _ => self.read_counts(&tx).await?,
        };
        let planned = [(path, bytes.len() as u64, None)];
        let after = self.plan_counts(&counts, &planned);
        self.check_limits(&after)?;
        self.check_hosts(path, bytes)?;
        let item = Item {
            path: path.as_str().to_string(),
            new: Some(bytes.to_vec()),
            kind: VersionKind::Create,
            current: None,
        };
        let (_, written) = self.finish_marked(tx, vec![item], true).await?;
        *state = Some(SeedState { counts: after, mark: written });
        Ok(SeedOutcome::Created)
    }

    async fn seed_file(&self, path: &RelPath, bytes: &[u8]) -> Result<SeedOutcome, StoreError> {
        self.deny_write()?;
        self.check_path(path)?;
        self.check_bytes(bytes)?;
        self.seed_one(path, bytes, &mut None).await
    }

    /// Read, in one read transaction, the held state of each path and the counts of 2.30 of the live files.
    async fn seed_preread(&self, paths: &[&str], lengths: &[i64]) -> Result<(Vec<Held>, SeedState), StoreError> {
        let mut conn = self.shared.conn().await?;
        let tx = conn
            .build_transaction()
            .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
            .read_only(true)
            .start()
            .await?;
        let counts = self.read_counts(&tx).await?;
        let mark: i64 =
            tx.query_one("SELECT COALESCE(max(change_seq), 0)::bigint FROM files", &[]).await?.try_get(0)?;
        let rows = tx
            .query(
                "SELECT p.path, \
                        (SELECT v.kind FROM file_versions v WHERE v.volume = $1 AND v.path = p.path \
                         ORDER BY v.version DESC LIMIT 1), \
                        EXISTS (SELECT 1 FROM files f WHERE f.volume = $1 AND f.path = p.path), \
                        (SELECT sha256(f.bytes) FROM files f \
                         WHERE f.volume = $1 AND f.path = p.path AND octet_length(f.bytes) = p.len) \
                 FROM ROWS FROM (pg_catalog.unnest($2::text[]), pg_catalog.unnest($3::bigint[])) \
                      WITH ORDINALITY AS p(path, len, n) ORDER BY p.n",
                &[&self.volume, &paths, &lengths],
            )
            .await?;
        tx.commit().await?;
        let mut held = Vec::with_capacity(rows.len());
        for row in &rows {
            let item = Held::of(row.try_get(1)?, row.try_get(2)?, row.try_get(3)?);
            #[cfg(feature = "conformance")]
            if matches!(item, Held::Stored(Some(_))) {
                self.hashed_rows.fetch_add(1, Ordering::SeqCst);
            }
            held.push(item);
        }
        Ok((held, SeedState { counts, mark }))
    }

    #[cfg(feature = "conformance")]
    fn take_seed_fault(&self, written: u64) -> bool {
        let stop = self.seed_stop_after.load(std::sync::atomic::Ordering::SeqCst);
        if stop != u64::MAX && written >= stop {
            self.seed_stop_after.store(u64::MAX, std::sync::atomic::Ordering::SeqCst);
            return true;
        }
        false
    }

    #[cfg(not(feature = "conformance"))]
    fn take_seed_fault(&self, _written: u64) -> bool {
        false
    }

    /// The stop of a test between two files of the seed.
    #[cfg(feature = "conformance")]
    async fn seed_gate_point(&self, written: u64) {
        let gate = {
            let mut slot = self.seed_gate.lock().expect("the gate lock");
            if slot.as_ref().is_some_and(|g| written >= g.after) { slot.take() } else { None }
        };
        if let Some(gate) = gate {
            gate.reached.notify_one();
            gate.resume.notified().await;
        }
    }

    #[cfg(not(feature = "conformance"))]
    async fn seed_gate_point(&self, _written: u64) {}

    async fn seed_files(&self, files: &[NewFileBytes]) -> Result<SeedReport, StoreError> {
        self.deny_write()?;
        let mut sorted: Vec<&NewFileBytes> = files.iter().collect();
        sorted.sort_by(|a, b| a.path.as_str().as_bytes().cmp(b.path.as_str().as_bytes()));
        for pair in sorted.windows(2) {
            if pair[0].path == pair[1].path {
                return Err(StoreError::InvalidFile(format!("the seed names the path {} two times", pair[0].path)));
            }
        }
        for file in &sorted {
            self.check_path(&file.path)?;
            self.check_bytes(&file.bytes)?;
        }
        let mut report = SeedReport { files: sorted.len() as u64, ..SeedReport::default() };
        if sorted.is_empty() {
            return Ok(report);
        }
        let paths: Vec<&str> = sorted.iter().map(|f| f.path.as_str()).collect();
        // The read hashes a stored row only when its length is the length of the file of the folder: another length
        // means other bytes, so the hash of a large row costs nothing under `statement_timeout`.
        let lengths: Vec<i64> = sorted.iter().map(|f| to_i64(f.bytes.len() as u64)).collect();
        let (held, state) = self.seed_preread(&paths, &lengths).await?;
        let counts = &state.counts;
        let mut kept: Vec<&RelPath> = Vec::new();
        let mut to_create: Vec<&NewFileBytes> = Vec::new();
        for (file, held) in sorted.iter().zip(&held) {
            match held.outcome(&file.bytes) {
                None => to_create.push(file),
                Some(outcome) => count(&mut report, &mut kept, &file.path, outcome),
            }
        }
        // The pre-check of 2.29: when a file is new, the new files must fit in the limits of the files and the bytes.
        if !to_create.is_empty() {
            let m = to_create.len() as u64;
            let t: u64 = to_create.iter().map(|f| f.bytes.len() as u64).sum();
            if counts.files.saturating_add(m) > u64::from(self.limits.max_volume_files) {
                return Err(StoreError::LimitExceeded {
                    limit: "limits.max_volume_files",
                    max: u64::from(self.limits.max_volume_files),
                });
            }
            if counts.bytes.saturating_add(t) > self.limits.max_volume_bytes {
                return Err(StoreError::LimitExceeded {
                    limit: "limits.max_volume_bytes",
                    max: self.limits.max_volume_bytes,
                });
            }
        }
        let mut state = Some(state);
        for file in to_create {
            if self.take_seed_fault(report.created) {
                return Err(unavailable("a fault of the test stopped the seed"));
            }
            self.seed_gate_point(report.created).await;
            let outcome = self.seed_one(&file.path, &file.bytes, &mut state).await?;
            count(&mut report, &mut kept, &file.path, outcome);
        }
        kept.sort_by(|a, b| a.as_str().as_bytes().cmp(b.as_str().as_bytes()));
        report.kept_paths = kept.into_iter().take(SEED_KEPT_PATHS_MAX).cloned().collect();
        Ok(report)
    }

    async fn holds_no_file(&self) -> Result<bool, StoreError> {
        let conn = self.shared.conn().await?;
        // A deleted file has a row with no bytes. It is no file (2.32).
        let row = conn
            .query_one("SELECT EXISTS (SELECT 1 FROM files WHERE volume = $1 AND bytes IS NOT NULL)", &[&self.volume])
            .await?;
        let any: bool = row.try_get(0)?;
        Ok(!any)
    }

    // -----------------------------------------------------------------------------------------
    // Import and export (2.29).

    async fn import_raw(&self, files: &[RawFile]) -> Result<ImportReport, StoreError> {
        self.deny_write()?;
        let limits = &self.limits;
        if files.len() as u64 > u64::from(limits.max_volume_files) {
            return Err(StoreError::LimitExceeded {
                limit: "limits.max_volume_files",
                max: u64::from(limits.max_volume_files),
            });
        }
        let mut names = BTreeSet::new();
        let mut total = 0u64;
        for file in files {
            check_raw_path(&file.path).map_err(StoreError::InvalidFile)?;
            if self.excluded(&file.path) {
                return Err(StoreError::InvalidFile(format!(
                    "{:?}: the path is in an excluded folder (2.2)",
                    file.path
                )));
            }
            if file.bytes.len() as u64 > limits.max_file_bytes {
                return Err(StoreError::LimitExceeded { limit: "limits.max_file_bytes", max: limits.max_file_bytes });
            }
            total = total.saturating_add(file.bytes.len() as u64);
            if !names.insert(file.path.as_str()) {
                return Err(StoreError::InvalidFile(format!("the list names the path {:?} two times", file.path)));
            }
        }
        if total > limits.max_volume_bytes {
            return Err(StoreError::LimitExceeded { limit: "limits.max_volume_bytes", max: limits.max_volume_bytes });
        }
        let mut conn = self.shared.conn().await?;
        let tx = self.begin_write(&mut conn).await?;
        // Lock each row of the volume, in the order of the paths.
        let rows = tx
            .query(
                "SELECT path, bytes FROM files WHERE volume = $1 ORDER BY path COLLATE \"C\" FOR UPDATE",
                &[&self.volume],
            )
            .await?;
        let mut live: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for row in &rows {
            let bytes: Option<Vec<u8>> = row.try_get(1)?;
            if let Some(bytes) = bytes {
                live.insert(row.try_get(0)?, bytes);
            }
        }
        let mut items = Vec::with_capacity(files.len());
        for file in files {
            items.push(Item {
                path: file.path.clone(),
                new: Some(file.bytes.clone()),
                kind: VersionKind::Import,
                current: live.get(&file.path).cloned(),
            });
        }
        let mut deleted = 0u64;
        for (path, bytes) in &live {
            if !names.contains(path.as_str()) && !self.excluded(path) {
                items.push(Item {
                    path: path.clone(),
                    new: None,
                    kind: VersionKind::Delete,
                    current: Some(bytes.clone()),
                });
                deleted += 1;
            }
        }
        match self.write_items(&tx, &items, false).await {
            Ok(_) => {}
            Err(StoreError::AlreadyExists) => {
                return Err(unavailable("a writer made a file during the import: run the command again"));
            }
            Err(e) => return Err(e),
        }
        tx.commit().await?;
        Ok(ImportReport { imported: files.len() as u64, deleted })
    }

    /// Read the live files with their head version number, in one read transaction (2.29).
    async fn export_rows(&self) -> Result<Vec<(RawFile, u64)>, StoreError> {
        let mut conn = self.shared.conn().await?;
        let tx = conn
            .build_transaction()
            .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
            .read_only(true)
            .start()
            .await?;
        let sql = format!(
            "SELECT count(*)::bigint, COALESCE(sum(octet_length(bytes)), 0)::bigint FROM files \
             WHERE volume = $1 AND bytes IS NOT NULL AND {NOT_EXCLUDED}"
        );
        let agg = tx.query_one(&sql, &[&self.volume, &self.excluded]).await?;
        let (files, bytes): (i64, i64) = (agg.try_get(0)?, agg.try_get(1)?);
        if to_u64(files) > u64::from(self.limits.max_volume_files) {
            return Err(StoreError::LimitExceeded {
                limit: "limits.max_volume_files",
                max: u64::from(self.limits.max_volume_files),
            });
        }
        if to_u64(bytes) > self.limits.max_volume_bytes {
            return Err(StoreError::LimitExceeded {
                limit: "limits.max_volume_bytes",
                max: self.limits.max_volume_bytes,
            });
        }
        let sql = format!(
            "SELECT path, bytes, version FROM files WHERE volume = $1 AND bytes IS NOT NULL AND {NOT_EXCLUDED} \
             ORDER BY path COLLATE \"C\""
        );
        let rows = tx.query(&sql, &[&self.volume, &self.excluded]).await?;
        tx.commit().await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let path: String = row.try_get(0)?;
            if path.split('/').any(|s| s.starts_with('.')) {
                continue;
            }
            if let Err(reason) = check_raw_path(&path) {
                return Err(StoreError::Corrupt(format!("files.path: {reason}")));
            }
            let version: i64 = row.try_get(2)?;
            out.push((RawFile { path, bytes: row.try_get(1)? }, to_u64(version)));
        }
        Ok(out)
    }

    async fn export_raw(&self) -> Result<Vec<RawFile>, StoreError> {
        Ok(self.export_rows().await?.into_iter().map(|(file, _)| file).collect())
    }
}

/// A unique key that two writers want: the answer is `AlreadyExists`. The caller maps it again.
fn map_unique(e: tokio_postgres::Error) -> StoreError {
    if is_unique_violation(&e) { StoreError::AlreadyExists } else { e.into() }
}

fn info_of(path: &RelPath, row: &tokio_postgres::Row) -> Result<VersionInfo, StoreError> {
    let corrupt = |what: &str| StoreError::Corrupt(format!("file_versions {}: {what}", path.as_str()));
    let version: i64 = row.try_get(0)?;
    let kind: String = row.try_get(1)?;
    let etag: Option<Vec<u8>> = row.try_get(2)?;
    let saved_at: SystemTime = row.try_get(3)?;
    let etag = match etag {
        None => None,
        Some(raw) => Some(Etag::from_bytes(raw.try_into().map_err(|_| corrupt("the etag has not 32 bytes"))?)),
    };
    Ok(VersionInfo {
        version: to_u64(version),
        kind: VersionKind::from_name(&kind).ok_or_else(|| corrupt("the kind is not one of 2.15"))?,
        etag,
        saved_at: UtcMillis::from_system(saved_at),
    })
}

impl FileStore for PgFileStore {
    async fn load(&self) -> Result<Loaded, StoreError> {
        self.inner.load().await
    }

    async fn poll(&self, marks: &Marks) -> Result<Changes, StoreError> {
        self.inner.poll(marks).await
    }

    async fn get(&self, path: &RelPath) -> Result<StoredFile, StoreError> {
        self.inner.get(path).await
    }

    async fn put(&self, path: &RelPath, bytes: &[u8], precondition: &Precondition) -> Result<Written, StoreError> {
        self.inner.put(path, bytes, precondition).await
    }

    async fn edit(&self, path: &RelPath, request: &EditRequest) -> Result<EditResult, StoreError> {
        self.inner.edit(path, request).await
    }

    async fn create_files(&self, files: &[NewFileBytes]) -> Result<Vec<Written>, StoreError> {
        self.inner.create_files(files).await
    }

    async fn history(&self, path: &RelPath) -> Result<Vec<VersionInfo>, StoreError> {
        self.inner.history(path).await
    }

    async fn version(&self, path: &RelPath, version: u64) -> Result<StoredVersion, StoreError> {
        self.inner.version(path, version).await
    }

    async fn import_volume(&self, files: &[NewFileBytes]) -> Result<ImportReport, StoreError> {
        let raw: Vec<RawFile> =
            files.iter().map(|f| RawFile { path: f.path.as_str().to_string(), bytes: f.bytes.clone() }).collect();
        self.inner.import_raw(&raw).await
    }

    async fn export_volume(&self) -> Result<Vec<StoredFile>, StoreError> {
        let rows = self.inner.export_rows().await?;
        rows.into_iter()
            .map(|(f, version)| {
                let path = RelPath::parse(&f.path, usize::MAX).map_err(|_| {
                    StoreError::Corrupt(format!("files.path: {:?} breaks the name rule of 2.1", f.path))
                })?;
                Ok(StoredFile { path, etag: Etag::of(&f.bytes), bytes: f.bytes, version })
            })
            .collect()
    }

    async fn seed_file(&self, path: &RelPath, bytes: &[u8]) -> Result<SeedOutcome, StoreError> {
        self.inner.seed_file(path, bytes).await
    }

    async fn seed_files(&self, files: &[NewFileBytes]) -> Result<SeedReport, StoreError> {
        self.inner.seed_files(files).await
    }

    async fn holds_no_file(&self) -> Result<bool, StoreError> {
        self.inner.holds_no_file().await
    }
}
