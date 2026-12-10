// SPDX-License-Identifier: MIT OR Apache-2.0
//! The suite `RunStore` of 2.31: one function for each property. Each function takes the harness of one
//! profile. The functions here cover the runs, the host holds, the cap, the output, the prune, the Stop
//! requests, the lease, the fence, the key and the MAC. The sealed inputs, the sign requests and the
//! stored keys are in `run_store_relay.rs` and `run_store_keys.rs`. The functions here call them.

use std::time::Duration;

use pupitre_core::ids::RunId;
use pupitre_core::run::{RunRecord, RunStatus};

use super::harness::{Profile, RunHarness, SECRET, holds, local_host, run_id, run_record, run_record_in, ssh_host};
use crate::mac::{DerivedKeys, SecretKey};
use crate::postgres::RejectedRow;
use crate::store::{AnyRunStore, RunStore};
use crate::types::{Fence, HostBusy, LeaseOutcome, RunFilter, SealKey, SignReply, StoreError};

/// The cap that the properties give to `Holds` when they test something else.
const MAX_PARALLEL: u32 = 100;

fn keys() -> DerivedKeys {
    DerivedKeys::derive(&SecretKey::from_bytes(SECRET))
}

/// Create a run with no hold on the hosts of its record.
async fn create_plain(store: &AnyRunStore, record: &RunRecord) {
    let hosts = record.hosts.iter().map(|h| local_host(h.as_str())).collect();
    store.create_run(record, &holds(false, hosts, MAX_PARALLEL), None).await.expect("the run is created");
}

/// Move a run from `from` to `to` with `update_run`.
async fn move_run(store: &AnyRunStore, record: &RunRecord, from: RunStatus, to: RunStatus) -> RunRecord {
    let mut next = store.get_run(&record.id).await.expect("the run exists");
    next.status = to;
    store.update_run(from, &next, None).await.expect("the status change is permitted")
}

/// `update_run` with a stored status that is not the expected one gives `Conflict`. A transition that 4.36 forbids is refused, also by an outside `UPDATE`.
pub async fn update_run_wrong_status_conflicts_and_forbidden_transition_refused(harness: &RunHarness) {
    let store = &harness.store;
    let record = run_record(1, &["web-01"]);
    create_plain(store, &record).await;
    // The stored status is `starting`: an update that expects `running` gives `Conflict`.
    let mut running = record.clone();
    running.status = RunStatus::Running;
    assert_eq!(store.update_run(RunStatus::Running, &running, None).await, Err(StoreError::Conflict { current: None }));
    // A change that 4.36 does not permit gives `BadTransition`.
    let mut passed = record.clone();
    passed.status = RunStatus::Passed;
    assert_eq!(
        store.update_run(RunStatus::Starting, &passed, None).await,
        Err(StoreError::BadTransition { from: RunStatus::Starting, to: RunStatus::Passed })
    );
    assert_eq!(store.get_run(&record.id).await.expect("the run exists").status, RunStatus::Starting);
    // A permitted change works and gives the stored record.
    let stored = store.update_run(RunStatus::Starting, &running, None).await.expect("starting to running");
    assert_eq!(stored.status, RunStatus::Running);
    let done = move_run(store, &record, RunStatus::Running, RunStatus::Passed).await;
    assert_eq!(done.status, RunStatus::Passed);
    // A run that ended keeps its status.
    assert_eq!(
        store.update_run(RunStatus::Passed, &running, None).await,
        Err(StoreError::BadTransition { from: RunStatus::Passed, to: RunStatus::Running })
    );
    // The same refusal holds for a person who writes the column outside the store.
    let id = record.id;
    let refused = harness.change_outside(&format!("UPDATE runs SET status = 'running' WHERE id = '{id}'")).await;
    assert!(refused.is_err(), "an outside UPDATE of a final status is refused");
    assert_eq!(store.get_run(&id).await.expect("the run exists").status, RunStatus::Passed);
    // An unknown run gives `NotFound`.
    let other = run_record(9, &["web-01"]);
    assert_eq!(store.update_run(RunStatus::Starting, &other, None).await, Err(StoreError::NotFound));
    node_is_written_one_time(harness).await;
    final_status_and_immutable_part_never_change(harness).await;
    the_store_gives_its_time(harness).await;
}

/// `now` gives the time of the store to the millisecond: the clock of the database or of the process. The test machine has
/// one clock, so the two agree within one minute.
async fn the_store_gives_its_time(harness: &RunHarness) {
    let store_time = harness.store.now().await.expect("the store gives its time");
    let own = pupitre_core::time::UtcMillis::now();
    assert!(store_time.since(own).max(own.since(store_time)) < 60_000, "{store_time} and {own}");
}

/// `update_run` gives `Conflict` when the stored record has a `node` and the new state has another `node` or none (2.22).
/// So a Stop that read the run before the claim, and that writes the state `canceled` with no node, fails after the claim.
async fn node_is_written_one_time(harness: &RunHarness) {
    let store = &harness.store;
    let record = run_record(21, &["web-21"]);
    create_plain(store, &record).await;
    let before_claim = store.get_run(&record.id).await.expect("the run exists");
    // The claim: the first write of the node, with no node stored.
    let mut claimed = before_claim.clone();
    claimed.node = Some("node-a".to_string());
    store.update_run(RunStatus::Starting, &claimed, None).await.expect("the claim writes the node");
    // The Stop writes the record that it read before the claim: no node.
    let mut stop = before_claim.clone();
    stop.status = RunStatus::Canceled;
    assert_eq!(store.update_run(RunStatus::Starting, &stop, None).await, Err(StoreError::Conflict { current: None }));
    // Another node is refused as well.
    let mut other = claimed.clone();
    other.node = Some("node-b".to_string());
    assert_eq!(store.update_run(RunStatus::Starting, &other, None).await, Err(StoreError::Conflict { current: None }));
    let kept = store.get_run(&record.id).await.expect("the run exists");
    assert_eq!((kept.status, kept.node.as_deref()), (RunStatus::Starting, Some("node-a")));
    // The same node passes: the start writes `running` with the id of the claim.
    let mut running = claimed.clone();
    running.status = RunStatus::Running;
    let stored = store.update_run(RunStatus::Starting, &running, None).await.expect("the same node is allowed");
    assert_eq!(stored.node.as_deref(), Some("node-a"));
}

