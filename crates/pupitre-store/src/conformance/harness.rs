// SPDX-License-Identifier: MIT OR Apache-2.0
//! The harness of the contract suites (2.31). A harness holds one store of one profile and the
//! means to make a state that a property needs: a clock that a test moves, an outside change of a
//! file or of a row, and a second open of the same store. Each harness has a `volume` side and a
//! `postgres` side.
//!
//! The harness also holds the builders of the run records that the suites use.
#![allow(clippy::unimplemented, unused_variables)]

use std::collections::BTreeMap;
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::time::Duration;

use pupitre_core::folder::model::{FolderLimits, HostName, InventoryName, Layout, RelPath, VolumeId};
use pupitre_core::ids::RunId;
use pupitre_core::run::{RunMode, RunRecord, RunStatus, Versions};
use pupitre_core::time::UtcMillis;

use crate::faults::{FaultPoint, Faults};
use crate::mac::SecretKey;
use crate::postgres::PgRunStore;
use crate::postgres::files::{BARRIER_LOCK, PgFileStore, PgFilesSettings};
use crate::postgres::testing::{PgTestEnv, TestDb};
use crate::sqlite::{SqliteRunStore, SqliteSettings};
use crate::store::{AnyFileStore, AnyRunStore, FileStore};
use crate::types::{Holds, HostLocks, StoreError};
use crate::volume::{VolumeFileStore, VolumeSettings};

/// The secret key of the stores that the harness opens (2.27).
pub const SECRET: [u8; 32] = [0x42; 32];

/// The size limit of the SQLite file of the harness: the reference value of `storage.sqlite.max_bytes` (6.10).
const MAX_BYTES: u64 = 4_294_967_296;

/// The profile that a suite runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// The profile `volume`: a folder and a SQLite file.
    Volume,
    /// The profile `postgres`: a database. The test needs the variables `PUPITRE_TEST_PG_*` that `tests/ci/store-pg.sh` sets.
    Postgres,
}

/// The versions that the stores of the `FileStore` harness keep for each path: `storage.volume.history_keep`
/// (2.15). The property `history_keep` writes more versions than this number.
pub const HISTORY_KEEP: u32 = 5;

/// The folder that the stores of the `FileStore` harness exclude (2.2): `storage.volume.excluded_dirs`.
pub const EXCLUDED_DIR: &str = "excluded";

/// The limits of 2.30 that the stores of the `FileStore` harness use. They are small, so a property can
/// reach a limit with a few bytes.
pub const FILE_LIMITS: FolderLimits = FolderLimits {
    max_volume_files: 200,
    max_volume_bytes: 1_048_576,
    max_file_bytes: 65_536,
    max_file_depth: 6,
    max_inventories: 10,
    max_hosts_per_inventory: 100,
    max_playbooks: 50,
    max_yaml_depth: 32,
};

/// The layout keys that the stores of the `FileStore` harness use (2.2).
pub fn file_layout() -> Layout {
    Layout {
        inventories_dir: RelPath::parse("inventories", 12).expect("a valid path"),
        playbooks_dir: RelPath::parse("playbooks", 12).expect("a valid path"),
        excluded_dirs: vec![RelPath::parse(EXCLUDED_DIR, 12).expect("a valid path")],
    }
}

/// The harness of the suite `FileStore`. A store of the harness has the folders `inventories` and
/// `playbooks`, the excluded folder `excluded`, the limits `FILE_LIMITS` and `HISTORY_KEEP` versions.
#[derive(Debug)]
pub struct FileHarness {
    /// The profile.
    pub profile: Profile,
    /// The store under test.
    pub store: AnyFileStore,
    volume: Option<FileVolume>,
    postgres: Option<TestDb>,
}

/// The parts of a store of the profile `volume` that the harness needs.
#[derive(Debug)]
struct FileVolume {
    // The folder goes away when the harness drops.
    _dir: TempDir,
    root: PathBuf,
    faults: Faults,
}

/// A folder in the temporary folder of the system. It goes away when the value drops.
#[derive(Debug)]
struct TempDir(PathBuf);

