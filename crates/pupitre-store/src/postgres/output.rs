// SPDX-License-Identifier: MIT OR Apache-2.0
//! The output, the events, the manifest and the plan of a run, and the cache of the outlines in PostgreSQL
//! (2.20, 2.23, 2.26).
//!
//! The output is a list of chunks. Each chunk has its number `seq` and the offset of its first byte, so the
//! length of the output is the offset plus the size of the last chunk. The caps of 4.27 are the work of the
//! runner.

use pupitre_core::ids::RunId;
use tokio_postgres::GenericClient;

use super::lease::check_fence;
use super::runs::require_run;
use super::{OUTLINE_LOCK, PgShared, conn};
use crate::types::{EventLine, Fence, OutputChunk, StoreError};

/// The most outlines that the cache holds (2.26).
pub const MAX_OUTLINES: i64 = 1024;

/// How many chunks one read statement fetches.
const READ_BATCH: i64 = 32;

fn to_u64(value: i64, what: &str) -> Result<u64, StoreError> {
    u64::try_from(value).map_err(|_| StoreError::Corrupt(format!("{what}: expected an integer of 0 or more")))
}

/// Lock the row of a run against a delete, and make sure that it exists. `update_run` is not blocked.
async fn pin_run(client: &impl GenericClient, id: &RunId) -> Result<(), StoreError> {
    let row = client.query_opt("SELECT 1 FROM runs WHERE id = $1 FOR KEY SHARE", &[&id.to_string()]).await?;
    row.map(|_| ()).ok_or(StoreError::NotFound)
}

/// The last chunk of the output: its `seq` and the length of the output up to its end. `(0, 0)` for no chunk.
async fn output_end(client: &impl GenericClient, id: &RunId) -> Result<(i64, u64), StoreError> {
    let row = client
        .query_opt(
            "SELECT seq, byte_offset + octet_length(bytes) FROM run_output WHERE run_id = $1 \
             ORDER BY seq DESC LIMIT 1",
            &[&id.to_string()],
        )
        .await?;
    match row {
        None => Ok((0, 0)),
        Some(row) => Ok((row.try_get(0)?, to_u64(row.try_get(1)?, "run_output")?)),
    }
}

/// `append_output` (2.23): `offset` MUST be the current length, else `Conflict`. The answer is the new length.
/// Two appends at the same time give one `Conflict`: they make the same `seq`.
pub(crate) async fn append_output(
    shared: &PgShared,
    id: &RunId,
    offset: u64,
    bytes: &[u8],
    fence: Option<&Fence>,
) -> Result<u64, StoreError> {
    let mut client = shared.conn().await?;
    let tx = client.transaction().await?;
    check_fence(&tx, fence).await?;
    pin_run(&*tx, id).await?;
    let (last_seq, length) = output_end(&*tx, id).await?;
    if offset != length {
        return Err(StoreError::Conflict { current: None });
    }
    if bytes.is_empty() {
        return Ok(length);
    }
    let start = i64::try_from(offset)
        .map_err(|_| StoreError::LimitExceeded { limit: "run output bytes", max: i64::MAX as u64 })?;
    let inserted = tx
        .execute(
            "INSERT INTO run_output (run_id, seq, byte_offset, bytes) VALUES ($1, $2, $3, $4)",
            &[&id.to_string(), &(last_seq + 1), &start, &bytes],
        )
        .await;
    match inserted {
        Ok(_) => {}
        Err(e) if conn::is_unique_violation(&e) => return Err(StoreError::Conflict { current: None }),
        Err(e) => return Err(e.into()),
    }
    tx.commit().await?;
    Ok(length + bytes.len() as u64)
}

