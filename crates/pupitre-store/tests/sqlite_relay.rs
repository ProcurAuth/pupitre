// SPDX-License-Identifier: MIT OR Apache-2.0
//! The sealed inputs and the relay of the profile `volume` (2.21, 2.25, 4.9, 4.24): the suite properties, the caps of
//! the memory, the end of a run, the fence, the restart and the proof that no byte reaches the SQLite file.
#![cfg(feature = "conformance")]

use std::path::{Path, PathBuf};
use std::time::Duration;

use pupitre_core::ids::RunId;
use pupitre_core::run::{RunRecord, RunStatus};
use pupitre_store::conformance::harness::{holds, local_host, run_record};
use pupitre_store::conformance::run_store;
use pupitre_store::conformance::{Profile, RunHarness};
use pupitre_store::mac::SecretKey;
use pupitre_store::sqlite::{
    MAX_INPUT_ROWS, MAX_KEY_ID_BYTES, MAX_OPEN_SIGN_REQUESTS, MAX_SEALED_BYTES, MAX_SIGN_DATA_BYTES,
    MAX_SIGNATURE_BYTES, SqliteRunStore, SqliteSettings,
};
use pupitre_store::store::RunStore;
use pupitre_store::types::{
    Fence, Holds, LeaseOutcome, SealKey, SealedInput, SignRefusal, SignReply, SignRequestRow, StoreError,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p2_25_create_run_writes_run_and_inputs_in_one_step() {
    let harness = RunHarness::open(Profile::Volume).await;
    run_store::create_run_writes_run_and_inputs_in_one_step(&harness).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p2_25_inputs_are_taken_once_and_expire() {
    let harness = RunHarness::open(Profile::Volume).await;
    run_store::inputs_are_taken_once_and_expire(&harness).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p2_25_sign_request_expires_and_reply_goes_once() {
    let harness = RunHarness::open(Profile::Volume).await;
    run_store::sign_request_expires_and_reply_goes_once(&harness).await;
}

const SECRET: [u8; 32] = [0x31; 32];
const TTL: Duration = Duration::from_secs(60);

fn settings(path: &Path, max_bytes: u64) -> SqliteSettings {
    SqliteSettings { path: path.to_path_buf(), max_bytes, secret_key: SecretKey::from_bytes(SECRET) }
}

fn open(path: &Path) -> SqliteRunStore {
    SqliteRunStore::open(&settings(path, 1 << 40)).expect("the store opens")
}

fn new_dir() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join("state.sqlite");
    (dir, path)
}

fn plain(host: &str) -> Holds {
    holds(false, vec![local_host(host)], 10_000)
}

fn blob(fill: u8) -> SealedInput {
    SealedInput { key_id: "k1".to_string(), sealed: vec![fill; 76] }
}

fn row(n: u64) -> SignRequestRow {
    SignRequestRow { n, host_index: 0, data: vec![n as u8; 32] }
}

/// Create a live run with no hold.
async fn live(store: &SqliteRunStore, n: u64, inputs: Option<&SealedInput>) -> RunRecord {
    let record = run_record(n, &[&format!("web-{n:03}")]);
    store.create_run(&record, &plain(&format!("web-{n:03}")), inputs).await.expect("the run is created");
    record
}

async fn end(store: &SqliteRunStore, record: &RunRecord, to: RunStatus) {
    let mut next = store.get_run(&record.id).await.expect("the run");
    let from = next.status;
    next.status = to;
    store.update_run(from, &next, None).await.expect("the run ends");
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_25_the_sealed_inputs_and_the_relay_never_reach_the_sqlite_file() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let pattern = |fill: u8| vec![fill; 48];
    let inputs = SealedInput { key_id: "k-mark".to_string(), sealed: pattern(0xA1) };
    let record = live(&store, 1, Some(&inputs)).await;
    let request = SignRequestRow { n: 1, host_index: 0, data: pattern(0xB2) };
    store.put_sign_request(&record.id, &request, TTL, None).await.expect("the request");
    store.put_sign_reply(&record.id, 1, &SignReply::Signature(pattern(0xC3))).await.expect("the reply");
    // The control: a byte string that the store writes to the file is found by the same scan.
    store.append_output(&record.id, 0, &pattern(0xD4), None).await.expect("the output");
    let mut files = vec![path.clone()];
    let mut wal = path.clone().into_os_string();
    wal.push("-wal");
    files.push(PathBuf::from(wal));
    let bytes: Vec<u8> = files.iter().filter_map(|f| std::fs::read(f).ok()).flatten().collect();
    let has = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
    assert!(has(&pattern(0xD4)), "the scan finds a byte string that the store wrote");
    for fill in [0xA1, 0xB2, 0xC3] {
        assert!(!has(&pattern(fill)), "the byte 0x{fill:02X} reached the file");
    }
    assert!(!has(b"k-mark"), "the key id of the inputs reached the file");
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_25_a_restart_loses_the_inputs_and_the_relay_but_not_the_run() {
    let (_dir, path) = new_dir();
    let record;
    {
        let store = open(&path);
        record = live(&store, 1, Some(&blob(1))).await;
        store.put_sign_request(&record.id, &row(1), TTL, None).await.expect("the request");
        store.mark_relay_poll(&record.id).await.expect("the poll");
        assert_eq!(store.memory_rows(), (1, 1));
    }
    let store = open(&path);
    assert_eq!(store.get_run(&record.id).await.expect("the run stays").id, record.id);
    assert_eq!(store.take_inputs(&record.id, None).await, Ok(None));
    assert_eq!(store.next_sign_request(&record.id, 0).await, Ok(None));
    assert_eq!(store.read_relay_poll(&record.id).await, Ok(None));
    assert_eq!(store.memory_rows(), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_25_the_end_of_a_run_deletes_its_rows_and_only_its_rows() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let a = live(&store, 1, Some(&blob(1))).await;
    let b = live(&store, 2, Some(&blob(2))).await;
    for run in [&a, &b] {
        store.put_sign_request(&run.id, &row(1), TTL, None).await.expect("a request");
        store.put_sign_reply(&run.id, 1, &SignReply::Signature(vec![9; 8])).await.expect("a reply");
        store.mark_relay_poll(&run.id).await.expect("a poll");
    }
    assert_eq!(store.memory_rows(), (2, 2));
    end(&store, &a, RunStatus::Running).await; // a change to `running` ends nothing
    assert_eq!(store.memory_rows(), (2, 2));
    end(&store, &a, RunStatus::Passed).await;
    assert_eq!(store.memory_rows(), (1, 1), "the rows of the run that ended are gone");
    assert_eq!(store.take_inputs(&a.id, None).await, Ok(None));
    assert_eq!(store.take_sign_reply(&a.id, 1).await, Ok(None));
    assert_eq!(store.read_relay_poll(&a.id).await, Ok(None));
    assert_eq!(store.take_inputs(&b.id, None).await, Ok(Some(blob(2))), "the other run keeps its rows");
    assert_eq!(store.take_sign_reply(&b.id, 1).await, Ok(Some(SignReply::Signature(vec![9; 8]))));
    // A run that ended has no relay: a request gives `Conflict`, and a poll does nothing.
    assert_eq!(store.put_sign_request(&a.id, &row(2), TTL, None).await, Err(StoreError::Conflict { current: None }));
    assert_eq!(store.mark_relay_poll(&a.id).await, Ok(()));
    assert_eq!(store.read_relay_poll(&a.id).await, Ok(None));
    // A run that the store does not hold has no relay.
    let unknown = run_record(9, &["web-009"]);
    assert_eq!(store.mark_relay_poll(&unknown.id).await, Err(StoreError::NotFound));
    end(&store, &b, RunStatus::Canceled).await;
    assert_eq!(store.memory_rows(), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_25_a_run_has_at_most_the_cap_of_open_sign_requests() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let a = live(&store, 1, None).await;
    let b = live(&store, 2, None).await;
    assert_eq!(MAX_OPEN_SIGN_REQUESTS, 200, "2 x the largest value of runner.forks (100)");
    for n in 1..=MAX_OPEN_SIGN_REQUESTS as u64 {
        store.put_sign_request(&a.id, &row(n), TTL, None).await.expect("a request below the cap");
    }
    let over = store.put_sign_request(&a.id, &row(201), TTL, None).await;
    assert_eq!(over, Err(StoreError::LimitExceeded { limit: "open sign requests", max: 200 }));
    // The cap is for one run.
    store.put_sign_request(&b.id, &row(1), TTL, None).await.expect("the other run has its own cap");
    // A request that the runner node took gives room.
    store.put_sign_reply(&a.id, 1, &SignReply::Signature(vec![1; 4])).await.expect("a reply");
    assert!(store.take_sign_reply(&a.id, 1).await.expect("take").is_some());
    store.put_sign_request(&a.id, &row(201), TTL, None).await.expect("room after a take");
    // Requests past their deadline give room too.
    store.advance_clock(TTL + Duration::from_secs(1));
    store.put_sign_request(&a.id, &row(202), TTL, None).await.expect("room after the deadline");
    assert_eq!(store.next_sign_request(&a.id, 0).await, Ok(Some(row(202))), "the old requests are not read");
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_25_the_memory_inputs_have_a_cap_and_a_refused_run_leaves_nothing() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    for n in 1..=MAX_INPUT_ROWS as u64 {
        live(&store, n, Some(&blob(1))).await;
    }
    let extra = run_record(MAX_INPUT_ROWS as u64 + 1, &["web-extra"]);
    let refused = store.create_run(&extra, &plain("web-extra"), Some(&blob(2))).await;
    assert!(matches!(refused, Err(StoreError::LimitExceeded { max: 128, .. })), "{refused:?}");
    assert_eq!(store.get_run(&extra.id).await, Err(StoreError::NotFound), "the refused run is not inserted");
    // A run with no inputs is not refused by this cap.
    live(&store, 500, None).await;
    // A run that ends gives its place back.
    let first = run_record(1, &["web-001"]);
    end(&store, &first, RunStatus::Failed).await;
    store.create_run(&extra, &plain("web-extra"), Some(&blob(2))).await.expect("a place is free");
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_25_a_create_that_fails_in_the_file_takes_its_inputs_out_of_the_memory() {
    let (_dir, path) = new_dir();
    // A file that cannot grow: `create_run` gives `store_over_limit` (2.18).
    let store = SqliteRunStore::open(&settings(&path, 1)).expect("the store opens");
    let record = run_record(1, &["web-01"]);
    let answer = store.create_run(&record, &plain("web-01"), Some(&blob(1))).await;
    assert_eq!(answer, Err(StoreError::StoreOverLimit));
    assert_eq!(store.memory_rows(), (0, 0));
    assert_eq!(store.take_inputs(&record.id, None).await, Ok(None));
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_25_the_sizes_of_the_memory_rows_have_caps() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    // The blob and the key id of the sealed inputs.
    let big = SealedInput { key_id: "k".to_string(), sealed: vec![1; MAX_SEALED_BYTES + 1] };
    let record = run_record(1, &["web-01"]);
    let refused = store.create_run(&record, &plain("web-01"), Some(&big)).await;
    assert_eq!(refused, Err(StoreError::LimitExceeded { limit: "sealed input bytes", max: 8192 }));
    let long_id = SealedInput { key_id: "k".repeat(MAX_KEY_ID_BYTES + 1), sealed: vec![1; 8] };
    assert!(matches!(
        store.create_run(&record, &plain("web-01"), Some(&long_id)).await,
        Err(StoreError::LimitExceeded { max: 64, .. })
    ));
    for bad in [
        SealedInput { key_id: "k".to_string(), sealed: Vec::new() },
        SealedInput { key_id: String::new(), sealed: vec![1] },
    ] {
        assert!(matches!(store.create_run(&record, &plain("web-01"), Some(&bad)).await, Err(StoreError::Corrupt(_))));
    }
    assert_eq!(store.get_run(&record.id).await, Err(StoreError::NotFound), "a refused run is not inserted");
    let edge = SealedInput { key_id: "k".repeat(MAX_KEY_ID_BYTES), sealed: vec![1; MAX_SEALED_BYTES] };
    store.create_run(&record, &plain("web-01"), Some(&edge)).await.expect("a blob at the caps");
    assert_eq!(store.take_inputs(&record.id, None).await, Ok(Some(edge)));
    // The data of a sign request and the signature of a reply.
    let id = &record.id;
    let data = SignRequestRow { n: 1, host_index: 0, data: vec![0; MAX_SIGN_DATA_BYTES + 1] };
    assert!(matches!(store.put_sign_request(id, &data, TTL, None).await, Err(StoreError::LimitExceeded { .. })));
    let data = SignRequestRow { n: 1, host_index: 0, data: vec![0; MAX_SIGN_DATA_BYTES] };
    store.put_sign_request(id, &data, TTL, None).await.expect("data at the cap");
    let big_sig = SignReply::Signature(vec![1; MAX_SIGNATURE_BYTES + 1]);
    assert!(matches!(store.put_sign_reply(id, 1, &big_sig).await, Err(StoreError::LimitExceeded { max: 4096, .. })));
    assert!(matches!(
        store.put_sign_reply(id, 1, &SignReply::Signature(Vec::new())).await,
        Err(StoreError::Corrupt(_))
    ));
    let edge_sig = SignReply::Signature(vec![1; MAX_SIGNATURE_BYTES]);
    store.put_sign_reply(id, 1, &edge_sig).await.expect("a signature at the cap");
    assert_eq!(store.take_sign_reply(id, 1).await, Ok(Some(edge_sig)));
}

async fn lease(store: &SqliteRunStore, holder: &str) -> Fence {
    let seal = SealKey { key_id: "k1".to_string(), public_key: [7; 32] };
    match store.acquire_lease(holder, Duration::from_secs(30), &seal).await.expect("acquire") {
        LeaseOutcome::Acquired { generation } => Fence { holder: holder.to_string(), generation },
        other => panic!("the profile volume always gives the lease, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_21_the_fenced_calls_of_the_relay_give_lost_with_an_old_generation_and_change_nothing() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let old = lease(&store, "node-a").await;
    let record = live(&store, 1, Some(&blob(1))).await;
    let id = &record.id;
    let current = lease(&store, "node-a").await;
    assert!(current.generation > old.generation);
    assert_eq!(store.take_inputs(id, Some(&old)).await, Err(StoreError::Lost));
    assert_eq!(store.delete_inputs(id, Some(&old)).await, Err(StoreError::Lost));
    assert_eq!(store.put_sign_request(id, &row(1), TTL, Some(&old)).await, Err(StoreError::Lost));
    assert_eq!(store.memory_rows(), (1, 0), "a refused call changes nothing");
    store.put_sign_request(id, &row(1), TTL, Some(&current)).await.expect("the current generation writes");
    assert_eq!(store.take_inputs(id, Some(&current)).await, Ok(Some(blob(1))));
    // A fence of another holder gives `Lost` as well.
    let stranger = Fence { holder: "node-b".to_string(), generation: current.generation };
    assert_eq!(store.delete_inputs(id, Some(&stranger)).await, Err(StoreError::Lost));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p2_25_the_inputs_and_the_reply_go_to_exactly_one_of_many_calls() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let record = live(&store, 1, Some(&blob(5))).await;
    store.put_sign_request(&record.id, &row(1), TTL, None).await.expect("the request");
    store.put_sign_reply(&record.id, 1, &SignReply::Refused(SignRefusal::CapReached)).await.expect("the reply");
    let mut inputs = Vec::new();
    let mut replies = Vec::new();
    for _ in 0..8 {
        let (a, b, id): (SqliteRunStore, SqliteRunStore, RunId) = (store.clone(), store.clone(), record.id);
        inputs.push(tokio::spawn(async move { a.take_inputs(&id, None).await }));
        replies.push(tokio::spawn(async move { b.take_sign_reply(&id, 1).await }));
    }
    let mut got_inputs = 0;
    for task in inputs {
        if task.await.expect("task").expect("answer").is_some() {
            got_inputs += 1;
        }
    }
    let mut got_replies = 0;
    for task in replies {
        if task.await.expect("task").expect("answer").is_some() {
            got_replies += 1;
        }
    }
    assert_eq!((got_inputs, got_replies), (1, 1));
}
