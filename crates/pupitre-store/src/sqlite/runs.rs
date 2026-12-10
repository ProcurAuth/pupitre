// SPDX-License-Identifier: MIT OR Apache-2.0
//! The runs in the SQLite file (2.22): create with the host holds and the cap (4.5, 4.6), read, list, update,
//! prune, the hosts of a run, and the Stop marks.

use pupitre_core::ids::RunId;
use pupitre_core::run::{MAX_RECORD_BYTES, RunRecord, RunStatus};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use super::db::{Db, file_bytes};
use super::memory_state::Memory;
use super::schema::db_error;
use crate::mac::DerivedKeys;
use crate::types::{Fence, Holds, HostBusy, HostLocks, RunFilter, StoreError};

/// The statuses of a live run (4.6), as the SQL text of a list.
const LIVE: &str = "('starting', 'running')";

/// The scope column of a record: `<volume>/<inventory>` (2.18).
fn scope_of(record: &RunRecord) -> String {
    format!("{}/{}", record.volume.as_str(), record.inventory.as_str())
}

fn corrupt_column(id: &str, column: &str) -> StoreError {
    StoreError::Corrupt(format!("runs.{column} of the run {id}: the column is not the member of the record"))
}

/// Read a row as a record. The bytes must parse (2.9, 4.35), and the columns that repeat facts of the record
/// must agree with it (2.22). Else the row is `Corrupt`.
fn record_of_row(
    id: &str,
    scope: &str,
    playbook: &str,
    mode: &str,
    status: &str,
    bytes: &[u8],
) -> Result<RunRecord, StoreError> {
    let record =
        RunRecord::parse(bytes).map_err(|e| StoreError::Corrupt(format!("runs.record of the run {id}: {e}")))?;
    if record.id.to_string() != id {
        return Err(corrupt_column(id, "id"));
    }
    if scope_of(&record) != scope {
        return Err(corrupt_column(id, "scope"));
    }
    if record.playbook.as_str() != playbook {
        return Err(corrupt_column(id, "playbook"));
    }
    if record.mode.name() != mode {
        return Err(corrupt_column(id, "mode"));
    }
    if record.status.name() != status {
        return Err(corrupt_column(id, "status"));
    }
    Ok(record)
}

/// Read one row by id, or `NotFound`.
fn read_row(conn: &Connection, id: &RunId) -> Result<RunRecord, StoreError> {
    let mut stmt = conn
        .prepare_cached("SELECT id, scope, playbook, mode, status, record FROM runs WHERE id = ?1")
        .map_err(|e| db_error(&e))?;
    let row = stmt
        .query_row(params![id.to_string()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Vec<u8>>(5)?,
            ))
        })
        .optional()
        .map_err(|e| db_error(&e))?;
    match row {
        None => Err(StoreError::NotFound),
        Some((id, scope, playbook, mode, status, bytes)) => {
            record_of_row(&id, &scope, &playbook, &mode, &status, &bytes)
        }
    }
}

/// Make sure that a run exists. The four methods of 2.23 and the plan and the manifest give `NotFound` for a
/// run that does not exist.
pub fn require_run(conn: &Connection, id: &RunId) -> Result<(), StoreError> {
    let found: Option<i64> = conn
        .prepare_cached("SELECT 1 FROM runs WHERE id = ?1")
        .map_err(|e| db_error(&e))?
        .query_row(params![id.to_string()], |r| r.get(0))
        .optional()
        .map_err(|e| db_error(&e))?;
    found.map(|_| ()).ok_or(StoreError::NotFound)
}

/// The live runs that hold a lock key (4.5), in the order of the ids.
fn holders_of(conn: &Connection, key: &str) -> Result<Vec<RunId>, StoreError> {
    let mut stmt = conn
        .prepare_cached(&format!(
            "SELECT DISTINCT r.id FROM run_hosts h JOIN runs r ON r.id = h.run_id \
             WHERE h.lock_key = ?1 AND r.holds = 1 AND r.status IN {LIVE} ORDER BY r.id"
        ))
        .map_err(|e| db_error(&e))?;
    let texts = stmt
        .query_map(params![key], |r| r.get::<_, String>(0))
        .map_err(|e| db_error(&e))?
        .collect::<Result<Vec<String>, _>>()
        .map_err(|e| db_error(&e))?;
    texts
        .iter()
        .map(|t| RunId::parse(t).map_err(|_| StoreError::Corrupt(format!("runs.id: {t} is not a run id"))))
        .collect()
}

