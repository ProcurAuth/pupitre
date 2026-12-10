// SPDX-License-Identifier: MIT OR Apache-2.0
//! The sealed inputs and the relay rows in PostgreSQL (2.20, 2.25, 4.9, 4.24): `run_inputs`, `sign_requests` and
//! the poll time of the signer route.
//!
//! The sealed blob is cipher text that the page made. The store never opens it. Each sign request row has a MAC
//! with the relay key (2.27). A row with a wrong MAC is never given to a caller. The store deletes the row and
//! notes it for the log (6.30), one note for each deleted row. Each time is the time of the database.

use std::time::Duration;

use pupitre_core::ids::RunId;
use pupitre_core::time::UtcMillis;
use tokio_postgres::Transaction;

use super::lease::{check_fence, push_ssh_string};
use super::runs::lock_run;
use super::{PgShared, RejectedRow, conn};
use crate::types::{Fence, SealedInput, SignRefusal, SignReply, SignRequestRow, StoreError};

/// The bytes of one sealed blob at most (2.20).
pub const MAX_SEALED_BYTES: usize = 8192;
/// The bytes of the key id of a sealed blob at most (2.20).
pub const MAX_KEY_ID_BYTES: usize = 64;
/// The bytes of the data of one sign request at most (2.20).
pub const MAX_SIGN_DATA_BYTES: usize = 8192;
/// The bytes of one signature at most (2.20).
pub const MAX_SIGNATURE_BYTES: usize = 4096;
/// The open sign requests of one run that the store accepts at most: 2 x the largest value of `runner.forks`
/// (2.25, 6.12). The bound of the runner node is lower (4.24).
pub const MAX_OPEN_SIGN_REQUESTS: i64 = 200;

/// The bytes that start the input of the MAC of a sign request (2.25).
const SIGN_MAC_TAG: &[u8] = b"pupitre sign request v1\n";

fn micros(ttl: Duration) -> i64 {
    i64::try_from(ttl.as_micros()).unwrap_or(i64::MAX)
}

/// The input of the MAC of a sign request (2.25): the tag, the run id as an SSH string, `n` and the host index
/// as 8-byte big-endian integers, and the data as an SSH string.
fn request_mac_input(run: &RunId, n: u64, host_index: u32, data: &[u8]) -> Vec<u8> {
    let mut input = SIGN_MAC_TAG.to_vec();
    push_ssh_string(&mut input, run.to_string().as_bytes());
    input.extend_from_slice(&n.to_be_bytes());
    input.extend_from_slice(&u64::from(host_index).to_be_bytes());
    push_ssh_string(&mut input, data);
    input
}

/// Check the sealed inputs against the DDL of 2.20.
pub(crate) fn check_inputs(inputs: &SealedInput) -> Result<(), StoreError> {
    if inputs.sealed.is_empty() || inputs.key_id.is_empty() {
        return Err(StoreError::Corrupt("sealed inputs: the key id and the blob must not be empty".to_string()));
    }
    if inputs.sealed.len() > MAX_SEALED_BYTES {
        return Err(StoreError::LimitExceeded { limit: "sealed input bytes", max: MAX_SEALED_BYTES as u64 });
    }
    if inputs.key_id.len() > MAX_KEY_ID_BYTES {
        return Err(StoreError::LimitExceeded { limit: "sealed input key id bytes", max: MAX_KEY_ID_BYTES as u64 });
    }
    Ok(())
}

/// Insert the sealed inputs of a run in the transaction of `create_run` (2.22, 2.25). `expires_at` is the
/// creation time plus `runner.input_ttl`. The call also deletes the rows that are past their end time.
pub(crate) async fn insert_inputs(
    tx: &Transaction<'_>,
    shared: &PgShared,
    id: &RunId,
    inputs: &SealedInput,
) -> Result<(), StoreError> {
    tx.execute("DELETE FROM run_inputs WHERE expires_at <= clock_timestamp()", &[]).await?;
    tx.execute(
        "INSERT INTO run_inputs (run_id, sealed, key_id, expires_at) \
         VALUES ($1, $2, $3, clock_timestamp() + ($4::bigint OPERATOR(pg_catalog.*) interval '1 microsecond'))",
        &[&id.to_string(), &inputs.sealed, &inputs.key_id, &micros(shared.input_ttl())],
    )
    .await?;
    Ok(())
}

