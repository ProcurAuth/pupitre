// SPDX-License-Identifier: MIT OR Apache-2.0
//! The output and the events of a run in the SQLite file (2.23).
//!
//! The output is a list of chunks. Each chunk has its number `seq` and the offset of its first byte, so the length
//! of the output is the offset plus the size of the last chunk. The caps of 4.27 are the work of the runner.

use pupitre_core::ids::RunId;
use rusqlite::{Connection, OptionalExtension, params};

use super::db::Db;
use super::memory_state::Memory;
use super::runs::require_run;
use super::schema::db_error;
use crate::types::{EventLine, Fence, OutputChunk, StoreError};

fn to_u64(value: i64, what: &str) -> Result<u64, StoreError> {
    u64::try_from(value).map_err(|_| StoreError::Corrupt(format!("{what}: expected an integer of 0 or more")))
}

/// The last chunk of the output: its `seq` and the length of the output up to its end. `(0, 0)` for no chunk.
fn output_end(conn: &Connection, id: &RunId) -> Result<(i64, u64), StoreError> {
    let row: Option<(i64, i64, i64)> = conn
        .prepare_cached(
            "SELECT seq, byte_offset, length(bytes) FROM run_output WHERE run_id = ?1 ORDER BY seq DESC LIMIT 1",
        )
        .map_err(|e| db_error(&e))?
        .query_row(params![id.to_string()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()
        .map_err(|e| db_error(&e))?;
    match row {
        None => Ok((0, 0)),
        Some((seq, offset, size)) => {
            Ok((seq, to_u64(offset, "run_output.byte_offset")?.saturating_add(to_u64(size, "run_output")?)))
        }
    }
}

/// `append_output` (2.23): `offset` MUST be the current length, else `Conflict`. The answer is the new length.
pub fn append_output(
    db: &Db,
    memory: &Memory,
    id: &RunId,
    offset: u64,
    bytes: &[u8],
    fence: Option<&Fence>,
) -> Result<u64, StoreError> {
    memory.check_fence(fence)?;
    db.write(|tx| {
        require_run(tx, id)?;
        let (last_seq, length) = output_end(tx, id)?;
        if offset != length {
            return Err(StoreError::Conflict { current: None });
        }
        if bytes.is_empty() {
            return Ok(length);
        }
        let start = i64::try_from(offset)
            .map_err(|_| StoreError::LimitExceeded { limit: "run output bytes", max: i64::MAX as u64 })?;
        tx.execute(
            "INSERT INTO run_output (run_id, seq, byte_offset, bytes) VALUES (?1, ?2, ?3, ?4)",
            params![id.to_string(), last_seq + 1, start, bytes],
        )
        .map_err(|e| db_error(&e))?;
        Ok(length + bytes.len() as u64)
    })
}

/// `read_output` (2.23): the bytes from `offset`, at most `max` bytes, and the current length.
pub fn read_output(db: &Db, id: &RunId, offset: u64, max: u32) -> Result<OutputChunk, StoreError> {
    db.read(|conn| {
        require_run(conn, id)?;
        let (_, length) = output_end(conn, id)?;
        let mut bytes = Vec::new();
        if offset >= length || max == 0 {
            return Ok(OutputChunk { bytes, length });
        }
        let wanted = u64::from(max).min(length - offset);
        let at = i64::try_from(offset).unwrap_or(i64::MAX);
        // The first chunk is the last one that starts at or before `offset`. The chunks follow in order.
        let first: i64 = conn
            .prepare_cached(
                "SELECT seq FROM run_output WHERE run_id = ?1 AND byte_offset <= ?2 ORDER BY seq DESC LIMIT 1",
            )
            .map_err(|e| db_error(&e))?
            .query_row(params![id.to_string(), at], |r| r.get(0))
            .map_err(|e| db_error(&e))?;
        let mut stmt = conn
            .prepare_cached("SELECT byte_offset, bytes FROM run_output WHERE run_id = ?1 AND seq >= ?2 ORDER BY seq")
            .map_err(|e| db_error(&e))?;
        let mut rows = stmt.query(params![id.to_string(), first]).map_err(|e| db_error(&e))?;
        while let Some(row) = rows.next().map_err(|e| db_error(&e))? {
            let chunk_start = to_u64(row.get(0).map_err(|e| db_error(&e))?, "run_output.byte_offset")?;
            let chunk: Vec<u8> = row.get(1).map_err(|e| db_error(&e))?;
            let skip = usize::try_from(offset.saturating_sub(chunk_start)).unwrap_or(usize::MAX);
            let room = usize::try_from(wanted).unwrap_or(usize::MAX) - bytes.len();
            let part = chunk.get(skip..).unwrap_or(&[]);
            bytes.extend_from_slice(&part[..part.len().min(room)]);
            if bytes.len() as u64 >= wanted {
                break;
            }
        }
        Ok(OutputChunk { bytes, length })
    })
}

/// The number of the last event of a run, or 0.
fn last_event(conn: &Connection, id: &RunId) -> Result<u64, StoreError> {
    let last: Option<i64> = conn
        .prepare_cached("SELECT max(seq) FROM run_events WHERE run_id = ?1")
        .map_err(|e| db_error(&e))?
        .query_row(params![id.to_string()], |r| r.get(0))
        .map_err(|e| db_error(&e))?;
    to_u64(last.unwrap_or(0), "run_events.seq")
}

/// `append_events` (2.23): `first_seq` MUST be the next number, else `Conflict`.
pub fn append_events(
    db: &Db,
    memory: &Memory,
    id: &RunId,
    first_seq: u64,
    lines: &[Vec<u8>],
    fence: Option<&Fence>,
) -> Result<(), StoreError> {
    memory.check_fence(fence)?;
    db.write(|tx| {
        require_run(tx, id)?;
        if first_seq != last_event(tx, id)? + 1 {
            return Err(StoreError::Conflict { current: None });
        }
        let mut insert = tx
            .prepare_cached("INSERT INTO run_events (run_id, seq, line) VALUES (?1, ?2, ?3)")
            .map_err(|e| db_error(&e))?;
        for (i, line) in lines.iter().enumerate() {
            let seq = i64::try_from(first_seq + i as u64)
                .map_err(|_| StoreError::LimitExceeded { limit: "run events", max: i64::MAX as u64 })?;
            insert.execute(params![id.to_string(), seq, line]).map_err(|e| db_error(&e))?;
        }
        Ok(())
    })
}

/// `read_events` (2.23): the lines with a number above `after`, at most `limit` lines.
pub fn read_events(db: &Db, id: &RunId, after: u64, limit: u32) -> Result<Vec<EventLine>, StoreError> {
    db.read(|conn| {
        require_run(conn, id)?;
        let after = i64::try_from(after).unwrap_or(i64::MAX);
        let mut stmt = conn
            .prepare_cached("SELECT seq, line FROM run_events WHERE run_id = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3")
            .map_err(|e| db_error(&e))?;
        let rows = stmt
            .query_map(params![id.to_string(), after, i64::from(limit)], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?))
            })
            .map_err(|e| db_error(&e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| db_error(&e))?;
        rows.into_iter().map(|(seq, line)| Ok(EventLine { seq: to_u64(seq, "run_events.seq")?, line })).collect()
    })
}
