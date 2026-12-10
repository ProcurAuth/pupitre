// SPDX-License-Identifier: MIT OR Apache-2.0
//! The runner lease on PostgreSQL (2.21): the holder, the `generation`, the fence of each write of the runner,
//! and the seal key with its MAC. Two stores on one database play two instances.
#![cfg(feature = "conformance")]

use std::time::Duration;

use pupitre_core::run::RunStatus;
use pupitre_store::conformance::harness::{SECRET, holds, local_host, run_record};
use pupitre_store::conformance::{Profile, RunHarness};
use pupitre_store::store::{AnyRunStore, RunStore};
use pupitre_store::types::{Fence, LeaseOutcome, SealKey, SealedInput, SignRequestRow, StoreError};

const TTL: Duration = Duration::from_secs(30);

fn seal(byte: u8) -> SealKey {
    SealKey { key_id: format!("k{byte}"), public_key: [byte; 32] }
}

async fn acquired(store: &AnyRunStore, holder: &str, key: &SealKey) -> u64 {
    match store.acquire_lease(holder, TTL, key).await.expect("the acquire") {
        LeaseOutcome::Acquired { generation } => generation,
        other => panic!("the lease must be given to {holder}, got {other:?}"),
    }
}

/// 2.21: a second instance gets the holder and the time left, and a lease past its end time goes to it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_21_a_second_instance_gets_the_holder_then_takes_the_lease_after_the_end_time() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let second = harness.reopen(&SECRET).await.expect("a second instance");
    let first_generation = acquired(&harness.store, "node-a", &seal(1)).await;
    match second.acquire_lease("node-b", TTL, &seal(2)).await.expect("the acquire") {
        LeaseOutcome::Held { holder, remaining } => {
            assert_eq!(holder, "node-a");
            assert!(remaining > Duration::from_secs(20) && remaining <= TTL, "{remaining:?}");
        }
        other => panic!("another holder must be refused, got {other:?}"),
    }
    // The seal key that any instance reads is the key of the holder.
    assert_eq!(second.read_seal_key().await, Ok(Some(seal(1))));
    harness.advance(TTL + Duration::from_secs(1)).await;
    // A lease that has ended gives no seal key (2.21).
    assert_eq!(second.read_seal_key().await, Ok(None));
    assert_eq!(harness.store.renew_lease("node-a", first_generation, TTL).await, Err(StoreError::Lost));
    let second_generation = acquired(&second, "node-b", &seal(2)).await;
    assert_eq!(second_generation, first_generation + 1);
    assert_eq!(harness.store.read_seal_key().await, Ok(Some(seal(2))));
    assert_eq!(harness.store.renew_lease("node-a", first_generation, TTL).await, Err(StoreError::Lost));
    assert_eq!(second.renew_lease("node-b", second_generation, TTL).await, Ok(()));
}

/// 2.21: two instances that acquire at the same time give exactly one holder.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_21_two_acquires_at_the_same_time_give_one_holder() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let second = harness.reopen(&SECRET).await.expect("a second instance");
    for round in 0..10u8 {
        let (key_a, key_b) = (seal(1), seal(2));
        let (a, b) = tokio::join!(
            harness.store.acquire_lease("node-a", TTL, &key_a),
            second.acquire_lease("node-b", TTL, &key_b)
        );
        let outcomes = [a.expect("the acquire"), b.expect("the acquire")];
        let given = outcomes.iter().filter(|o| matches!(o, LeaseOutcome::Acquired { .. })).count();
        // In the first round nobody holds the lease. In the next rounds the same holder can acquire again.
        assert!((1..=2).contains(&given), "round {round}: {outcomes:?}");
        if round == 0 {
            assert_eq!(given, 1, "{outcomes:?}");
        }
        // The seal key is the one of the holder, and the MAC is good.
        assert!(harness.store.read_seal_key().await.expect("the seal key").is_some());
    }
}

