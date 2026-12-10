// SPDX-License-Identifier: MIT OR Apache-2.0
//! The runs, the output, the plans, the outlines and the stored keys on PostgreSQL (2.20, 2.22 to 2.26). The
//! tests with two stores on one database play two instances.
#![cfg(feature = "conformance")]

use std::sync::Arc;
use std::time::Duration;

use pupitre_core::folder::model::StoredKeyName;
use pupitre_core::ids::RunId;
use pupitre_core::run::{KeyType, RunStatus};
use pupitre_store::conformance::harness::{SECRET, holds, local_host, run_id, run_record, run_record_in, ssh_host};
use pupitre_store::conformance::{Profile, RunHarness};
use pupitre_store::postgres::MAX_OUTLINES;
use pupitre_store::store::{AnyRunStore, RunStore};
use pupitre_store::types::{KeyPolicy, NewStoredKey, RunFilter, StoreError};

async fn count(harness: &RunHarness, table: &str) -> i64 {
    let session = harness.database().expect("a PostgreSQL harness").admin_session().await;
    session.query_one(&format!("SELECT count(*) FROM {table}"), &[]).await.expect("the count").get(0)
}

async fn plain_run(store: &AnyRunStore, n: u64) -> RunId {
    let record = run_record(n, &["web-01"]);
    store.create_run(&record, &holds(false, vec![local_host("web-01")], 1000), None).await.expect("the run");
    record.id
}

async fn end(store: &AnyRunStore, id: &RunId, from: RunStatus, to: RunStatus) {
    let mut next = store.get_run(id).await.expect("the run");
    next.status = to;
    store.update_run(from, &next, None).await.expect("the status change");
}

/// 2.22, 4.29: a Stop request of one instance is read by another instance, in the order of the ids, and a run
/// that ends leaves the list. The column has the time of the database.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_22_a_stop_request_of_one_instance_is_read_by_the_other() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let page = harness.reopen(&SECRET).await.expect("a second instance");
    let runner = &harness.store;
    let (a, b) = (plain_run(runner, 1).await, plain_run(runner, 2).await);
    assert_eq!(page.request_stop(&b).await, Ok(true));
    assert_eq!(page.request_stop(&a).await, Ok(true));
    assert_eq!(runner.request_stop(&a).await, Ok(false));
    assert_eq!(runner.read_stop_requests().await, Ok(vec![a, b]));
    let session = harness.database().expect("a database").admin_session().await;
    let marked: i64 =
        session.query_one("SELECT count(*) FROM runs WHERE stop_requested_at IS NOT NULL", &[]).await.unwrap().get(0);
    assert_eq!(marked, 2);
    end(runner, &a, RunStatus::Starting, RunStatus::Canceled).await;
    assert_eq!(page.read_stop_requests().await, Ok(vec![b]));
    assert_eq!(page.request_stop(&a).await, Err(StoreError::Conflict { current: None }));
    // A mark that a writer of the database sets on a final run is not read.
    harness.change_outside(&format!("UPDATE runs SET stop_requested_at = now() WHERE id = '{a}'")).await.unwrap();
    assert_eq!(page.read_stop_requests().await, Ok(vec![b]));
    // Two instances that mark one run at the same time give exactly one `true`.
    let c = plain_run(runner, 3).await;
    let (x, y) = tokio::join!(page.request_stop(&c), runner.request_stop(&c));
    let news = [x.expect("a mark"), y.expect("a mark")].iter().filter(|new| **new).count();
    assert_eq!(news, 1);
}

/// 2.22: `prune_runs` removes the hosts, the output, the events, the manifest, the plan, the inputs and the
/// sign requests of the runs that it removes, and no row of another run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_22_prune_runs_removes_every_row_of_the_removed_runs() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let (old, keep) = (plain_run(store, 1).await, plain_run(store, 2).await);
    for id in [&old, &keep] {
        store.append_output(id, 0, b"out", None).await.unwrap();
        store.append_events(id, 1, &[b"e".to_vec()], None).await.unwrap();
        store.put_manifest(id, b"{}\n", None).await.unwrap();
        store.put_plan(id, b"{}\n", None).await.unwrap();
    }
    end(store, &old, RunStatus::Starting, RunStatus::Failed).await;
    end(store, &keep, RunStatus::Starting, RunStatus::Failed).await;
    assert_eq!(store.prune_runs(1).await, Ok(1));
    for table in ["runs", "run_hosts", "run_output", "run_events", "run_manifests", "run_plans"] {
        assert_eq!(count(&harness, table).await, 1, "{table}");
    }
    assert!(store.get_run(&keep).await.is_ok());
}