/// `take_inputs` (2.25, 4.9): read the sealed inputs and delete them in one statement. A row past `expires_at`
/// is deleted and never read. A second call gives `None`. A fenced write (2.21).
pub(crate) async fn take_inputs(
    shared: &PgShared,
    id: &RunId,
    fence: Option<&Fence>,
) -> Result<Option<SealedInput>, StoreError> {
    let mut client = shared.conn().await?;
    let tx = client.transaction().await?;
    check_fence(&tx, fence).await?;
    let row = tx
        .query_opt(
            "DELETE FROM run_inputs WHERE run_id = $1 \
             RETURNING sealed, key_id, (expires_at > clock_timestamp()) AS live",
            &[&id.to_string()],
        )
        .await?;
    tx.commit().await?;
    let Some(row) = row else {
        return Ok(None);
    };
    if !row.try_get::<_, bool>("live")? {
        return Ok(None);
    }
    Ok(Some(SealedInput { key_id: row.try_get("key_id")?, sealed: row.try_get("sealed")? }))
}

/// `now` (4.8 step 1): the time of the database, to the millisecond.
pub(crate) async fn database_now(shared: &PgShared) -> Result<UtcMillis, StoreError> {
    let conn = shared.conn().await?;
    let row = conn
        .query_one("SELECT (EXTRACT(EPOCH FROM clock_timestamp()) OPERATOR(pg_catalog.*) 1000)::bigint AS ms", &[])
        .await?;
    let ms: i64 = row.try_get("ms")?;
    Ok(UtcMillis(u64::try_from(ms).unwrap_or(0)))
}

/// `purge_inputs` (2.25): delete the sealed inputs that are past `expires_at`, by the clock of the database. The answer is
/// the count of deleted rows.
pub(crate) async fn purge_inputs(shared: &PgShared) -> Result<u64, StoreError> {
    let conn = shared.conn().await?;
    Ok(conn.execute("DELETE FROM run_inputs WHERE expires_at <= clock_timestamp()", &[]).await?)
}

/// `delete_inputs` (2.25): delete the sealed inputs of a run. The call is silent when the run has none. A
/// fenced write (2.21).
pub(crate) async fn delete_inputs(shared: &PgShared, id: &RunId, fence: Option<&Fence>) -> Result<(), StoreError> {
    let mut client = shared.conn().await?;
    let tx = client.transaction().await?;
    check_fence(&tx, fence).await?;
    tx.execute("DELETE FROM run_inputs WHERE run_id = $1", &[&id.to_string()]).await?;
    tx.commit().await?;
    Ok(())
}

/// `put_sign_request` (2.25, 4.24): insert a request with the deadline `ttl`. A run that is not in the store
/// gives `NotFound`. A run that ended gives `Conflict`. A number that exists gives `Conflict`. The store refuses
/// more than 200 open requests for one run. A fenced write (2.21). The lock on the row of the run makes the
/// insert and the end of the run two steps in a fixed order, so no row of a run lives on after its end.
pub(crate) async fn put_sign_request(
    shared: &PgShared,
    id: &RunId,
    request: &SignRequestRow,
    ttl: Duration,
    fence: Option<&Fence>,
) -> Result<(), StoreError> {
    if request.data.is_empty() {
        return Err(StoreError::Corrupt("sign request: the data must not be empty".to_string()));
    }
    if request.data.len() > MAX_SIGN_DATA_BYTES {
        return Err(StoreError::LimitExceeded { limit: "sign request data bytes", max: MAX_SIGN_DATA_BYTES as u64 });
    }
    let n = i64::try_from(request.n)
        .map_err(|_| StoreError::LimitExceeded { limit: "sign request number", max: i64::MAX as u64 })?;
    let host_index = i32::try_from(request.host_index)
        .map_err(|_| StoreError::LimitExceeded { limit: "sign request host index", max: i32::MAX as u64 })?;
    if n == 0 {
        return Err(StoreError::Corrupt("sign request: the number starts at 1".to_string()));
    }
    let mac = shared.keys().relay.sign(&request_mac_input(id, request.n, request.host_index, &request.data));
    let text = id.to_string();
    let mut client = shared.conn().await?;
    let tx = client.transaction().await?;
    check_fence(&tx, fence).await?;
    let status = lock_run(&*tx, id).await?;
    if !status.is_live() {
        return Err(StoreError::Conflict { current: None });
    }
    tx.execute("DELETE FROM sign_requests WHERE run_id = $1 AND expires_at <= clock_timestamp()", &[&text]).await?;
    let open: i64 = tx.query_one("SELECT count(*) FROM sign_requests WHERE run_id = $1", &[&text]).await?.try_get(0)?;
    if open >= MAX_OPEN_SIGN_REQUESTS {
        return Err(StoreError::LimitExceeded { limit: "open sign requests", max: MAX_OPEN_SIGN_REQUESTS as u64 });
    }
    let inserted = tx
        .execute(
            "INSERT INTO sign_requests (run_id, n, host_index, data, expires_at, mac) \
             VALUES ($1, $2, $3, $4, clock_timestamp() + ($5::bigint OPERATOR(pg_catalog.*) interval '1 microsecond'), $6)",
            &[&text, &n, &host_index, &request.data, &micros(ttl), &mac.as_slice()],
        )
        .await;
    match inserted {
        Ok(_) => {}
        Err(e) if conn::is_unique_violation(&e) => return Err(StoreError::Conflict { current: None }),
        Err(e) => return Err(e.into()),
    }
    tx.commit().await?;
    Ok(())
}

