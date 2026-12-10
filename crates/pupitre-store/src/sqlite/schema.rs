// SPDX-License-Identifier: MIT OR Apache-2.0
//! The base schema of the profile `volume` (2.18), the open of the file, and the check of the schema version
//! and of the key (2.27, 2.28).

use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::mac::DerivedKeys;
use crate::types::StoreError;

/// The store schema number of this version of Pupitre (2.28).
pub const STORE_SCHEMA: u32 = 3;
/// The four bytes `PUPI` as the `application_id` of the file (2.18).
pub const APPLICATION_ID: u32 = 0x5055_5049;
/// The most time that a connection waits for a lock of another process on the file. The one process of the
/// profile `volume` has one writer, so a wait means another process uses the file.
pub const BUSY_TIMEOUT_MS: u32 = 5000;
/// The mode of the file (2.18).
const FILE_MODE: u32 = 0o600;

/// The DDL of 2.18, in the order of the specification.
pub const DDL: &str = "
CREATE TABLE pupitre_meta (
  singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
  store_schema INTEGER NOT NULL CHECK (store_schema > 0),
  key_check TEXT NOT NULL CHECK (length(key_check) = 64)
) STRICT;

CREATE TABLE runs (
  id TEXT PRIMARY KEY CHECK (length(id) = 36),
  scope TEXT NOT NULL CHECK (length(scope) BETWEEN 3 AND 128),
  playbook TEXT NOT NULL CHECK (length(playbook) BETWEEN 1 AND 1024),
  mode TEXT NOT NULL CHECK (mode IN ('check', 'apply')),
  status TEXT NOT NULL CHECK (status IN ('starting', 'running', 'passed', 'failed', 'canceled', 'lost')),
  holds INTEGER NOT NULL CHECK (holds IN (0, 1)),
  record BLOB NOT NULL
) STRICT;
CREATE INDEX runs_pair ON runs (scope, playbook, id);
CREATE INDEX runs_status ON runs (status, id);

CREATE TABLE run_hosts (
  run_id TEXT NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
  host_name TEXT NOT NULL CHECK (length(host_name) BETWEEN 1 AND 100),
  slot INTEGER NOT NULL CHECK (slot IN (0, 1)),
  lock_key TEXT CHECK (lock_key IS NULL OR length(lock_key) BETWEEN 6 AND 300),
  PRIMARY KEY (run_id, host_name, slot),
  CHECK ((slot = 0 AND (lock_key IS NULL OR lock_key LIKE 'name:%'))
      OR (slot = 1 AND lock_key IS NOT NULL AND lock_key LIKE 'addr:%'))
) STRICT, WITHOUT ROWID;
CREATE INDEX run_hosts_lock ON run_hosts (lock_key, run_id) WHERE lock_key IS NOT NULL;
CREATE INDEX run_hosts_name ON run_hosts (host_name, run_id);

CREATE TABLE run_manifests (
  run_id TEXT PRIMARY KEY REFERENCES runs (id) ON DELETE CASCADE,
  manifest BLOB NOT NULL
) STRICT;

CREATE TABLE run_output (
  run_id TEXT NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
  seq INTEGER NOT NULL CHECK (seq > 0),
  byte_offset INTEGER NOT NULL CHECK (byte_offset >= 0),
  bytes BLOB NOT NULL,
  PRIMARY KEY (run_id, seq)
) STRICT, WITHOUT ROWID;

CREATE TABLE run_events (
  run_id TEXT NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
  seq INTEGER NOT NULL CHECK (seq > 0),
  line BLOB NOT NULL,
  PRIMARY KEY (run_id, seq)
) STRICT, WITHOUT ROWID;