/// `create_run` (2.22, 4.5, 4.6): one transaction checks the size of the file, the host holds and the cap, then
/// inserts the run and its hosts.
pub fn create_run(db: &Db, keys: &DerivedKeys, record: &RunRecord, holds: &Holds) -> Result<(), StoreError> {
    if record.status != RunStatus::Starting {
        return Err(StoreError::Corrupt("record.status: expected starting at the creation of a run".to_string()));
    }
    for (i, host) in holds.hosts.iter().enumerate() {
        if holds.hosts[..i].iter().any(|h| h.host_name == host.host_name) {
            return Err(StoreError::Corrupt(format!("holds.hosts: the host {} occurs two times", host.host_name)));
        }
    }
    let signed = keys.sign_record(record);
    let bytes = signed.canonical_bytes();
    if bytes.len() > MAX_RECORD_BYTES {
        return Err(StoreError::LimitExceeded { limit: "run record bytes", max: MAX_RECORD_BYTES as u64 });
    }
    let id = record.id.to_string();
    db.write(|tx| {
        if file_bytes(tx)? >= db.max_bytes {
            return Err(StoreError::StoreOverLimit);
        }
        if require_run(tx, &record.id).is_ok() {
            return Err(StoreError::AlreadyExists);
        }
        if holds.hold {
            let mut busy: Vec<HostBusy> = Vec::new();
            for host in &holds.hosts {
                for key in [&host.name_key, &host.addr_key].into_iter().flatten() {
                    for run in holders_of(tx, key)? {
                        let entry = HostBusy { host: host.host_name.clone(), run };
                        if !busy.contains(&entry) {
                            busy.push(entry);
                        }
                    }
                }
            }
            if !busy.is_empty() {
                return Err(StoreError::HostBusy { hosts: busy });
            }
        }
        let live: i64 = tx
            .query_row(&format!("SELECT count(*) FROM runs WHERE status IN {LIVE}"), [], |r| r.get(0))
            .map_err(|e| db_error(&e))?;
        if u64::try_from(live).unwrap_or(u64::MAX) >= u64::from(holds.max_parallel) {
            return Err(StoreError::RunnerBusy { limit: holds.max_parallel });
        }
        tx.execute(
            "INSERT INTO runs (id, scope, playbook, mode, status, holds, record) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                id,
                scope_of(record),
                record.playbook.as_str(),
                record.mode.name(),
                record.status.name(),
                i64::from(holds.hold),
                bytes
            ],
        )
        .map_err(|e| db_error(&e))?;
        let mut insert = tx
            .prepare_cached("INSERT INTO run_hosts (run_id, host_name, slot, lock_key) VALUES (?1, ?2, ?3, ?4)")
            .map_err(|e| db_error(&e))?;
        for host in &holds.hosts {
            insert.execute(params![id, host.host_name, 0, host.name_key]).map_err(|e| db_error(&e))?;
            if let Some(addr) = &host.addr_key {
                insert.execute(params![id, host.host_name, 1, addr]).map_err(|e| db_error(&e))?;
            }
        }
        Ok(())
    })
}

/// `get_run` (2.22).
pub fn get_run(db: &Db, id: &RunId) -> Result<RunRecord, StoreError> {
    db.read(|conn| read_row(conn, id))
}