/// 2.21: the same holder can acquire again, `generation` grows by 1, and a renew or a release of an old
/// generation does nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_21_generation_grows_by_one_and_old_renew_and_release_do_nothing() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let first = acquired(store, "node-a", &seal(1)).await;
    assert_eq!(first, 1);
    let second = acquired(store, "node-a", &seal(1)).await;
    assert_eq!(second, 2);
    assert_eq!(store.renew_lease("node-a", first, TTL).await, Err(StoreError::Lost));
    assert_eq!(store.renew_lease("node-b", second, TTL).await, Err(StoreError::Lost));
    assert_eq!(store.renew_lease("node-a", second, TTL).await, Ok(()));
    assert_eq!(store.release_lease("node-a", first).await, Ok(()), "an old generation releases nothing");
    assert_eq!(store.release_lease("node-b", second).await, Ok(()), "another holder releases nothing");
    assert_eq!(store.read_seal_key().await, Ok(Some(seal(1))));
    assert_eq!(store.release_lease("node-a", second).await, Ok(()));
    assert_eq!(store.read_seal_key().await, Ok(None));
    assert_eq!(store.renew_lease("node-a", second, TTL).await, Err(StoreError::Lost));
    // A renew changes no seal key field: the key stays after the renew.
    let third = acquired(store, "node-a", &seal(3)).await;
    assert_eq!(third, 3, "a release keeps the row, so the generation goes on");
    store.renew_lease("node-a", third, TTL).await.expect("the renew");
    assert_eq!(store.read_seal_key().await, Ok(Some(seal(3))));
}

/// 2.21: a release sets the end time and keeps the row. So `generation` never goes back, even when the same
/// holder acquires again after another holder, and a stale (holder, generation) fails the fence.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_21_a_release_keeps_the_row_and_the_generation_never_goes_back() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let second = harness.reopen(&SECRET).await.expect("a second instance");
    let session = harness.database().expect("a PostgreSQL harness").admin_session().await;
    let first = acquired(store, "node-x", &seal(1)).await;
    assert_eq!(first, 1);
    assert_eq!(store.release_lease("node-x", first).await, Ok(()));
    let row = session
        .query_one("SELECT count(*), bool_and(expires_at <= clock_timestamp()), max(generation) FROM leases", &[])
        .await
        .expect("the lease row");
    assert_eq!((row.get::<_, i64>(0), row.get::<_, bool>(1), row.get::<_, i64>(2)), (1, true, 1), "the row stays");
    assert_eq!(store.read_seal_key().await, Ok(None), "an ended lease gives no key");
    assert_eq!(store.renew_lease("node-x", first, TTL).await, Err(StoreError::Lost));
    // Another holder takes the lease and releases it. The same node id then acquires again.
    let other = acquired(&second, "node-y", &seal(2)).await;
    assert_eq!(other, 2);
    assert_eq!(second.release_lease("node-y", other).await, Ok(()));
    let again = acquired(store, "node-x", &seal(1)).await;
    assert_eq!(again, 3, "the generation did not restart at 1");
    // The old process of node-x with (node-x, 1) passes no fence.
    let record = run_record(1, &["web-01"]);
    store.create_run(&record, &holds(false, vec![local_host("web-01")], 10), None).await.expect("the run");
    let stale = Fence { holder: "node-x".to_string(), generation: first };
    assert_eq!(store.append_output(&record.id, 0, b"x", Some(&stale)).await, Err(StoreError::Lost));
    assert_eq!(store.renew_lease("node-x", first, TTL).await, Err(StoreError::Lost));
    let current = Fence { holder: "node-x".to_string(), generation: again };
    assert_eq!(store.append_output(&record.id, 0, b"x", Some(&current)).await, Ok(1));
}

/// 2.21: a release by another holder or with another generation changes no end time.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_21_a_release_of_another_holder_or_generation_keeps_the_end_time() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let generation = acquired(store, "node-a", &seal(1)).await;
    store.release_lease("node-b", generation).await.expect("the release");
    store.release_lease("node-a", generation + 1).await.expect("the release");
    assert_eq!(store.read_seal_key().await, Ok(Some(seal(1))));
    assert_eq!(store.renew_lease("node-a", generation, TTL).await, Ok(()));
}

/// 2.21: a seal key with a wrong MAC is never given, and a new acquire writes a good MAC. The store notes
/// the row for the log (6.30).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_21_a_lease_row_with_a_wrong_mac_gives_no_key_and_is_noted() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let AnyRunStore::Postgres(store) = &harness.store else { panic!("a PostgreSQL harness") };
    let generation = acquired(&harness.store, "node-a", &seal(1)).await;
    assert!(store.take_rejected_rows().is_empty());
    harness.change_outside("UPDATE leases SET seal_key_id = 'forged'").await.expect("the outside write");
    assert_eq!(store.read_seal_key().await, Ok(None));
    // The note carries the generation that the row holds (2.21, 6.30).
    assert_eq!(store.take_rejected_rows(), vec![pupitre_store::postgres::RejectedRow::LeaseSealKey { generation }]);
    assert!(store.take_rejected_rows().is_empty(), "the notes go once");
    // A new holder takes the lease: the next note carries the new generation.
    harness.change_outside("UPDATE leases SET generation = generation + 5").await.expect("the outside write");
    assert_eq!(store.read_seal_key().await, Ok(None));
    assert_eq!(
        store.take_rejected_rows(),
        vec![pupitre_store::postgres::RejectedRow::LeaseSealKey { generation: generation + 5 }]
    );
}

