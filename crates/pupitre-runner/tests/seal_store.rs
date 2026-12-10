// SPDX-License-Identifier: MIT OR Apache-2.0
//! The sealed inputs through the store and the real parts of the runner (4.9, 2.21, 2.25, 8.12 row Sealed inputs): the
//! page seals to the key that the lease row gives, the store holds the blob, and `SystemParts` opens it one time. The
//! tests with `ignored` need PostgreSQL: run them with a database as `tests/ci/store-pg.sh` does.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod seal_support;

use std::path::Path;
use std::time::Duration;

use pupitre_runner::executor::{RunParts, SystemParts};
use pupitre_runner::seal::SealError;
use pupitre_runner::vault::VaultPassword;
use pupitre_store::conformance::harness::{Profile, RunHarness, SECRET, holds, local_host};
use pupitre_store::store::{AnyRunStore, RunStore};
use pupitre_store::types::{LeaseOutcome, SealedInput};
use seal_support::{pack, page_seal, record};

const TTL: Duration = Duration::from_secs(30);
const PASSWORD: &[u8] = b"a very secret vault password 7f3a91c2";

fn all_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            all_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

async fn create(store: &AnyRunStore, run: &pupitre_core::run::RunRecord, input: &SealedInput) {
    let hosts = run.hosts.iter().map(|h| local_host(h.as_str())).collect();
    store.create_run(run, &holds(false, hosts, 10), Some(input)).await.expect("the run is created");
}

/// 4.9, 2.25, 8.12: the node publishes its key with the lease, the page seals to the key that it reads, the store holds
/// the bytes of 2.25, and the node opens the blob one time with the real parts.
#[tokio::test]
async fn p8_12_the_blob_goes_through_the_store_and_opens_one_time() {
    let harness = RunHarness::open(Profile::Volume).await;
    let store = &harness.store;
    let parts = SystemParts::new(16);
    let public = parts.new_seal_key();
    assert!(matches!(store.acquire_lease("node-a", TTL, &public).await, Ok(LeaseOutcome::Acquired { .. })));
    // The page reads the key from the lease row, as the route of 5.24 does.
    let published = store.read_seal_key().await.unwrap().expect("a key");
    assert_eq!(published, public);
    let run = record(1);
    let sealed = page_seal(&published, &run, PASSWORD);
    let input = pack(&sealed);
    assert_eq!(input.sealed.len(), 32 + 12 + PASSWORD.len() + 16, "epk, nonce, ciphertext with its tag");
    create(store, &run, &input).await;
    // 4.8 step 2: the node takes the blob (the store deletes it) and opens it.
    let taken = store.take_inputs(&run.id, None).await.unwrap().expect("the blob");
    assert_eq!(taken, input);
    assert_eq!(parts.open_inputs(&run, &taken), Ok(VaultPassword::from(PASSWORD.to_vec())));
    assert_eq!(store.take_inputs(&run.id, None).await, Ok(None), "the store holds no blob after the take");
    // A copy of the blob does not open a second time.
    assert_eq!(parts.open_inputs(&run, &taken), Err(SealError::Unreadable));
}

/// 4.9 last paragraph, 2.25: the plain vault password is in no file of the store, with or without the take.
#[tokio::test]
async fn p4_9_the_plain_password_is_in_no_file_of_the_volume_profile() {
    let harness = RunHarness::open(Profile::Volume).await;
    let store = &harness.store;
    let parts = SystemParts::new(16);
    let public = parts.new_seal_key();
    let run = record(1);
    let input = pack(&page_seal(&public, &run, PASSWORD));
    create(store, &run, &input).await;
    let folder = harness.folder().expect("the folder of the harness");
    let scan = || {
        let mut files = Vec::new();
        all_files(folder, &mut files);
        assert!(!files.is_empty());
        for file in files {
            let bytes = std::fs::read(&file).unwrap();
            assert!(!contains(&bytes, PASSWORD), "the password is in {}", file.display());
            // The profile `volume` keeps the blob in memory only (4.9): not even the ciphertext is in SQLite.
            assert!(!contains(&bytes, &input.sealed[44..]), "the ciphertext is in {}", file.display());
        }
    };
    scan();
    let taken = store.take_inputs(&run.id, None).await.unwrap().unwrap();
    assert_eq!(parts.open_inputs(&run, &taken), Ok(VaultPassword::from(PASSWORD.to_vec())));
    scan();
}

