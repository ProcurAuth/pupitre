// SPDX-License-Identifier: MIT OR Apache-2.0
//! The stored keys of the profile `volume` (2.18, 2.24): the suite property, the file, the start, the limits of the
//! fields and the calls that run at the same time.
#![cfg(feature = "conformance")]

use std::path::{Path, PathBuf};
use std::time::Duration;

use pupitre_core::folder::model::StoredKeyName;
use pupitre_core::run::KeyType;
use pupitre_store::conformance::run_store;
use pupitre_store::conformance::{Profile, RunHarness};
use pupitre_store::mac::SecretKey;
use pupitre_store::sqlite::{MAX_BLOB_BYTES, MAX_FINGERPRINT_CHARS, MAX_PUBLIC_KEY_CHARS};
use pupitre_store::sqlite::{SqliteRunStore, SqliteSettings};
use pupitre_store::store::RunStore;
use pupitre_store::types::{KeyPolicy, NewStoredKey, StoreError};
use rusqlite::Connection;

const SECRET: [u8; 32] = [0x21; 32];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p2_24_a_stored_key_is_created_never_replaced() {
    let harness = RunHarness::open(Profile::Volume).await;
    run_store::stored_key_is_created_never_replaced(&harness).await;
}

fn open(path: &Path) -> SqliteRunStore {
    SqliteRunStore::open(&SqliteSettings {
        path: path.to_path_buf(),
        max_bytes: 1 << 40,
        secret_key: SecretKey::from_bytes(SECRET),
    })
    .expect("the store opens")
}

fn new_dir() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join("state.sqlite");
    (dir, path)
}

fn policy(max_stored: u32) -> KeyPolicy {
    KeyPolicy { max_stored, max_age: Duration::from_secs(3600) }
}

fn name(text: &str) -> StoredKeyName {
    StoredKeyName::parse(text).expect("a valid name")
}

fn key(text: &str) -> NewStoredKey {
    NewStoredKey {
        name: name(text),
        key_type: KeyType::EcdsaP256,
        fingerprint: format!("SHA256:{text}"),
        public_key: format!("ecdsa-sha2-nistp256 AAAA{text}"),
        blob: (0..=255u8).cycle().take(1000).collect(),
    }
}

