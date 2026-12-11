// SPDX-License-Identifier: MIT OR Apache-2.0
//! The signer route on PostgreSQL (5.22, 2.25, 7.12): the instance of the page reads the requests that the runner node
//! wrote, writes the replies for it, and drops a row with a wrong MAC with one log event `relay.mac_refused`. The tests
//! call the handler on a state with the PostgreSQL run store. They need a database: run them as `tests/ci/store-pg.sh`
//! does (`ignored` else).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::Method;
use http::header::HeaderMap;
use pupitre::access::{AnyAccess, Granted, OpenAccess, Subject};
use pupitre::server::handlers::{Request, signer};
use pupitre::server::log::{Logger, MemoryLog};
use pupitre::server::routes::{self, Listener, Matched};
use pupitre::server::state::{Parts, State};
use pupitre::server::telemetry::Telemetry;
use pupitre_core::ids::RunId;
use pupitre_core::json::Json;
use pupitre_runner::broker::known_hosts::base64_encode;
use pupitre_runner::signer::wire::Writer;
use pupitre_runner::{Relay, Wake};
use pupitre_store::conformance::harness::{Profile, RunHarness, SECRET, holds, run_record, ssh_host};
use pupitre_store::mac::{DerivedKeys, SecretKey};
use pupitre_store::types::{SignReply, SignRequestRow};
use pupitre_store::volume::VolumeSettings;
use pupitre_store::{AnyFileStore, RunStore, VolumeFileStore};
use sha2::{Digest, Sha256};

/// A state with the PostgreSQL run store of the harness, as a second instance (the instance of the page).
async fn page_instance(harness: &RunHarness, dir: &std::path::Path) -> (State, MemoryLog) {
    let settings = server_common::settings(false, true);
    let volume = dir.join("volume");
    for folder in ["inventories", "playbooks"] {
        std::fs::create_dir_all(volume.join(folder)).unwrap();
    }
    let files = VolumeFileStore::open(&VolumeSettings {
        path: volume,
        sqlite_path: dir.join("pupitre.db"),
        layout: settings.layout.clone(),
        limits: settings.folder_limits,
        history_keep: 10,
        read_only: false,
    })
    .unwrap();
    let runs = harness.reopen(&SECRET).await.expect("a second instance");
    let (logger, log) = Logger::memory(pupitre::config::LogLevel::Debug);
    let state = State::new(Parts {
        settings,
        files: Arc::new(AnyFileStore::Volume(files)),
        runs: Arc::new(runs),
        access: AnyAccess::Open(OpenAccess),
        runner: None,
        wake: Wake::new(),
        log: logger,
        telemetry: Telemetry::disabled(),
        cursor_key: DerivedKeys::derive(&SecretKey::from_bytes(SECRET)).cursor,
        plan_helper: None,
        ansible_version: None,
    });
    (state, log)
}

