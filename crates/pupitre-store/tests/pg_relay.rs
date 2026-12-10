// SPDX-License-Identifier: MIT OR Apache-2.0
//! The sealed inputs and the relay rows on PostgreSQL (2.20, 2.25, 7.12): the end times, the caps, the delete at
//! the end of a run, and two stores on one database that play the instance of the page and the runner node.
#![cfg(feature = "conformance")]

use std::time::Duration;

use pupitre_core::run::RunStatus;
use pupitre_store::conformance::harness::{SECRET, holds, local_host, run_record};
use pupitre_store::conformance::{Profile, RunHarness};
use pupitre_store::store::{AnyRunStore, RunStore};
use pupitre_store::types::{SealedInput, SignReply, SignRequestRow, StoreError};

const TTL: Duration = Duration::from_secs(60);

async fn count(harness: &RunHarness, table: &str) -> i64 {
    let session = harness.database().expect("a PostgreSQL harness").admin_session().await;
    session.query_one(&format!("SELECT count(*) FROM {table}"), &[]).await.expect("the count").get(0)
}

async fn plain_run(store: &AnyRunStore, n: u64, inputs: Option<&SealedInput>) -> pupitre_core::ids::RunId {
    let record = run_record(n, &["web-01"]);
    store.create_run(&record, &holds(false, vec![local_host("web-01")], 100), inputs).await.expect("the run");
    record.id
}

fn row(n: u64) -> SignRequestRow {
    SignRequestRow { n, host_index: 0, data: vec![n as u8; 24] }
}

/// 2.25: `expires_at` of a sealed input is the creation time plus `runner.input_ttl`, by the clock of the
/// database.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_25_the_end_time_of_a_sealed_input_is_the_creation_time_plus_the_input_ttl() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let blob = SealedInput { key_id: "k1".to_string(), sealed: vec![5; 76] };
    plain_run(&harness.store, 1, Some(&blob)).await;
    let session = harness.database().expect("a database").admin_session().await;
    // The harness gives the input_ttl of 120 s.
    let left: f64 = session
        .query_one("SELECT EXTRACT(EPOCH FROM (expires_at - clock_timestamp()))::float8 FROM run_inputs", &[])
        .await
        .expect("the row")
        .get(0);
    assert!((100.0..=120.0).contains(&left), "{left}");
    // A row that nobody reads goes at its end time: the next create deletes it.
    harness.advance(Duration::from_secs(121)).await;
    plain_run(&harness.store, 2, None).await;
    assert_eq!(count(&harness, "run_inputs").await, 1, "the create of run 2 has no inputs");
    let blob2 = SealedInput { key_id: "k2".to_string(), sealed: vec![6; 76] };
    plain_run(&harness.store, 3, Some(&blob2)).await;
    assert_eq!(count(&harness, "run_inputs").await, 1, "the row past its end time is deleted");
}

/// 2.25: a sealed blob and its key id keep the limits of the DDL: 8192 bytes and 64 bytes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_25_sealed_inputs_over_the_limits_of_the_table_are_refused_and_make_no_run() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let record = run_record(1, &["web-01"]);
    let hold = holds(false, vec![local_host("web-01")], 100);
    for (key_id, sealed) in
        [("k".repeat(65), vec![1u8; 8]), ("k1".to_string(), vec![1u8; 8193]), (String::new(), vec![1u8; 8])]
    {
        let inputs = SealedInput { key_id, sealed };
        assert!(store.create_run(&record, &hold, Some(&inputs)).await.is_err());
        assert_eq!(store.get_run(&record.id).await, Err(StoreError::NotFound), "no run without its inputs");
    }
    let edge = SealedInput { key_id: "k".repeat(64), sealed: vec![1u8; 8192] };
    store.create_run(&record, &hold, Some(&edge)).await.expect("the limits themselves are accepted");
}