impl TempDir {
    fn make() -> TempDir {
        let mut random = [0u8; 8];
        // A failure of the random source of the system is a failure of the test machine.
        getrandom::fill(&mut random).expect("the system gives random bytes");
        let name: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let path = std::env::temp_dir().join(format!("pupitre-conformance-{name}"));
        std::fs::DirBuilder::new().mode(0o700).create(&path).expect("the temporary folder can be made");
        TempDir(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The parts of a store of the profile `volume` that the harness needs.
#[derive(Debug)]
struct VolumeParts {
    dir: TempDir,
    path: PathBuf,
}

/// The id of the volume of the `FileStore` harness in the profile `postgres`.
pub const FILE_VOLUME: &str = "ops";

/// The settings of the files of the profile `postgres` that the `FileStore` harness uses: the layout, the limits
/// and the history of the profile `volume`.
pub fn pg_files_settings() -> PgFilesSettings {
    PgFilesSettings {
        volume: VolumeId::parse(FILE_VOLUME).expect("a valid volume id"),
        layout: file_layout(),
        limits: FILE_LIMITS,
        history_keep: HISTORY_KEEP,
        read_only: false,
    }
}

/// The harness of the suite `RunStore`.
#[derive(Debug)]
pub struct RunHarness {
    /// The profile.
    pub profile: Profile,
    /// The store under test.
    pub store: AnyRunStore,
    volume: Option<VolumeParts>,
    postgres: Option<TestDb>,
}

impl FileHarness {
    /// Open an empty store of the profile.
    pub async fn open(profile: Profile) -> FileHarness {
        match profile {
            Profile::Volume => {
                let dir = TempDir::make();
                let root = dir.0.join("volume");
                for folder in [root.clone(), root.join("inventories"), root.join("playbooks")] {
                    std::fs::DirBuilder::new().mode(0o750).create(&folder).expect("a folder of the volume can be made");
                }
                let faults = Faults::new();
                let settings = VolumeSettings {
                    path: root.clone(),
                    sqlite_path: dir.0.join("state.sqlite"),
                    layout: file_layout(),
                    limits: FILE_LIMITS,
                    history_keep: HISTORY_KEEP,
                    read_only: false,
                };
                let store = VolumeFileStore::open_with(&settings, faults.clone()).expect("an empty volume opens");
                FileHarness {
                    profile,
                    store: AnyFileStore::Volume(store),
                    volume: Some(FileVolume { _dir: dir, root, faults }),
                    postgres: None,
                }
            }
            Profile::Postgres => {
                let db = PgTestEnv::require().new_database().await;
                let runs = PgRunStore::open(&db.settings(&SECRET)).await.expect("an empty PostgreSQL store opens");
                let store = PgFileStore::open(runs.shared(), &pg_files_settings()).await.expect("the files open");
                FileHarness { profile, store: AnyFileStore::Postgres(store), volume: None, postgres: Some(db) }
            }
        }
    }

    /// Open a store with `storage.read_only = true` on a state that holds `files`, each one a path and its text. The
    /// profile `volume` finds the files on disk. The profile `postgres` gets them from a store that is not read-only,
    /// then the harness opens the read-only store on the same database (2.32).
    pub async fn open_read_only(profile: Profile, files: &[(&str, &str)]) -> FileHarness {
        match profile {
            Profile::Volume => {
                let dir = TempDir::make();
                let root = dir.0.join("volume");
                for folder in [root.clone(), root.join("inventories"), root.join("playbooks")] {
                    std::fs::DirBuilder::new().mode(0o750).create(&folder).expect("a folder of the volume can be made");
                }
                for (at, text) in files {
                    let target = root.join(at);
                    if let Some(parent) = target.parent() {
                        std::fs::create_dir_all(parent).expect("the folders of the path can be made");
                    }
                    std::fs::write(&target, text).expect("the file can be written");
                }
                let faults = Faults::new();
                let settings = VolumeSettings {
                    path: root.clone(),
                    sqlite_path: dir.0.join("state.sqlite"),
                    layout: file_layout(),
                    limits: FILE_LIMITS,
                    history_keep: HISTORY_KEEP,
                    read_only: true,
                };
                let store = VolumeFileStore::open_with(&settings, faults.clone()).expect("a read-only volume opens");
                FileHarness {
                    profile,
                    store: AnyFileStore::Volume(store),
                    volume: Some(FileVolume { _dir: dir, root, faults }),
                    postgres: None,
                }
            }
            Profile::Postgres => {
                let db = PgTestEnv::require().new_database().await;
                let runs = PgRunStore::open(&db.settings(&SECRET)).await.expect("an empty PostgreSQL store opens");
                let writer = PgFileStore::open(runs.shared(), &pg_files_settings()).await.expect("the files open");
                for (at, text) in files {
                    let path = RelPath::parse(at, 12).expect("a valid path");
                    writer
                        .put(&path, text.as_bytes(), &crate::types::Precondition::Create)
                        .await
                        .expect("the file can be written");
                }
                let settings = PgFilesSettings { read_only: true, ..pg_files_settings() };
                let store = PgFileStore::open(runs.shared(), &settings).await.expect("the read-only files open");
                FileHarness { profile, store: AnyFileStore::Postgres(store), volume: None, postgres: Some(db) }
            }
        }
    }

    /// The database of the store of the profile `postgres`, so a test can open a second instance on it, or play
    /// a person who writes the tables.
    pub fn database(&self) -> Option<&TestDb> {
        self.postgres.as_ref()
    }

    /// Change a file the way a person does outside the store (2.15, 2.17). The folders of the path are made.
    /// In the profile `postgres`, the writer follows the rule of the barrier and takes a new change number (2.19).
    /// It writes `bytes` and leaves the column `etag` as it is, so a store that trusts the column fails.
    pub async fn change_outside(&self, path: &str, bytes: &[u8]) {
        match (&self.volume, &self.postgres) {
            (Some(volume), _) => {
                let target = volume.root.join(path);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent).expect("the folders of the path can be made");
                }
                std::fs::write(&target, bytes).expect("the file can be written");
            }
            (None, Some(db)) => {
                let mut admin = db.admin_session().await;
                let tx = admin.transaction().await.expect("a transaction");
                tx.execute("SELECT pg_advisory_xact_lock_shared($1)", &[&BARRIER_LOCK]).await.expect("the barrier");
                tx.execute(
                    "INSERT INTO files (volume, path, bytes, etag, version, change_seq, updated_at) \
                     VALUES ($1, $2, $3, sha256($3), 1, nextval('pupitre_change_seq'), now()) \
                     ON CONFLICT (volume, path) DO UPDATE SET bytes = EXCLUDED.bytes, \
                         etag = COALESCE(files.etag, EXCLUDED.etag), \
                         change_seq = nextval('pupitre_change_seq'), updated_at = now()",
                    &[&FILE_VOLUME, &path, &bytes],
                )
                .await
                .expect("the row can be written");
                tx.commit().await.expect("commit");
            }
            (None, None) => unreachable!("a harness holds one profile"),
        }
    }

    /// Remove a file the way a person does outside the store (2.17). In the profile `postgres`, the row keeps and
    /// its bytes and etag become `NULL` (2.19).
    pub async fn remove_outside(&self, path: &str) {
        match (&self.volume, &self.postgres) {
            (Some(volume), _) => std::fs::remove_file(volume.root.join(path)).expect("the file can be removed"),
            (None, Some(db)) => {
                let mut admin = db.admin_session().await;
                let tx = admin.transaction().await.expect("a transaction");
                tx.execute("SELECT pg_advisory_xact_lock_shared($1)", &[&BARRIER_LOCK]).await.expect("the barrier");
                tx.execute(
                    "UPDATE files SET bytes = NULL, etag = NULL, change_seq = nextval('pupitre_change_seq'), \
                     updated_at = now() WHERE volume = $1 AND path = $2",
                    &[&FILE_VOLUME, &path],
                )
                .await
                .expect("the row can be changed");
                tx.commit().await.expect("commit");
            }
            (None, None) => unreachable!("a harness holds one profile"),
        }
    }

    /// Make the next write fail after it stored its version and before it writes the file: the state that a
    /// crash leaves (2.12, 2.15). The failure happens one time. In the profile `postgres`, a write is one
    /// transaction, so the store commits its versions and stops before the row: the state that an outside
    /// writer can make.
    pub async fn fail_next_write_after_version(&self) {
        match (&self.volume, &self.store) {
            (Some(volume), _) => volume.faults.fail_once(FaultPoint::AfterHistory, 5),
            (None, AnyFileStore::Postgres(store)) => store.fail_next_write_after_version(),
            (None, AnyFileStore::Volume(_)) => unreachable!("a harness holds one profile"),
        }
    }

    /// The folder of the volume, so a test can make the entries that a file system holds and a row cannot:
    /// a link or a file with a name outside 2.1. The profile `postgres` has none.
    pub fn folder(&self) -> Option<&std::path::Path> {
        self.volume.as_ref().map(|v| v.root.as_path())
    }
}

impl RunHarness {
    /// Open an empty store of the profile, with the secret key `SECRET`.
    pub async fn open(profile: Profile) -> RunHarness {
        match profile {
            Profile::Volume => {
                let dir = TempDir::make();
                let path = dir.0.join("state.sqlite");
                let store = SqliteRunStore::open(&settings(&path, &SECRET)).expect("an empty SQLite store opens");
                RunHarness {
                    profile,
                    store: AnyRunStore::Sqlite(store),
                    volume: Some(VolumeParts { dir, path }),
                    postgres: None,
                }
            }
            Profile::Postgres => {
                let db = PgTestEnv::require().new_database().await;
                let store = PgRunStore::open(&db.settings(&SECRET)).await.expect("an empty PostgreSQL store opens");
                RunHarness { profile, store: AnyRunStore::Postgres(store), volume: None, postgres: Some(db) }
            }
        }
    }