const CHANNEL: [u8; 32] = [0x42; 32];

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The request of the route for a run, with the body of 5.22.
fn request(id: &RunId, after: u64, replies: &str) -> Request {
    let Matched::Route(_, params) = routes::route(Listener::Main, &Method::POST, &format!("api/runs/{id}/signer"))
    else {
        panic!("the route exists");
    };
    let text = format!(r#"{{"channel":"{}","after":{after},"replies":{replies}}}"#, base64_encode(&CHANNEL));
    Request {
        params,
        query: Vec::new(),
        headers: HeaderMap::new(),
        body: Bytes::from(text),
        subject: Subject::anonymous(),
        granted: Granted::default(),
        request_id: "r1".to_string(),
        route: "POST /api/runs/{r}/signer",
        raw_query: String::new(),
        trace: None,
    }
}

/// The run of the tests: two SSH hosts, the hash of `CHANNEL`.
async fn ssh_run(runner: &Relay) -> RunId {
    let mut record = run_record(1, &["web-01", "web-02"]);
    record.volume = pupitre_core::folder::model::VolumeId::parse("main").unwrap();
    record.channel_hash = Some(hex(&Sha256::digest(CHANNEL)));
    record.users.insert("web-01".to_string(), "deploy".to_string());
    record.users.insert("web-02".to_string(), "admin".to_string());
    let locks = vec![ssh_host("web-01", "10.0.0.1"), ssh_host("web-02", "10.0.0.2")];
    runner.store().create_run(&record, &holds(false, locks, 100), None).await.expect("the run is created");
    record.id
}

fn data(n: u8) -> Vec<u8> {
    let mut w = Writer::new();
    w.string(&[n; 32]).u8(50).text("deploy").text("ssh-connection").text("publickey").bool(true);
    w.text("ssh-ed25519").string(b"blob");
    w.into_bytes()
}

async fn body_of(response: pupitre::server::response::Response) -> Json {
    let bytes = http_body_util::BodyExt::collect(response.into_body()).await.ok().unwrap().to_bytes();
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    server_common::to_json(&value)
}

fn numbers(answer: &Json) -> Vec<Json> {
    let requests = answer.as_object().unwrap()["requests"].as_array().unwrap().to_vec();
    requests.iter().map(|r| r.as_object().unwrap()["n"].clone()).collect()
}

/// 5.22, 2.25, 7.12: the runner node writes requests, the instance of the page gives them in rising `n`, the reply of
/// the page reaches the runner node, and a row with a wrong MAC is dropped with one log event.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p5_22_pg_the_page_instance_reads_the_requests_and_writes_the_replies_and_drops_a_wrong_mac() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let dir = tempfile::tempdir().unwrap();
    let (state, log) = page_instance(&harness, dir.path()).await;
    // The runner node is another instance.
    let runner = Relay::new(Arc::new(harness.reopen(&SECRET).await.expect("the instance of the runner node")));
    let id = ssh_run(&runner).await;
    for n in [3u64, 1, 2] {
        let row = SignRequestRow { n, host_index: 0, data: data(n as u8) };
        runner.put_request(&id, &row, Duration::from_secs(60), None).await.unwrap();
    }
    let answer = body_of(signer::post(&state, request(&id, 0, "[]")).await.expect("the answer")).await;
    assert_eq!(answer.as_object().unwrap()["state"].as_str(), Some("attached"));
    assert_eq!(numbers(&answer), [Json::Int(1), Json::Int(2), Json::Int(3)]);
    assert!(log.lines().iter().all(|l| l.as_object().unwrap()["event"].as_str() != Some("relay.mac_refused")));
    // The poll wrote its time for the runner node.
    assert_eq!(runner.state(&id, false).await.unwrap(), pupitre_runner::relay::RelayState::Attached);
    // The replies reach the runner node.
    let replies = format!(r#"[{{"n":1,"signature":"{}"}},{{"n":2,"refused":"replay"}}]"#, base64_encode(&[7u8; 64]));
    let answer = body_of(signer::post(&state, request(&id, 1, &replies)).await.expect("the answer")).await;
    assert_eq!(numbers(&answer), [Json::Int(3)]);
    assert_eq!(runner.take_reply(&id, 1).await.unwrap(), Some(SignReply::Signature(vec![7u8; 64])));
    assert!(matches!(runner.take_reply(&id, 2).await.unwrap(), Some(SignReply::Refused(_))));
    // A person changes the data of the request 3 outside the store: the MAC no longer matches (2.21, 2.25).
    harness.change_outside("UPDATE sign_requests SET data = decode('00', 'hex') WHERE n = 3").await.expect("the write");
    let row = SignRequestRow { n: 4, host_index: 1, data: data(4) };
    runner.put_request(&id, &row, Duration::from_secs(60), None).await.unwrap();
    let answer = body_of(signer::post(&state, request(&id, 2, "[]")).await.expect("the answer")).await;
    assert_eq!(numbers(&answer), [Json::Int(4)], "the request with the wrong MAC is not given");
    // The pipeline writes the notes of the store after the request. The test calls the route with no pipeline.
    pupitre::server::ctx::drain_store_notes(&state, None);
    let lines = log.lines();
    let refused: Vec<_> =
        lines.iter().filter(|l| l.as_object().unwrap()["event"].as_str() == Some("relay.mac_refused")).collect();
    assert_eq!(refused.len(), 1, "{lines:?}");
    assert_eq!(refused[0].as_object().unwrap()["n"], Json::Int(3));
}