/// `list_runs` (2.22): newest first. A row that is not its record is left out. The ids of such rows go to the
/// second part of the answer.
pub fn list_runs(db: &Db, filter: &RunFilter) -> Result<(Vec<RunRecord>, Vec<RunId>), StoreError> {
    let mut sql = String::from("SELECT id, scope, playbook, mode, status, record FROM runs WHERE 1 = 1");
    let mut args: Vec<Value> = Vec::new();
    if let Some(scope) = &filter.scope {
        args.push(Value::Text(scope.clone()));
        sql.push_str(&format!(" AND scope = ?{}", args.len()));
    }
    if let Some(playbook) = &filter.playbook {
        args.push(Value::Text(playbook.as_str().to_string()));
        sql.push_str(&format!(" AND playbook = ?{}", args.len()));
    }
    if let Some(host) = &filter.host {
        args.push(Value::Text(host.as_str().to_string()));
        sql.push_str(&format!(
            " AND EXISTS (SELECT 1 FROM run_hosts h WHERE h.run_id = runs.id AND h.host_name = ?{})",
            args.len()
        ));
    }
    if let Some(status) = filter.status {
        args.push(Value::Text(status.name().to_string()));
        sql.push_str(&format!(" AND status = ?{}", args.len()));
    }
    if let Some(holds) = filter.holds {
        args.push(Value::Integer(i64::from(holds)));
        sql.push_str(&format!(" AND holds = ?{}", args.len()));
    }
    if let Some(before) = &filter.before {
        args.push(Value::Text(before.to_string()));
        sql.push_str(&format!(" AND id < ?{}", args.len()));
    }
    args.push(Value::Integer(i64::from(filter.limit)));
    sql.push_str(&format!(" ORDER BY id DESC LIMIT ?{}", args.len()));
    db.read(|conn| {
        let mut stmt = conn.prepare_cached(&sql).map_err(|e| db_error(&e))?;
        let rows = stmt
            .query_map(params_from_iter(args.iter()), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Vec<u8>>(5)?,
                ))
            })
            .map_err(|e| db_error(&e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| db_error(&e))?;
        let mut records = Vec::new();
        let mut skipped = Vec::new();
        for (id, scope, playbook, mode, status, bytes) in rows {
            match record_of_row(&id, &scope, &playbook, &mode, &status, &bytes) {
                Ok(record) => records.push(record),
                Err(_) => {
                    if let Ok(run) = RunId::parse(&id) {
                        skipped.push(run);
                    }
                }
            }
        }
        Ok((records, skipped))
    })
}

/// `update_run` (2.22): replace the record when the stored status is `expected`. A final `expected` and a change of
/// the immutable part give `BadTransition` (4.35, 4.36).
pub fn update_run(
    db: &Db,
    keys: &DerivedKeys,
    memory: &Memory,
    expected: RunStatus,
    record: &RunRecord,
    fence: Option<&Fence>,
) -> Result<RunRecord, StoreError> {
    memory.check_fence(fence)?;
    let stored_record = db.write(|tx| {
        let stored = read_row(tx, &record.id)?;
        if stored.status != expected {
            return Err(StoreError::Conflict { current: None });
        }
        // A final status never changes (4.36). The immutable part never changes (4.35).
        if expected.is_final() || record.immutable_mac_input() != stored.immutable_mac_input() {
            return Err(StoreError::BadTransition { from: expected, to: record.status });
        }
        // The node is written one time: by the claim, or by the start with the same id (2.22).
        if stored.node.is_some() && stored.node != record.node {
            return Err(StoreError::Conflict { current: None });
        }
        if record.status != expected && !expected.may_become(record.status) {
            return Err(StoreError::BadTransition { from: expected, to: record.status });
        }
        let updated = keys.update_record(&stored, record);
        let bytes = updated.canonical_bytes();
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(StoreError::LimitExceeded { limit: "run record bytes", max: MAX_RECORD_BYTES as u64 });
        }
        tx.execute(
            "UPDATE runs SET scope = ?2, playbook = ?3, mode = ?4, status = ?5, record = ?6 WHERE id = ?1",
            params![
                updated.id.to_string(),
                scope_of(&updated),
                updated.playbook.as_str(),
                updated.mode.name(),
                updated.status.name(),
                bytes
            ],
        )
        .map_err(|e| db_error(&e))?;
        Ok(updated)
    })?;
    if stored_record.status.is_final() {
        memory.clear_stop(&stored_record.id);
    }
    Ok(stored_record)
}