/// Read the columns of a row that the MAC covers, and check the MAC. A row with a wrong MAC gives `None`. The
/// caller then drops the row with `drop_bad_row`.
fn authentic_row(
    shared: &PgShared,
    id: &RunId,
    row: &tokio_postgres::Row,
) -> Result<Option<SignRequestRow>, StoreError> {
    let n: i64 = row.try_get("n")?;
    let host_index: i32 = row.try_get("host_index")?;
    let data: Vec<u8> = row.try_get("data")?;
    let mac: Vec<u8> = row.try_get("mac")?;
    let (Ok(n), Ok(host_index)) = (u64::try_from(n), u32::try_from(host_index)) else {
        return Err(StoreError::Corrupt("sign_requests: n and host_index must be 0 or more".to_string()));
    };
    if shared.keys().relay.verify(&request_mac_input(id, n, host_index, &data), &mac) {
        Ok(Some(SignRequestRow { n, host_index, data }))
    } else {
        Ok(None)
    }
}

/// Delete a row with a wrong MAC (2.25, 6.30). The statement names the bad MAC, so it never deletes a good row
/// that took the place of the bad one. The store notes one `RejectedRow` for each row that this call deletes: a
/// row that another call deleted first gives no note.
async fn drop_bad_row(
    shared: &PgShared,
    client: &tokio_postgres::Client,
    id: &RunId,
    row: &tokio_postgres::Row,
) -> Result<(), StoreError> {
    let n: i64 = row.try_get("n")?;
    let mac: Vec<u8> = row.try_get("mac")?;
    let deleted = client
        .execute("DELETE FROM sign_requests WHERE run_id = $1 AND n = $2 AND mac = $3", &[&id.to_string(), &n, &mac])
        .await?;
    note_dropped(shared, id, n, deleted);
    Ok(())
}

/// Note the deleted rows of `drop_bad_row` for the log.
fn note_dropped(shared: &PgShared, id: &RunId, n: i64, deleted: u64) {
    if deleted == 1
        && let Ok(n) = u64::try_from(n)
    {
        shared.note_rejected(RejectedRow::SignRequest { run: *id, n });
    }
}

/// `next_sign_request` (2.25): the open request with the lowest `n` above `after`. A request is open when it
/// has no reply and is not past its deadline. A row with a wrong MAC is never given: the call deletes it, notes
/// it for the log, and goes on to the next row.
pub(crate) async fn next_sign_request(
    shared: &PgShared,
    id: &RunId,
    after: u64,
) -> Result<Option<SignRequestRow>, StoreError> {
    let client = shared.conn().await?;
    let text = id.to_string();
    let mut after = i64::try_from(after).unwrap_or(i64::MAX);
    // The loop stops at the cap of the rows of one run, so a flood of bad rows cannot hold the call.
    for _ in 0..=MAX_OPEN_SIGN_REQUESTS {
        let row = client
            .query_opt(
                "SELECT n, host_index, data, mac FROM sign_requests \
                 WHERE run_id = $1 AND n > $2 AND reply IS NULL AND refused IS NULL \
                   AND expires_at > clock_timestamp() ORDER BY n LIMIT 1",
                &[&text, &after],
            )
            .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        if let Some(found) = authentic_row(shared, id, &row)? {
            return Ok(Some(found));
        }
        after = row.try_get("n")?;
        drop_bad_row(shared, &client, id, &row).await?;
    }
    Ok(None)
}