/// A final status never changes, also to the same status, and the immutable part of a record never changes
/// (4.35, 4.36). The refusal is `BadTransition`, and the stored record keeps its MAC. This is a part of the property
/// `update_run_wrong_status_conflicts_and_forbidden_transition_refused`.
async fn final_status_and_immutable_part_never_change(harness: &RunHarness) {
    let store = &harness.store;
    let keys = keys();
    let record = run_record(31, &["web-31"]);
    create_plain(store, &record).await;
    move_run(store, &record, RunStatus::Starting, RunStatus::Running).await;
    let passed = move_run(store, &record, RunStatus::Running, RunStatus::Passed).await;
    // A write with the same final status and other members changes nothing.
    let mut again = passed.clone();
    again.exit_code = Some(7);
    assert_eq!(
        store.update_run(RunStatus::Passed, &again, None).await,
        Err(StoreError::BadTransition { from: RunStatus::Passed, to: RunStatus::Passed })
    );
    let stored = store.get_run(&record.id).await.expect("the run exists");
    assert_eq!(stored, passed, "the final record did not change");
    assert!(keys.is_authentic(&stored), "the final record keeps a valid MAC");
    // A change of the immutable part is refused, with the same status and with a new status. The MAC stays valid.
    let live = run_record(32, &["web-32"]);
    create_plain(store, &live).await;
    let mut same_status = store.get_run(&live.id).await.expect("the run exists");
    same_status.command.push_str(" --tags all");
    assert_eq!(
        store.update_run(RunStatus::Starting, &same_status, None).await,
        Err(StoreError::BadTransition { from: RunStatus::Starting, to: RunStatus::Starting })
    );
    let mut new_status = same_status.clone();
    new_status.status = RunStatus::Running;
    assert_eq!(
        store.update_run(RunStatus::Starting, &new_status, None).await,
        Err(StoreError::BadTransition { from: RunStatus::Starting, to: RunStatus::Running })
    );
    let stored = store.get_run(&live.id).await.expect("the run exists");
    assert_eq!((stored.status, stored.command.as_str()), (RunStatus::Starting, live.command.as_str()));
    assert!(keys.is_authentic(&stored), "the record keeps a valid MAC");
    // A change of the state members only is still permitted.
    let mut ok = stored.clone();
    ok.status = RunStatus::Running;
    let updated = store.update_run(RunStatus::Starting, &ok, None).await.expect("a state change is permitted");
    assert!(keys.is_authentic(&updated));
}

/// The check of the host holds and the insert of the run are one step. Two Applies on one host at the same time: exactly one succeeds. Two Applies with the same host under two names or two inventories conflict.
pub async fn host_hold_check_and_insert_are_one_step(harness: &RunHarness) {
    let store = &harness.store;
    let a = run_record(1, &["web-01"]);
    let b = run_record(2, &["web-01"]);
    let hosts = || vec![ssh_host("web-01", "192.0.2.10")];
    // Two Applies on one host at the same time: exactly one succeeds.
    let (hold_a, hold_b) = (holds(true, hosts(), MAX_PARALLEL), holds(true, hosts(), MAX_PARALLEL));
    let (first, second) = tokio::join!(store.create_run(&a, &hold_a, None), store.create_run(&b, &hold_b, None));
    let (winner, loser, error) = match (first, second) {
        (Ok(()), Err(e)) => (&a, &b, e),
        (Err(e), Ok(())) => (&b, &a, e),
        other => panic!("exactly one of two Applies on one host succeeds, got {other:?}"),
    };
    assert_eq!(error, StoreError::HostBusy { hosts: vec![HostBusy { host: "web-01".to_string(), run: winner.id }] });
    assert_eq!(store.get_run(&loser.id).await, Err(StoreError::NotFound), "the refused run is not inserted");
    // The same host under two names conflicts: the address key is the same.
    let alias = run_record(3, &["web-alias"]);
    let refused =
        store.create_run(&alias, &holds(true, vec![ssh_host("web-alias", "192.0.2.10")], MAX_PARALLEL), None).await;
    assert_eq!(
        refused,
        Err(StoreError::HostBusy { hosts: vec![HostBusy { host: "web-alias".to_string(), run: winner.id }] })
    );
    // The same host in two inventories conflicts: the name key is the same.
    let staging = run_record_in(4, "staging", &["web-01"]);
    let refused =
        store.create_run(&staging, &holds(true, vec![ssh_host("web-01", "192.0.2.77")], MAX_PARALLEL), None).await;
    assert_eq!(
        refused,
        Err(StoreError::HostBusy { hosts: vec![HostBusy { host: "web-01".to_string(), run: winner.id }] })
    );
    // Another host is free.
    let other = run_record(5, &["db-01"]);
    store
        .create_run(&other, &holds(true, vec![ssh_host("db-01", "192.0.2.11")], MAX_PARALLEL), None)
        .await
        .expect("db-01 is free");
    // The hosts of the winner keep their lock keys.
    let listed = store.list_run_hosts(&winner.id).await.expect("the hosts are listed");
    assert_eq!(listed, hosts());
    // A hold ends when the run leaves the statuses `starting` and `running`.
    move_run(store, winner, RunStatus::Starting, RunStatus::Failed).await;
    store
        .create_run(&alias, &holds(true, vec![ssh_host("web-alias", "192.0.2.10")], MAX_PARALLEL), None)
        .await
        .expect("the hold of the failed run ended");
}

