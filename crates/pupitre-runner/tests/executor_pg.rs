// SPDX-License-Identifier: MIT OR Apache-2.0
//! The runner nodes on the profile `postgres` (4.7, 4.32, 2.21): two executors on one database, the move of
//! the lease, the fence and the log events of the rows with a wrong MAC. The tests need a database: run them
//! with `tests/ci/store-pg.sh` (package `pupitre-runner`, test `executor_pg`).

mod executor_support;

use std::sync::Arc;
use std::time::Duration;

use executor_support::*;
use pupitre_core::log_event::LogEvent;
use pupitre_core::run::{RunReason, RunStatus};
use pupitre_runner::process::StopSignal;
use pupitre_store::conformance::harness::{FileHarness, Profile, RunHarness, SECRET};
use pupitre_store::store::{AnyRunStore, RunStore};
use pupitre_store::types::SignRequestRow;

const TTL: Duration = Duration::from_secs(3);

struct Pair {
    dir: tempfile::TempDir,
    harness: RunHarness,
    a: Node,
    b: Node,
}

async fn pair() -> Pair {
    let dir = tempfile::tempdir().unwrap();
    let harness = RunHarness::open(Profile::Postgres).await;
    let files = Arc::new(FileHarness::open(Profile::Volume).await.store);
    let mut nodes = Vec::new();
    for name in ["a", "b"] {
        let runs = Arc::new(harness.reopen(&SECRET).await.unwrap());
        nodes.push(Node::new(&dir.path().join(name), runs, files.clone(), Some(TTL)));
    }
    let b = nodes.pop().unwrap();
    let a = nodes.pop().unwrap();
    Pair { dir, harness, a, b }
}