/// `put_sign_reply` (2.25): write the reply or the refusal of the page. A request that is absent, past its
/// deadline gives `NotFound`. A request with a wrong MAC gives `NotFound` too, and the store deletes the row.
/// The same reply a second time is silent. Another reply gives
/// `Conflict`, and the first reply stays.
pub(crate) async fn put_sign_reply(shared: &PgShared, id: &RunId, n: u64, reply: &SignReply) -> Result<(), StoreError> {
    if let SignReply::Signature(bytes) = reply {
        if bytes.is_empty() {
            return Err(StoreError::Corrupt("sign reply: the signature is empty".to_string()));
        }
        if bytes.len() > MAX_SIGNATURE_BYTES {
            return Err(StoreError::LimitExceeded { limit: "signature bytes", max: MAX_SIGNATURE_BYTES as u64 });
        }
    }
    let Ok(number) = i64::try_from(n) else {
        return Err(StoreError::NotFound);
    };
    let mut client = shared.conn().await?;
    let tx = client.transaction().await?;
    let row = tx
        .query_opt(
            "SELECT n, host_index, data, mac, reply, refused FROM sign_requests \
             WHERE run_id = $1 AND n = $2 AND expires_at > clock_timestamp() FOR UPDATE",
            &[&id.to_string(), &number],
        )
        .await?
        .ok_or(StoreError::NotFound)?;
    if authentic_row(shared, id, &row)?.is_none() {
        let deleted =
            tx.execute("DELETE FROM sign_requests WHERE run_id = $1 AND n = $2", &[&id.to_string(), &number]).await?;
        tx.commit().await?;
        note_dropped(shared, id, number, deleted);
        return Err(StoreError::NotFound);
    }
    let stored_reply: Option<Vec<u8>> = row.try_get("reply")?;
    let stored_refusal: Option<String> = row.try_get("refused")?;
    let (bytes, refusal): (Option<&[u8]>, Option<&str>) = match reply {
        SignReply::Signature(bytes) => (Some(bytes.as_slice()), None),
        SignReply::Refused(code) => (None, Some(code.name())),
    };
    if stored_reply.is_some() || stored_refusal.is_some() {
        return if stored_reply.as_deref() == bytes && stored_refusal.as_deref() == refusal {
            Ok(())
        } else {
            Err(StoreError::Conflict { current: None })
        };
    }
    tx.execute(
        "UPDATE sign_requests SET reply = $3, refused = $4 WHERE run_id = $1 AND n = $2",
        &[&id.to_string(), &number, &bytes, &refusal],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// `take_sign_reply` (2.25, 4.24): give the reply of a request and delete the request, in one statement. A
/// second call gives `None`. A request with no reply or past its deadline gives `None`. A request with a wrong
/// MAC gives `None`: the same statement deletes the row, and the store notes it for the log.
pub(crate) async fn take_sign_reply(shared: &PgShared, id: &RunId, n: u64) -> Result<Option<SignReply>, StoreError> {
    let Ok(number) = i64::try_from(n) else {
        return Ok(None);
    };
    let client = shared.conn().await?;
    let row = client
        .query_opt(
            "DELETE FROM sign_requests WHERE run_id = $1 AND n = $2 AND expires_at > clock_timestamp() \
               AND (reply IS NOT NULL OR refused IS NOT NULL) \
             RETURNING n, host_index, data, mac, reply, refused",
            &[&id.to_string(), &number],
        )
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    if authentic_row(shared, id, &row)?.is_none() {
        // The statement above deleted the row.
        note_dropped(shared, id, number, 1);
        return Ok(None);
    }
    let reply: Option<Vec<u8>> = row.try_get("reply")?;
    let refusal: Option<String> = row.try_get("refused")?;
    match (reply, refusal) {
        (Some(bytes), None) => Ok(Some(SignReply::Signature(bytes))),
        (None, Some(name)) => SignRefusal::from_name(&name)
            .map(|code| Some(SignReply::Refused(code)))
            .ok_or_else(|| StoreError::Corrupt(format!("sign_requests.refused: {name} is not a refusal code"))),
        _ => Err(StoreError::Corrupt("sign_requests: a row has a reply and a refusal".to_string())),
    }
}

/// `mark_relay_poll` (2.25): write the time of a poll of the signer route, by the clock of the database. A run
/// that is not in the store gives `NotFound`. A run that ended keeps no time: the call does nothing.
pub(crate) async fn mark_relay_poll(shared: &PgShared, id: &RunId) -> Result<(), StoreError> {
    let client = shared.conn().await?;
    let text = id.to_string();
    let changed = client
        .execute(
            "UPDATE runs SET relay_polled_at = clock_timestamp() WHERE id = $1 AND status IN ('starting', 'running')",
            &[&text],
        )
        .await?;
    if changed == 1 {
        return Ok(());
    }
    super::runs::require_run(&**client, id).await
}

/// `read_relay_poll` (2.25, 4.24): the age of the last poll, by the clock of the database. `None` when no poll
/// came, or when the run is not in the store.
pub(crate) async fn read_relay_poll(shared: &PgShared, id: &RunId) -> Result<Option<Duration>, StoreError> {
    let client = shared.conn().await?;
    let row = client
        .query_opt(
            "SELECT (EXTRACT(EPOCH FROM (clock_timestamp() - relay_polled_at)) OPERATOR(pg_catalog.*) 1000000)::bigint \
             FROM runs WHERE id = $1",
            &[&id.to_string()],
        )
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let age: Option<i64> = row.try_get(0)?;
    Ok(age.map(|us| Duration::from_micros(u64::try_from(us).unwrap_or(0))))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2.25: the input of the MAC of a sign request is the tag, the run id as an SSH string, `n` and the host
    /// index as 8 bytes each, and the data as an SSH string.
    #[test]
    fn p2_25_the_input_of_the_sign_request_mac_has_the_layout_of_the_specification() {
        let run = RunId::parse("0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42").expect("a run id");
        let mut expected = b"pupitre sign request v1\n".to_vec();
        expected.extend_from_slice(&[0, 0, 0, 36]);
        expected.extend_from_slice(b"0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42");
        expected.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 5]);
        expected.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 2]);
        expected.extend_from_slice(&[0, 0, 0, 3, 9, 8, 7]);
        assert_eq!(request_mac_input(&run, 5, 2, &[9, 8, 7]), expected);
    }

    /// 2.25: the MAC covers the run, `n`, the host index and the data.
    #[test]
    fn p2_25_a_change_of_the_run_n_the_host_or_the_data_changes_the_input() {
        let run = RunId::parse("0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42").expect("a run id");
        let other = RunId::parse("0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a43").expect("a run id");
        let base = request_mac_input(&run, 1, 0, b"data");
        assert_ne!(base, request_mac_input(&other, 1, 0, b"data"));
        assert_ne!(base, request_mac_input(&run, 2, 0, b"data"));
        assert_ne!(base, request_mac_input(&run, 1, 1, b"data"));
        assert_ne!(base, request_mac_input(&run, 1, 0, b"datb"));
    }

    /// 2.25: the limits of the table are the limits of the DDL.
    #[test]
    fn p2_25_the_sealed_inputs_keep_the_limits_of_the_ddl() {
        let ok = SealedInput { key_id: "k".repeat(MAX_KEY_ID_BYTES), sealed: vec![1; MAX_SEALED_BYTES] };
        assert_eq!(check_inputs(&ok), Ok(()));
        let long_id = SealedInput { key_id: "k".repeat(MAX_KEY_ID_BYTES + 1), sealed: vec![1] };
        assert!(matches!(check_inputs(&long_id), Err(StoreError::LimitExceeded { .. })));
        let big = SealedInput { key_id: "k".to_string(), sealed: vec![1; MAX_SEALED_BYTES + 1] };
        assert!(matches!(check_inputs(&big), Err(StoreError::LimitExceeded { .. })));
        let empty = SealedInput { key_id: String::new(), sealed: vec![1] };
        assert!(matches!(check_inputs(&empty), Err(StoreError::Corrupt(_))));
    }
}
