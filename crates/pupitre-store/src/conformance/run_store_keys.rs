// SPDX-License-Identifier: MIT OR Apache-2.0
//! The property of the suite `RunStore` (2.31) for the stored keys (2.24). The suite runs it on the profile
//! `volume` and on the profile `postgres`.
//!
//! The harness moves the clock of the store with `advance`. The property uses it to make a key older.

use std::time::Duration;

use pupitre_core::folder::model::StoredKeyName;
use pupitre_core::run::KeyType;

use super::harness::RunHarness;
use crate::store::RunStore;
use crate::types::{KeyPolicy, NewStoredKey, StoreError};

fn new_key(name: &str, fill: u8) -> NewStoredKey {
    NewStoredKey {
        name: StoredKeyName::parse(name).expect("a valid key name"),
        key_type: KeyType::Ed25519,
        fingerprint: format!("SHA256:{name}"),
        public_key: format!("ssh-ed25519 AAAA{name}"),
        blob: vec![fill; 200],
    }
}

fn name(text: &str) -> StoredKeyName {
    StoredKeyName::parse(text).expect("a valid key name")
}

/// A stored key is created and never replaced. A name that exists gives `already_exists`. A key over the cap gives `limit_exceeded`. A key older than the maximum age is deleted.
pub async fn stored_key_is_created_never_replaced(harness: &RunHarness) {
    let store = &harness.store;
    let policy = KeyPolicy { max_stored: 3, max_age: Duration::from_secs(3600) };
    assert_eq!(store.list_keys(&policy).await, Ok(Vec::new()));
    assert_eq!(store.get_key(&name("deploy"), &policy).await, Err(StoreError::NotFound));
    // A key is created, and it reads back with its blob.
    let deploy = new_key("deploy", 1);
    store.put_key(&deploy, &policy).await.expect("the key is created");
    let stored = store.get_key(&name("deploy"), &policy).await.expect("the key is read");
    assert_eq!(stored.blob, deploy.blob);
    assert_eq!(stored.info.name, deploy.name);
    assert_eq!(stored.info.key_type, KeyType::Ed25519);
    assert_eq!(stored.info.fingerprint, deploy.fingerprint);
    assert_eq!(stored.info.public_key, deploy.public_key);
    assert!(stored.info.created_at.0 > 0);
    // A name that exists gives `already_exists`, and the old key stays.
    let other = new_key("deploy", 2);
    assert_eq!(store.put_key(&other, &policy).await, Err(StoreError::AlreadyExists));
    assert_eq!(store.get_key(&name("deploy"), &policy).await.expect("the old key").blob, deploy.blob);
    // The list has the clear fields, in the order of the names.
    store.put_key(&new_key("backup", 3), &policy).await.expect("a second key");
    let listed = store.list_keys(&policy).await.expect("the list");
    let names: Vec<&str> = listed.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(names, ["backup", "deploy"]);
    // The list gives the size of the blob, so a caller reads no blob to show it (2.24).
    assert!(listed.iter().all(|k| k.blob_bytes == 200), "{listed:?}");
    assert_eq!(stored.info.blob_bytes, 200);
    // The cap: the table holds the most keys, and a name that exists still gives `already_exists`.
    store.put_key(&new_key("ci", 4), &policy).await.expect("the third key");
    assert_eq!(
        store.put_key(&new_key("extra", 5), &policy).await,
        Err(StoreError::LimitExceeded { limit: "limits.max_stored_keys", max: 3 })
    );
    assert_eq!(store.put_key(&new_key("ci", 6), &policy).await, Err(StoreError::AlreadyExists));
    assert_eq!(store.get_key(&name("extra"), &policy).await, Err(StoreError::NotFound), "a refused key is not stored");
    // A delete gives room, and it never finds a key twice.
    store.delete_key(&name("backup")).await.expect("the delete");
    assert_eq!(store.delete_key(&name("backup")).await, Err(StoreError::NotFound));
    store.put_key(&new_key("extra", 5), &policy).await.expect("a key below the cap");
    // To replace a key, the user deletes it and stores it again.
    store.delete_key(&name("deploy")).await.expect("the delete");
    store.put_key(&other, &policy).await.expect("the name is free again");
    assert_eq!(store.get_key(&name("deploy"), &policy).await.expect("the new key").blob, other.blob);
    // The age: a key that is older than the maximum age is deleted at the next list and at the next read.
    harness.advance(Duration::from_secs(1800)).await;
    store
        .put_key(&new_key("young", 7), &KeyPolicy { max_stored: 10, max_age: policy.max_age })
        .await
        .expect("a young key");
    harness.advance(Duration::from_secs(1900)).await;
    let policy = KeyPolicy { max_stored: 10, max_age: policy.max_age };
    // The old keys are 3700 s old. The young key is 1900 s old.
    assert_eq!(store.get_key(&name("ci"), &policy).await, Err(StoreError::NotFound), "a read deletes an old key");
    let listed = store.list_keys(&policy).await.expect("the list");
    let names: Vec<&str> = listed.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(names, ["young"], "a list deletes the old keys");
    // The deleted keys are gone, and their names are free.
    assert_eq!(store.delete_key(&name("ci")).await, Err(StoreError::NotFound));
    store.put_key(&new_key("ci", 8), &policy).await.expect("the name of an old key is free");
}