fn now_micros() -> i64 {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("a clock after 1970");
    i64::try_from(d.as_micros()).expect("a time that fits")
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_24_a_key_survives_a_restart_and_the_row_holds_the_blob_and_the_time_in_microseconds() {
    let (_dir, path) = new_dir();
    let before = now_micros();
    let new = key("deploy");
    {
        let store = open(&path);
        store.put_key(&new, &policy(5)).await.expect("the key is created");
    }
    let after = now_micros();
    let store = open(&path);
    let stored = store.get_key(&name("deploy"), &policy(5)).await.expect("the key survives");
    assert_eq!(stored.blob, new.blob, "the store never changes the blob");
    assert_eq!(stored.info.key_type, KeyType::EcdsaP256);
    let ms = stored.info.created_at.0;
    assert!(i64::try_from(ms).unwrap() >= before / 1000 && i64::try_from(ms).unwrap() <= after / 1000 + 1);
    let conn = Connection::open(&path).expect("an outside connection");
    let (blob, created, kind): (Vec<u8>, i64, String) = conn
        .query_row("SELECT blob, created_at, type FROM stored_keys WHERE name = 'deploy'", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .expect("the row");
    assert_eq!(blob, new.blob);
    assert_eq!(kind, "ecdsa-p256");
    assert!(created >= before && created <= after, "created_at is in microseconds: {created}");
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_24_a_key_older_than_the_maximum_age_is_deleted_by_the_first_list_after_the_open() {
    let (_dir, path) = new_dir();
    {
        let store = open(&path);
        store.put_key(&key("old"), &policy(5)).await.expect("the first key");
        store.put_key(&key("young"), &policy(5)).await.expect("the second key");
    }
    // The first key was created two hours ago, and the maximum age is one hour.
    let conn = Connection::open(&path).expect("an outside connection");
    let aged = now_micros() - 7_200_000_000;
    conn.execute("UPDATE stored_keys SET created_at = ?1 WHERE name = 'old'", [aged]).expect("the age changes");
    drop(conn);
    let store = open(&path);
    // The list deletes the old keys. The server lists the keys at start (2.24), and its test is in `server_start_pg.rs`.
    let listed = store.list_keys(&policy(5)).await.expect("the list");
    assert_eq!(listed.iter().map(|k| k.name.as_str()).collect::<Vec<_>>(), ["young"]);
    let conn = Connection::open(&path).expect("an outside connection");
    let rows: i64 = conn.query_row("SELECT count(*) FROM stored_keys", [], |r| r.get(0)).expect("a count");
    assert_eq!(rows, 1, "the old key is deleted from the file");
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_24_a_key_with_a_field_over_its_limit_is_refused_and_not_stored() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let p = policy(20);
    let mut at_limit = key("edge");
    at_limit.blob = vec![1; MAX_BLOB_BYTES];
    at_limit.fingerprint = "f".repeat(MAX_FINGERPRINT_CHARS);
    at_limit.public_key = "p".repeat(MAX_PUBLIC_KEY_CHARS);
    store.put_key(&at_limit, &p).await.expect("a key at the limits");
    assert_eq!(store.get_key(&name("edge"), &p).await.expect("read").blob.len(), MAX_BLOB_BYTES);

    let mut big = key("big");
    big.blob = vec![1; MAX_BLOB_BYTES + 1];
    assert!(matches!(store.put_key(&big, &p).await, Err(StoreError::LimitExceeded { max: 8192, .. })));
    let mut long = key("long");
    long.fingerprint = "f".repeat(MAX_FINGERPRINT_CHARS + 1);
    assert!(matches!(store.put_key(&long, &p).await, Err(StoreError::LimitExceeded { max: 128, .. })));
    let mut wide = key("wide");
    wide.public_key = "p".repeat(MAX_PUBLIC_KEY_CHARS + 1);
    assert!(matches!(store.put_key(&wide, &p).await, Err(StoreError::LimitExceeded { max: 2048, .. })));
    for field in ["blob", "fingerprint", "public_key"] {
        let mut empty = key(field);
        match field {
            "blob" => empty.blob.clear(),
            "fingerprint" => empty.fingerprint.clear(),
            _ => empty.public_key.clear(),
        }
        assert!(matches!(store.put_key(&empty, &p).await, Err(StoreError::Corrupt(_))), "an empty {field}");
    }
    let listed = store.list_keys(&p).await.expect("the list");
    assert_eq!(listed.len(), 1, "only the key at the limits is stored");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p2_24_the_cap_holds_when_calls_run_at_the_same_time() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let mut tasks = Vec::new();
    for i in 0..12 {
        let store = store.clone();
        tasks.push(tokio::spawn(async move { store.put_key(&key(&format!("k{i}")), &policy(4)).await }));
    }
    let (mut created, mut refused) = (0, 0);
    for task in tasks {
        match task.await.expect("the task ends") {
            Ok(()) => created += 1,
            Err(StoreError::LimitExceeded { limit: "limits.max_stored_keys", max: 4 }) => refused += 1,
            other => panic!("unexpected answer {other:?}"),
        }
    }
    assert_eq!((created, refused), (4, 8));
    assert_eq!(store.list_keys(&policy(4)).await.expect("the list").len(), 4);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p2_24_one_name_is_created_by_exactly_one_of_many_calls() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let mut tasks = Vec::new();
    for i in 0..8u8 {
        let store = store.clone();
        tasks.push(tokio::spawn(async move {
            let mut k = key("same");
            k.blob = vec![i; 10];
            store.put_key(&k, &policy(10)).await.map(|()| i)
        }));
    }
    let mut winners = Vec::new();
    for task in tasks {
        match task.await.expect("the task ends") {
            Ok(i) => winners.push(i),
            Err(StoreError::AlreadyExists) => {}
            other => panic!("unexpected answer {other:?}"),
        }
    }
    assert_eq!(winners.len(), 1, "exactly one call creates the key");
    let stored = store.get_key(&name("same"), &policy(10)).await.expect("the key");
    assert_eq!(stored.blob, vec![winners[0]; 10], "the key is the key of the winner");
}
