// SPDX-License-Identifier: MIT OR Apache-2.0
//! The properties of the suite `RunStore` (2.31) for the sealed inputs, the sign requests and the poll time of
//! the relay (2.25). The suite runs them on the profile `volume`
//! and on the profile `postgres`.
//!
//! The harness moves the clock of the store with `advance`. A property uses it to pass a deadline.
//!
//! The profiles differ in one point. The profile `postgres` deletes a sealed input at `runner.input_ttl` (2.25).
//! The profile `volume` has no such key (6.12). Its memory keeps the blob until the run starts or ends (4.9).
//! The property tests the profile that its harness holds.

use std::time::Duration;

use pupitre_core::run::{RunRecord, RunStatus};

use super::harness::{Profile, RunHarness, holds, local_host, run_record, ssh_host};
use crate::store::{AnyRunStore, RunStore};
use crate::types::{HostBusy, SealedInput, SignRefusal, SignReply, SignRequestRow, StoreError};

/// The cap that the properties give to `Holds`.
const MAX_PARALLEL: u32 = 100;

/// A time that is longer than the largest `runner.input_ttl` (6.12: 1 h).
const PAST_INPUT_TTL: Duration = Duration::from_secs(3601);

fn sealed(key_id: &str, fill: u8) -> SealedInput {
    SealedInput { key_id: key_id.to_string(), sealed: vec![fill; 76] }
}

/// Create a run with no hold, with these inputs.
async fn create_with(store: &AnyRunStore, record: &RunRecord, inputs: Option<&SealedInput>) {
    let hosts = record.hosts.iter().map(|h| local_host(h.as_str())).collect();
    store.create_run(record, &holds(false, hosts, MAX_PARALLEL), inputs).await.expect("the run is created");
}

/// End a run: `starting` to `failed`.
async fn end_run(store: &AnyRunStore, record: &RunRecord) {
    let mut next = store.get_run(&record.id).await.expect("the run exists");
    next.status = RunStatus::Failed;
    store.update_run(RunStatus::Starting, &next, None).await.expect("the run ends");
}

/// Wait until the run is visible, then take its inputs at once. A reader that sees the run must see the inputs.
async fn take_when_visible(store: &AnyRunStore, record: &RunRecord) -> Option<SealedInput> {
    for _ in 0..200_000 {
        match store.get_run(&record.id).await {
            Ok(_) => return store.take_inputs(&record.id, None).await.expect("the inputs are read"),
            Err(StoreError::NotFound) => tokio::task::yield_now().await,
            Err(other) => panic!("a reader of the run got {other:?}"),
        }
    }
    panic!("the reader never saw the run");
}

/// `create_run` writes the run and its inputs in one step. No reader sees the run with no inputs.
pub async fn create_run_writes_run_and_inputs_in_one_step(harness: &RunHarness) {
    let store = &harness.store;
    // A reader that sees the run takes its inputs at once and finds them.
    let a = run_record(1, &["web-01"]);
    let blob = sealed("k1", 7);
    let hosts = vec![ssh_host("web-01", "192.0.2.10")];
    let hold = holds(true, hosts.clone(), MAX_PARALLEL);
    let (created, seen) = tokio::join!(store.create_run(&a, &hold, Some(&blob)), take_when_visible(store, &a));
    created.expect("the run is created with its inputs");
    assert_eq!(seen, Some(blob.clone()), "a run that a reader sees has its inputs");
    assert_eq!(store.take_inputs(&a.id, None).await, Ok(None), "the reader took the inputs");
    // A refused create leaves no run and no inputs.
    let b = run_record(2, &["web-01"]);
    let refused = store.create_run(&b, &holds(true, hosts, MAX_PARALLEL), Some(&sealed("k2", 8))).await;
    assert_eq!(refused, Err(StoreError::HostBusy { hosts: vec![HostBusy { host: "web-01".to_string(), run: a.id }] }));
    assert_eq!(store.get_run(&b.id).await, Err(StoreError::NotFound), "the refused run is not inserted");
    assert_eq!(store.take_inputs(&b.id, None).await, Ok(None), "the refused run has no inputs");
    // A create of a run that exists keeps the inputs that the run has.
    let c = run_record(3, &["db-01"]);
    let first = sealed("k3", 9);
    create_with(store, &c, Some(&first)).await;
    let again =
        store.create_run(&c, &holds(false, vec![local_host("db-01")], MAX_PARALLEL), Some(&sealed("k4", 1))).await;
    assert_eq!(again, Err(StoreError::AlreadyExists));
    assert_eq!(store.take_inputs(&c.id, None).await, Ok(Some(first)), "the first inputs stay");
    // A run with no inputs has none.
    let d = run_record(4, &["db-02"]);
    create_with(store, &d, None).await;
    assert_eq!(store.take_inputs(&d.id, None).await, Ok(None));
}