CREATE TABLE outlines (
  hash BLOB PRIMARY KEY CHECK (length(hash) = 32),
  bytes BLOB NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX outlines_age ON outlines (created_at);

CREATE TABLE run_plans (
  run_id TEXT PRIMARY KEY REFERENCES runs (id) ON DELETE CASCADE,
  plan BLOB NOT NULL
) STRICT;

CREATE TABLE stored_keys (
  name TEXT PRIMARY KEY
    CHECK (length(name) BETWEEN 1 AND 64 AND name GLOB '[A-Za-z0-9]*' AND name NOT GLOB '*[^A-Za-z0-9._-]*'),
  type TEXT NOT NULL CHECK (type IN ('ed25519', 'ecdsa-p256', 'ecdsa-p384', 'rsa')),
  fingerprint TEXT NOT NULL CHECK (length(fingerprint) BETWEEN 1 AND 128),
  public_key TEXT NOT NULL CHECK (length(public_key) BETWEEN 1 AND 2048),
  blob BLOB NOT NULL CHECK (length(blob) BETWEEN 1 AND 8192),
  created_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

CREATE TRIGGER runs_status_guard BEFORE UPDATE OF status ON runs
WHEN NEW.status <> OLD.status AND NOT (
     (OLD.status = 'starting' AND NEW.status IN ('running', 'failed', 'canceled', 'lost'))
  OR (OLD.status = 'running' AND NEW.status IN ('passed', 'failed', 'canceled', 'lost')))
BEGIN
  SELECT RAISE(ABORT, 'runs.status: this change is not a change of 4.36');
END;
";

/// Turn a SQLite error into a store error. The text holds the SQLite message and never a value of a row.
pub fn db_error(error: &rusqlite::Error) -> StoreError {
    StoreError::Unavailable(format!("sqlite: {error}"))
}

fn io_error(path: &Path, what: &str, error: &std::io::Error) -> StoreError {
    StoreError::Unavailable(format!("storage.sqlite.path {}: {what}: {error}", path.display()))
}

/// Make sure that the file exists with the mode 0600, or that an existing file has this mode (2.18). The folder
/// of the file must exist. The function never changes the mode of an existing file.
pub fn prepare_file(path: &Path) -> Result<(), StoreError> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    match fs::metadata(parent) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => {
            return Err(StoreError::Unavailable(format!(
                "storage.sqlite.path {}: expected a file in an existing folder, but {} is not a folder",
                path.display(),
                parent.display()
            )));
        }
        Err(e) => return Err(io_error(path, "the folder of the file must exist", &e)),
    }
    match OpenOptions::new().write(true).create_new(true).mode(FILE_MODE).open(path) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            let meta = fs::symlink_metadata(path).map_err(|e| io_error(path, "cannot read the file", &e))?;
            if !meta.is_file() {
                return Err(StoreError::Unavailable(format!(
                    "storage.sqlite.path {}: expected a regular file",
                    path.display()
                )));
            }
            let mode = meta.mode() & 0o777;
            if mode != FILE_MODE {
                return Err(StoreError::Unavailable(format!(
                    "storage.sqlite.path {}: expected the file mode 0600, found {mode:04o}",
                    path.display()
                )));
            }
            Ok(())
        }
        Err(e) => Err(io_error(path, "cannot create the file", &e)),
    }
}

/// The pragmas of 2.18 that every connection sets.
fn set_connection_pragmas(conn: &Connection, reader: bool) -> Result<(), StoreError> {
    let sql = format!(
        "PRAGMA busy_timeout = {BUSY_TIMEOUT_MS}; PRAGMA trusted_schema = OFF; PRAGMA foreign_keys = ON;{}",
        if reader { " PRAGMA query_only = ON;" } else { "" }
    );
    conn.execute_batch(&sql).map_err(|e| db_error(&e))
}

/// Open the writer connection and set the pragmas of 2.18. `auto_vacuum` comes first: it has effect only before
/// the first table.
pub fn open_writer(path: &Path) -> Result<Connection, StoreError> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| db_error(&e))?;
    set_connection_pragmas(&conn, false)?;
    conn.execute_batch("PRAGMA auto_vacuum = INCREMENTAL;").map_err(|e| db_error(&e))?;
    let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0)).map_err(|e| db_error(&e))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(StoreError::Unavailable(format!(
            "storage.sqlite.path {}: expected journal_mode wal, found {mode}; a network file system is not supported",
            path.display()
        )));
    }
    conn.execute_batch("PRAGMA synchronous = FULL;").map_err(|e| db_error(&e))?;
    Ok(conn)
}

/// Open a reader connection. The reader cannot write.
pub fn open_reader(path: &Path) -> Result<Connection, StoreError> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| db_error(&e))?;
    set_connection_pragmas(&conn, true)?;
    conn.execute_batch("PRAGMA synchronous = FULL;").map_err(|e| db_error(&e))?;
    Ok(conn)
}