/// `read_output` (2.23): the bytes from `offset`, at most `max` bytes, and the current length.
pub(crate) async fn read_output(
    shared: &PgShared,
    id: &RunId,
    offset: u64,
    max: u32,
) -> Result<OutputChunk, StoreError> {
    let client = shared.conn().await?;
    require_run(&**client, id).await?;
    let (_, length) = output_end(&**client, id).await?;
    let mut bytes = Vec::new();
    if offset >= length || max == 0 {
        return Ok(OutputChunk { bytes, length });
    }
    let wanted = usize::try_from(u64::from(max).min(length - offset)).unwrap_or(usize::MAX);
    let at = i64::try_from(offset).unwrap_or(i64::MAX);
    let text = id.to_string();
    // The first chunk is the last one that starts at or before `offset`. The chunks follow in order.
    let first: i64 = client
        .query_opt(
            "SELECT seq FROM run_output WHERE run_id = $1 AND byte_offset <= $2 ORDER BY seq DESC LIMIT 1",
            &[&text, &at],
        )
        .await?
        .ok_or_else(|| StoreError::Corrupt("run_output: no chunk holds the offset".to_string()))?
        .try_get(0)?;
    let mut from = first;
    while bytes.len() < wanted {
        let rows = client
            .query(
                "SELECT seq, byte_offset, bytes FROM run_output WHERE run_id = $1 AND seq >= $2 \
                 ORDER BY seq LIMIT $3",
                &[&text, &from, &READ_BATCH],
            )
            .await?;
        if rows.is_empty() {
            break;
        }
        for row in &rows {
            let seq: i64 = row.try_get(0)?;
            let chunk_start = to_u64(row.try_get(1)?, "run_output.byte_offset")?;
            let chunk: Vec<u8> = row.try_get(2)?;
            let skip = usize::try_from(offset.saturating_sub(chunk_start)).unwrap_or(usize::MAX);
            let room = wanted - bytes.len();
            let part = chunk.get(skip..).unwrap_or(&[]);
            bytes.extend_from_slice(&part[..part.len().min(room)]);
            from = seq + 1;
            if bytes.len() >= wanted {
                break;
            }
        }
    }
    Ok(OutputChunk { bytes, length })
}

/// The number of the last event of a run, or 0.
async fn last_event(client: &impl GenericClient, id: &RunId) -> Result<u64, StoreError> {
    let last: Option<i64> =
        client.query_one("SELECT max(seq) FROM run_events WHERE run_id = $1", &[&id.to_string()]).await?.try_get(0)?;
    to_u64(last.unwrap_or(0), "run_events.seq")
}

/// `append_events` (2.23): `first_seq` MUST be the next number, else `Conflict`.
pub(crate) async fn append_events(
    shared: &PgShared,
    id: &RunId,
    first_seq: u64,
    lines: &[Vec<u8>],
    fence: Option<&Fence>,
) -> Result<(), StoreError> {
    let mut client = shared.conn().await?;
    let tx = client.transaction().await?;
    check_fence(&tx, fence).await?;
    pin_run(&*tx, id).await?;
    if first_seq != last_event(&*tx, id).await? + 1 {
        return Err(StoreError::Conflict { current: None });
    }
    let text = id.to_string();
    for (i, line) in lines.iter().enumerate() {
        let seq = i64::try_from(first_seq + i as u64)
            .map_err(|_| StoreError::LimitExceeded { limit: "run events", max: i64::MAX as u64 })?;
        let inserted =
            tx.execute("INSERT INTO run_events (run_id, seq, line) VALUES ($1, $2, $3)", &[&text, &seq, line]).await;
        match inserted {
            Ok(_) => {}
            Err(e) if conn::is_unique_violation(&e) => return Err(StoreError::Conflict { current: None }),
            Err(e) => return Err(e.into()),
        }
    }
    tx.commit().await?;
    Ok(())
}

/// `read_events` (2.23): the lines with a number above `after`, at most `limit` lines.
pub(crate) async fn read_events(
    shared: &PgShared,
    id: &RunId,
    after: u64,
    limit: u32,
) -> Result<Vec<EventLine>, StoreError> {
    let client = shared.conn().await?;
    require_run(&**client, id).await?;
    let after = i64::try_from(after).unwrap_or(i64::MAX);
    let rows = client
        .query(
            "SELECT seq, line FROM run_events WHERE run_id = $1 AND seq > $2 ORDER BY seq LIMIT $3",
            &[&id.to_string(), &after, &i64::from(limit)],
        )
        .await?;
    rows.iter()
        .map(|row| {
            Ok::<_, StoreError>(EventLine { seq: to_u64(row.try_get(0)?, "run_events.seq")?, line: row.try_get(1)? })
        })
        .collect()
}