fn lease_generation(log: &[LogEvent]) -> Vec<u64> {
    log.iter()
        .filter_map(|e| match e {
            LogEvent::RunnerLeaseTaken { generation } => Some(*generation),
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p4_7_one_node_holds_the_lease_and_the_other_serves_nothing_until_the_first_stops() {
    let mut p = pair().await;
    p.a.start().await;
    p.b.start().await;
    assert_eq!(lease_generation(&p.a.log()), [1]);
    assert!(lease_generation(&p.b.log()).is_empty(), "the second node does not get the lease");
    let first = create_run(p.a.runs(), 1, None).await;
    p.a.wake.wake();
    p.a.wait_status(&first.id, RunStatus::Passed).await;
    assert_eq!(p.a.run(&first.id).await.node.as_deref(), Some(p.a.node_id().as_str()));
    assert!(p.b.steps().is_empty(), "the node without the lease starts nothing");
    // The first node stops: it gives the lease back. The generation never goes back (2.21).
    p.a.stop().await;
    let second = create_run(p.b.runs(), 2, None).await;
    p.b.wait_status(&second.id, RunStatus::Passed).await;
    assert_eq!(lease_generation(&p.b.log()), [2], "the new term has a greater generation");
    assert_eq!(p.b.run(&second.id).await.node.as_deref(), Some(p.b.node_id().as_str()));
    p.b.stop().await;
    drop(p.dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p4_32_the_lease_moves_the_old_node_stops_its_child_and_the_new_node_ends_the_run_lost() {
    let mut p = pair().await;
    p.a.process.push(Script::runs());
    p.a.start().await;
    let run = create_run(p.a.runs(), 1, None).await;
    p.a.wake.wake();
    p.a.wait_status(&run.id, RunStatus::Running).await;
    p.b.start().await;
    assert!(lease_generation(&p.b.log()).is_empty());
    // The lease of the first node passes its end time (a pause of the process).
    p.harness.advance(TTL * 2).await;
    until("the second node takes the lease", || async { !lease_generation(&p.b.log()).is_empty() }).await;
    // The second node holds the run of the first one until the grace of 4.32 ends.
    assert_eq!(p.b.run(&run.id).await.status, RunStatus::Running);
    // The first node learns that it lost the lease at its next renew, and it stops its child.
    until("the first node stops its child", || async {
        p.a.process.signals().iter().any(|(_, s)| *s == StopSignal::Term)
    })
    .await;
    until("the first node logs the loss", || async { is_event(&p.a.log(), "runner.lease_lost") }).await;
    let done = p.b.wait_status(&run.id, RunStatus::Lost).await;
    assert_eq!(done.reason, Some(RunReason::NodeChanged));
    // The old node wrote no end of its own: the reason is the one of the new node.
    assert_eq!(done.exit_code, None);
    p.a.stop().await;
    p.b.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_25_the_loop_writes_one_log_event_for_each_row_with_a_wrong_mac() {
    let mut p = pair().await;
    p.a.start().await;
    let run = create_run(p.a.runs(), 1, None).await;
    p.a.process.push(Script::runs());
    p.a.wake.wake();
    p.a.wait_status(&run.id, RunStatus::Running).await;
    let row = |n: u64| SignRequestRow { n, host_index: 0, data: vec![1, 2, 3] };
    for n in [1, 2] {
        p.a.runs().put_sign_request(&run.id, &row(n), Duration::from_secs(30), None).await.unwrap();
    }
    p.harness.change_outside("UPDATE sign_requests SET mac = decode(repeat('01', 32), 'hex')").await.unwrap();
    // The relay of the node reads the rows: the store deletes each wrong row and notes it.
    assert_eq!(p.a.runs().next_sign_request(&run.id, 0).await, Ok(None));
    until("one event for each row", || async { count_events(&p.a.log(), "relay.mac_refused") == 2 }).await;
    let refused: Vec<(u64, String)> =
        p.a.log()
            .iter()
            .filter_map(|e| match e {
                LogEvent::RelayMacRefused { run, n } => Some((*n, run.to_string())),
                _ => None,
            })
            .collect();
    assert_eq!(refused, [(1, run.id.to_string()), (2, run.id.to_string())]);
    // The seal key row with a wrong MAC gives the event `lease.seal_key_refused`.
    p.harness.change_outside("UPDATE leases SET seal_key_id = 'forged'").await.unwrap();
    let AnyRunStore::Postgres(store) = p.a.runs() else { panic!("PostgreSQL") };
    assert_eq!(store.read_seal_key().await, Ok(None));
    until("the seal key event", || async { is_event(&p.a.log(), "lease.seal_key_refused") }).await;
    p.a.stop().await;
}

/// 2.25: the loop of the runner node deletes the sealed inputs that are past `expires_at`, at each poll period. A run
/// that no node takes has its row deleted too. The node of the test has no lease: another holder has it, so the node claims no
/// run, and the only way that the row goes is the purge of the loop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_25_the_loop_deletes_the_sealed_inputs_that_are_past_their_end_time() {
    use pupitre_store::types::{LeaseOutcome, SealKey};
    let mut p = pair().await;
    let seal = SealKey { key_id: "f".repeat(64), public_key: [9; 32] };
    let outcome = p.harness.store.acquire_lease("another-node", Duration::from_secs(36_000), &seal).await.unwrap();
    assert!(matches!(outcome, LeaseOutcome::Acquired { .. }), "{outcome:?}");
    p.a.start().await;
    let run = create_run_with(p.a.runs(), 1, Some(b"vault-password"), |_| {}).await;
    let no_rows = "DO $$ BEGIN IF EXISTS (SELECT 1 FROM run_inputs) THEN RAISE EXCEPTION 'a row stays'; END IF; END $$";
    assert!(p.harness.change_outside(no_rows).await.is_err(), "the row of the run is in the table");
    // The rows are past `expires_at`: the harness has the bound of 120 s.
    p.harness.advance(Duration::from_secs(121)).await;
    let mut gone = false;
    for _ in 0..200 {
        if p.harness.change_outside(no_rows).await.is_ok() {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(gone, "the loop did not delete the expired row");
    assert_eq!(p.a.run(&run.id).await.status, RunStatus::Starting, "the node with no lease claimed nothing");
    p.a.stop().await;
}

/// 4.7: a store that stops answering ends the term of the node, and the supervisor stops its child. The node does not
/// wait for a store that never answers: its last good renew is older than `runner.lease_ttl` after `TTL`, the term ends
/// after `TTL` plus one third of it for the period of the renew, and the child gets TERM at once after that. The bound of
/// the test is 4/3 `TTL`, one period of the poll and one second for the scheduler. Before the fix, the call of the
/// supervisor started again for ever and the child ran on without a lease.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p4_7_a_store_that_stops_answering_stops_the_child_within_four_thirds_of_the_lease_time_and_one_poll() {
    let mut p = pair().await;
    p.a.process.push(Script::runs());
    p.a.start().await;
    let run = create_run(p.a.runs(), 1, None).await;
    p.a.wake.wake();
    p.a.wait_status(&run.id, RunStatus::Running).await;
    // The store stops answering: an administrator holds a lock on each table of the store, in one open transaction.
    let db = p.harness.database().expect("a PostgreSQL harness has a database");
    let admin = db.admin_session().await;
    admin
        .batch_execute(
            "BEGIN; DO $$ DECLARE t text; BEGIN \
               FOR t IN SELECT format('%I.%I', schemaname, tablename) FROM pg_tables WHERE schemaname = 'pupitre' LOOP \
                 EXECUTE 'LOCK TABLE ' || t || ' IN ACCESS EXCLUSIVE MODE'; \
               END LOOP; END $$",
        )
        .await
        .expect("the lock of the tables");
    let locked_at = std::time::Instant::now();
    let poll = options(&p.a.root, p.a.sink.clone()).timing.poll;
    let bound = TTL * 4 / 3 + poll + Duration::from_secs(1);
    until("the child of the first node gets TERM", || async {
        p.a.process.signals().iter().any(|(_, s)| *s == StopSignal::Term)
    })
    .await;
    let took = locked_at.elapsed();
    assert!(took <= bound, "the child stopped after {took:?}, the bound is {bound:?}");
    assert!(is_event(&p.a.log(), "runner.lease_lost"), "the node logs the loss of the lease");
    admin.batch_execute("ROLLBACK").await.expect("the lock ends");
    p.a.stop().await;
    p.b.stop().await;
    drop(p.dir);
}