/// Check the file against the schema and the key (2.27, 2.28). An empty file gets the base schema in one
/// transaction, with the key check. The other cases give an error that stops the start.
pub fn prepare_schema(conn: &mut Connection, keys: &DerivedKeys) -> Result<(), StoreError> {
    let application_id: u32 = conn.query_row("PRAGMA application_id", [], |r| r.get(0)).map_err(|e| db_error(&e))?;
    let user_version: u32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|e| db_error(&e))?;
    let tables: i64 = conn
        .query_row("SELECT count(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'", [], |r| r.get(0))
        .map_err(|e| db_error(&e))?;
    if tables == 0 && application_id == 0 && user_version == 0 {
        return make_base_schema(conn, keys);
    }
    if application_id != APPLICATION_ID {
        return Err(StoreError::Corrupt(format!(
            "application_id: expected the four bytes PUPI (0x{APPLICATION_ID:08x}), found 0x{application_id:08x}"
        )));
    }
    if user_version < STORE_SCHEMA {
        return Err(StoreError::SchemaOlder { found: user_version, expected: STORE_SCHEMA });
    }
    if user_version > STORE_SCHEMA {
        return Err(StoreError::SchemaNewer { found: user_version, expected: STORE_SCHEMA });
    }
    let meta: Result<(i64, String), rusqlite::Error> =
        conn.query_row("SELECT store_schema, key_check FROM pupitre_meta WHERE singleton = 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        });
    let (store_schema, key_check) = meta.map_err(|_| {
        StoreError::Corrupt("pupitre_meta: expected one row with the store schema and the key check".to_string())
    })?;
    if store_schema != i64::from(STORE_SCHEMA) {
        return Err(StoreError::Corrupt(format!(
            "pupitre_meta.store_schema: expected {STORE_SCHEMA} as user_version, found {store_schema}"
        )));
    }
    if !keys.key_check_matches(&key_check) {
        return Err(StoreError::KeyMismatch);
    }
    Ok(())
}

fn make_base_schema(conn: &mut Connection, keys: &DerivedKeys) -> Result<(), StoreError> {
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| db_error(&e))?;
    tx.execute_batch(DDL).map_err(|e| db_error(&e))?;
    tx.execute(
        "INSERT INTO pupitre_meta (singleton, store_schema, key_check) VALUES (1, ?1, ?2)",
        rusqlite::params![STORE_SCHEMA, keys.key_check()],
    )
    .map_err(|e| db_error(&e))?;
    tx.execute_batch(&format!("PRAGMA application_id = {APPLICATION_ID}; PRAGMA user_version = {STORE_SCHEMA};"))
        .map_err(|e| db_error(&e))?;
    tx.commit().map_err(|e| db_error(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pragma(conn: &Connection, name: &str) -> i64 {
        conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn p2_18_each_connection_sets_the_pragmas_of_the_profile() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.sqlite");
        prepare_file(&path).unwrap();
        let writer = open_writer(&path).unwrap();
        let reader = open_reader(&path).unwrap();
        for (conn, query_only) in [(&writer, 0), (&reader, 1)] {
            assert_eq!(pragma(conn, "synchronous"), 2, "FULL");
            assert_eq!(pragma(conn, "trusted_schema"), 0);
            assert_eq!(pragma(conn, "foreign_keys"), 1);
            assert_eq!(pragma(conn, "query_only"), query_only);
            assert_eq!(pragma(conn, "busy_timeout"), i64::from(BUSY_TIMEOUT_MS));
        }
        assert_eq!(pragma(&writer, "auto_vacuum"), 2, "INCREMENTAL");
    }

    #[test]
    fn p2_18_a_reader_cannot_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.sqlite");
        prepare_file(&path).unwrap();
        let mut writer = open_writer(&path).unwrap();
        let keys = DerivedKeys::derive(&crate::mac::SecretKey::from_bytes([1; 32]));
        prepare_schema(&mut writer, &keys).unwrap();
        let reader = open_reader(&path).unwrap();
        assert!(reader.execute("DELETE FROM pupitre_meta", []).is_err());
    }

    #[test]
    fn p2_18_the_status_guard_allows_the_changes_of_4_36_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.sqlite");
        prepare_file(&path).unwrap();
        let mut conn = open_writer(&path).unwrap();
        prepare_schema(&mut conn, &DerivedKeys::derive(&crate::mac::SecretKey::from_bytes([1; 32]))).unwrap();
        let id = "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42";
        conn.execute(
            "INSERT INTO runs (id, scope, playbook, mode, status, holds, record) VALUES (?1, 'ops/a', 'p.yml', 'apply', 'starting', 0, x'00')",
            [id],
        )
        .unwrap();
        let set = |status: &str| conn.execute("UPDATE runs SET status = ?2 WHERE id = ?1", [id, status]);
        assert!(set("passed").is_err(), "starting to passed");
        assert!(set("starting").is_ok(), "no change of status");
        assert!(set("running").is_ok());
        assert!(set("starting").is_err(), "running to starting");
        assert!(set("canceled").is_ok());
        for next in ["starting", "running", "passed", "failed", "lost"] {
            assert!(set(next).is_err(), "canceled to {next}");
        }
    }
}