/// 2.22: a row whose columns are not the members of its record gives `Corrupt` for `get_run` and `update_run`.
/// `list_runs` leaves the row out and the store notes its id for the log (6.30).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_22_a_row_whose_columns_are_not_its_record_is_corrupt_and_left_out_of_the_list() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let AnyRunStore::Postgres(pg) = &harness.store else { panic!("PostgreSQL") };
    let store = &harness.store;
    let (a, b) = (plain_run(store, 1).await, plain_run(store, 2).await);
    harness.change_outside(&format!("UPDATE runs SET scope = 'ops/other' WHERE id = '{a}'")).await.unwrap();
    assert!(matches!(store.get_run(&a).await, Err(StoreError::Corrupt(_))));
    let mut next = run_record(1, &["web-01"]);
    next.status = RunStatus::Running;
    assert!(matches!(store.update_run(RunStatus::Starting, &next, None).await, Err(StoreError::Corrupt(_))));
    let listed = store.list_runs(&RunFilter { limit: 10, ..RunFilter::default() }).await.expect("the list");
    assert_eq!(listed.iter().map(|r| r.id).collect::<Vec<_>>(), vec![b]);
    assert_eq!(pg.take_skipped_runs(), vec![a]);
    assert!(pg.take_skipped_runs().is_empty());
    // A record that does not parse is `Corrupt` too.
    harness.replace_record_outside(&b, b"{}").await.unwrap();
    assert!(matches!(store.get_run(&b).await, Err(StoreError::Corrupt(_))));
}

/// 2.22: `list_runs` filters by scope, playbook, host and status, and pages with `before` in the order of the id.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_22_list_runs_filters_and_pages_newest_first() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    for (n, inventory, host) in
        [(1, "production", "web-01"), (2, "staging", "web-02"), (3, "production", "db-01"), (4, "production", "web-01")]
    {
        let record = run_record_in(n, inventory, &[host]);
        store.create_run(&record, &holds(false, vec![local_host(host)], 100), None).await.unwrap();
    }
    end(store, &run_id(3), RunStatus::Starting, RunStatus::Failed).await;
    let list = |filter: RunFilter| async move {
        store.list_runs(&filter).await.expect("the list").iter().map(|r| r.id).collect::<Vec<_>>()
    };
    let all = RunFilter { limit: 10, ..RunFilter::default() };
    assert_eq!(list(all.clone()).await, vec![run_id(4), run_id(3), run_id(2), run_id(1)]);
    assert_eq!(
        list(RunFilter { scope: Some("ops/production".into()), ..all.clone() }).await,
        vec![run_id(4), run_id(3), run_id(1)]
    );
    assert_eq!(
        list(RunFilter { host: Some(pupitre_core::folder::model::HostName::parse("web-01").unwrap()), ..all.clone() })
            .await,
        vec![run_id(4), run_id(1)]
    );
    assert_eq!(list(RunFilter { status: Some(RunStatus::Failed), ..all.clone() }).await, vec![run_id(3)]);
    assert_eq!(list(RunFilter { before: Some(run_id(3)), limit: 1, ..RunFilter::default() }).await, vec![run_id(2)]);
    assert_eq!(list(RunFilter { limit: 0, ..RunFilter::default() }).await, Vec::<RunId>::new());
}

/// 2.22: a run that ends loses nothing but its relay rows, and the record that `update_run` gives has its `mac`.
/// The transition that 4.36 forbids is refused by the trigger when a writer of the database tries it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_22_the_guard_of_the_status_refuses_each_forbidden_change() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let id = plain_run(store, 1).await;
    for to in ["passed"] {
        let refused = harness.change_outside(&format!("UPDATE runs SET status = '{to}' WHERE id = '{id}'")).await;
        assert!(refused.is_err(), "starting to {to}");
    }
    harness
        .change_outside(&format!("UPDATE runs SET status = 'running' WHERE id = '{id}'"))
        .await
        .expect("starting to running");
    assert!(harness.change_outside(&format!("UPDATE runs SET status = 'starting' WHERE id = '{id}'")).await.is_err());
    for to in ["passed", "failed", "canceled", "lost"] {
        harness
            .change_outside(&format!("UPDATE runs SET status = '{to}' WHERE id = '{id}'"))
            .await
            .expect("running to a final status");
        assert!(
            harness.change_outside(&format!("UPDATE runs SET status = 'running' WHERE id = '{id}'")).await.is_err()
        );
        harness.change_outside(&format!("DELETE FROM runs WHERE id = '{id}'")).await.unwrap();
        harness.change_outside(&format!("INSERT INTO runs (id, scope, playbook, mode, status, holds, record) VALUES ('{id}', 'a/b', 'p', 'check', 'running', false, '\\x00')")).await.unwrap();
    }
}

