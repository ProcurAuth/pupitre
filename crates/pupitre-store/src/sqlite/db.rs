// SPDX-License-Identifier: MIT OR Apache-2.0
//! The connections of the profile `volume` (2.18): one writer and two readers. The writer starts each
//! transaction with `BEGIN IMMEDIATE`. A lock on the connection makes the calls of one process wait in turn.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use rusqlite::{Connection, Transaction, TransactionBehavior};

use super::schema::{db_error, open_reader, open_writer, prepare_file, prepare_schema};
use crate::mac::DerivedKeys;
use crate::types::StoreError;

/// The reader connections of the process (2.18).
const READERS: usize = 2;

/// The open file: the writer, the readers and the file size limit.
#[derive(Debug)]
pub struct Db {
    writer: Mutex<Connection>,
    readers: Vec<Mutex<Connection>>,
    next_reader: AtomicUsize,
    /// `storage.sqlite.max_bytes` (6.10).
    pub max_bytes: u64,
}

fn lock<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>, StoreError> {
    mutex.lock().map_err(|_| StoreError::Unavailable("a connection of the store failed in another call".to_string()))
}

impl Db {
    /// Open the file at `path` (2.18), make the base schema when the file is empty, and check the schema version
    /// and the key (2.27, 2.28).
    pub fn open(path: &Path, max_bytes: u64, keys: &DerivedKeys) -> Result<Db, StoreError> {
        prepare_file(path)?;
        let mut writer = open_writer(path)?;
        prepare_schema(&mut writer, keys)?;
        let mut readers = Vec::with_capacity(READERS);
        for _ in 0..READERS {
            readers.push(Mutex::new(open_reader(path)?));
        }
        Ok(Db { writer: Mutex::new(writer), readers, next_reader: AtomicUsize::new(0), max_bytes })
    }

    /// Run `f` in one write transaction (`BEGIN IMMEDIATE`). The transaction commits when `f` gives `Ok` and
    /// rolls back when it gives `Err`.
    pub fn write<T>(&self, f: impl FnOnce(&Transaction<'_>) -> Result<T, StoreError>) -> Result<T, StoreError> {
        let mut conn = lock(&self.writer)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|e| db_error(&e))?;
        let value = f(&tx)?;
        tx.commit().map_err(|e| db_error(&e))?;
        Ok(value)
    }

    /// Run `f` on a reader connection. A reader sees the state of one commit.
    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T, StoreError>) -> Result<T, StoreError> {
        let start = self.next_reader.fetch_add(1, Ordering::Relaxed);
        for i in 0..READERS {
            if let Some(reader) = self.readers.get((start + i) % READERS)
                && let Ok(conn) = reader.try_lock()
            {
                return f(&conn);
            }
        }
        match self.readers.get(start % READERS) {
            Some(reader) => f(&*lock(reader)?),
            None => Err(StoreError::Unavailable("the store has no reader connection".to_string())),
        }
    }

    /// Run `f` on the writer outside a transaction. The caller uses it for the pragmas that a transaction
    /// forbids: `incremental_vacuum` and `wal_checkpoint`.
    pub fn with_writer<T>(&self, f: impl FnOnce(&Connection) -> Result<T, StoreError>) -> Result<T, StoreError> {
        let conn = lock(&self.writer)?;
        f(&conn)
    }
}

/// The size of the database as the connection sees it: the pages times the page size (2.18).
pub fn file_bytes(conn: &Connection) -> Result<u64, StoreError> {
    let pages: i64 = conn.query_row("PRAGMA page_count", [], |r| r.get(0)).map_err(|e| db_error(&e))?;
    let size: i64 = conn.query_row("PRAGMA page_size", [], |r| r.get(0)).map_err(|e| db_error(&e))?;
    Ok(u64::try_from(pages).unwrap_or(0).saturating_mul(u64::try_from(size).unwrap_or(0)))
}