    /// Open the same store again with another secret key. The result is the second open of 2.27 and 2.28.
    pub async fn reopen(&self, secret: &[u8; 32]) -> Result<AnyRunStore, StoreError> {
        match (&self.volume, &self.postgres) {
            (Some(parts), _) => SqliteRunStore::open(&settings(&parts.path, secret)).map(AnyRunStore::Sqlite),
            (None, Some(db)) => PgRunStore::open(&db.settings(secret)).await.map(AnyRunStore::Postgres),
            (None, None) => unreachable!("a harness holds one profile"),
        }
    }

    /// Move the clock of the store forward. The profile `postgres` moves the end times instead.
    pub async fn advance(&self, by: Duration) {
        match (&self.store, &self.postgres) {
            (AnyRunStore::Sqlite(store), _) => store.advance_clock(by),
            (AnyRunStore::Postgres(_), Some(db)) => {
                // The database has one clock that a test cannot move. So each stored time moves back.
                let us = by.as_micros();
                let shift = format!("interval '{us} microseconds'");
                let statements = format!(
                    "UPDATE leases SET expires_at = expires_at - {shift}; \
                     UPDATE run_inputs SET expires_at = expires_at - {shift}; \
                     UPDATE sign_requests SET expires_at = expires_at - {shift}; \
                     UPDATE runs SET relay_polled_at = relay_polled_at - {shift}; \
                     UPDATE stored_keys SET created_at = created_at - {shift}; \
                     UPDATE outlines SET created_at = created_at - {shift}"
                );
                db.admin_session().await.batch_execute(&statements).await.expect("the stored times move");
            }
            (AnyRunStore::Postgres(_), None) => unreachable!("a PostgreSQL harness holds its database"),
        }
    }

