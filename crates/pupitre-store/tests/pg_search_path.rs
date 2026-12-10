// SPDX-License-Identifier: MIT OR Apache-2.0
//! The search path of the store on PostgreSQL (2.19, 2.28). Each connection has the path `pg_catalog, pupitre`.
//! An object of the schema `pupitre` whose argument types match the call exactly wins over a `pg_catalog` object
//! that needs a cast. So the SQL of the store names `pg_catalog` for each operator and each polymorphic function
//! that a call would otherwise find in `pupitre`. Each test plants such objects after the start, with the owner
//! of the test database, and runs the calls of the store. The start check of 2.28 does not run again.
#![cfg(feature = "conformance")]

use std::time::Duration;

use pupitre_core::folder::model::{RelPath, StoredKeyName};
use pupitre_core::run::KeyType;
use pupitre_store::conformance::harness::{holds, local_host, run_record};
use pupitre_store::conformance::{FileHarness, Profile, RunHarness};
use pupitre_store::postgres::files::RawFile;
use pupitre_store::store::AnyFileStore;
use pupitre_store::store::{FileStore, RunStore};
use pupitre_store::types::{
    KeyPolicy, LeaseOutcome, NewFileBytes, NewStoredKey, Precondition, SealKey, SealedInput, SignRequestRow,
};

const TTL: Duration = Duration::from_secs(60);

/// A function that fails when it runs, and the statements that make the objects of the planted kinds.
const PLANT_OPERATORS: &str = "\
    CREATE FUNCTION pupitre.planted_mul_bigint_interval(bigint, interval) RETURNS interval LANGUAGE plpgsql \
        AS $$ BEGIN RAISE EXCEPTION 'planted operator bigint * interval'; END $$; \
    CREATE OPERATOR pupitre.* (LEFTARG = bigint, RIGHTARG = interval, FUNCTION = pupitre.planted_mul_bigint_interval); \
    CREATE FUNCTION pupitre.planted_mul_numeric_integer(numeric, integer) RETURNS numeric LANGUAGE plpgsql \
        AS $$ BEGIN RAISE EXCEPTION 'planted operator numeric * integer'; END $$; \
    CREATE OPERATOR pupitre.* (LEFTARG = numeric, RIGHTARG = integer, FUNCTION = pupitre.planted_mul_numeric_integer)";

const PLANT_FUNCTIONS: &str = "\
    CREATE FUNCTION pupitre.unnest(text[]) RETURNS SETOF text LANGUAGE plpgsql \
        AS $$ BEGIN RAISE EXCEPTION 'planted unnest(text[])'; END $$; \
    CREATE FUNCTION pupitre.unnest(bytea[]) RETURNS SETOF bytea LANGUAGE plpgsql \
        AS $$ BEGIN RAISE EXCEPTION 'planted unnest(bytea[])'; END $$; \
    CREATE FUNCTION pupitre.unnest(bigint[]) RETURNS SETOF bigint LANGUAGE plpgsql \
        AS $$ BEGIN RAISE EXCEPTION 'planted unnest(bigint[])'; END $$; \
    CREATE FUNCTION pupitre.array_length(text[], integer) RETURNS integer LANGUAGE plpgsql \
        AS $$ BEGIN RAISE EXCEPTION 'planted array_length(text[], integer)'; END $$; \
    CREATE FUNCTION pupitre.planted_agg_step(text[], text) RETURNS text[] LANGUAGE plpgsql \
        AS $$ BEGIN RAISE EXCEPTION 'planted array_agg(text)'; END $$; \
    CREATE AGGREGATE pupitre.array_agg(text) (SFUNC = pupitre.planted_agg_step, STYPE = text[])";

fn seal() -> SealKey {
    SealKey { key_id: "k1".to_string(), public_key: [1; 32] }
}

fn new_key(name: &str) -> NewStoredKey {
    NewStoredKey {
        name: StoredKeyName::parse(name).expect("a valid key name"),
        key_type: KeyType::Ed25519,
        fingerprint: format!("SHA256:{name}"),
        public_key: format!("ssh-ed25519 AAAA{name}"),
        blob: vec![7; 200],
    }
}