/// A plain Check holds nothing and is never refused for a host.
pub async fn plain_check_holds_nothing(harness: &RunHarness) {
    let store = &harness.store;
    let apply = run_record(1, &["web-01"]);
    let hosts = || vec![ssh_host("web-01", "192.0.2.10")];
    store.create_run(&apply, &holds(true, hosts(), MAX_PARALLEL), None).await.expect("the Apply holds web-01");
    // A plain Check is never refused for a host, also when an Apply holds it.
    let check = run_record(2, &["web-01"]);
    store.create_run(&check, &holds(false, hosts(), MAX_PARALLEL), None).await.expect("a plain Check holds nothing");
    let second = run_record(3, &["web-01"]);
    store.create_run(&second, &holds(false, hosts(), MAX_PARALLEL), None).await.expect("a second plain Check");
    // A plain Check holds nothing: after the Apply ends, an Apply passes while the Checks still run.
    move_run(store, &apply, RunStatus::Starting, RunStatus::Canceled).await;
    let next = run_record(4, &["web-01"]);
    store.create_run(&next, &holds(true, hosts(), MAX_PARALLEL), None).await.expect("the Checks hold nothing");
    // A Check that holds (check_mode false in a task) is refused like an Apply.
    let holding = run_record(5, &["web-01"]);
    assert!(matches!(
        store.create_run(&holding, &holds(true, hosts(), MAX_PARALLEL), None).await,
        Err(StoreError::HostBusy { .. })
    ));
}

/// 4.5: `list_runs` with `holds: Some(true)` lists the live runs that hold their hosts, and not a plain Check.
/// `Some(false)` lists the other runs. This case is not one of the properties of 2.31: `held_by` of 5.10 needs it.
pub async fn list_runs_filters_by_holds(harness: &RunHarness) {
    let store = &harness.store;
    let holding = run_record(1, &["web-01"]);
    store
        .create_run(&holding, &holds(true, vec![ssh_host("web-01", "192.0.2.10")], MAX_PARALLEL), None)
        .await
        .expect("a holding Check");
    let plain = run_record(2, &["web-02"]);
    store
        .create_run(&plain, &holds(false, vec![ssh_host("web-02", "192.0.2.11")], MAX_PARALLEL), None)
        .await
        .expect("a plain Check");
    let ids = |list: Vec<RunRecord>| list.into_iter().map(|r| r.id).collect::<Vec<_>>();
    let with = |holds: Option<bool>| RunFilter { holds, limit: 10, ..RunFilter::default() };
    assert_eq!(ids(store.list_runs(&with(Some(true))).await.expect("the list")), vec![holding.id]);
    assert_eq!(ids(store.list_runs(&with(Some(false))).await.expect("the list")), vec![plain.id]);
    assert_eq!(ids(store.list_runs(&with(None)).await.expect("the list")), vec![plain.id, holding.id]);
}

/// 2.26: a second `put_outline` with one hash replaces the bytes, so the next `get_outline` gives the second
/// bytes. This case is not one of the properties of 2.31.
pub async fn put_outline_replaces_a_stale_entry(harness: &RunHarness) {
    let store = &harness.store;
    let hash = [7u8; 32];
    assert_eq!(store.get_outline(&hash).await, Ok(None));
    store.put_outline(&hash, b"first").await.expect("the first put");
    store.put_outline(&hash, b"second").await.expect("the second put");
    assert_eq!(store.get_outline(&hash).await, Ok(Some(b"second".to_vec())));
}

/// The cap `runner.max_parallel` refuses a run over the cap with `runner_busy`.
pub async fn max_parallel_refuses_with_runner_busy(harness: &RunHarness) {
    let store = &harness.store;
    let a = run_record(1, &["web-01"]);
    let b = run_record(2, &["web-02"]);
    let c = run_record(3, &["web-03"]);
    let plain = |r: &RunRecord| holds(false, r.hosts.iter().map(|h| local_host(h.as_str())).collect(), 2);
    store.create_run(&a, &plain(&a), None).await.expect("the first run fits");
    store.create_run(&b, &plain(&b), None).await.expect("the second run fits");
    // The cap covers each mode, also a plain Check.
    assert_eq!(store.create_run(&c, &plain(&c), None).await, Err(StoreError::RunnerBusy { limit: 2 }));
    assert_eq!(store.get_run(&c.id).await, Err(StoreError::NotFound));
    // A `running` run is live too. A final run frees a slot.
    move_run(store, &a, RunStatus::Starting, RunStatus::Running).await;
    assert_eq!(store.create_run(&c, &plain(&c), None).await, Err(StoreError::RunnerBusy { limit: 2 }));
    move_run(store, &a, RunStatus::Running, RunStatus::Passed).await;
    store.create_run(&c, &plain(&c), None).await.expect("a slot is free");
}

