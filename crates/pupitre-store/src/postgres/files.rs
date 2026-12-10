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
    Changes, EditResult, ImportReport, Loaded, Marks, NewFileBytes, Precondition, RejectReason, Rejected, StoreError,
    StoredFile, StoredVersion, VersionInfo, VersionKind, Written,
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
    /// `storage.volume.history_keep`: the versions kept for each file (2.15).
    pub history_keep: u32,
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
    excluded: Vec<String>,
    #[cfg(feature = "conformance")]
    fail_after_version: AtomicBool,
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
        if settings.history_keep == 0 || settings.history_keep > HISTORY_KEEP_MAX {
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
            excluded: settings.layout.excluded_dirs.iter().map(|d| d.as_str().to_string()).collect(),
            #[cfg(feature = "conformance")]
            fail_after_version: AtomicBool::new(false),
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
        tx: &Transaction<'_>,
        items: &[Item],
        stop: bool,
    ) -> Result<Option<Vec<u64>>, StoreError> {
        let at = SystemTime::now();
        let mut numbers = Vec::with_capacity(items.len());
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
                Some(chunk) => numbers.extend(chunk),
                None => return Ok(None),
            }
            start = end;
        }
        Ok(Some(numbers))
    }

    async fn write_chunk(
        &self,
        tx: &Transaction<'_>,
        chunk: &[Item],
        at: SystemTime,
        stop: bool,
    ) -> Result<Option<Vec<u64>>, StoreError> {
        let paths: Vec<&str> = chunk.iter().map(|i| i.path.as_str()).collect();
        let heads = tx
            .query(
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
        tx.execute(
            "INSERT INTO file_versions (volume, path, version, kind, bytes, etag, saved_at) \
             SELECT $1, t.path, t.version, t.kind, t.bytes, t.etag, $7 \
             FROM ROWS FROM (pg_catalog.unnest($2::text[]), pg_catalog.unnest($3::bigint[]), pg_catalog.unnest($4::text[]), \
                             pg_catalog.unnest($5::bytea[]), pg_catalog.unnest($6::bytea[])) \
                  AS t(path, version, kind, bytes, etag)",
            &[&self.volume, &v_paths, &v_numbers, &v_kinds, &v_bytes, &v_etags, &at],
        )
        .await
        .map_err(map_unique)?;
        if stop {
            return Ok(None);
        }
        tx.execute(
            "INSERT INTO files (volume, path, bytes, etag, version, change_seq, updated_at) \
             SELECT $1, t.path, t.bytes, t.etag, t.version, pg_catalog.nextval('pupitre.pupitre_change_seq'::regclass), $6 \
             FROM ROWS FROM (pg_catalog.unnest($2::text[]), pg_catalog.unnest($3::bytea[]), pg_catalog.unnest($4::bytea[]), \
                             pg_catalog.unnest($5::bigint[])) AS t(path, bytes, etag, version) \
             ORDER BY t.path \
             ON CONFLICT (volume, path) DO UPDATE SET bytes = EXCLUDED.bytes, etag = EXCLUDED.etag, \
                 version = EXCLUDED.version, change_seq = EXCLUDED.change_seq, updated_at = EXCLUDED.updated_at",
            &[&self.volume, &f_paths, &f_bytes, &f_etags, &f_numbers, &at],
        )
        .await
        .map_err(map_unique)?;
        if !p_paths.is_empty() {
            tx.execute(
                "DELETE FROM file_versions v USING ROWS FROM (pg_catalog.unnest($2::text[]), pg_catalog.unnest($3::bigint[])) AS t(path, upto) \
                 WHERE v.volume = $1 AND v.path = t.path AND v.version <= t.upto",
                &[&self.volume, &p_paths, &p_upto],
            )
            .await?;
        }
        Ok(Some(numbers))
    }

    // -----------------------------------------------------------------------------------------
    // Import and export (2.29).

    async fn import_raw(&self, files: &[RawFile]) -> Result<ImportReport, StoreError> {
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
}