/// 2.19, 2.28: an operator `bigint * interval` and an operator `numeric * integer` that a person plants in the
/// schema `pupitre` do not run. The lease, the sealed inputs, the sign requests, the poll mark of the relay, the
/// clock and the stored keys of the run store use `pg_catalog.*`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_a_planted_operator_does_not_take_the_place_of_the_multiplication_in_the_run_store() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let admin = harness.database().expect("the database").admin_session().await;
    admin.batch_execute(PLANT_OPERATORS).await.expect("the planted operators");
    // The lease: the acquire reads the time left, and it writes the end time. The renew writes it again.
    let generation = match store.acquire_lease("node-a", TTL, &seal()).await.expect("the acquire") {
        LeaseOutcome::Acquired { generation } => generation,
        other => panic!("the lease must be given, got {other:?}"),
    };
    store.renew_lease("node-a", generation, TTL).await.expect("the renew");
    assert!(store.read_seal_key().await.expect("the seal key").is_some());
    // The clock of the database, a sealed input and a sign request with their end times, and the poll mark.
    store.now().await.expect("the time of the database");
    let record = run_record(1, &["web-01"]);
    let sealed = SealedInput { key_id: "k1".to_string(), sealed: vec![5; 76] };
    store
        .create_run(&record, &holds(false, vec![local_host("web-01")], 100), Some(&sealed))
        .await
        .expect("a run with a sealed input");
    let row = SignRequestRow { n: 1, host_index: 0, data: vec![1; 24] };
    store.put_sign_request(&record.id, &row, TTL, None).await.expect("a sign request");
    store.mark_relay_poll(&record.id).await.expect("the poll mark");
    assert!(store.read_relay_poll(&record.id).await.expect("the poll age").is_some());
    // The stored keys: the put, the list that purges old keys, and its clear fields.
    let policy = KeyPolicy { max_stored: 5, max_age: Duration::from_secs(3600) };
    store.put_key(&new_key("deploy"), &policy).await.expect("a key");
    let listed = store.list_keys(&policy).await.expect("the list");
    assert_eq!(listed.len(), 1);
}

/// 2.19, 2.28: a function `unnest(text[])`, `unnest(bytea[])`, `unnest(bigint[])`, `array_length(text[], integer)`
/// and an aggregate `array_agg(text)` that a person plants in the schema `pupitre` do not run. The counts, the
/// write of the versions and of the rows, the prune of the history and the import use `pg_catalog`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_a_planted_function_does_not_take_the_place_of_unnest_array_length_and_array_agg() {
    let harness = FileHarness::open(Profile::Postgres).await;
    let AnyFileStore::Postgres(store) = &harness.store else { panic!("the profile postgres") };
    let admin = harness.database().expect("the database").admin_session().await;
    admin.batch_execute(PLANT_FUNCTIONS).await.expect("the planted functions");
    let path = |text: &str| RelPath::parse(text, 12).expect("a valid path");
    // The counts read `array_agg` and `array_length`. The write reads `unnest` for the versions and the rows.
    store.put(&path("playbooks/a.yml"), b"a: 1\n", &Precondition::Create).await.expect("a create");
    let file = store.get(&path("playbooks/a.yml")).await.expect("the read");
    store.put(&path("playbooks/a.yml"), b"a: 2\n", &Precondition::Etag(file.etag)).await.expect("a save");
    let files = [
        NewFileBytes { path: path("inventories/production/hosts.yml"), bytes: b"all:\n  hosts: {}\n".to_vec() },
        NewFileBytes { path: path("playbooks/b.yml"), bytes: b"b: 1\n".to_vec() },
    ];
    store.create_files(&files).await.expect("a bulk create");
    // The history is kept at 5 versions (`HISTORY_KEEP`): 8 saves make the prune delete rows through `unnest`.
    let mut etag = store.get(&path("playbooks/b.yml")).await.expect("the read").etag;
    for n in 0..8 {
        let text = format!("b: {n}\n");
        etag =
            store.put(&path("playbooks/b.yml"), text.as_bytes(), &Precondition::Etag(etag)).await.expect("a save").etag;
    }
    // The import reads the same SQL in one transaction.
    let raw = [RawFile { path: "playbooks/c.yml".to_string(), bytes: b"c: 1\n".to_vec() }];
    store.import_raw(&raw).await.expect("the import");
    store.load().await.expect("the load");
}
