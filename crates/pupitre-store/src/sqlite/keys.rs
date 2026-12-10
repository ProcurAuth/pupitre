// SPDX-License-Identifier: MIT OR Apache-2.0
//! The stored keys in the table `stored_keys` (2.18, 2.24). The page encrypts the blob of a key. The store never
//! reads it.
//!
//! A key is created and never replaced. The cap is `limits.max_stored_keys`. A key that is older than
//! `runner.stored_key_max_age` is deleted at the next list and at the next read. The server lists the keys at
//! start, so the keys that are too old go at start also.

use pupitre_core::folder::model::StoredKeyName;
use pupitre_core::run::KeyType;
use pupitre_core::time::UtcMillis;
use rusqlite::{OptionalExtension, Row, Transaction, params};

use super::db::Db;
use super::memory_state::Clock;
use super::schema::db_error;
use crate::types::{KeyPolicy, NewStoredKey, StoreError, StoredKey, StoredKeyInfo};

/// The bytes of a blob at most (2.24, 2.18).
pub const MAX_BLOB_BYTES: usize = 8192;
/// The characters of a fingerprint at most (2.18).
pub const MAX_FINGERPRINT_CHARS: usize = 128;
/// The characters of a public key at most (2.18).
pub const MAX_PUBLIC_KEY_CHARS: usize = 2048;

/// The key of the limit that `put_key` names at the cap (6.14).
const CAP_KEY: &str = "limits.max_stored_keys";

const COLUMNS: &str = "name, type, fingerprint, public_key, created_at, length(blob)";

/// The time limit in microseconds: now minus the maximum age. A key that was created before it is too old.
fn cutoff(clock: &Clock, policy: &KeyPolicy) -> i64 {
    let age = i64::try_from(policy.max_age.as_micros()).unwrap_or(i64::MAX);
    clock.now_micros().saturating_sub(age)
}

/// Delete the keys that are older than the maximum age (2.24).
fn purge(tx: &Transaction<'_>, clock: &Clock, policy: &KeyPolicy) -> Result<(), StoreError> {
    tx.execute("DELETE FROM stored_keys WHERE created_at < ?1", params![cutoff(clock, policy)])
        .map_err(|e| db_error(&e))?;
    Ok(())
}

fn corrupt(name: &str, what: &str) -> StoreError {
    StoreError::Corrupt(format!("stored_keys of the key {name}: {what}"))
}

/// Read the clear fields of a row. The row must hold values that the types accept. Else it is `Corrupt`.
fn info_of_row(row: &Row<'_>) -> Result<StoredKeyInfo, StoreError> {
    let read = |e: rusqlite::Error| db_error(&e);
    let name: String = row.get(0).map_err(read)?;
    let key_type: String = row.get(1).map_err(read)?;
    let created_us: i64 = row.get(4).map_err(read)?;
    let blob_bytes: i64 = row.get(5).map_err(read)?;
    Ok(StoredKeyInfo {
        name: StoredKeyName::parse(&name).map_err(|_| corrupt(&name, "the name is not a name of 2.1"))?,
        key_type: KeyType::from_name(&key_type).ok_or_else(|| corrupt(&name, "the type is not a key type"))?,
        fingerprint: row.get(2).map_err(read)?,
        public_key: row.get(3).map_err(read)?,
        created_at: UtcMillis(u64::try_from(created_us / 1000).unwrap_or(0)),
        blob_bytes: u64::try_from(blob_bytes).unwrap_or(0),
    })
}

/// Check the size of a text field against its `CHECK` of 2.18. An empty field is `Corrupt`. A long field is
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
pub fn list_keys(db: &Db, clock: &Clock, policy: &KeyPolicy) -> Result<Vec<StoredKeyInfo>, StoreError> {
    db.write(|tx| {
        purge(tx, clock, policy)?;
        let mut stmt =
            tx.prepare_cached(&format!("SELECT {COLUMNS} FROM stored_keys ORDER BY name")).map_err(|e| db_error(&e))?;
        let mut rows = stmt.query([]).map_err(|e| db_error(&e))?;
        let mut list = Vec::new();
        while let Some(row) = rows.next().map_err(|e| db_error(&e))? {
            list.push(info_of_row(row)?);
        }
        Ok(list)
    })
}

/// `get_key` (2.24): delete the keys that are too old, then read one key. A name with no key gives `NotFound`.
pub fn get_key(db: &Db, clock: &Clock, name: &StoredKeyName, policy: &KeyPolicy) -> Result<StoredKey, StoreError> {
    db.write(|tx| {
        purge(tx, clock, policy)?;
        let found = tx
            .query_row(
                &format!("SELECT {COLUMNS}, blob FROM stored_keys WHERE name = ?1"),
                params![name.as_str()],
                |row| Ok((info_of_row(row), row.get::<_, Vec<u8>>(6))),
            )
            .optional()
            .map_err(|e| db_error(&e))?;
        match found {
            None => Err(StoreError::NotFound),
            Some((info, blob)) => Ok(StoredKey { info: info?, blob: blob.map_err(|e| db_error(&e))? }),
        }
    })
}

/// `put_key` (2.24): create a key. A name that exists gives `AlreadyExists`, and the old key stays. A table at
/// the cap gives `LimitExceeded`. The store sets the creation time. The check of the name, the check of the
/// count and the insert are one transaction. The count includes the keys that are too old and not yet deleted.
pub fn put_key(db: &Db, clock: &Clock, key: &NewStoredKey, policy: &KeyPolicy) -> Result<(), StoreError> {
    check_text("stored key fingerprint characters", &key.fingerprint, MAX_FINGERPRINT_CHARS)?;
    check_text("stored key public key characters", &key.public_key, MAX_PUBLIC_KEY_CHARS)?;
    if key.blob.is_empty() {
        return Err(StoreError::Corrupt("stored key: the blob is empty".to_string()));
    }
    if key.blob.len() > MAX_BLOB_BYTES {
        return Err(StoreError::LimitExceeded { limit: "stored key blob bytes", max: MAX_BLOB_BYTES as u64 });
    }
    let now = clock.now_micros();
    db.write(|tx| {
        let exists: Option<i64> = tx
            .query_row("SELECT 1 FROM stored_keys WHERE name = ?1", params![key.name.as_str()], |r| r.get(0))
            .optional()
            .map_err(|e| db_error(&e))?;
        if exists.is_some() {
            return Err(StoreError::AlreadyExists);
        }
        let count: i64 =
            tx.query_row("SELECT count(*) FROM stored_keys", [], |r| r.get(0)).map_err(|e| db_error(&e))?;
        if u64::try_from(count).unwrap_or(u64::MAX) >= u64::from(policy.max_stored) {
            return Err(StoreError::LimitExceeded { limit: CAP_KEY, max: u64::from(policy.max_stored) });
        }
        tx.execute(
            "INSERT INTO stored_keys (name, type, fingerprint, public_key, blob, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![key.name.as_str(), key.key_type.name(), key.fingerprint, key.public_key, key.blob, now],
        )
        .map_err(|e| db_error(&e))?;
        Ok(())
    })
}

/// `delete_key` (2.24). A name with no key gives `NotFound`.
pub fn delete_key(db: &Db, name: &StoredKeyName) -> Result<(), StoreError> {
    db.write(|tx| {
        let removed =
            tx.execute("DELETE FROM stored_keys WHERE name = ?1", params![name.as_str()]).map_err(|e| db_error(&e))?;
        if removed == 0 { Err(StoreError::NotFound) } else { Ok(()) }
    })
}