/// `append_output` and `append_events` with a wrong offset or number give `Conflict` and add nothing.
pub async fn wrong_offset_or_number_conflicts_and_adds_nothing(harness: &RunHarness) {
    let store = &harness.store;
    let record = run_record(1, &["web-01"]);
    create_plain(store, &record).await;
    let id = &record.id;
    assert_eq!(store.append_output(id, 0, b"abc", None).await, Ok(3));
    // A wrong offset gives `Conflict` with no current value, and the output stays as it is.
    assert_eq!(store.append_output(id, 0, b"zzz", None).await, Err(StoreError::Conflict { current: None }));
    assert_eq!(store.append_output(id, 5, b"zzz", None).await, Err(StoreError::Conflict { current: None }));
    let chunk = store.read_output(id, 0, 100).await.expect("the output is read");
    assert_eq!((chunk.bytes.as_slice(), chunk.length), (b"abc".as_slice(), 3));
    assert_eq!(store.append_output(id, 3, b"def", None).await, Ok(6));
    // A read starts at an offset, inside a chunk, and stops at `max`.
    let chunk = store.read_output(id, 2, 3).await.expect("the output is read");
    assert_eq!((chunk.bytes.as_slice(), chunk.length), (b"cde".as_slice(), 6));
    let chunk = store.read_output(id, 6, 10).await.expect("the output is read");
    assert_eq!((chunk.bytes.len(), chunk.length), (0, 6));
    // The events follow the same rule with the numbers.
    let lines = vec![b"one".to_vec(), b"two".to_vec()];
    assert_eq!(store.append_events(id, 1, &lines, None).await, Ok(()));
    assert_eq!(store.append_events(id, 1, &lines, None).await, Err(StoreError::Conflict { current: None }));
    assert_eq!(store.append_events(id, 5, &lines, None).await, Err(StoreError::Conflict { current: None }));
    assert_eq!(store.read_events(id, 0, 100).await.expect("events").len(), 2);
    assert_eq!(store.append_events(id, 3, &[b"three".to_vec()], None).await, Ok(()));
    let events = store.read_events(id, 1, 1).await.expect("events");
    assert_eq!((events.len(), events[0].seq, events[0].line.as_slice()), (1, 2, b"two".as_slice()));
    assert_eq!(store.read_events(id, 0, 100).await.expect("events").len(), 3);
    // The four methods give `NotFound` for a run that does not exist.
    let missing = run_id(99);
    assert_eq!(store.append_output(&missing, 0, b"x", None).await, Err(StoreError::NotFound));
    assert_eq!(store.read_output(&missing, 0, 1).await, Err(StoreError::NotFound));
    assert_eq!(store.append_events(&missing, 1, &lines, None).await, Err(StoreError::NotFound));
    assert_eq!(store.read_events(&missing, 0, 1).await, Err(StoreError::NotFound));
}

/// `prune_runs` removes the oldest final runs with their rows, and never a live run.
pub async fn prune_runs_removes_oldest_final_never_live(harness: &RunHarness) {
    let store = &harness.store;
    let mut records = Vec::new();
    for n in 1..=5u64 {
        let record = run_record(n, &["web-01"]);
        create_plain(store, &record).await;
        records.push(record);
    }
    // The rows of the first run: output, events, manifest, plan.
    let first = &records[0].id;
    store.append_output(first, 0, b"out", None).await.expect("output");
    store.append_events(first, 1, &[b"e".to_vec()], None).await.expect("events");
    store.put_manifest(first, b"{}\n", None).await.expect("manifest");
    store.put_plan(first, b"{}\n", None).await.expect("plan");
    // Runs 1 to 3 end, run 4 runs, run 5 waits.
    for record in &records[..3] {
        move_run(store, record, RunStatus::Starting, RunStatus::Failed).await;
    }
    move_run(store, &records[3], RunStatus::Starting, RunStatus::Running).await;
    // The oldest final runs above `keep` go, with their rows.
    assert_eq!(store.prune_runs(1).await, Ok(2));
    for record in &records[..2] {
        assert_eq!(store.get_run(&record.id).await, Err(StoreError::NotFound));
        assert_eq!(store.read_output(&record.id, 0, 1).await, Err(StoreError::NotFound));
        assert_eq!(store.list_run_hosts(&record.id).await, Err(StoreError::NotFound));
    }
    assert_eq!(store.get_manifest(first).await, Err(StoreError::NotFound));
    assert_eq!(store.get_plan(first).await, Err(StoreError::NotFound));
    assert_eq!(store.prune_runs(1).await, Ok(0), "a second call has nothing to remove");
    // A live run is never removed, also with `keep` 0.
    assert_eq!(store.prune_runs(0).await, Ok(1));
    assert!(store.get_run(&records[2].id).await.is_err());
    assert!(store.get_run(&records[3].id).await.is_ok());
    assert!(store.get_run(&records[4].id).await.is_ok());
    assert_eq!(store.prune_runs(0).await, Ok(0));
    let listed = store.list_runs(&RunFilter { limit: 10, ..RunFilter::default() }).await.expect("the list");
    let ids: Vec<RunId> = listed.iter().map(|r| r.id).collect();
    assert_eq!(ids, vec![records[4].id, records[3].id], "newest first");
}