    /// Change a column the way a person does outside the store (2.22). The statement is SQL that both profiles
    /// read. The answer is the error text of the database when it refuses the statement.
    pub async fn change_outside(&self, statement: &str) -> Result<(), String> {
        match (&self.volume, &self.postgres) {
            (Some(parts), _) => {
                let conn = rusqlite::Connection::open(&parts.path).map_err(|e| e.to_string())?;
                conn.execute_batch(statement).map_err(|e| e.to_string())
            }
            (None, Some(db)) => db.admin_session().await.batch_execute(statement).await.map_err(|e| e.to_string()),
            (None, None) => unreachable!("a harness holds one profile"),
        }
    }

    /// Replace the bytes of the column `record` of a run, the way a person does outside the store (2.22).
    pub async fn replace_record_outside(&self, id: &RunId, bytes: &[u8]) -> Result<(), String> {
        match (&self.volume, &self.postgres) {
            (Some(parts), _) => {
                let conn = rusqlite::Connection::open(&parts.path).map_err(|e| e.to_string())?;
                conn.execute("UPDATE runs SET record = ?1 WHERE id = ?2", rusqlite::params![bytes, id.to_string()])
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            }
            (None, Some(db)) => db
                .admin_session()
                .await
                .execute("UPDATE runs SET record = $1 WHERE id = $2", &[&bytes, &id.to_string()])
                .await
                .map(|_| ())
                .map_err(|e| e.to_string()),
            (None, None) => unreachable!("a harness holds one profile"),
        }
    }