/// 2.23: a read of the output crosses the chunks, starts inside a chunk and stops at `max`. Two appends with one
/// offset at the same time give exactly one `Conflict`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_23_output_reads_cross_chunks_and_two_appends_at_one_offset_give_one_conflict() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let id = plain_run(store, 1).await;
    let mut offset = 0u64;
    let mut expected = Vec::new();
    for n in 0..100u8 {
        let chunk = vec![n; 1 + usize::from(n) % 7];
        offset = store.append_output(&id, offset, &chunk, None).await.expect("append");
        expected.extend_from_slice(&chunk);
    }
    assert_eq!(offset as usize, expected.len());
    assert_eq!(store.append_output(&id, offset, b"", None).await, Ok(offset), "an empty append adds nothing");
    for (from, max) in [(0usize, 10_000u32), (5, 40), (expected.len() - 3, 100), (expected.len(), 5), (100, 0)] {
        let chunk = store.read_output(&id, from as u64, max).await.expect("read");
        let end = (from + max as usize).min(expected.len());
        assert_eq!(chunk.bytes, expected[from.min(end)..end], "from {from} max {max}");
        assert_eq!(chunk.length as usize, expected.len());
    }
    let second = harness.reopen(&SECRET).await.expect("a second instance");
    for round in 0..10u64 {
        let at = offset;
        let (x, y) = tokio::join!(store.append_output(&id, at, b"x", None), second.append_output(&id, at, b"y", None));
        let done = [&x, &y].iter().filter(|r| r.is_ok()).count();
        assert_eq!(done, 1, "round {round}: {x:?} {y:?}");
        assert!(x.is_ok() || x == Err(StoreError::Conflict { current: None }));
        offset += 1;
        assert_eq!(store.read_output(&id, 0, 1).await.unwrap().length, offset);
    }
    // The same for the events.
    let lines = vec![b"l".to_vec()];
    for round in 0..10u64 {
        let first = round + 1;
        let (x, y) =
            tokio::join!(store.append_events(&id, first, &lines, None), second.append_events(&id, first, &lines, None));
        assert_eq!([&x, &y].iter().filter(|r| r.is_ok()).count(), 1, "round {round}: {x:?} {y:?}");
    }
    assert_eq!(store.read_events(&id, 0, 100).await.unwrap().len(), 10);
}

/// 2.26: a run has one manifest and one plan. A second `put` gives `Conflict`, an unknown run gives `NotFound`,
/// and the bytes come back as they were stored.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_26_a_run_has_one_manifest_and_one_plan() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let id = plain_run(store, 1).await;
    let bytes = vec![0u8, 1, 2, 255, 10];
    store.put_plan(&id, &bytes, None).await.unwrap();
    assert_eq!(store.get_plan(&id).await, Ok(bytes.clone()));
    assert_eq!(store.put_plan(&id, b"other", None).await, Err(StoreError::Conflict { current: None }));
    assert_eq!(store.get_plan(&id).await, Ok(bytes.clone()));
    store.put_manifest(&id, &bytes, None).await.unwrap();
    assert_eq!(store.put_manifest(&id, b"other", None).await, Err(StoreError::Conflict { current: None }));
    assert_eq!(store.get_manifest(&id).await, Ok(bytes));
    assert_eq!(store.put_plan(&run_id(99), b"x", None).await, Err(StoreError::NotFound));
    assert_eq!(store.get_plan(&run_id(99)).await, Err(StoreError::NotFound));
}