/// `request_stop` marks a live run one time and gives `Conflict` for a final run. `read_stop_requests` gives only live runs with a mark.
pub async fn request_stop_marks_a_live_run_once_and_conflicts_for_a_final_run(harness: &RunHarness) {
    let store = &harness.store;
    let a = run_record(1, &["web-01"]);
    let b = run_record(2, &["web-02"]);
    let c = run_record(3, &["web-03"]);
    for record in [&a, &b, &c] {
        create_plain(store, record).await;
    }
    assert_eq!(store.read_stop_requests().await, Ok(Vec::new()));
    // A new mark gives `true`, a second mark on the same run gives `false`.
    assert_eq!(store.request_stop(&b.id).await, Ok(true));
    assert_eq!(store.request_stop(&b.id).await, Ok(false));
    move_run(store, &c, RunStatus::Starting, RunStatus::Running).await;
    assert_eq!(store.request_stop(&c.id).await, Ok(true), "a `running` run takes a mark too");
    // The list holds the live runs with a mark, in the order of the ids.
    assert_eq!(store.read_stop_requests().await, Ok(vec![b.id, c.id]));
    // A run that ends leaves the list, and a final run gives `Conflict`.
    move_run(store, &b, RunStatus::Starting, RunStatus::Canceled).await;
    assert_eq!(store.read_stop_requests().await, Ok(vec![c.id]));
    assert_eq!(store.request_stop(&b.id).await, Err(StoreError::Conflict { current: None }));
    // A run with no mark is not in the list, and an unknown run gives `NotFound`.
    assert_eq!(store.request_stop(&run_id(99)).await, Err(StoreError::NotFound));
    assert!(!store.read_stop_requests().await.expect("the list").contains(&a.id));
}

/// A release (2.21, 2.31): the holder ends its lease, then another holder acquires. The new `generation` is larger
/// than the old one, so the counter never goes back. A fence of the old holder, or of any older generation, gives
/// `Lost` and changes nothing. The caller gives the current (holder, generation) of the lease.
async fn release_then_acquire_by_another_holder(
    harness: &RunHarness,
    holder: &str,
    generation: u64,
    other: &str,
    seal: &SealKey,
) {
    let store = &harness.store;
    let ttl = Duration::from_secs(30);
    let record = run_record(90, &["web-90"]);
    create_plain(store, &record).await;
    let id = &record.id;
    let stale = Fence { holder: holder.to_string(), generation };
    assert_eq!(store.release_lease(holder, generation).await, Ok(()));
    assert_eq!(store.read_seal_key().await, Ok(None), "an ended lease gives no seal key");
    assert_eq!(
        store.renew_lease(holder, generation, ttl).await,
        Err(StoreError::Lost),
        "an ended lease is not renewed"
    );
    let LeaseOutcome::Acquired { generation: next } =
        store.acquire_lease(other, ttl, seal).await.expect("the acquire after the release")
    else {
        panic!("a released lease is given");
    };
    assert!(next > generation, "a release never takes the generation back: {next} after {generation}");
    assert_eq!(store.append_output(id, 0, b"x", Some(&stale)).await, Err(StoreError::Lost));
    assert_eq!(store.renew_lease(holder, generation, ttl).await, Err(StoreError::Lost));
    assert_eq!(store.read_output(id, 0, 10).await.expect("output").length, 0, "a stale fence changes nothing");
    let current = Fence { holder: other.to_string(), generation: next };
    assert_eq!(store.append_output(id, 0, b"x", Some(&current)).await, Ok(1));
    // A second release by the old holder does nothing.
    assert_eq!(store.release_lease(holder, generation).await, Ok(()));
    assert_eq!(store.read_seal_key().await, Ok(Some(seal.clone())));
}

/// A lease: acquire, a second acquire gives the holder, renew, the end time passes, a second holder acquires, the first renew gives `Lost`. `generation` grows at each acquire. A release, then an acquire by another holder, gives a larger `generation`.
pub async fn lease_cycle_and_generation_grows(harness: &RunHarness) {
    let store = &harness.store;
    let ttl = Duration::from_secs(30);
    let seal = SealKey { key_id: "k1".to_string(), public_key: [7; 32] };
    let LeaseOutcome::Acquired { generation: first } =
        store.acquire_lease("node-a", ttl, &seal).await.expect("the first acquire")
    else {
        panic!("a lease with no row is given");
    };
    assert_eq!(store.read_seal_key().await, Ok(Some(seal.clone())));
    assert_eq!(store.renew_lease("node-a", first, ttl).await, Ok(()));
    if harness.profile == Profile::Postgres {
        // The profile `postgres` has one holder at a time, and a lease has an end time (2.21).
        match store.acquire_lease("node-b", ttl, &seal).await.expect("a second acquire") {
            LeaseOutcome::Held { holder, remaining } => {
                assert_eq!(holder, "node-a");
                assert!(remaining > Duration::ZERO && remaining <= ttl);
            }
            other => panic!("another holder must be refused, got {other:?}"),
        }
        harness.advance(ttl + Duration::from_secs(1)).await;
        let LeaseOutcome::Acquired { generation: second } =
            store.acquire_lease("node-b", ttl, &seal).await.expect("the lease ended")
        else {
            panic!("a lease past its end time is given");
        };
        assert!(second > first);
        assert_eq!(store.renew_lease("node-a", first, ttl).await, Err(StoreError::Lost));
        release_then_acquire_by_another_holder(harness, "node-b", second, "node-a", &seal).await;
        return;
    }
    // The profile `volume` has no other holder and no end time: each acquire makes `generation` grow.
    let LeaseOutcome::Acquired { generation: second } =
        store.acquire_lease("node-a", ttl, &seal).await.expect("the same holder acquires again")
    else {
        panic!("the holder gets the lease again");
    };
    assert_eq!(second, first + 1);
    assert_eq!(store.renew_lease("node-a", first, ttl).await, Err(StoreError::Lost));
    assert_eq!(store.renew_lease("node-b", second, ttl).await, Err(StoreError::Lost));
    assert_eq!(store.renew_lease("node-a", second, ttl).await, Ok(()));
    assert_eq!(store.release_lease("node-a", first).await, Ok(()), "a release with an old generation does nothing");
    assert_eq!(store.read_seal_key().await, Ok(Some(seal.clone())));
    assert_eq!(store.release_lease("node-a", second).await, Ok(()));
    assert_eq!(store.read_seal_key().await, Ok(None));
    release_then_acquire_by_another_holder(harness, "node-a", second, "node-b", &seal).await;
}