/// A row of `run_inputs` is read and deleted by the runner node. A row past `expires_at` is never read.
pub async fn inputs_are_taken_once_and_expire(harness: &RunHarness) {
    let store = &harness.store;
    // Taken once: the second call finds nothing.
    let a = run_record(1, &["web-01"]);
    let blob = sealed("k1", 1);
    create_with(store, &a, Some(&blob)).await;
    assert_eq!(store.take_inputs(&a.id, None).await, Ok(Some(blob)));
    assert_eq!(store.take_inputs(&a.id, None).await, Ok(None));
    // A run that the store does not hold has no inputs.
    assert_eq!(store.take_inputs(&run_record(9, &["web-09"]).id, None).await, Ok(None));
    // Deleted: the call is silent for a run that has no inputs.
    let b = run_record(2, &["web-02"]);
    create_with(store, &b, Some(&sealed("k2", 2))).await;
    assert_eq!(store.delete_inputs(&b.id, None).await, Ok(()));
    assert_eq!(store.take_inputs(&b.id, None).await, Ok(None));
    assert_eq!(store.delete_inputs(&b.id, None).await, Ok(()));
    // The end of the run deletes the inputs.
    let c = run_record(3, &["web-03"]);
    create_with(store, &c, Some(&sealed("k3", 3))).await;
    end_run(store, &c).await;
    assert_eq!(store.take_inputs(&c.id, None).await, Ok(None), "a run that ended has no inputs");
    // The time.
    let d = run_record(4, &["web-04"]);
    let kept = sealed("k4", 4);
    create_with(store, &d, Some(&kept)).await;
    // The purge: a row that is not past `expires_at` stays, and the count is 0.
    assert_eq!(store.purge_inputs().await, Ok(0));
    harness.advance(PAST_INPUT_TTL).await;
    // A row that nobody takes is deleted by the purge, with no call that names its run (2.25). The purge comes before any
    // create: a create of a run with inputs also deletes the expired rows.
    match harness.profile {
        Profile::Postgres => {
            assert_eq!(store.purge_inputs().await, Ok(1), "the row of the run 4 is past its end time");
            assert_eq!(store.take_inputs(&d.id, None).await, Ok(None), "the purge deleted the row");
        }
        // The memory keeps the blob until the run starts or ends (4.9): the purge deletes nothing.
        Profile::Volume => {
            assert_eq!(store.purge_inputs().await, Ok(0));
            assert_eq!(store.take_inputs(&d.id, None).await, Ok(Some(kept)));
        }
    }
    // A row that is not past its end time stays.
    let e = run_record(5, &["web-05"]);
    let fresh = sealed("k5", 5);
    create_with(store, &e, Some(&fresh)).await;
    assert_eq!(store.purge_inputs().await, Ok(0));
    assert_eq!(store.take_inputs(&e.id, None).await, Ok(Some(fresh)), "a row that is not past its end time stays");
}