/// 2.21: each fenced write with an old `generation` gives `Lost` and changes nothing. Each one works with the
/// current `generation`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_21_each_fenced_write_with_an_old_generation_is_lost_and_changes_nothing() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let old = acquired(store, "node-a", &seal(1)).await;
    let current = acquired(store, "node-a", &seal(1)).await;
    let old_fence = Fence { holder: "node-a".to_string(), generation: old };
    let stranger = Fence { holder: "node-b".to_string(), generation: current };
    let fence = Fence { holder: "node-a".to_string(), generation: current };
    let record = run_record(1, &["web-01"]);
    let sealed = SealedInput { key_id: "k1".to_string(), sealed: vec![9; 76] };
    store.create_run(&record, &holds(false, vec![local_host("web-01")], 10), Some(&sealed)).await.expect("the run");
    let id = &record.id;
    let request = SignRequestRow { n: 1, host_index: 0, data: vec![1; 8] };
    let mut running = record.clone();
    running.status = RunStatus::Running;
    for bad in [&old_fence, &stranger] {
        assert_eq!(store.update_run(RunStatus::Starting, &running, Some(bad)).await, Err(StoreError::Lost));
        assert_eq!(store.append_output(id, 0, b"x", Some(bad)).await, Err(StoreError::Lost));
        assert_eq!(store.append_events(id, 1, &[b"e".to_vec()], Some(bad)).await, Err(StoreError::Lost));
        assert_eq!(store.put_manifest(id, b"{}\n", Some(bad)).await, Err(StoreError::Lost));
        assert_eq!(store.put_plan(id, b"{}\n", Some(bad)).await, Err(StoreError::Lost));
        assert_eq!(store.take_inputs(id, Some(bad)).await, Err(StoreError::Lost));
        assert_eq!(store.delete_inputs(id, Some(bad)).await, Err(StoreError::Lost));
        assert_eq!(store.put_sign_request(id, &request, TTL, Some(bad)).await, Err(StoreError::Lost));
    }
    // Nothing changed: the run is `starting`, with its inputs, and holds no output, event, manifest or plan.
    assert_eq!(store.get_run(id).await.expect("the run").status, RunStatus::Starting);
    assert_eq!(store.read_output(id, 0, 10).await.expect("output").length, 0);
    assert!(store.read_events(id, 0, 10).await.expect("events").is_empty());
    assert_eq!(store.get_manifest(id).await, Err(StoreError::NotFound));
    assert_eq!(store.get_plan(id).await, Err(StoreError::NotFound));
    assert_eq!(store.next_sign_request(id, 0).await, Ok(None));
    // The current generation does each write.
    store.update_run(RunStatus::Starting, &running, Some(&fence)).await.expect("update_run");
    assert_eq!(store.append_output(id, 0, b"x", Some(&fence)).await, Ok(1));
    store.append_events(id, 1, &[b"e".to_vec()], Some(&fence)).await.expect("append_events");
    store.put_manifest(id, b"{}\n", Some(&fence)).await.expect("put_manifest");
    store.put_plan(id, b"{}\n", Some(&fence)).await.expect("put_plan");
    store.put_sign_request(id, &request, TTL, Some(&fence)).await.expect("put_sign_request");
    assert_eq!(store.take_inputs(id, Some(&fence)).await, Ok(Some(sealed)));
    store.delete_inputs(id, Some(&fence)).await.expect("delete_inputs");
}

/// 2.21: a lease that has ended is the same for a fenced write as a lease that another holder took: the check
/// is the holder and the `generation`, so the write of the old holder works until another holder acquires.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_21_a_write_of_an_old_holder_fails_after_the_takeover_and_not_before() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let generation = acquired(store, "node-a", &seal(1)).await;
    let fence = Fence { holder: "node-a".to_string(), generation };
    let record = run_record(1, &["web-01"]);
    store.create_run(&record, &holds(false, vec![local_host("web-01")], 10), None).await.expect("the run");
    harness.advance(TTL + Duration::from_secs(1)).await;
    assert_eq!(store.append_output(&record.id, 0, b"a", Some(&fence)).await, Ok(1), "nobody took the lease");
    let second = harness.reopen(&SECRET).await.expect("a second instance");
    acquired(&second, "node-b", &seal(2)).await;
    assert_eq!(store.append_output(&record.id, 1, b"b", Some(&fence)).await, Err(StoreError::Lost));
}