/// Which table a run blob lives in.
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    /// `run_manifests` (2.20, 4.17).
    Manifest,
    /// `run_plans` (2.26).
    Plan,
}

impl Kind {
    fn insert_sql(self) -> &'static str {
        match self {
            Kind::Manifest => "INSERT INTO run_manifests (run_id, manifest) VALUES ($1, $2)",
            Kind::Plan => "INSERT INTO run_plans (run_id, plan) VALUES ($1, $2)",
        }
    }

    fn select_sql(self) -> &'static str {
        match self {
            Kind::Manifest => "SELECT manifest FROM run_manifests WHERE run_id = $1",
            Kind::Plan => "SELECT plan FROM run_plans WHERE run_id = $1",
        }
    }
}

/// Store the bytes of a manifest or a plan. A run has one of each: a second call gives `Conflict` (2.26). A run
/// that the store does not hold gives `NotFound`. A fenced write (2.21).
pub(crate) async fn put_blob(
    shared: &PgShared,
    kind: Kind,
    id: &RunId,
    bytes: &[u8],
    fence: Option<&Fence>,
) -> Result<(), StoreError> {
    let mut client = shared.conn().await?;
    let tx = client.transaction().await?;
    check_fence(&tx, fence).await?;
    pin_run(&*tx, id).await?;
    match tx.execute(kind.insert_sql(), &[&id.to_string(), &bytes]).await {
        Ok(_) => {}
        Err(e) if conn::is_unique_violation(&e) => return Err(StoreError::Conflict { current: None }),
        Err(e) => return Err(e.into()),
    }
    tx.commit().await?;
    Ok(())
}

/// Read the bytes of a manifest or a plan, or `NotFound`.
pub(crate) async fn get_blob(shared: &PgShared, kind: Kind, id: &RunId) -> Result<Vec<u8>, StoreError> {
    let client = shared.conn().await?;
    let row = client.query_opt(kind.select_sql(), &[&id.to_string()]).await?;
    match row {
        None => Err(StoreError::NotFound),
        Some(row) => Ok(row.try_get(0)?),
    }
}

/// Store an outline by the hash of the input of the helper (2.26). A second call with the same hash replaces the
/// bytes and the time of the entry, so a stale entry never stays. Over 1024 rows, the oldest rows go. The advisory lock makes the insert and
/// the trim one step for all instances, so the cache never holds more than 1024 rows.
pub(crate) async fn put_outline(shared: &PgShared, hash: &[u8; 32], outline: &[u8]) -> Result<(), StoreError> {
    let mut client = shared.conn().await?;
    let tx = client.transaction().await?;
    tx.execute("SELECT pg_advisory_xact_lock($1)", &[&OUTLINE_LOCK]).await?;
    tx.execute(
        "INSERT INTO outlines (hash, bytes, created_at) VALUES ($1, $2, clock_timestamp()) \
         ON CONFLICT (hash) DO UPDATE SET bytes = EXCLUDED.bytes, created_at = clock_timestamp()",
        &[&hash.as_slice(), &outline],
    )
    .await?;
    tx.execute(
        "DELETE FROM outlines WHERE hash IN \
         (SELECT hash FROM outlines ORDER BY created_at DESC, hash DESC OFFSET $1)",
        &[&MAX_OUTLINES],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Read a cached outline, or `None` (2.26).
pub(crate) async fn get_outline(shared: &PgShared, hash: &[u8; 32]) -> Result<Option<Vec<u8>>, StoreError> {
    let client = shared.conn().await?;
    let row = client.query_opt("SELECT bytes FROM outlines WHERE hash = $1", &[&hash.as_slice()]).await?;
    match row {
        None => Ok(None),
        Some(row) => Ok(Some(row.try_get(0)?)),
    }
}