/// A fenced write (2.21) with an old `generation` gives `Lost` and changes nothing.
pub async fn fenced_write_with_old_generation_is_lost(harness: &RunHarness) {
    let store = &harness.store;
    let ttl = Duration::from_secs(30);
    let seal = SealKey { key_id: "k1".to_string(), public_key: [7; 32] };
    let LeaseOutcome::Acquired { generation: old } =
        store.acquire_lease("node-a", ttl, &seal).await.expect("the first acquire")
    else {
        panic!("a lease with no row is given");
    };
    let record = run_record(1, &["web-01"]);
    create_plain(store, &record).await;
    let id = &record.id;
    let old_fence = Fence { holder: "node-a".to_string(), generation: old };
    let mut running = record.clone();
    running.status = RunStatus::Running;
    store.update_run(RunStatus::Starting, &running, Some(&old_fence)).await.expect("the holder writes");
    store.append_output(id, 0, b"abc", Some(&old_fence)).await.expect("the holder writes");
    // The same holder acquires again: the old `generation` is no longer the fence.
    let LeaseOutcome::Acquired { generation: current } =
        store.acquire_lease("node-a", ttl, &seal).await.expect("the second acquire")
    else {
        panic!("the holder gets the lease again");
    };
    assert!(current > old);
    let mut passed = record.clone();
    passed.status = RunStatus::Passed;
    assert_eq!(store.update_run(RunStatus::Running, &passed, Some(&old_fence)).await, Err(StoreError::Lost));
    assert_eq!(store.append_output(id, 3, b"def", Some(&old_fence)).await, Err(StoreError::Lost));
    assert_eq!(store.append_events(id, 1, &[b"e".to_vec()], Some(&old_fence)).await, Err(StoreError::Lost));
    assert_eq!(store.put_manifest(id, b"{}\n", Some(&old_fence)).await, Err(StoreError::Lost));
    assert_eq!(store.put_plan(id, b"{}\n", Some(&old_fence)).await, Err(StoreError::Lost));
    // Nothing changed.
    assert_eq!(store.get_run(id).await.expect("the run").status, RunStatus::Running);
    assert_eq!(store.read_output(id, 0, 100).await.expect("output").length, 3);
    assert!(store.read_events(id, 0, 10).await.expect("events").is_empty());
    assert_eq!(store.get_manifest(id).await, Err(StoreError::NotFound));
    assert_eq!(store.get_plan(id).await, Err(StoreError::NotFound));
    // The current `generation` writes.
    let fence = Fence { holder: "node-a".to_string(), generation: current };
    assert_eq!(store.append_output(id, 3, b"def", Some(&fence)).await, Ok(6));
    store.update_run(RunStatus::Running, &passed, Some(&fence)).await.expect("the new holder writes");
}

/// `create_run` writes the run and its inputs in one step. No reader sees the run with no inputs.
pub async fn create_run_writes_run_and_inputs_in_one_step(harness: &RunHarness) {
    super::run_store_relay::create_run_writes_run_and_inputs_in_one_step(harness).await
}

/// A row of `run_inputs` is read and deleted by the runner node. A row past `expires_at` is never read.
pub async fn inputs_are_taken_once_and_expire(harness: &RunHarness) {
    super::run_store_relay::inputs_are_taken_once_and_expire(harness).await
}

/// A row of `sign_requests` past `expires_at` is never read. The reply of a request goes to the runner node once.
pub async fn sign_request_expires_and_reply_goes_once(harness: &RunHarness) {
    super::run_store_relay::sign_request_expires_and_reply_goes_once(harness).await
}

