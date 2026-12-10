// SPDX-License-Identifier: MIT OR Apache-2.0
//! The runner lease in PostgreSQL (2.21): acquire, renew, release, the seal key with its MAC, and the fence of
//! the writes of the runner.
//!
//! The clock of the database decides each end time. `generation` grows at each acquire, and a release keeps
//! the row, so it never goes back. The MAC of the seal
//! key covers the generation, so the store computes it in the same transaction that makes the generation.

use std::time::Duration;

use tokio_postgres::Transaction;

use super::{LEASE_LOCK, PgShared, RejectedRow};
use crate::types::{Fence, LeaseOutcome, SealKey, StoreError};

/// The bytes that start the input of `seal_key_mac` (2.21).
const SEAL_MAC_TAG: &[u8] = b"pupitre seal key v1\n";

/// The longest holder name and key id that the DDL of 2.20 accepts, in bytes.
const MAX_HOLDER_BYTES: usize = 256;
const MAX_SEAL_KEY_ID_BYTES: usize = 64;

/// Add an SSH string: a 4-byte big-endian length and the bytes (RFC 4251 section 5).
pub(crate) fn push_ssh_string(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&u32::try_from(bytes.len()).unwrap_or(u32::MAX).to_be_bytes());
    out.extend_from_slice(bytes);
}

/// The input of `seal_key_mac` (2.21): the tag, the generation, the key id and the public key.
fn seal_mac_input(generation: i64, seal: &SealKey) -> Vec<u8> {
    let mut input = SEAL_MAC_TAG.to_vec();
    input.extend_from_slice(&u64::try_from(generation).unwrap_or(0).to_be_bytes());
    push_ssh_string(&mut input, seal.key_id.as_bytes());
    input.extend_from_slice(&seal.public_key);
    input
}

/// Check the fence of a write of the runner, inside the transaction of the write (2.21). A call with no fence
/// passes: the profile `volume` has no lease, and a request of another instance (for example the Stop of a run
/// that has no node) is not a fenced write. The lock `FOR SHARE` makes a takeover wait for the writes that are
/// in progress, so a write of an old holder never commits after the new holder has the lease.
pub(crate) async fn check_fence(tx: &Transaction<'_>, fence: Option<&Fence>) -> Result<(), StoreError> {
    let Some(fence) = fence else {
        return Ok(());
    };
    let Ok(generation) = i64::try_from(fence.generation) else {
        return Err(StoreError::Lost);
    };
    let row = tx
        .query_opt(
            "SELECT 1 FROM leases WHERE name = 'runner' AND holder = $1 AND generation = $2 FOR SHARE",
            &[&fence.holder, &generation],
        )
        .await?;
    row.map(|_| ()).ok_or(StoreError::Lost)
}

fn micros(ttl: Duration) -> i64 {
    i64::try_from(ttl.as_micros()).unwrap_or(i64::MAX)
}

/// `acquire_lease` (2.21): the lease is given when it has no row, when its end time is past, or when the holder
/// is the same. Else the answer names the holder and the time left. A transaction under an advisory lock makes
/// the new `generation` and the MAC.
pub(crate) async fn acquire(
    shared: &PgShared,
    holder: &str,
    ttl: Duration,
    seal: &SealKey,
) -> Result<LeaseOutcome, StoreError> {
    if holder.is_empty() || holder.len() > MAX_HOLDER_BYTES {
        return Err(StoreError::LimitExceeded { limit: "lease holder bytes", max: MAX_HOLDER_BYTES as u64 });
    }
    if seal.key_id.is_empty() || seal.key_id.len() > MAX_SEAL_KEY_ID_BYTES {
        return Err(StoreError::LimitExceeded { limit: "seal key id bytes", max: MAX_SEAL_KEY_ID_BYTES as u64 });
    }
    let mut conn = shared.conn().await?;
    let tx = conn.transaction().await?;
    tx.execute("SELECT pg_advisory_xact_lock($1)", &[&LEASE_LOCK]).await?;
    let row = tx
        .query_opt(
            "SELECT holder, generation, \
                    (expires_at > clock_timestamp()) AS live, \
                    (EXTRACT(EPOCH FROM (expires_at - clock_timestamp())) OPERATOR(pg_catalog.*) 1000000)::bigint AS remaining \
             FROM leases WHERE name = 'runner' FOR UPDATE",
            &[],
        )
        .await?;
    let previous = match &row {
        None => 0,
        Some(row) => {
            let current: String = row.try_get("holder")?;
            let live: bool = row.try_get("live")?;
            if live && current != holder {
                let remaining: i64 = row.try_get("remaining")?;
                return Ok(LeaseOutcome::Held {
                    holder: current,
                    remaining: Duration::from_micros(u64::try_from(remaining).unwrap_or(0)),
                });
            }
            row.try_get::<_, i64>("generation")?
        }
    };
    let generation = previous.saturating_add(1);
    let mac = shared.keys().relay.sign(&seal_mac_input(generation, seal));
    tx.execute(
        "INSERT INTO leases (name, holder, expires_at, generation, seal_key_id, seal_public_key, seal_key_mac) \
         VALUES ('runner', $1, clock_timestamp() + ($2::bigint OPERATOR(pg_catalog.*) interval '1 microsecond'), $3, $4, $5, $6) \
         ON CONFLICT (name) DO UPDATE SET holder = EXCLUDED.holder, expires_at = EXCLUDED.expires_at, \
             generation = EXCLUDED.generation, seal_key_id = EXCLUDED.seal_key_id, \
             seal_public_key = EXCLUDED.seal_public_key, seal_key_mac = EXCLUDED.seal_key_mac",
        &[&holder, &micros(ttl), &generation, &seal.key_id, &seal.public_key.as_slice(), &mac.as_slice()],
    )
    .await?;
    tx.commit().await?;
    Ok(LeaseOutcome::Acquired { generation: u64::try_from(generation).unwrap_or(u64::MAX) })
}