/// A row of `sign_requests` past `expires_at` is never read. The reply of a request goes to the runner node once.
///
/// A request is open when it has no reply and is not past its deadline. `next_sign_request` gives open requests
/// only. A request keeps its slot until the runner node takes its reply, the deadline passes, or the run ends.
pub async fn sign_request_expires_and_reply_goes_once(harness: &RunHarness) {
    let store = &harness.store;
    let ttl = Duration::from_secs(60);
    let run = run_record(1, &["web-01"]);
    create_with(store, &run, None).await;
    let id = &run.id;
    let row = |n: u64| SignRequestRow { n, host_index: 0, data: vec![n as u8; 40] };
    // A run that the store does not hold has no relay.
    let unknown = run_record(9, &["web-09"]);
    assert_eq!(store.put_sign_request(&unknown.id, &row(1), ttl, None).await, Err(StoreError::NotFound));
    // The page reads the requests in the order of `n`.
    assert_eq!(store.next_sign_request(id, 0).await, Ok(None));
    store.put_sign_request(id, &row(1), ttl, None).await.expect("the first request");
    store.put_sign_request(id, &row(2), ttl, None).await.expect("the second request");
    assert_eq!(store.put_sign_request(id, &row(2), ttl, None).await, Err(StoreError::Conflict { current: None }));
    assert_eq!(store.next_sign_request(id, 0).await, Ok(Some(row(1))));
    assert_eq!(store.next_sign_request(id, 1).await, Ok(Some(row(2))));
    assert_eq!(store.next_sign_request(id, 2).await, Ok(None));
    // No reply yet: the runner node finds nothing.
    assert_eq!(store.take_sign_reply(id, 1).await, Ok(None));
    // The reply goes to the runner node one time.
    let signature = SignReply::Signature(vec![5; 64]);
    store.put_sign_reply(id, 1, &signature).await.expect("the page replies");
    assert_eq!(store.put_sign_reply(id, 1, &signature).await, Ok(()), "the same reply again changes nothing");
    assert_eq!(
        store.put_sign_reply(id, 1, &SignReply::Signature(vec![6; 64])).await,
        Err(StoreError::Conflict { current: None }),
        "another reply never replaces the first"
    );
    assert_eq!(store.next_sign_request(id, 0).await, Ok(Some(row(2))), "a request that has a reply is not open");
    assert_eq!(store.take_sign_reply(id, 1).await, Ok(Some(signature)));
    assert_eq!(store.take_sign_reply(id, 1).await, Ok(None), "the reply goes once");
    // A refusal goes the same way.
    let refusal = SignReply::Refused(SignRefusal::Replay);
    store.put_sign_reply(id, 2, &refusal).await.expect("the page refuses");
    assert_eq!(store.take_sign_reply(id, 2).await, Ok(Some(refusal)));
    assert_eq!(store.take_sign_reply(id, 2).await, Ok(None));
    // A reply for a request that does not exist is refused.
    assert_eq!(store.put_sign_reply(id, 7, &SignReply::Refused(SignRefusal::Replay)).await, Err(StoreError::NotFound));
    // A request past its deadline is never read, and its reply is never taken.
    store.put_sign_request(id, &row(3), Duration::from_secs(5), None).await.expect("a short request");
    store.put_sign_request(id, &row(4), Duration::from_secs(50), None).await.expect("a long request");
    store.put_sign_reply(id, 3, &SignReply::Signature(vec![1; 8])).await.expect("a reply before the deadline");
    harness.advance(Duration::from_secs(6)).await;
    assert_eq!(store.take_sign_reply(id, 3).await, Ok(None), "a reply of a request past its deadline is not given");
    assert_eq!(store.next_sign_request(id, 2).await, Ok(Some(row(4))), "the request past its deadline is not read");
    harness.advance(Duration::from_secs(50)).await;
    assert_eq!(store.next_sign_request(id, 0).await, Ok(None), "no request is open");
    assert_eq!(
        store.put_sign_reply(id, 4, &SignReply::Signature(vec![1; 8])).await,
        Err(StoreError::NotFound),
        "a reply to a request past its deadline is refused"
    );
    // The poll time: none before a poll, the age after.
    assert_eq!(store.read_relay_poll(id).await, Ok(None));
    store.mark_relay_poll(id).await.expect("a poll");
    let age = store.read_relay_poll(id).await.expect("the poll time").expect("a poll came");
    assert!(age < Duration::from_secs(5), "{age:?}");
    harness.advance(Duration::from_secs(30)).await;
    let later = store.read_relay_poll(id).await.expect("the poll time").expect("a poll came");
    assert!(later >= Duration::from_secs(30) && later < Duration::from_secs(40), "{later:?}");
    // The end of the run deletes the rows.
    store.put_sign_request(id, &row(5), ttl, None).await.expect("a request");
    store.put_sign_reply(id, 5, &SignReply::Signature(vec![2; 8])).await.expect("a reply");
    store.put_sign_request(id, &row(6), ttl, None).await.expect("a request");
    end_run(store, &run).await;
    assert_eq!(store.take_sign_reply(id, 5).await, Ok(None));
    assert_eq!(store.next_sign_request(id, 0).await, Ok(None));
    assert_eq!(store.read_relay_poll(id).await, Ok(None));
}
