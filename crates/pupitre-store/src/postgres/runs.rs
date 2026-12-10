// SPDX-License-Identifier: MIT OR Apache-2.0
//! The runs in PostgreSQL (2.20, 2.22): create with the host holds and the cap (4.5, 4.6), read, list,
//! update, prune, the hosts of a run, and the Stop marks (2.22, 4.29).

use pupitre_core::ids::RunId;
use pupitre_core::run::{MAX_RECORD_BYTES, RunRecord, RunStatus};
use tokio_postgres::types::ToSql;
use tokio_postgres::{GenericClient, Row};

use super::lease::check_fence;
use super::{HOLD_LOCK, PgShared};
use crate::types::{Fence, Holds, HostBusy, HostLocks, RunFilter, StoreError};

/// The statuses of a live run (4.6), as the SQL text of a list.
pub(crate) const LIVE: &str = "('starting', 'running')";

/// The scope column of a record: `<volume>/<inventory>` (2.20).
fn scope_of(record: &RunRecord) -> String {
    format!("{}/{}", record.volume.as_str(), record.inventory.as_str())
}

fn corrupt_column(id: &str, column: &str) -> StoreError {
    StoreError::Corrupt(format!("runs.{column} of the run {id}: the column is not the member of the record"))
}

/// Read a row as a record. The bytes must parse (2.9, 4.35), and the columns that repeat facts of the record
/// must agree with it (2.22). Else the row is `Corrupt`.
fn record_of_row(row: &Row) -> Result<RunRecord, StoreError> {
    let id: String = row.try_get("id")?;
    let scope: String = row.try_get("scope")?;
    let playbook: String = row.try_get("playbook")?;
    let mode: String = row.try_get("mode")?;
    let status: String = row.try_get("status")?;
    let bytes: Vec<u8> = row.try_get("record")?;
    let record =
        RunRecord::parse(&bytes).map_err(|e| StoreError::Corrupt(format!("runs.record of the run {id}: {e}")))?;
    if record.id.to_string() != id {
        return Err(corrupt_column(&id, "id"));
    }
    if scope_of(&record) != scope {
        return Err(corrupt_column(&id, "scope"));
    }
    if record.playbook.as_str() != playbook {
        return Err(corrupt_column(&id, "playbook"));
    }
    if record.mode.name() != mode {
        return Err(corrupt_column(&id, "mode"));
    }
    if record.status.name() != status {
        return Err(corrupt_column(&id, "status"));
    }
    Ok(record)
}

const COLUMNS: &str = "id, scope, playbook, mode, status, record";

/// Make sure that a run exists. The methods of 2.23, the plan and the manifest give `NotFound` for a run that
/// does not exist.
pub(crate) async fn require_run(client: &impl GenericClient, id: &RunId) -> Result<(), StoreError> {
    let found = client.query_opt("SELECT 1 FROM runs WHERE id = $1", &[&id.to_string()]).await?;
    found.map(|_| ()).ok_or(StoreError::NotFound)
}

/// Lock the row of a run for the time of the transaction, and give its status. A run that does not exist
/// gives `NotFound`. The lock stops `update_run` and `prune_runs` from changing the run under the caller.
pub(crate) async fn lock_run(client: &impl GenericClient, id: &RunId) -> Result<RunStatus, StoreError> {
    let row = client.query_opt("SELECT status FROM runs WHERE id = $1 FOR NO KEY UPDATE", &[&id.to_string()]).await?;
    let row = row.ok_or(StoreError::NotFound)?;
    let text: String = row.try_get(0)?;
    RunStatus::from_name(&text)
        .ok_or_else(|| StoreError::Corrupt(format!("runs.status of the run {id}: {text} is not a status")))
}