/// 2.25: the end of a run deletes its sealed inputs, its sign requests and its poll time. Another run keeps its
/// rows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_25_the_end_of_a_run_deletes_its_relay_rows_and_no_other_row() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let blob = SealedInput { key_id: "k1".to_string(), sealed: vec![5; 76] };
    let (a, b) = (plain_run(store, 1, Some(&blob)).await, plain_run(store, 2, Some(&blob)).await);
    for id in [&a, &b] {
        store.put_sign_request(id, &row(1), TTL, None).await.expect("a request");
        store.mark_relay_poll(id).await.expect("a poll");
    }
    assert_eq!((count(&harness, "run_inputs").await, count(&harness, "sign_requests").await), (2, 2));
    let mut next = store.get_run(&a).await.expect("the run");
    next.status = RunStatus::Canceled;
    store.update_run(RunStatus::Starting, &next, None).await.expect("the end");
    assert_eq!((count(&harness, "run_inputs").await, count(&harness, "sign_requests").await), (1, 1));
    assert_eq!(store.read_relay_poll(&a).await, Ok(None));
    assert!(store.read_relay_poll(&b).await.expect("the poll").is_some());
    // A run that ended takes no new row.
    assert_eq!(store.put_sign_request(&a, &row(2), TTL, None).await, Err(StoreError::Conflict { current: None }));
    assert_eq!(store.mark_relay_poll(&a).await, Ok(()));
    assert_eq!(store.read_relay_poll(&a).await, Ok(None), "a run that ended keeps no poll time");
    // A prune deletes the rows of the runs that it removes (the cascade).
    assert_eq!(store.prune_runs(0).await, Ok(1));
    assert_eq!(count(&harness, "runs").await, 1);
}

/// 2.25: the store refuses more than 200 open sign requests for one run. A request that has its reply taken, or
/// that is past its deadline, leaves room.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_25_a_run_has_at_most_200_open_sign_requests() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let id = plain_run(store, 1, None).await;
    let other = plain_run(store, 2, None).await;
    for n in 1..=200 {
        store.put_sign_request(&id, &row(n), TTL, None).await.expect("a request under the cap");
    }
    assert_eq!(
        store.put_sign_request(&id, &row(201), TTL, None).await,
        Err(StoreError::LimitExceeded { limit: "open sign requests", max: 200 })
    );
    store.put_sign_request(&other, &row(1), TTL, None).await.expect("the cap is for each run");
    // A reply that the runner node took frees one slot.
    store.put_sign_reply(&id, 1, &SignReply::Signature(vec![1; 8])).await.expect("the reply");
    assert_eq!(store.take_sign_reply(&id, 1).await, Ok(Some(SignReply::Signature(vec![1; 8]))));
    store.put_sign_request(&id, &row(201), TTL, None).await.expect("a slot is free");
    // The deadline frees the slots too.
    harness.advance(TTL + Duration::from_secs(1)).await;
    store.put_sign_request(&id, &row(202), TTL, None).await.expect("the old requests are past their deadline");
    assert_eq!(
        count(&harness, &format!("sign_requests WHERE run_id = '{id}'")).await,
        1,
        "the rows of the run that are past the deadline are deleted by the next put"
    );
}

/// 2.25: the limits of the DDL for the data of a request, for a signature, and for the host index.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_25_a_sign_request_and_a_reply_over_the_limits_of_the_table_are_refused() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let id = plain_run(store, 1, None).await;
    let big = SignRequestRow { n: 1, host_index: 0, data: vec![1; 8193] };
    assert!(matches!(store.put_sign_request(&id, &big, TTL, None).await, Err(StoreError::LimitExceeded { .. })));
    let empty = SignRequestRow { n: 1, host_index: 0, data: Vec::new() };
    assert!(matches!(store.put_sign_request(&id, &empty, TTL, None).await, Err(StoreError::Corrupt(_))));
    let high = SignRequestRow { n: 1, host_index: u32::MAX, data: vec![1; 8] };
    assert!(matches!(store.put_sign_request(&id, &high, TTL, None).await, Err(StoreError::LimitExceeded { .. })));
    store
        .put_sign_request(&id, &SignRequestRow { n: 1, host_index: 0, data: vec![1; 8192] }, TTL, None)
        .await
        .expect("8192 bytes");
    assert!(matches!(
        store.put_sign_reply(&id, 1, &SignReply::Signature(vec![1; 4097])).await,
        Err(StoreError::LimitExceeded { .. })
    ));
    store.put_sign_reply(&id, 1, &SignReply::Signature(vec![1; 4096])).await.expect("4096 bytes");
}

