// SPDX-License-Identifier: MIT OR Apache-2.0
//! The stored keys in the table `stored_keys` (2.20, 2.24). The page encrypts the blob of a key. The store
//! never reads it.
//!
//! A key is created and never replaced. The cap is `limits.max_stored_keys`. A key that is older than
//! `runner.stored_key_max_age` is deleted at the next list and at the next read. The age is the age by the
//! clock of the database.

use std::time::Duration;

use pupitre_core::folder::model::StoredKeyName;
use pupitre_core::run::KeyType;
use pupitre_core::time::UtcMillis;
use tokio_postgres::{GenericClient, Row};

use super::{KEYS_LOCK, PgShared};
use crate::sqlite::{MAX_BLOB_BYTES, MAX_FINGERPRINT_CHARS, MAX_PUBLIC_KEY_CHARS};
use crate::types::{KeyPolicy, NewStoredKey, StoreError, StoredKey, StoredKeyInfo};

/// The key of the limit that `put_key` names at the cap (6.14).
const CAP_KEY: &str = "limits.max_stored_keys";

const COLUMNS: &str = "name, type, fingerprint, public_key, \
     (EXTRACT(EPOCH FROM created_at) OPERATOR(pg_catalog.*) 1000)::bigint AS created_ms, octet_length(blob)::bigint AS blob_bytes";

fn micros(age: Duration) -> i64 {
    i64::try_from(age.as_micros()).unwrap_or(i64::MAX)
}

/// Delete the keys that are older than the maximum age (2.24).
async fn purge(client: &impl GenericClient, policy: &KeyPolicy) -> Result<(), StoreError> {
    client
        .execute(
            "DELETE FROM stored_keys WHERE created_at < clock_timestamp() - ($1::bigint OPERATOR(pg_catalog.*) interval '1 microsecond')",
            &[&micros(policy.max_age)],
        )
        .await?;
    Ok(())
}

fn corrupt(name: &str, what: &str) -> StoreError {
    StoreError::Corrupt(format!("stored_keys of the key {name}: {what}"))
}

/// Read the clear fields of a row. The row must hold values that the types accept. Else it is `Corrupt`.
fn info_of_row(row: &Row) -> Result<StoredKeyInfo, StoreError> {
    let name: String = row.try_get("name")?;
    let key_type: String = row.try_get("type")?;
    let created_ms: i64 = row.try_get("created_ms")?;
    let blob_bytes: i64 = row.try_get("blob_bytes")?;
    Ok(StoredKeyInfo {
        name: StoredKeyName::parse(&name).map_err(|_| corrupt(&name, "the name is not a name of 2.1"))?,
        key_type: KeyType::from_name(&key_type).ok_or_else(|| corrupt(&name, "the type is not a key type"))?,
        fingerprint: row.try_get("fingerprint")?,
        public_key: row.try_get("public_key")?,
        created_at: UtcMillis(u64::try_from(created_ms).unwrap_or(0)),
        blob_bytes: u64::try_from(blob_bytes).unwrap_or(0),
    })
}

/// Check the size of a text field against its `CHECK` of 2.20. An empty field is `Corrupt`. A long field is
/// `LimitExceeded`.
fn check_text(what: &'static str, text: &str, max: usize) -> Result<(), StoreError> {
    if text.is_empty() {
        return Err(StoreError::Corrupt(format!("stored key: {what} is empty")));
    }
    if text.chars().count() > max {
        return Err(StoreError::LimitExceeded { limit: what, max: max as u64 });
    }
    Ok(())
}

/// `list_keys` (2.24): delete the keys that are too old, then give the others in the order of the names.
pub(crate) async fn list_keys(shared: &PgShared, policy: &KeyPolicy) -> Result<Vec<StoredKeyInfo>, StoreError> {
    let client = shared.conn().await?;
    purge(&**client, policy).await?;
    let rows = client.query(&format!("SELECT {COLUMNS} FROM stored_keys ORDER BY name"), &[]).await?;
    rows.iter().map(info_of_row).collect()
}

/// `get_key` (2.24): delete the keys that are too old, then read one key. A name with no key gives `NotFound`.
pub(crate) async fn get_key(
    shared: &PgShared,
    name: &StoredKeyName,
    policy: &KeyPolicy,
) -> Result<StoredKey, StoreError> {
    let client = shared.conn().await?;
    purge(&**client, policy).await?;
    let row = client
        .query_opt(&format!("SELECT {COLUMNS}, blob FROM stored_keys WHERE name = $1"), &[&name.as_str()])
        .await?
        .ok_or(StoreError::NotFound)?;
    Ok(StoredKey { info: info_of_row(&row)?, blob: row.try_get("blob")? })
}

/// `put_key` (2.24): create a key. A name that exists gives `AlreadyExists`, and the old key stays. A table at
/// the cap gives `LimitExceeded`. The store sets the creation time. An advisory lock makes the check of the
/// count and the insert one step for all instances. The count includes the keys that are too old and not yet
/// deleted.
pub(crate) async fn put_key(shared: &PgShared, key: &NewStoredKey, policy: &KeyPolicy) -> Result<(), StoreError> {
    check_text("stored key fingerprint characters", &key.fingerprint, MAX_FINGERPRINT_CHARS)?;
    check_text("stored key public key characters", &key.public_key, MAX_PUBLIC_KEY_CHARS)?;
    if key.blob.is_empty() {
        return Err(StoreError::Corrupt("stored key: the blob is empty".to_string()));
    }
    if key.blob.len() > MAX_BLOB_BYTES {
        return Err(StoreError::LimitExceeded { limit: "stored key blob bytes", max: MAX_BLOB_BYTES as u64 });
    }
    let mut client = shared.conn().await?;
    let tx = client.transaction().await?;
    tx.execute("SELECT pg_advisory_xact_lock($1)", &[&KEYS_LOCK]).await?;
    if tx.query_opt("SELECT 1 FROM stored_keys WHERE name = $1", &[&key.name.as_str()]).await?.is_some() {
        return Err(StoreError::AlreadyExists);
    }
    let count: i64 = tx.query_one("SELECT count(*) FROM stored_keys", &[]).await?.try_get(0)?;
    if u64::try_from(count).unwrap_or(u64::MAX) >= u64::from(policy.max_stored) {
        return Err(StoreError::LimitExceeded { limit: CAP_KEY, max: u64::from(policy.max_stored) });
    }
    tx.execute(
        "INSERT INTO stored_keys (name, type, fingerprint, public_key, blob, created_at) \
         VALUES ($1, $2, $3, $4, $5, clock_timestamp())",
        &[&key.name.as_str(), &key.key_type.name(), &key.fingerprint, &key.public_key, &key.blob],
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// `delete_key` (2.24). A name with no key gives `NotFound`.
pub(crate) async fn delete_key(shared: &PgShared, name: &StoredKeyName) -> Result<(), StoreError> {
    let client = shared.conn().await?;
    let removed = client.execute("DELETE FROM stored_keys WHERE name = $1", &[&name.as_str()]).await?;
    if removed == 0 { Err(StoreError::NotFound) } else { Ok(()) }
}