/// 4.7, 4.31: a new seal key (a restart or a move of the lease) does not open the blob of the old key.
#[tokio::test]
async fn p4_31_a_blob_of_an_earlier_seal_key_gives_unreadable_after_a_new_key() {
    let harness = RunHarness::open(Profile::Volume).await;
    let store = &harness.store;
    let parts = SystemParts::new(16);
    let old = parts.new_seal_key();
    let run = record(1);
    let input = pack(&page_seal(&old, &run, PASSWORD));
    create(store, &run, &input).await;
    // The node starts again: the parts make a new key and forget the old one.
    let new = parts.new_seal_key();
    assert_ne!(old.key_id, new.key_id);
    let taken = store.take_inputs(&run.id, None).await.unwrap().unwrap();
    assert_eq!(parts.open_inputs(&run, &taken), Err(SealError::Unreadable));
}

/// 4.9: a blob that the store holds with the wrong size, or with no key made, never opens.
#[tokio::test]
async fn p4_9_a_stored_blob_with_a_bad_layout_gives_unreadable() {
    let run = record(1);
    let parts = SystemParts::new(16);
    let public = parts.new_seal_key();
    let good = pack(&page_seal(&public, &run, PASSWORD));
    for size in [0usize, 31, 43, 44, 59] {
        let input = SealedInput { key_id: public.key_id.clone(), sealed: good.sealed[..size].to_vec() };
        assert_eq!(parts.open_inputs(&run, &input), Err(SealError::Unreadable), "{size} bytes");
    }
    // Parts that made no key open nothing.
    assert_eq!(SystemParts::new(16).open_inputs(&run, &good), Err(SealError::Unreadable));
    // The blob is still good for the key.
    assert_eq!(parts.open_inputs(&run, &good), Ok(VaultPassword::from(PASSWORD.to_vec())));
}

/// 4.9, 2.25: in the profile `volume` the blob has no end time. A change of the clock does not remove it.
#[tokio::test]
async fn p4_9_the_memory_of_the_profile_volume_keeps_the_blob_until_the_run_starts() {
    let harness = RunHarness::open(Profile::Volume).await;
    let store = &harness.store;
    let parts = SystemParts::new(16);
    let public = parts.new_seal_key();
    let run = record(1);
    let input = pack(&page_seal(&public, &run, PASSWORD));
    create(store, &run, &input).await;
    harness.advance(Duration::from_secs(3601)).await;
    let taken = store.take_inputs(&run.id, None).await.unwrap().expect("the memory keeps the blob");
    assert_eq!(parts.open_inputs(&run, &taken), Ok(VaultPassword::from(PASSWORD.to_vec())));
}

// ---------------------------------------------------------------------------------------------
// The profile `postgres`.

/// 4.9, 2.25, 8.12: the blob goes through PostgreSQL as bytes and a key id, and it opens one time.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p8_12_pg_the_blob_goes_through_postgresql_and_opens_one_time() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let reader = harness.reopen(&SECRET).await.expect("a second instance");
    let parts = SystemParts::new(16);
    let public = parts.new_seal_key();
    assert!(matches!(harness.store.acquire_lease("node-a", TTL, &public).await, Ok(LeaseOutcome::Acquired { .. })));
    // The instance of the page reads the key that the runner node published (7.12).
    let published = reader.read_seal_key().await.unwrap().expect("a key");
    assert_eq!(published, public);
    let run = record(1);
    let input = pack(&page_seal(&published, &run, PASSWORD));
    create(&reader, &run, &input).await;
    let taken = harness.store.take_inputs(&run.id, None).await.unwrap().expect("the blob");
    assert_eq!(taken, input);
    assert_eq!(parts.open_inputs(&run, &taken), Ok(VaultPassword::from(PASSWORD.to_vec())));
    assert_eq!(harness.store.take_inputs(&run.id, None).await, Ok(None));
    assert_eq!(parts.open_inputs(&run, &taken), Err(SealError::Unreadable));
}

/// 4.9 table, 2.25: a blob older than `runner.input_ttl` is never given. The run ends `inputs_expired`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p4_9_pg_a_blob_past_the_input_ttl_is_never_given() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let parts = SystemParts::new(16);
    let public = parts.new_seal_key();
    let run = record(1);
    let input = pack(&page_seal(&public, &run, PASSWORD));
    create(&harness.store, &run, &input).await;
    harness.advance(Duration::from_secs(3601)).await;
    assert_eq!(harness.store.take_inputs(&run.id, None).await, Ok(None));
}

/// 2.21, 5.24: a lease row with a wrong MAC gives no seal key, so nobody can seal to a key that a writer put there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_21_pg_a_seal_key_with_a_wrong_mac_is_never_given() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let public = SystemParts::new(16).new_seal_key();
    assert!(matches!(harness.store.acquire_lease("node-a", TTL, &public).await, Ok(LeaseOutcome::Acquired { .. })));
    assert_eq!(harness.store.read_seal_key().await, Ok(Some(public)));
    harness.change_outside("UPDATE leases SET seal_key_id = 'forged'").await.expect("the outside write");
    assert_eq!(harness.store.read_seal_key().await, Ok(None));
}