/// `renew_lease` (2.21): move the end time when the holder and the generation are the same and the end time is
/// in the future. Else `Lost`. A renew changes no seal key field.
pub(crate) async fn renew(shared: &PgShared, holder: &str, generation: u64, ttl: Duration) -> Result<(), StoreError> {
    let Ok(generation) = i64::try_from(generation) else {
        return Err(StoreError::Lost);
    };
    let conn = shared.conn().await?;
    let changed = conn
        .execute(
            "UPDATE leases SET expires_at = clock_timestamp() + ($3::bigint OPERATOR(pg_catalog.*) interval '1 microsecond') \
             WHERE name = 'runner' AND holder = $1 AND generation = $2 AND expires_at > clock_timestamp()",
            &[&holder, &generation, &micros(ttl)],
        )
        .await?;
    if changed == 1 { Ok(()) } else { Err(StoreError::Lost) }
}

/// `release_lease` (2.21): set the end time to the time of the database when the holder and the generation are
/// the same. The row stays, so `generation` never goes back and the next acquire gives a larger one. A lease
/// that has ended gives no seal key. A call with another holder or generation does nothing.
pub(crate) async fn release(shared: &PgShared, holder: &str, generation: u64) -> Result<(), StoreError> {
    let Ok(generation) = i64::try_from(generation) else {
        return Ok(());
    };
    let conn = shared.conn().await?;
    conn.execute(
        "UPDATE leases SET expires_at = now() WHERE name = 'runner' AND holder = $1 AND generation = $2",
        &[&holder, &generation],
    )
    .await?;
    Ok(())
}

/// `read_seal_key` (2.21): the seal key of a lease that has not ended. A row with a wrong MAC gives `None`,
/// and the store notes the row for the log (6.30).
pub(crate) async fn read_seal_key(shared: &PgShared) -> Result<Option<SealKey>, StoreError> {
    let conn = shared.conn().await?;
    let row = conn
        .query_opt(
            "SELECT generation, seal_key_id, seal_public_key, seal_key_mac FROM leases \
             WHERE name = 'runner' AND expires_at > clock_timestamp()",
            &[],
        )
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let generation: i64 = row.try_get(0)?;
    let key_id: String = row.try_get(1)?;
    let public: Vec<u8> = row.try_get(2)?;
    let mac: Vec<u8> = row.try_get(3)?;
    // The CHECK of the table keeps the generation above 0, so the conversion gives the generation of the row.
    let row_generation = u64::try_from(generation).unwrap_or(0);
    let Ok(public_key) = <[u8; 32]>::try_from(public.as_slice()) else {
        shared.note_rejected(RejectedRow::LeaseSealKey { generation: row_generation });
        return Ok(None);
    };
    let seal = SealKey { key_id, public_key };
    if shared.keys().relay.verify(&seal_mac_input(generation, &seal), &mac) {
        Ok(Some(seal))
    } else {
        shared.note_rejected(RejectedRow::LeaseSealKey { generation: row_generation });
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2.21: the input of `seal_key_mac` is the tag, the generation as 8 bytes, the key id as an SSH string and
    /// the 32 bytes of the public key, in this order.
    #[test]
    fn p2_21_the_input_of_the_seal_key_mac_has_the_layout_of_the_specification() {
        let seal = SealKey { key_id: "k1".to_string(), public_key: [7; 32] };
        let mut expected = b"pupitre seal key v1\n".to_vec();
        expected.extend_from_slice(&[0, 0, 0, 0, 0, 0, 1, 2]);
        expected.extend_from_slice(&[0, 0, 0, 2, b'k', b'1']);
        expected.extend_from_slice(&[7; 32]);
        assert_eq!(seal_mac_input(258, &seal), expected);
    }

    /// 2.21: the MAC covers the generation, the key id and the public key, so a change of one of them changes the
    /// MAC.
    #[test]
    fn p2_21_a_change_of_the_generation_the_key_id_or_the_key_changes_the_input() {
        let seal = SealKey { key_id: "k1".to_string(), public_key: [7; 32] };
        let base = seal_mac_input(1, &seal);
        assert_ne!(base, seal_mac_input(2, &seal));
        assert_ne!(base, seal_mac_input(1, &SealKey { key_id: "k2".to_string(), ..seal.clone() }));
        assert_ne!(base, seal_mac_input(1, &SealKey { public_key: [8; 32], ..seal.clone() }));
        // The length prefix makes the key id and the key two separate fields.
        assert_ne!(
            seal_mac_input(1, &SealKey { key_id: "k".to_string(), public_key: [7; 32] }),
            seal_mac_input(1, &SealKey { key_id: "k7".to_string(), public_key: [7; 32] })
        );
    }
}