/// The live runs that hold a lock key (4.5), in the order of the ids.
async fn holders_of(client: &impl GenericClient, key: &str) -> Result<Vec<RunId>, StoreError> {
    let rows = client
        .query(
            &format!(
                "SELECT DISTINCT r.id FROM run_hosts h JOIN runs r ON r.id = h.run_id \
                 WHERE h.lock_key = $1 AND r.holds AND r.status IN {LIVE} ORDER BY r.id"
            ),
            &[&key],
        )
        .await?;
    rows.iter()
        .map(|row| {
            let text: String = row.try_get(0)?;
            RunId::parse(&text).map_err(|_| StoreError::Corrupt(format!("runs.id: {text} is not a run id")))
        })
        .collect::<Result<Vec<RunId>, StoreError>>()
}

/// `create_run` (2.22, 4.5, 4.6): one transaction takes the advisory lock, checks the host holds and the cap,
/// then inserts the run, its hosts and its inputs. So two instances never accept two runs that hold one host.
pub(crate) async fn create_run(
    shared: &PgShared,
    record: &RunRecord,
    holds: &Holds,
    inputs: Option<&crate::types::SealedInput>,
) -> Result<(), StoreError> {
    if record.status != RunStatus::Starting {
        return Err(StoreError::Corrupt("record.status: expected starting at the creation of a run".to_string()));
    }
    for (i, host) in holds.hosts.iter().enumerate() {
        if holds.hosts[..i].iter().any(|h| h.host_name == host.host_name) {
            return Err(StoreError::Corrupt(format!("holds.hosts: the host {} occurs two times", host.host_name)));
        }
    }
    if let Some(inputs) = inputs {
        super::relay::check_inputs(inputs)?;
    }
    let signed = shared.keys().sign_record(record);
    let bytes = signed.canonical_bytes();
    if bytes.len() > MAX_RECORD_BYTES {
        return Err(StoreError::LimitExceeded { limit: "run record bytes", max: MAX_RECORD_BYTES as u64 });
    }
    let id = record.id.to_string();
    let mut conn = shared.conn().await?;
    let tx = conn.transaction().await?;
    tx.execute("SELECT pg_advisory_xact_lock($1)", &[&HOLD_LOCK]).await?;
    if require_run(&*tx, &record.id).await.is_ok() {
        return Err(StoreError::AlreadyExists);
    }
    if holds.hold {
        let mut busy: Vec<HostBusy> = Vec::new();
        for host in &holds.hosts {
            for key in [&host.name_key, &host.addr_key].into_iter().flatten() {
                for run in holders_of(&*tx, key).await? {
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
    let live: i64 =
        tx.query_one(&format!("SELECT count(*) FROM runs WHERE status IN {LIVE}"), &[]).await?.try_get(0)?;
    if u64::try_from(live).unwrap_or(u64::MAX) >= u64::from(holds.max_parallel) {
        return Err(StoreError::RunnerBusy { limit: holds.max_parallel });
    }
    tx.execute(
        "INSERT INTO runs (id, scope, playbook, mode, status, holds, record) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        &[
            &id,
            &scope_of(record),
            &record.playbook.as_str(),
            &record.mode.name(),
            &record.status.name(),
            &holds.hold,
            &bytes,
        ],
    )
    .await?;
    for host in &holds.hosts {
        tx.execute(
            "INSERT INTO run_hosts (run_id, host_name, slot, lock_key) VALUES ($1, $2, 0, $3)",
            &[&id, &host.host_name, &host.name_key],
        )
        .await?;
        if let Some(addr) = &host.addr_key {
            tx.execute(
                "INSERT INTO run_hosts (run_id, host_name, slot, lock_key) VALUES ($1, $2, 1, $3)",
                &[&id, &host.host_name, addr],
            )
            .await?;
        }
    }
    if let Some(inputs) = inputs {
        super::relay::insert_inputs(&tx, shared, &record.id, inputs).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// `get_run` (2.22).
pub(crate) async fn get_run(shared: &PgShared, id: &RunId) -> Result<RunRecord, StoreError> {
    let conn = shared.conn().await?;
    let row = conn.query_opt(&format!("SELECT {COLUMNS} FROM runs WHERE id = $1"), &[&id.to_string()]).await?;
    record_of_row(&row.ok_or(StoreError::NotFound)?)
}

/// `list_runs` (2.22): newest first. A row that is not its record is left out. The ids of such rows go to the
/// second part of the answer.
pub(crate) async fn list_runs(
    shared: &PgShared,
    filter: &RunFilter,
) -> Result<(Vec<RunRecord>, Vec<RunId>), StoreError> {
    let mut sql = format!("SELECT {COLUMNS} FROM runs WHERE true");
    let mut args: Vec<Box<dyn ToSql + Sync + Send>> = Vec::new();
    let mut add = |sql: &mut String, clause: &str, value: Box<dyn ToSql + Sync + Send>| {
        args.push(value);
        sql.push_str(&clause.replace('?', &format!("${}", args.len())));
    };
    if let Some(scope) = &filter.scope {
        add(&mut sql, " AND scope = ?", Box::new(scope.clone()));
    }
    if let Some(playbook) = &filter.playbook {
        add(&mut sql, " AND playbook = ?", Box::new(playbook.as_str().to_string()));
    }
    if let Some(host) = &filter.host {
        add(
            &mut sql,
            " AND EXISTS (SELECT 1 FROM run_hosts h WHERE h.run_id = runs.id AND h.host_name = ?)",
            Box::new(host.as_str().to_string()),
        );
    }
    if let Some(status) = filter.status {
        add(&mut sql, " AND status = ?", Box::new(status.name().to_string()));
    }
    if let Some(holds) = filter.holds {
        add(&mut sql, " AND holds = ?", Box::new(holds));
    }
    if let Some(before) = &filter.before {
        add(&mut sql, " AND id < ?", Box::new(before.to_string()));
    }
    add(&mut sql, " ORDER BY id DESC LIMIT ?", Box::new(i64::from(filter.limit)));
    let params: Vec<&(dyn ToSql + Sync)> = args.iter().map(|a| &**a as &(dyn ToSql + Sync)).collect();
    let conn = shared.conn().await?;
    let rows = conn.query(&sql, &params).await?;
    let mut records = Vec::new();
    let mut skipped = Vec::new();
    for row in &rows {
        match record_of_row(row) {
            Ok(record) => records.push(record),
            Err(StoreError::Corrupt(_)) => {
                let text: String = row.try_get("id")?;
                if let Ok(run) = RunId::parse(&text) {
                    skipped.push(run);
                }
            }
            Err(other) => return Err(other),
        }
    }
    Ok((records, skipped))
}

/// `update_run` (2.22): replace the record when the stored status is `expected`. A final `expected` and a change of
/// the immutable part give `BadTransition` (4.35, 4.36). A run that ends loses its sealed inputs, its sign requests
/// and its poll time (2.25).
pub(crate) async fn update_run(
    shared: &PgShared,
    expected: RunStatus,
    record: &RunRecord,
    fence: Option<&Fence>,
) -> Result<RunRecord, StoreError> {
    let mut conn = shared.conn().await?;
    let tx = conn.transaction().await?;
    check_fence(&tx, fence).await?;
    let row = tx
        .query_opt(&format!("SELECT {COLUMNS} FROM runs WHERE id = $1 FOR NO KEY UPDATE"), &[&record.id.to_string()])
        .await?;
    let stored = record_of_row(&row.ok_or(StoreError::NotFound)?)?;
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
    let updated = shared.keys().update_record(&stored, record);
    let bytes = updated.canonical_bytes();
    if bytes.len() > MAX_RECORD_BYTES {
        return Err(StoreError::LimitExceeded { limit: "run record bytes", max: MAX_RECORD_BYTES as u64 });
    }
    let id = updated.id.to_string();
    tx.execute(
        "UPDATE runs SET scope = $2, playbook = $3, mode = $4, status = $5, record = $6 WHERE id = $1",
        &[&id, &scope_of(&updated), &updated.playbook.as_str(), &updated.mode.name(), &updated.status.name(), &bytes],
    )
    .await?;
    if updated.status.is_final() {
        tx.execute("DELETE FROM run_inputs WHERE run_id = $1", &[&id]).await?;
        tx.execute("DELETE FROM sign_requests WHERE run_id = $1", &[&id]).await?;
        tx.execute("UPDATE runs SET relay_polled_at = NULL WHERE id = $1", &[&id]).await?;
    }
    tx.commit().await?;
    Ok(updated)
}

/// `prune_runs` (2.22): remove the oldest final runs above `keep`. The rows of the hosts, the output, the
/// events, the manifest, the plan, the inputs and the sign requests go with them (`ON DELETE CASCADE`).
pub(crate) async fn prune_runs(shared: &PgShared, keep: u32) -> Result<u64, StoreError> {
    let conn = shared.conn().await?;
    let removed = conn
        .execute(
            &format!(
                "DELETE FROM runs WHERE id IN \
                 (SELECT id FROM runs WHERE status NOT IN {LIVE} ORDER BY id DESC OFFSET $1)"
            ),
            &[&i64::from(keep)],
        )
        .await?;
    Ok(removed)
}

/// `list_run_hosts` (2.20, 4.5): the hosts of a run in the order of its record, with their lock keys.
pub(crate) async fn list_run_hosts(shared: &PgShared, id: &RunId) -> Result<Vec<HostLocks>, StoreError> {
    let conn = shared.conn().await?;
    let row = conn.query_opt(&format!("SELECT {COLUMNS} FROM runs WHERE id = $1"), &[&id.to_string()]).await?;
    let record = record_of_row(&row.ok_or(StoreError::NotFound)?)?;
    let rows = conn
        .query(
            "SELECT host_name, slot, lock_key FROM run_hosts WHERE run_id = $1 ORDER BY host_name, slot",
            &[&id.to_string()],
        )
        .await?;
    let mut hosts: Vec<HostLocks> = Vec::new();
    for row in &rows {
        let name: String = row.try_get(0)?;
        let slot: i16 = row.try_get(1)?;
        let key: Option<String> = row.try_get(2)?;
        if slot == 0 {
            hosts.push(HostLocks { host_name: name, name_key: key, addr_key: None });
        } else if let Some(host) = hosts.iter_mut().find(|h| h.host_name == name) {
            host.addr_key = key;
        }
    }
    let position = |name: &str| record.hosts.iter().position(|h| h.as_str() == name).unwrap_or(usize::MAX);
    hosts.sort_by_key(|h| position(&h.host_name));
    Ok(hosts)
}

/// `request_stop` (2.22, 4.29): `true` for a new mark, `false` when the run has one, `Conflict` for a final
/// run. The mark is the time of the database in `stop_requested_at`.
pub(crate) async fn request_stop(shared: &PgShared, id: &RunId) -> Result<bool, StoreError> {
    let conn = shared.conn().await?;
    let text = id.to_string();
    let marked = conn
        .execute(
            &format!(
                "UPDATE runs SET stop_requested_at = clock_timestamp() \
                 WHERE id = $1 AND status IN {LIVE} AND stop_requested_at IS NULL"
            ),
            &[&text],
        )
        .await?;
    if marked > 0 {
        return Ok(true);
    }
    let row = conn
        .query_opt(&format!("SELECT status IN {LIVE} FROM runs WHERE id = $1"), &[&text])
        .await?
        .ok_or(StoreError::NotFound)?;
    if row.try_get::<_, bool>(0)? { Ok(false) } else { Err(StoreError::Conflict { current: None }) }
}

/// `read_stop_requests` (2.22): the live runs that have a mark, in the order of the ids.
pub(crate) async fn read_stop_requests(shared: &PgShared) -> Result<Vec<RunId>, StoreError> {
    let conn = shared.conn().await?;
    let rows = conn
        .query(
            &format!("SELECT id FROM runs WHERE status IN {LIVE} AND stop_requested_at IS NOT NULL ORDER BY id"),
            &[],
        )
        .await?;
    rows.iter()
        .map(|row| {
            let text: String = row.try_get(0)?;
            RunId::parse(&text).map_err(|_| StoreError::Corrupt(format!("runs.id: {text} is not a run id")))
        })
        .collect::<Result<Vec<RunId>, StoreError>>()
}