/// `prune_runs` (2.22): remove the oldest final runs above `keep`. The rows of the hosts, the output, the
/// events, the manifest and the plan go with them (`ON DELETE CASCADE`). Then the file shrinks (2.18).
pub fn prune_runs(db: &Db, memory: &Memory, keep: u32) -> Result<u64, StoreError> {
    let removed = db.write(|tx| {
        let finals: i64 = tx
            .query_row(&format!("SELECT count(*) FROM runs WHERE status NOT IN {LIVE}"), [], |r| r.get(0))
            .map_err(|e| db_error(&e))?;
        let extra = finals.saturating_sub(i64::from(keep));
        if extra <= 0 {
            return Ok(Vec::new());
        }
        let mut stmt = tx
            .prepare(&format!("SELECT id FROM runs WHERE status NOT IN {LIVE} ORDER BY id ASC LIMIT ?1"))
            .map_err(|e| db_error(&e))?;
        let ids = stmt
            .query_map(params![extra], |r| r.get::<_, String>(0))
            .map_err(|e| db_error(&e))?
            .collect::<Result<Vec<String>, _>>()
            .map_err(|e| db_error(&e))?;
        drop(stmt);
        let mut delete = tx.prepare("DELETE FROM runs WHERE id = ?1").map_err(|e| db_error(&e))?;
        for id in &ids {
            delete.execute(params![id]).map_err(|e| db_error(&e))?;
        }
        Ok(ids)
    })?;
    for id in &removed {
        if let Ok(run) = RunId::parse(id) {
            memory.clear_stop(&run);
        }
    }
    if !removed.is_empty() {
        db.with_writer(|conn| {
            // Each step of this statement frees one page, so the loop steps it to the end.
            let mut vacuum = conn.prepare("PRAGMA incremental_vacuum").map_err(|e| db_error(&e))?;
            let mut rows = vacuum.query([]).map_err(|e| db_error(&e))?;
            while rows.next().map_err(|e| db_error(&e))?.is_some() {}
            drop(rows);
            drop(vacuum);
            // A busy checkpoint (a reader holds the log) is not an error: the next prune does it again.
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).map_err(|e| db_error(&e))
        })?;
    }
    Ok(removed.len() as u64)
}

/// `list_run_hosts` (2.18, 4.5): the hosts of a run in the order of its record, with their lock keys.
pub fn list_run_hosts(db: &Db, id: &RunId) -> Result<Vec<HostLocks>, StoreError> {
    db.read(|conn| {
        let record = read_row(conn, id)?;
        let mut stmt = conn
            .prepare_cached(
                "SELECT host_name, slot, lock_key FROM run_hosts WHERE run_id = ?1 ORDER BY host_name, slot",
            )
            .map_err(|e| db_error(&e))?;
        let rows = stmt
            .query_map(params![id.to_string()], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?))
            })
            .map_err(|e| db_error(&e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| db_error(&e))?;
        let mut hosts: Vec<HostLocks> = Vec::new();
        for (name, slot, key) in rows {
            if slot == 0 {
                hosts.push(HostLocks { host_name: name, name_key: key, addr_key: None });
            } else if let Some(host) = hosts.iter_mut().find(|h| h.host_name == name) {
                host.addr_key = key;
            }
        }
        let position = |name: &str| record.hosts.iter().position(|h| h.as_str() == name).unwrap_or(usize::MAX);
        hosts.sort_by_key(|h| position(&h.host_name));
        Ok(hosts)
    })
}

/// `request_stop` (2.22, 4.29): `true` for a new mark, `false` when the run has one.
pub fn request_stop(db: &Db, memory: &Memory, id: &RunId) -> Result<bool, StoreError> {
    let status = db.read(|conn| read_status(conn, id))?;
    if status.is_final() {
        return Err(StoreError::Conflict { current: None });
    }
    memory.mark_stop(*id)
}

/// `read_stop_requests` (2.22): the live runs that have a mark, in the order of the ids.
pub fn read_stop_requests(db: &Db, memory: &Memory) -> Result<Vec<RunId>, StoreError> {
    let marked = memory.stops()?;
    if marked.is_empty() {
        return Ok(marked);
    }
    db.read(|conn| {
        let mut live = Vec::new();
        for id in marked {
            match read_status(conn, &id) {
                Ok(status) if status.is_live() => live.push(id),
                Ok(_) | Err(StoreError::NotFound) => memory.clear_stop(&id),
                Err(e) => return Err(e),
            }
        }
        Ok(live)
    })
}

/// The status column of a run, or `NotFound`.
fn read_status(conn: &Connection, id: &RunId) -> Result<RunStatus, StoreError> {
    let text: Option<String> = conn
        .prepare_cached("SELECT status FROM runs WHERE id = ?1")
        .map_err(|e| db_error(&e))?
        .query_row(params![id.to_string()], |r| r.get(0))
        .optional()
        .map_err(|e| db_error(&e))?;
    let text = text.ok_or(StoreError::NotFound)?;
    RunStatus::from_name(&text)
        .ok_or_else(|| StoreError::Corrupt(format!("runs.status of the run {id}: {text} is not a status")))
}