/// 2.25, 7.12: the instance of the page writes the reply, and the runner node, on another instance, reads the
/// request the other way round: the rows go through the database. A row with a wrong MAC from a writer of the
/// database is dropped, and the store notes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_25_the_relay_goes_through_the_database_between_two_instances() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let runner = &harness.store;
    let page = harness.reopen(&SECRET).await.expect("a second instance");
    let id = plain_run(runner, 1, None).await;
    runner.put_sign_request(&id, &row(1), TTL, None).await.expect("the runner node writes");
    assert_eq!(page.next_sign_request(&id, 0).await, Ok(Some(row(1))));
    page.mark_relay_poll(&id).await.expect("the page polls");
    assert!(runner.read_relay_poll(&id).await.expect("the poll time").expect("a poll came") < Duration::from_secs(5));
    page.put_sign_reply(&id, 1, &SignReply::Signature(vec![3; 32])).await.expect("the page replies");
    assert_eq!(runner.take_sign_reply(&id, 1).await, Ok(Some(SignReply::Signature(vec![3; 32]))));
    assert_eq!(page.take_sign_reply(&id, 1).await, Ok(None), "the reply goes once, to one instance");
    // A writer of the database changes the MAC of a row: the store drops the row and notes it.
    runner.put_sign_request(&id, &row(2), TTL, None).await.expect("the runner node writes");
    let AnyRunStore::Postgres(db_store) = &harness.store else { panic!("PostgreSQL") };
    assert!(db_store.take_rejected_rows().is_empty());
    harness.change_outside("UPDATE sign_requests SET mac = decode(repeat('01', 32), 'hex')").await.expect("write");
    assert_eq!(runner.next_sign_request(&id, 0).await, Ok(None));
    assert_eq!(
        db_store.take_rejected_rows(),
        vec![pupitre_store::postgres::RejectedRow::SignRequest { run: id, n: 2 }]
    );
    assert_eq!(count(&harness, "sign_requests").await, 0, "the store deleted the row with the wrong MAC");
}

/// Make `n` rows for a run, then give each a wrong MAC from outside.
async fn bad_rows(harness: &RunHarness, id: &pupitre_core::ids::RunId, numbers: &[u64]) {
    for n in numbers {
        harness.store.put_sign_request(id, &row(*n), TTL, None).await.expect("a request");
    }
    harness
        .change_outside(&format!(
            "UPDATE sign_requests SET mac = decode(repeat('01', 32), 'hex') WHERE run_id = '{id}'"
        ))
        .await
        .expect("the outside write");
}

fn dropped(run: &pupitre_core::ids::RunId, n: u64) -> pupitre_store::postgres::RejectedRow {
    pupitre_store::postgres::RejectedRow::SignRequest { run: *run, n }
}

/// 2.25, 6.30: a reply to a row with a wrong MAC gives `NotFound`. The store deletes the row and notes one event.
/// The runner node then reads no reply for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_25_a_reply_to_a_row_with_a_wrong_mac_gives_not_found_and_deletes_the_row() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let AnyRunStore::Postgres(pg) = store else { panic!("PostgreSQL") };
    let id = plain_run(store, 1, None).await;
    bad_rows(&harness, &id, &[1]).await;
    let reply = SignReply::Signature(vec![3; 32]);
    assert_eq!(store.put_sign_reply(&id, 1, &reply).await, Err(StoreError::NotFound));
    assert_eq!(count(&harness, "sign_requests").await, 0, "the row is deleted");
    assert_eq!(pg.take_rejected_rows(), vec![dropped(&id, 1)]);
    // The row is gone: a second reply and a take give the answers of an absent row, and no second event.
    assert_eq!(store.put_sign_reply(&id, 1, &reply).await, Err(StoreError::NotFound));
    assert_eq!(store.take_sign_reply(&id, 1).await, Ok(None));
    assert!(pg.take_rejected_rows().is_empty());
}