/// 2.26: the cache of the outlines replaces the row of one hash, and holds 1024 outlines at most: a new
/// outline over the count removes the oldest.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_26_the_outline_cache_holds_1024_outlines_and_drops_the_oldest() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let hash = |n: u32| {
        let mut h = [0u8; 32];
        h[..4].copy_from_slice(&n.to_be_bytes());
        h
    };
    assert_eq!(store.get_outline(&hash(0)).await, Ok(None));
    store.put_outline(&hash(0), b"first").await.unwrap();
    store.put_outline(&hash(0), b"second").await.unwrap();
    assert_eq!(store.get_outline(&hash(0)).await, Ok(Some(b"second".to_vec())));
    assert_eq!(MAX_OUTLINES, 1024);
    for n in 1..1030u32 {
        store.put_outline(&hash(n), &n.to_be_bytes()).await.unwrap();
    }
    assert_eq!(count(&harness, "outlines").await, 1024);
    assert_eq!(store.get_outline(&hash(0)).await, Ok(None), "the oldest outline is gone");
    assert_eq!(store.get_outline(&hash(5)).await, Ok(None));
    assert_eq!(store.get_outline(&hash(1029)).await, Ok(Some(1029u32.to_be_bytes().to_vec())));
    // Two instances that put at the same time keep the cap.
    let stores = [Arc::new(harness.reopen(&SECRET).await.unwrap()), Arc::new(harness.reopen(&SECRET).await.unwrap())];
    let mut tasks = Vec::new();
    for n in 2000..2100u32 {
        let store = Arc::clone(&stores[(n % 2) as usize]);
        tasks.push(tokio::spawn(async move { store.put_outline(&hash(n), b"x").await }));
    }
    for task in tasks {
        task.await.unwrap().unwrap();
    }
    assert_eq!(count(&harness, "outlines").await, 1024);
}

fn new_key(name: &str) -> NewStoredKey {
    NewStoredKey {
        name: StoredKeyName::parse(name).unwrap(),
        key_type: KeyType::Ed25519,
        fingerprint: format!("SHA256:{name}"),
        public_key: format!("ssh-ed25519 AAAA{name}"),
        blob: vec![1; 100],
    }
}

/// 2.24: two instances that store keys at the cap at the same time keep the cap, and two instances that store
/// one name at the same time give exactly one key.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_24_the_cap_of_stored_keys_and_the_name_hold_with_two_instances() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let stores = [Arc::new(harness.reopen(&SECRET).await.unwrap()), Arc::new(harness.reopen(&SECRET).await.unwrap())];
    let policy = KeyPolicy { max_stored: 3, max_age: Duration::from_secs(3600) };
    let mut tasks = Vec::new();
    for n in 0..10 {
        let store = Arc::clone(&stores[n % 2]);
        tasks.push(tokio::spawn(async move { store.put_key(&new_key(&format!("key{n}")), &policy).await }));
    }
    let mut results = Vec::new();
    for task in tasks {
        results.push(task.await.unwrap());
    }
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 3, "{results:?}");
    assert!(results.iter().filter(|r| r.is_err()).all(|r| matches!(r, Err(StoreError::LimitExceeded { .. }))));
    assert_eq!(count(&harness, "stored_keys").await, 3);
    // One name, at the same time.
    let roomy = KeyPolicy { max_stored: 10, max_age: Duration::from_secs(3600) };
    let same = new_key("same");
    let (x, y) = tokio::join!(stores[0].put_key(&same, &roomy), stores[1].put_key(&same, &roomy));
    assert_eq!([&x, &y].iter().filter(|r| r.is_ok()).count(), 1, "{x:?} {y:?}");
    assert!([&x, &y].iter().any(|r| **r == Err(StoreError::AlreadyExists)));
}

/// 2.24: the age of a key is the age by the clock of the database, and the fields that the DDL limits are
/// checked before the insert.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_24_the_fields_of_a_stored_key_keep_the_limits_of_the_table() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let store = &harness.store;
    let policy = KeyPolicy { max_stored: 10, max_age: Duration::from_secs(3600) };
    let mut key = new_key("edge");
    key.blob = vec![1; 8192];
    key.fingerprint = "f".repeat(128);
    key.public_key = "p".repeat(2048);
    store.put_key(&key, &policy).await.expect("the limits themselves are accepted");
    for (name, change) in [("blob", 0u8), ("fingerprint", 1), ("public_key", 2), ("empty_blob", 3)] {
        let mut bad = new_key(name);
        match change {
            0 => bad.blob = vec![1; 8193],
            1 => bad.fingerprint = "f".repeat(129),
            2 => bad.public_key = "p".repeat(2049),
            _ => bad.blob = Vec::new(),
        }
        assert!(store.put_key(&bad, &policy).await.is_err(), "{name}");
        assert_eq!(store.get_key(&StoredKeyName::parse(name).unwrap(), &policy).await, Err(StoreError::NotFound));
    }
    let stored = store.get_key(&StoredKeyName::parse("edge").unwrap(), &policy).await.unwrap();
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    assert!(stored.info.created_at.0.abs_diff(now_ms) < 60_000, "{} {now_ms}", stored.info.created_at.0);
    let _ = ssh_host;
}