    /// Write another store schema number outside the store (2.28).
    pub async fn set_schema_outside(&self, version: u32) -> Result<(), String> {
        match &self.postgres {
            None => self.change_outside(&format!("PRAGMA user_version = {version}")).await,
            Some(_) => self.change_outside(&format!("UPDATE pupitre_meta SET store_schema = {version}")).await,
        }
    }

    /// The folder of the store, so a test can see the files. The profile `postgres` has none.
    pub fn folder(&self) -> Option<&std::path::Path> {
        self.volume.as_ref().map(|p| p.dir.0.as_path())
    }

    /// The database of the store of the profile `postgres`, so a test can open a second instance on it, or
    /// play a person who writes the tables.
    pub fn database(&self) -> Option<&TestDb> {
        self.postgres.as_ref()
    }
}

fn settings(path: &std::path::Path, secret: &[u8; 32]) -> SqliteSettings {
    SqliteSettings { path: path.to_path_buf(), max_bytes: MAX_BYTES, secret_key: SecretKey::from_bytes(*secret) }
}

// ---------------------------------------------------------------------------------------------
// The builders of the suites.

/// The id of the run number `n`. The ids grow with `n`, as the ids of 2.1 grow with the time.
pub fn run_id(n: u64) -> RunId {
    RunId::from_parts(1_800_000_000_000 + n * 1000, [n as u8; 10])
}

/// A run record with the status `starting`, in the inventory `production`, with these hosts.
pub fn run_record(n: u64, hosts: &[&str]) -> RunRecord {
    run_record_in(n, "production", hosts)
}

/// A run record with the status `starting`, in an inventory, with these hosts.
pub fn run_record_in(n: u64, inventory: &str, hosts: &[&str]) -> RunRecord {
    RunRecord {
        id: run_id(n),
        mode: RunMode::Apply,
        volume: VolumeId::parse("ops").expect("a valid volume id"),
        inventory: InventoryName::parse(inventory).expect("a valid inventory name"),
        playbook: RelPath::parse("playbooks/site.yml", 12).expect("a valid path"),
        inventory_path: RelPath::parse(&format!("inventories/{inventory}/hosts.yml"), 12).expect("a valid path"),
        hosts: hosts.iter().map(|h| HostName::parse(h).expect("a valid host name")).collect(),
        users: BTreeMap::new(),
        vars: Vec::new(),
        command: "ansible-playbook playbooks/site.yml".to_string(),
        options: Vec::new(),
        key: None,
        channel_hash: None,
        vault: false,
        created_at: UtcMillis(1_800_000_000_000 + n * 1000),
        versions: Versions {
            ansible: "2.19.4".to_string(),
            pupitre: "0.1.1".to_string(),
            callback: "b".repeat(64),
            sandbox: "landlock".to_string(),
        },
        status: RunStatus::Starting,
        reason: None,
        run_hash: None,
        exit_code: None,
        stats: None,
        kex: None,
        started_at: None,
        finished_at: None,
        node: None,
        output_truncated: None,
        events_truncated: None,
        mac: None,
    }
}

/// The lock keys of an SSH host: the name key and the address key with the port 22 (4.5).
pub fn ssh_host(name: &str, address: &str) -> HostLocks {
    HostLocks {
        host_name: name.to_string(),
        name_key: Some(format!("name:{name}")),
        addr_key: Some(format!("addr:{address}:22")),
    }
}

/// A local host: it has no lock key (4.5).
pub fn local_host(name: &str) -> HostLocks {
    HostLocks { host_name: name.to_string(), name_key: None, addr_key: None }
}

/// The `Holds` of a run.
pub fn holds(hold: bool, hosts: Vec<HostLocks>, max_parallel: u32) -> Holds {
    Holds { hold, hosts, max_parallel }
}