/// 2.25, 6.30: a reply that a writer of the database put in a row with a wrong MAC is never given. The take
/// deletes the row and the store notes one event.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_25_a_reply_in_a_row_with_a_wrong_mac_is_never_given_and_the_row_is_deleted() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let AnyRunStore::Postgres(pg) = store else { panic!("PostgreSQL") };
    let id = plain_run(store, 1, None).await;
    bad_rows(&harness, &id, &[1]).await;
    harness.change_outside("UPDATE sign_requests SET reply = decode('01', 'hex')").await.expect("the outside write");
    assert_eq!(store.take_sign_reply(&id, 1).await, Ok(None));
    assert_eq!(count(&harness, "sign_requests").await, 0);
    assert_eq!(pg.take_rejected_rows(), vec![dropped(&id, 1)]);
    assert_eq!(store.take_sign_reply(&id, 1).await, Ok(None));
    assert!(pg.take_rejected_rows().is_empty(), "the row is gone, so no second event");
}

/// 2.25, 6.30: one poll that meets several rows with a wrong MAC deletes each one and notes one event for each.
/// A good row after them is given.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_25_each_deleted_row_with_a_wrong_mac_gives_one_event() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let AnyRunStore::Postgres(pg) = store else { panic!("PostgreSQL") };
    let id = plain_run(store, 1, None).await;
    bad_rows(&harness, &id, &[1, 2, 3, 4]).await;
    store.put_sign_request(&id, &row(5), TTL, None).await.expect("a good request");
    assert_eq!(store.next_sign_request(&id, 0).await, Ok(Some(row(5))));
    assert_eq!(count(&harness, "sign_requests").await, 1, "only the good row stays");
    assert_eq!(pg.take_rejected_rows(), vec![dropped(&id, 1), dropped(&id, 2), dropped(&id, 3), dropped(&id, 4)]);
    assert_eq!(store.next_sign_request(&id, 0).await, Ok(Some(row(5))));
    assert!(pg.take_rejected_rows().is_empty(), "a good row gives no event");
}

/// 2.25, 6.30: one poll deletes up to 200 rows with a wrong MAC, and the store keeps one note for each, so the
/// caller writes one event for each (the note list holds 200 rows, not 64).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_25_one_poll_that_deletes_150_rows_with_a_wrong_mac_gives_150_events() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let AnyRunStore::Postgres(pg) = store else { panic!("PostgreSQL") };
    let id = plain_run(store, 1, None).await;
    let numbers: Vec<u64> = (1..=150).collect();
    bad_rows(&harness, &id, &numbers).await;
    assert_eq!(store.next_sign_request(&id, 0).await, Ok(None));
    assert_eq!(count(&harness, "sign_requests").await, 0, "each row with a wrong MAC is deleted");
    let notes = pg.take_rejected_rows();
    assert_eq!(notes.len(), 150, "one note for each deleted row");
    assert_eq!(notes, numbers.iter().map(|n| dropped(&id, *n)).collect::<Vec<_>>());
}

/// 2.25, 6.30: two instances that poll the same row with a wrong MAC at the same time delete it once. Together
/// they note one event.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_25_two_instances_that_meet_the_same_bad_row_note_one_event() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let second = harness.reopen(&SECRET).await.expect("a second instance");
    let id = plain_run(&harness.store, 1, None).await;
    for round in 0..5u64 {
        bad_rows(&harness, &id, &[round + 1]).await;
        let (a, b) = tokio::join!(harness.store.next_sign_request(&id, 0), second.next_sign_request(&id, 0));
        assert_eq!((a, b), (Ok(None), Ok(None)));
        let (AnyRunStore::Postgres(first), AnyRunStore::Postgres(other)) = (&harness.store, &second) else {
            panic!("PostgreSQL")
        };
        let events = first.take_rejected_rows().len() + other.take_rejected_rows().len();
        assert_eq!(events, 1, "round {round}");
        assert_eq!(count(&harness, "sign_requests").await, 0);
    }
}