/// A sign request row or a lease row with a wrong MAC is never given to a caller (2.21, 2.25). The store deletes a
/// sign request row with a wrong MAC, and notes one `relay.mac_refused` for each deleted row (6.30). A reply to such
/// a row gives `NotFound`, and the runner node reads no reply for it.
///
/// The profile `postgres` has the rows. The profile `volume` keeps the lease and the relay in the memory of the
/// process, where no other writer can reach them, so it has no MAC and the property has nothing to test there.
pub async fn wrong_mac_row_is_never_given(harness: &RunHarness) {
    if harness.profile == Profile::Volume {
        return;
    }
    let store = &harness.store;
    let AnyRunStore::Postgres(pg) = store else {
        unreachable!("a PostgreSQL harness holds a PostgreSQL store");
    };
    let ttl = Duration::from_secs(30);
    // The lease row: each field that the MAC covers, and the MAC itself.
    let seal = SealKey { key_id: "k1".to_string(), public_key: [7; 32] };
    store.acquire_lease("node-a", ttl, &seal).await.expect("the acquire");
    assert_eq!(store.read_seal_key().await, Ok(Some(seal.clone())));
    for statement in [
        "UPDATE leases SET seal_public_key = decode(repeat('08', 32), 'hex')",
        "UPDATE leases SET seal_key_id = 'k2'",
        "UPDATE leases SET generation = generation + 1",
        "UPDATE leases SET seal_key_mac = decode(repeat('00', 32), 'hex')",
    ] {
        harness.change_outside(statement).await.expect("the outside write");
        assert_eq!(store.read_seal_key().await, Ok(None), "{statement}");
        // A new acquire of the holder writes a new MAC.
        store.acquire_lease("node-a", ttl, &seal).await.expect("the acquire");
        assert_eq!(store.read_seal_key().await, Ok(Some(seal.clone())), "{statement}");
    }
    // A lease row is never deleted: the store only notes it, and a new acquire repairs it.
    let notes = pg.take_rejected_rows();
    assert!(
        !notes.is_empty()
            && notes.iter().all(|n| matches!(n, RejectedRow::LeaseSealKey { generation } if *generation > 0)),
        "{notes:?}"
    );
    // The sign request rows: the MAC covers the run, `n`, the host index and the data.
    let (run, other) = (run_record(1, &["web-01"]), run_record(2, &["web-02"]));
    create_plain(store, &run).await;
    create_plain(store, &other).await;
    let id = &run.id;
    let row = |n: u64| crate::types::SignRequestRow { n, host_index: 0, data: vec![n as u8; 40] };
    for n in 1..=5 {
        store.put_sign_request(id, &row(n), Duration::from_secs(60), None).await.expect("a request");
    }
    store.put_sign_request(&other.id, &row(1), Duration::from_secs(60), None).await.expect("a request");
    for statement in [
        format!("UPDATE sign_requests SET mac = decode(repeat('00', 32), 'hex') WHERE run_id = '{id}' AND n = 1"),
        format!("UPDATE sign_requests SET data = decode('00ff', 'hex') WHERE run_id = '{id}' AND n = 2"),
        format!("UPDATE sign_requests SET host_index = 9 WHERE run_id = '{id}' AND n = 4"),
        format!("UPDATE sign_requests SET n = 7 WHERE run_id = '{id}' AND n = 5"),
    ] {
        harness.change_outside(&statement).await.expect("the outside write");
    }
    // A row that moved to another run has a wrong MAC for that run.
    harness
        .change_outside(&format!("UPDATE sign_requests SET run_id = '{id}', n = 9 WHERE run_id = '{}'", other.id))
        .await
        .expect("the outside write");
    // The page gets the only row that is good: `n` = 3. The store deletes each row with a wrong MAC that the
    // call meets, and notes one event for each deleted row.
    let sign_rows = |run: &RunId| format!("SELECT count(*) FROM sign_requests WHERE run_id = '{run}'");
    let count = |query: String| async move {
        let session = harness.database().expect("a PostgreSQL harness").admin_session().await;
        session.query_one(&query, &[]).await.expect("the count").get::<_, i64>(0)
    };
    assert_eq!(count(sign_rows(id)).await, 6, "the rows 1 to 4 and 7, and the row that moved here as 9");
    assert_eq!(store.next_sign_request(id, 0).await, Ok(Some(row(3))));
    assert_eq!(count(sign_rows(id)).await, 4, "the rows 1 and 2 are deleted");
    assert_eq!(store.next_sign_request(id, 3).await, Ok(None), "the rows after it have a wrong MAC");
    assert_eq!(count(sign_rows(id)).await, 1, "only the good row stays");
    assert_eq!(count(sign_rows(&other.id)).await, 0, "the row of the other run moved");
    let dropped = |run: &RunId, n: u64| RejectedRow::SignRequest { run: *run, n };
    let mut notes = pg.take_rejected_rows();
    notes.sort_by_key(|note| match note {
        RejectedRow::SignRequest { n, .. } => *n,
        RejectedRow::LeaseSealKey { .. } => 0,
    });
    assert_eq!(
        notes,
        vec![dropped(id, 1), dropped(id, 2), dropped(id, 4), dropped(id, 7), dropped(id, 9)],
        "one event for each deleted row"
    );
    // A reply never goes to a row with a wrong MAC, and a reply that is in such a row is never given.
    for n in 10..=12 {
        store.put_sign_request(id, &row(n), Duration::from_secs(60), None).await.expect("a request");
    }
    harness
        .change_outside(&format!(
            "UPDATE sign_requests SET mac = decode(repeat('00', 32), 'hex') WHERE run_id = '{id}' AND n >= 10"
        ))
        .await
        .expect("the outside write");
    let reply = SignReply::Signature(vec![1; 16]);
    assert_eq!(store.put_sign_reply(id, 10, &reply).await, Err(StoreError::NotFound));
    assert_eq!(count(sign_rows(id)).await, 3, "the reply to a bad row deletes it");
    harness
        .change_outside(&format!(
            "UPDATE sign_requests SET reply = decode('01', 'hex') WHERE run_id = '{id}' AND n = 11"
        ))
        .await
        .expect("the outside write");
    assert_eq!(store.take_sign_reply(id, 11).await, Ok(None));
    assert_eq!(count(sign_rows(id)).await, 2, "the take of a bad row deletes it");
    assert_eq!(store.take_sign_reply(id, 12).await, Ok(None), "a row with no reply gives nothing");
    assert_eq!(store.next_sign_request(id, 11).await, Ok(None));
    assert_eq!(count(sign_rows(id)).await, 1, "the poll deletes the last bad row");
    let mut notes = pg.take_rejected_rows();
    notes.sort_by_key(|note| match note {
        RejectedRow::SignRequest { n, .. } => *n,
        RejectedRow::LeaseSealKey { .. } => 0,
    });
    assert_eq!(notes, vec![dropped(id, 10), dropped(id, 11), dropped(id, 12)], "one event for each deleted row");
    // A good row works as before.
    store.put_sign_reply(id, 3, &reply).await.expect("the reply of a good row");
    assert_eq!(store.take_sign_reply(id, 3).await, Ok(Some(reply)));
    assert!(pg.take_rejected_rows().is_empty(), "a good row gives no event");
}

/// A stored key is created and never replaced. A name that exists gives `already_exists`. A key over the cap gives `limit_exceeded`. A key older than the maximum age is deleted.
pub async fn stored_key_is_created_never_replaced(harness: &RunHarness) {
    super::run_store_keys::stored_key_is_created_never_replaced(harness).await
}

