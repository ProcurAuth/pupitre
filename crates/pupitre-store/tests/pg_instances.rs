// SPDX-License-Identifier: MIT OR Apache-2.0
//! The host locks and the cap of live runs on two instances (4.5, 4.6, 2.20). Two stores on one database play two
//! instances. The advisory lock of the transaction makes the check and the insert one step for both.
#![cfg(feature = "conformance")]

use std::sync::Arc;

use pupitre_store::conformance::harness::{SECRET, holds, local_host, run_record, run_record_in, ssh_host};
use pupitre_store::conformance::{Profile, RunHarness};
use pupitre_store::postgres::PgRunStore;
use pupitre_store::postgres::testing::PgTestEnv;
use pupitre_store::store::{AnyRunStore, RunStore};
use pupitre_store::types::StoreError;

const ROUNDS: u64 = 25;

/// 4.5: two Applies on one host, one on each instance, at the same time: exactly one succeeds. The test repeats
/// the race with a new host in each round.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p4_5_two_applies_on_one_host_from_two_instances_give_exactly_one_run() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let (a, b) = (&harness.store, &harness.reopen(&SECRET).await.expect("a second instance"));
    for round in 0..ROUNDS {
        let host = format!("web-{round:02}");
        let address = format!("192.0.2.{}", round + 10);
        let hosts = || vec![ssh_host(&host, &address)];
        // The two runs name the host in two inventories, so the name key and the address key both conflict.
        let (one, two) =
            (run_record_in(round * 2 + 1, "production", &[&host]), run_record_in(round * 2 + 2, "staging", &[&host]));
        let (hold_one, hold_two) = (holds(true, hosts(), 1000), holds(true, hosts(), 1000));
        let (first, second) = tokio::join!(a.create_run(&one, &hold_one, None), b.create_run(&two, &hold_two, None));
        let accepted = [first.is_ok(), second.is_ok()].iter().filter(|ok| **ok).count();
        assert_eq!(accepted, 1, "round {round}: {first:?} {second:?}");
        let refused = first.err().or(second.err()).expect("one run is refused");
        assert!(matches!(refused, StoreError::HostBusy { .. }), "{refused:?}");
    }
}

/// 2.19, 4.5: a database whose default isolation level is `repeatable read` does not change the locks. Each
/// connection of the store sets `read committed`, so two Applies on one host from two instances give exactly one
/// run. The test repeats the race with a new host in each round.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_19_two_applies_on_one_host_give_one_run_when_the_database_defaults_to_repeatable_read() {
    let db = PgTestEnv::require().new_database().await;
    db.admin_session()
        .await
        .batch_execute(&format!("ALTER DATABASE {} SET default_transaction_isolation = 'repeatable read'", db.name))
        .await
        .expect("the default of the database");
    let a = PgRunStore::open(&db.settings(&SECRET)).await.expect("a first instance");
    let b = PgRunStore::open(&db.settings(&SECRET)).await.expect("a second instance");
    for round in 0..ROUNDS {
        let host = format!("web-{round:02}");
        let address = format!("192.0.2.{}", round + 10);
        let hosts = || vec![ssh_host(&host, &address)];
        let (one, two) =
            (run_record_in(round * 2 + 1, "production", &[&host]), run_record_in(round * 2 + 2, "staging", &[&host]));
        let (hold_one, hold_two) = (holds(true, hosts(), 1000), holds(true, hosts(), 1000));
        let (first, second) = tokio::join!(a.create_run(&one, &hold_one, None), b.create_run(&two, &hold_two, None));
        let accepted = [first.is_ok(), second.is_ok()].iter().filter(|ok| **ok).count();
        assert_eq!(accepted, 1, "round {round}: {first:?} {second:?}");
        let refused = first.err().or(second.err()).expect("one run is refused");
        assert!(matches!(refused, StoreError::HostBusy { .. }), "{refused:?}");
    }
}

/// 4.5: the same host under two names, on two instances, conflicts on the address key.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p4_5_a_hold_of_one_instance_refuses_the_other_instance_for_the_same_address() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let (a, b) = (&harness.store, harness.reopen(&SECRET).await.expect("a second instance"));
    a.create_run(&run_record(1, &["web-01"]), &holds(true, vec![ssh_host("web-01", "192.0.2.10")], 10), None)
        .await
        .expect("the first hold");
    let alias = run_record(2, &["web-alias"]);
    let refused = b.create_run(&alias, &holds(true, vec![ssh_host("web-alias", "192.0.2.10")], 10), None).await;
    assert!(matches!(refused, Err(StoreError::HostBusy { .. })), "{refused:?}");
    // A plain Check on the other instance holds nothing and is not refused.
    b.create_run(&alias, &holds(false, vec![ssh_host("web-alias", "192.0.2.10")], 10), None)
        .await
        .expect("a plain Check");
}

/// 4.6: many runs on two instances at the same time: exactly `runner.max_parallel` succeed, and the others get
/// `runner_busy`.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p4_6_the_cap_holds_with_many_runs_from_two_instances() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let stores: [Arc<AnyRunStore>; 2] = [
        Arc::new(harness.reopen(&SECRET).await.expect("a first instance")),
        Arc::new(harness.reopen(&SECRET).await.expect("a second instance")),
    ];
    let cap = 3;
    let attempts = 12u64;
    let mut tasks = Vec::new();
    for n in 1..=attempts {
        let store = Arc::clone(&stores[(n % 2) as usize]);
        let record = run_record(n, &[&format!("db-{n:02}")]);
        let hold = holds(false, vec![local_host(&format!("db-{n:02}"))], cap);
        tasks.push(async move { store.create_run(&record, &hold, None).await });
    }
    let results = futures_join_all(tasks).await;
    let accepted = results.iter().filter(|r| r.is_ok()).count();
    assert_eq!(accepted, cap as usize, "{results:?}");
    for result in results.iter().filter(|r| r.is_err()) {
        assert_eq!(result, &Err(StoreError::RunnerBusy { limit: cap }));
    }
}

/// Run futures at the same time on the runtime and collect their results.
async fn futures_join_all<F, T>(futures: Vec<F>) -> Vec<T>
where
    F: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let handles: Vec<_> = futures.into_iter().map(tokio::spawn).collect();
    let mut out = Vec::new();
    for handle in handles {
        out.push(handle.await.expect("the task ends"));
    }
    out
}
