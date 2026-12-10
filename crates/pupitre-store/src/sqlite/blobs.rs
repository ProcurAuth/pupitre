// SPDX-License-Identifier: MIT OR Apache-2.0
//! The manifest and the plan of a run, and the cache of the outlines (2.20, 2.26).

use pupitre_core::ids::RunId;
use rusqlite::{OptionalExtension, params};

use super::db::Db;
use super::memory_state::{Clock, Memory};
use super::runs::require_run;
use super::schema::db_error;
use crate::types::{Fence, StoreError};

/// The most outlines that the cache holds (2.26).
pub const MAX_OUTLINES: i64 = 1024;

/// Which table a run blob lives in.
#[derive(Clone, Copy)]
pub enum Kind {
    /// `run_manifests` (2.20, 4.17).
    Manifest,
    /// `run_plans` (2.26).
    Plan,
}

impl Kind {
    fn insert_sql(self) -> &'static str {
        match self {
            Kind::Manifest => "INSERT INTO run_manifests (run_id, manifest) VALUES (?1, ?2)",
            Kind::Plan => "INSERT INTO run_plans (run_id, plan) VALUES (?1, ?2)",
        }
    }

    fn select_sql(self) -> &'static str {
        match self {
            Kind::Manifest => "SELECT manifest FROM run_manifests WHERE run_id = ?1",
            Kind::Plan => "SELECT plan FROM run_plans WHERE run_id = ?1",
        }
    }

    fn exists_sql(self) -> &'static str {
        match self {
            Kind::Manifest => "SELECT 1 FROM run_manifests WHERE run_id = ?1",
            Kind::Plan => "SELECT 1 FROM run_plans WHERE run_id = ?1",
        }
    }
}

/// Store the bytes of a manifest or a plan. A run has one of each: a second call gives `Conflict` (2.26). A run
/// that the store does not hold gives `NotFound`. A fenced write (2.21).
pub fn put(
    db: &Db,
    memory: &Memory,
    kind: Kind,
    id: &RunId,
    bytes: &[u8],
    fence: Option<&Fence>,
) -> Result<(), StoreError> {
    memory.check_fence(fence)?;
    db.write(|tx| {
        require_run(tx, id)?;
        let exists: Option<i64> = tx
            .query_row(kind.exists_sql(), params![id.to_string()], |r| r.get(0))
            .optional()
            .map_err(|e| db_error(&e))?;
        if exists.is_some() {
            return Err(StoreError::Conflict { current: None });
        }
        tx.execute(kind.insert_sql(), params![id.to_string(), bytes]).map_err(|e| db_error(&e))?;
        Ok(())
    })
}

/// Read the bytes of a manifest or a plan, or `NotFound`.
pub fn get(db: &Db, kind: Kind, id: &RunId) -> Result<Vec<u8>, StoreError> {
    db.read(|conn| {
        let bytes: Option<Vec<u8>> = conn
            .query_row(kind.select_sql(), params![id.to_string()], |r| r.get(0))
            .optional()
            .map_err(|e| db_error(&e))?;
        bytes.ok_or(StoreError::NotFound)
    })
}

/// Store an outline by the hash of the input of the helper (2.26). A second call with the same hash replaces the
/// bytes and the time of the entry, so a stale entry never stays. Over 1024 rows, the oldest rows go.
pub fn put_outline(db: &Db, clock: &Clock, hash: &[u8; 32], outline: &[u8]) -> Result<(), StoreError> {
    let now = clock.now_micros();
    db.write(|tx| {
        tx.execute(
            "INSERT INTO outlines (hash, bytes, created_at) VALUES (?1, ?2, ?3) ON CONFLICT (hash) DO UPDATE SET bytes = excluded.bytes, created_at = excluded.created_at",
            params![hash.as_slice(), outline, now],
        )
        .map_err(|e| db_error(&e))?;
        let count: i64 = tx.query_row("SELECT count(*) FROM outlines", [], |r| r.get(0)).map_err(|e| db_error(&e))?;
        if count > MAX_OUTLINES {
            tx.execute(
                "DELETE FROM outlines WHERE rowid IN \
                 (SELECT rowid FROM outlines ORDER BY created_at ASC, rowid ASC LIMIT ?1)",
                params![count - MAX_OUTLINES],
            )
            .map_err(|e| db_error(&e))?;
        }
        Ok(())
    })
}

/// Read a cached outline, or `None` (2.26).
pub fn get_outline(db: &Db, hash: &[u8; 32]) -> Result<Option<Vec<u8>>, StoreError> {
    db.read(|conn| {
        conn.query_row("SELECT bytes FROM outlines WHERE hash = ?1", params![hash.as_slice()], |r| r.get(0))
            .optional()
            .map_err(|e| db_error(&e))
    })
}