/// A wrong `storage.secret_key` stops the open. A store of an earlier schema stops the open.
pub async fn wrong_secret_key_or_older_schema_stops_open(harness: &RunHarness) {
    // The same key opens the store a second time.
    harness.reopen(&SECRET).await.expect("the key of the store opens it");
    // A wrong key stops the open (2.27).
    let wrong = harness.reopen(&[0x43; 32]).await.expect_err("a wrong key stops the open");
    assert_eq!(wrong, StoreError::KeyMismatch);
    assert_eq!(wrong.to_string(), "storage.secret_key does not match the key of the store");
    // A store of an earlier schema stops the open, and a store of a later schema too (2.28).
    harness.set_schema_outside(2).await.expect("the schema number changes");
    assert_eq!(
        harness.reopen(&SECRET).await.expect_err("an earlier schema"),
        StoreError::SchemaOlder { found: 2, expected: 3 }
    );
    harness.set_schema_outside(4).await.expect("the schema number changes");
    assert_eq!(
        harness.reopen(&SECRET).await.expect_err("a later schema"),
        StoreError::SchemaNewer { found: 4, expected: 3 }
    );
    harness.set_schema_outside(3).await.expect("the schema number changes");
    harness.reopen(&SECRET).await.expect("the store opens again");
}

/// The MAC of a record that a person changed outside the store is not authentic.
pub async fn record_changed_outside_the_store_is_not_authentic(harness: &RunHarness) {
    let store = &harness.store;
    let keys = keys();
    let record = run_record(1, &["web-01"]);
    create_plain(store, &record).await;
    let stored = store.get_run(&record.id).await.expect("the run");
    assert!(keys.is_authentic(&stored), "the store signs the record at the creation");
    assert_eq!(stored.mac.as_deref().map(str::len), Some(128));
    // A person changes a member of the immutable part, and keeps the `mac`.
    let mut changed = stored.clone();
    changed.command.push_str(" --tags all");
    harness.replace_record_outside(&record.id, &changed.canonical_bytes()).await.expect("the outside write");
    let read = store.get_run(&record.id).await.expect("the row still reads");
    assert_eq!(read.command, changed.command);
    assert!(!keys.is_authentic(&read), "the MAC of a record that a person changed is not authentic");
    // A write of the store never signs a state that a person wrote.
    let mut next = read.clone();
    next.status = RunStatus::Running;
    let updated = store.update_run(RunStatus::Starting, &next, None).await.expect("the update works");
    assert!(!keys.is_authentic(&updated));
    assert!(!keys.is_authentic(&store.get_run(&record.id).await.expect("the run")));
    // A record with no `mac`, or with a `mac` of another length, is not authentic.
    let other = run_record(2, &["web-02"]);
    create_plain(store, &other).await;
    let mut bare = store.get_run(&other.id).await.expect("the run");
    bare.mac = None;
    harness.replace_record_outside(&other.id, &bare.canonical_bytes()).await.expect("the outside write");
    assert!(!keys.is_authentic(&store.get_run(&other.id).await.expect("the run")));
    bare.mac = Some("ab".repeat(32));
    harness.replace_record_outside(&other.id, &bare.canonical_bytes()).await.expect("the outside write");
    assert!(!keys.is_authentic(&store.get_run(&other.id).await.expect("the run")));
    // A key that differs gives no authentic record either.
    let third = run_record(3, &["web-03"]);
    create_plain(store, &third).await;
    let stranger = DerivedKeys::derive(&SecretKey::from_bytes([0x43; 32]));
    assert!(!stranger.is_authentic(&store.get_run(&third.id).await.expect("the run")));
}

/// The names of the properties of the suite, in the order of 2.31.
pub const PROPERTIES: &[&str] = &[
    "update_run_wrong_status_conflicts_and_forbidden_transition_refused",
    "host_hold_check_and_insert_are_one_step",
    "plain_check_holds_nothing",
    "max_parallel_refuses_with_runner_busy",
    "wrong_offset_or_number_conflicts_and_adds_nothing",
    "prune_runs_removes_oldest_final_never_live",
    "request_stop_marks_a_live_run_once_and_conflicts_for_a_final_run",
    "lease_cycle_and_generation_grows",
    "fenced_write_with_old_generation_is_lost",
    "create_run_writes_run_and_inputs_in_one_step",
    "inputs_are_taken_once_and_expire",
    "sign_request_expires_and_reply_goes_once",
    "wrong_mac_row_is_never_given",
    "stored_key_is_created_never_replaced",
    "wrong_secret_key_or_older_schema_stops_open",
    "record_changed_outside_the_store_is_not_authentic",
];

/// Run each property of the suite on one harness.
pub async fn run_all(harness: &RunHarness) {
    update_run_wrong_status_conflicts_and_forbidden_transition_refused(harness).await;
    host_hold_check_and_insert_are_one_step(harness).await;
    plain_check_holds_nothing(harness).await;
    max_parallel_refuses_with_runner_busy(harness).await;
    wrong_offset_or_number_conflicts_and_adds_nothing(harness).await;
    prune_runs_removes_oldest_final_never_live(harness).await;
    request_stop_marks_a_live_run_once_and_conflicts_for_a_final_run(harness).await;
    lease_cycle_and_generation_grows(harness).await;
    fenced_write_with_old_generation_is_lost(harness).await;
    create_run_writes_run_and_inputs_in_one_step(harness).await;
    inputs_are_taken_once_and_expire(harness).await;
    sign_request_expires_and_reply_goes_once(harness).await;
    wrong_mac_row_is_never_given(harness).await;
    stored_key_is_created_never_replaced(harness).await;
    wrong_secret_key_or_older_schema_stops_open(harness).await;
    record_changed_outside_the_store_is_not_authentic(harness).await;
}
