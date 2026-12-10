// SPDX-License-Identifier: MIT OR Apache-2.0
//! The signer route (5.22, 4.24): the channel check, the members and the codes, the requests that the page
//! gets, the replies that the runner node reads, the state `done`, and the poll that takes the place of an
//! older one. The relay is the memory of the process (profile `volume`). The tests of PostgreSQL are in
//! `server_signer_pg.rs`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;

use std::time::{Duration, Instant};

use pupitre_core::ids::RunId;
use pupitre_core::json::Json;
use pupitre_core::run::RunStatus;
use pupitre_runner::Relay;
use pupitre_runner::broker::known_hosts::base64_encode;
use pupitre_runner::relay::RelayState;
use pupitre_runner::signer::wire::Writer;
use pupitre_store::conformance::harness::{holds, local_host, run_record, ssh_host};
use pupitre_store::store::RunStore;
use pupitre_store::types::{SignRefusal, SignReply, SignRequestRow};
use server_common::access_support::Answer;
use server_common::*;
use sha2::{Digest, Sha256};

const CHANNEL: [u8; 32] = [0x42; 32];

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// An SSH run with the hosts `web-01` (SSH, user `deploy`) and `web-02` (SSH, user `admin`). Its record holds
/// the hash of `CHANNEL`.
async fn ssh_run(f: &Fixture, n: u64) -> RunId {
    let mut record = run_record(n, &["web-01", "web-02"]);
    record.volume = pupitre_core::folder::model::VolumeId::parse("main").unwrap();
    record.channel_hash = Some(hex(&Sha256::digest(CHANNEL)));
    record.users.insert("web-01".to_string(), "deploy".to_string());
    record.users.insert("web-02".to_string(), "admin".to_string());
    let locks = vec![ssh_host("web-01", "10.0.0.1"), ssh_host("web-02", "10.0.0.2")];
    f.state.runs.create_run(&record, &holds(false, locks, 100), None).await.expect("the run is created");
    record.id
}

fn relay(f: &Fixture) -> Relay {
    Relay::new(f.state.runs.clone())
}

/// The data of 11.9 for a user and an algorithm.
fn data(user: &str, algorithm: &str, seed: u8) -> Vec<u8> {
    let mut w = Writer::new();
    w.string(&[seed; 32]).u8(50).text(user).text("ssh-connection").text("publickey").bool(true);
    w.text(algorithm).string(b"public key blob");
    w.into_bytes()
}

async fn put_request(f: &Fixture, id: &RunId, n: u64, index: u32) -> Vec<u8> {
    let bytes = data(if index == 0 { "deploy" } else { "admin" }, "ssh-ed25519", n as u8);
    let row = SignRequestRow { n, host_index: index, data: bytes.clone() };
    relay(f).put_request(id, &row, Duration::from_secs(60), None).await.unwrap();
    bytes
}

fn b64(bytes: &[u8]) -> String {
    base64_encode(bytes)
}

fn body(channel: &[u8], after: u64, replies: &str) -> String {
    format!(r#"{{"channel":"{}","after":{after},"replies":{replies}}}"#, b64(channel))
}

fn post(id: &RunId, text: &str) -> Req {
    Req::post(&format!("/api/runs/{id}/signer")).json(text)
}

async fn poll(f: &Fixture, id: &RunId, after: u64, replies: &str) -> Resp {
    f.send(post(id, &body(&CHANNEL, after, replies))).await
}

async fn fixture() -> Fixture {
    start_fixture(Opts::open().runner()).await
}

/// 5.22: a request that has the shape and the channel gets the open requests with the members of the example.
#[tokio::test]
async fn p5_22_the_answer_gives_the_open_requests_with_their_members_in_rising_n() {
    let f = fixture().await;
    let id = ssh_run(&f, 1).await;
    let first = put_request(&f, &id, 2, 1).await;
    let second = put_request(&f, &id, 1, 0).await;
    let r = poll(&f, &id, 0, "[]").await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.header("cache-control"), Some("no-store"));
    assert_eq!(r.member("state").as_str(), Some("attached"));
    let requests = r.member("requests");
    let requests = requests.as_array().unwrap();
    assert_eq!(requests.len(), 2);
    let member = |i: usize, name: &str| requests[i].as_object().unwrap()[name].clone();
    // The order is the order of `n`, and the host and the user come from the record.
    assert_eq!((member(0, "n"), member(1, "n")), (Json::Int(1), Json::Int(2)));
    assert_eq!(member(0, "host").as_str(), Some("web-01"));
    assert_eq!(member(0, "user").as_str(), Some("deploy"));
    assert_eq!(member(1, "host").as_str(), Some("web-02"));
    assert_eq!(member(1, "user").as_str(), Some("admin"));
    assert_eq!(member(0, "algorithm").as_str(), Some("ssh-ed25519"));
    assert_eq!(member(0, "data").as_str(), Some(b64(&second).as_str()));
    assert_eq!(member(1, "data").as_str(), Some(b64(&first).as_str()));
    let names: Vec<&String> = requests[0].as_object().unwrap().keys().collect();
    assert_eq!(names, ["algorithm", "data", "host", "n", "user"]);
    // `after` hides the requests that the page has seen.
    let r = poll(&f, &id, 1, "[]").await;
    let requests = r.member("requests");
    assert_eq!(requests.as_array().unwrap().len(), 1);
    assert_eq!(requests.as_array().unwrap()[0].as_object().unwrap()["n"], Json::Int(2));
    f.stop().await;
}

/// 5.22: the hash is over the 32 decoded bytes of `channel`. A wrong channel gives `403 wrong_channel`, and a
/// `channel` that is not base64 of 32 bytes gives `400 bad_request`.
#[tokio::test]
async fn p5_22_the_channel_is_checked_against_the_hash_of_the_record() {
    let f = fixture().await;
    let id = ssh_run(&f, 1).await;
    let wrong = f.send(post(&id, &body(&[0x43; 32], 0, "[]"))).await;
    assert_eq!((wrong.status, wrong.error().as_str()), (403, "wrong_channel"), "{}", wrong.text());
    // 31 and 33 bytes, base64 without padding, text that is not base64, a number, and no channel.
    for text in [
        body(&CHANNEL[..31], 0, "[]"),
        body(&[CHANNEL.as_slice(), &[1]].concat(), 0, "[]"),
        format!(r#"{{"channel":"{}","after":0,"replies":[]}}"#, b64(&CHANNEL).trim_end_matches('=')),
        r#"{"channel":"not base64!","after":0,"replies":[]}"#.to_string(),
        r#"{"channel":12,"after":0,"replies":[]}"#.to_string(),
        r#"{"after":0,"replies":[]}"#.to_string(),
        // The base64 of the hex hash is not the channel either.
        format!(r#"{{"channel":"{}","after":0,"replies":[]}}"#, b64(hex(&Sha256::digest(CHANNEL)).as_bytes())),
    ] {
        let r = f.send(post(&id, &text)).await;
        assert_eq!((r.status, r.error().as_str()), (400, "bad_request"), "{text}: {}", r.text());
    }
    // A run with no channel hash (a run with no SSH host) gives `403` for each channel.
    let mut plain = run_record(2, &["web-01"]);
    plain.volume = pupitre_core::folder::model::VolumeId::parse("main").unwrap();
    plain.channel_hash = None;
    f.state.runs.create_run(&plain, &holds(false, vec![local_host("web-01")], 100), None).await.unwrap();
    let r = f.send(post(&plain.id, &body(&CHANNEL, 0, "[]"))).await;
    assert_eq!((r.status, r.error().as_str()), (403, "wrong_channel"));
    f.stop().await;
}

/// 2.19, 3.14: a run record of another volume is no run of this volume. The route gives the `404` of an unknown
/// run, also with the right channel.
#[tokio::test]
async fn p3_14_a_run_of_another_volume_gives_404_on_the_signer_route() {
    let f = fixture().await;
    let mut record = run_record(5, &["web-01"]);
    record.volume = pupitre_core::folder::model::VolumeId::parse("other").unwrap();
    record.channel_hash = Some(hex(&Sha256::digest(CHANNEL)));
    let locks = vec![ssh_host("web-01", "10.0.0.1")];
    f.state.runs.create_run(&record, &holds(false, locks, 100), None).await.unwrap();
    let r = poll(&f, &record.id, 0, "[]").await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"), "{}", r.text());
    f.stop().await;
}

/// 5.22: the members are closed and typed.
#[tokio::test]
async fn p5_22_the_members_of_the_body_are_closed_and_typed() {
    let f = fixture().await;
    let id = ssh_run(&f, 1).await;
    let c = b64(&CHANNEL);
    let sig = b64(&[1u8; 64]);
    let long = b64(&vec![1u8; 4097]);
    let many = format!("[{}]", vec![format!(r#"{{"n":1,"signature":"{sig}"}}"#); 201].join(","));
    let bad: Vec<String> = vec![
        format!(r#"{{"channel":"{c}","after":0}}"#),
        format!(r#"{{"channel":"{c}","replies":[]}}"#),
        format!(r#"{{"channel":"{c}","after":0,"replies":[],"extra":1}}"#),
        format!(r#"{{"channel":"{c}","after":-1,"replies":[]}}"#),
        format!(r#"{{"channel":"{c}","after":1.5,"replies":[]}}"#),
        format!(r#"{{"channel":"{c}","after":"0","replies":[]}}"#),
        format!(r#"{{"channel":"{c}","after":0,"replies":{{}}}}"#),
        format!(r#"{{"channel":"{c}","after":0,"replies":[1]}}"#),
        format!(r#"{{"channel":"{c}","after":0,"replies":[{{"n":1}}]}}"#),
        format!(r#"{{"channel":"{c}","after":0,"replies":[{{"n":1,"signature":"{sig}","refused":"replay"}}]}}"#),
        format!(r#"{{"channel":"{c}","after":0,"replies":[{{"n":0,"signature":"{sig}"}}]}}"#),
        format!(r#"{{"channel":"{c}","after":0,"replies":[{{"n":"1","signature":"{sig}"}}]}}"#),
        format!(r#"{{"channel":"{c}","after":0,"replies":[{{"n":1,"signature":"{sig}","x":1}}]}}"#),
        format!(r#"{{"channel":"{c}","after":0,"replies":[{{"n":1,"signature":"!!!"}}]}}"#),
        format!(r#"{{"channel":"{c}","after":0,"replies":[{{"n":1,"signature":""}}]}}"#),
        format!(r#"{{"channel":"{c}","after":0,"replies":[{{"n":1,"signature":"{long}"}}]}}"#),
        format!(r#"{{"channel":"{c}","after":0,"replies":[{{"n":1,"refused":"because"}}]}}"#),
        format!(r#"{{"channel":"{c}","after":0,"replies":[{{"n":1,"refused":1}}]}}"#),
        format!(r#"{{"channel":"{c}","after":0,"replies":{many}}}"#),
        "[]".to_string(),
        "{}".to_string(),
    ];
    for text in bad {
        let r = f.send(post(&id, &text)).await;
        assert_eq!((r.status, r.error().as_str()), (400, "bad_request"), "{text}: {}", r.text());
    }
    // A run that does not exist, and a run id that is not an id, give `404`.
    let missing = pupitre_store::conformance::harness::run_id(77);
    let r = f.send(post(&missing, &body(&CHANNEL, 0, "[]"))).await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    let r = f.send(Req::post("/api/runs/not-an-id/signer").json(&body(&CHANNEL, 0, "[]"))).await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    f.stop().await;
}

/// 5.22: a reply is written for the runner node. A second reply has no effect, a reply for a request that
/// does not wait is silent, and a reply for an `n` that the page cannot have seen gives `400`.
#[tokio::test]
async fn p5_22_the_replies_reach_the_relay_and_a_repeat_or_a_late_reply_has_no_effect() {
    let f = fixture().await;
    let id = ssh_run(&f, 1).await;
    for n in 1..=3 {
        put_request(&f, &id, n, 0).await;
    }
    let sig = b64(&[9u8; 64]);
    let replies = format!(r#"[{{"n":1,"signature":"{sig}"}},{{"n":2,"refused":"cap_reached"}}]"#);
    let r = poll(&f, &id, 2, &replies).await;
    assert_eq!(r.status, 200, "{}", r.text());
    // The request 3 is the one that is still open: the poll answers at once with it.
    let requests = r.member("requests");
    assert_eq!(requests.as_array().unwrap().len(), 1, "{requests:?}");
    assert_eq!(relay(&f).take_reply(&id, 1).await.unwrap(), Some(SignReply::Signature(vec![9u8; 64])));
    assert_eq!(relay(&f).take_reply(&id, 2).await.unwrap(), Some(SignReply::Refused(SignRefusal::CapReached)));
    // The request 3 is open: a page with `after` = 2 gets it, and a reply for it is stored one time.
    put_request(&f, &id, 4, 1).await;
    // The request 5 is open for the polls below: a poll with `after` = 4 answers with it at once.
    put_request(&f, &id, 5, 1).await;
    let again =
        format!(r#"[{{"n":4,"signature":"{sig}"}},{{"n":4,"signature":"{sig}"}},{{"n":4,"refused":"replay"}}]"#);
    assert_eq!(poll(&f, &id, 4, &again).await.status, 200);
    assert_eq!(relay(&f).take_reply(&id, 4).await.unwrap(), Some(SignReply::Signature(vec![9u8; 64])));
    // A reply for a request that the runner node took already: no row, and `n` below `after`.
    let late = format!(r#"[{{"n":1,"signature":"{sig}"}}]"#);
    assert_eq!(poll(&f, &id, 4, &late).await.status, 200);
    // A reply for an `n` above `after` that the runner never made.
    let future = format!(r#"[{{"n":50,"signature":"{sig}"}}]"#);
    let r = poll(&f, &id, 4, &future).await;
    assert_eq!((r.status, r.error().as_str()), (400, "bad_request"), "{}", r.text());
    // 6.31: the metric counts each reply that the relay took in: two signatures of the first polls and the late
    // signature of the request 1, which the relay still takes. The repeats of the request 4 and the request 50 count no
    // reply.
    let metrics = f.ops_get("/metrics").await.text();
    assert!(metrics.contains("pupitre_signatures_total{result=\"signed\"} 3\n"), "{metrics}");
    assert!(metrics.contains("pupitre_signatures_total{result=\"refused\"} 1\n"), "{metrics}");
    f.stop().await;
}

/// 4.24: the poll writes the time of the poll, so the relay is `attached` (4.24).
#[tokio::test]
async fn p4_24_a_poll_attaches_the_relay() {
    let f = fixture().await;
    let id = ssh_run(&f, 1).await;
    put_request(&f, &id, 1, 0).await;
    assert_eq!(relay(&f).state(&id, false).await.unwrap(), RelayState::Detached);
    assert_eq!(poll(&f, &id, 0, "[]").await.status, 200);
    assert_eq!(relay(&f).state(&id, false).await.unwrap(), RelayState::Attached);
    // A poll with a wrong channel writes no time.
    let id2 = ssh_run(&f, 2).await;
    put_request(&f, &id2, 1, 0).await;
    assert_eq!(f.send(post(&id2, &body(&[1; 32], 0, "[]"))).await.status, 403);
    assert_eq!(relay(&f).state(&id2, false).await.unwrap(), RelayState::Detached);
    f.stop().await;
}

/// 5.22: a run that ended gives `409 run_finished` for a reply, and the state `done` for a poll.
#[tokio::test]
async fn p5_22_a_run_that_ended_gives_done_and_run_finished() {
    let f = fixture().await;
    let id = ssh_run(&f, 1).await;
    let mut record = f.state.runs.get_run(&id).await.unwrap();
    let from = record.status;
    record.status = RunStatus::Canceled;
    f.state.runs.update_run(from, &record, None).await.unwrap();
    let r = poll(&f, &id, 0, "[]").await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.member("state").as_str(), Some("done"));
    assert_eq!(r.member("requests"), Json::Arr(Vec::new()));
    let reply = format!(r#"[{{"n":1,"signature":"{}"}}]"#, b64(&[1u8; 64]));
    let r = poll(&f, &id, 1, &reply).await;
    assert_eq!((r.status, r.error().as_str()), (409, "run_finished"), "{}", r.text());
    // A wrong channel is still `403`: the answer does not tell a stranger that the run ended.
    assert_eq!(f.send(post(&id, &body(&[1; 32], 0, "[]"))).await.status, 403);
    f.stop().await;
}

/// 5.22: the poll holds until the run ends, and the end gives the state `done`.
#[tokio::test]
async fn p5_22_a_held_poll_ends_with_done_when_the_run_ends() {
    let f = fixture().await;
    let id = ssh_run(&f, 1).await;
    let started = Instant::now();
    let held = {
        let (addr, req) = (f.addr, post(&id, &body(&CHANNEL, 0, "[]")));
        tokio::spawn(async move { send(addr, req).await })
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!held.is_finished(), "the poll holds while the run is live and no request is open");
    let mut record = f.state.runs.get_run(&id).await.unwrap();
    let from = record.status;
    record.status = RunStatus::Failed;
    f.state.runs.update_run(from, &record, None).await.unwrap();
    let r = held.await.unwrap();
    assert_eq!(r.member("state").as_str(), Some("done"), "{}", r.text());
    assert!(started.elapsed() < Duration::from_secs(5));
    f.stop().await;
}

/// 5.22: a held poll ends when a request becomes open, within the period of the poll of the store (2.25).
#[tokio::test]
async fn p5_22_a_held_poll_ends_when_a_request_becomes_open() {
    let f = fixture().await;
    let id = ssh_run(&f, 1).await;
    let held = {
        let (addr, req) = (f.addr, post(&id, &body(&CHANNEL, 0, "[]")));
        tokio::spawn(async move { send(addr, req).await })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!held.is_finished());
    let started = Instant::now();
    put_request(&f, &id, 1, 0).await;
    let r = held.await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    assert_eq!(r.member("requests").as_array().unwrap().len(), 1);
    f.stop().await;
}

/// 5.22: a second poll with the same channel ends the first with `200` and no request. A poll with a wrong
/// channel never ends another poll.
#[tokio::test]
async fn p5_22_a_second_poll_takes_the_place_of_the_first_and_a_wrong_channel_does_not() {
    let f = fixture().await;
    let id = ssh_run(&f, 1).await;
    let spawn_poll = |channel: [u8; 32]| {
        let (addr, req) = (f.addr, post(&id, &body(&channel, 0, "[]")));
        tokio::spawn(async move { send(addr, req).await })
    };
    let first = spawn_poll(CHANNEL);
    tokio::time::sleep(Duration::from_millis(300)).await;
    // The wrong channel gets `403` and the first poll goes on.
    assert_eq!(spawn_poll([9; 32]).await.unwrap().status, 403);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!first.is_finished(), "a wrong channel never ends another poll");
    let second = spawn_poll(CHANNEL);
    let ended = first.await.unwrap();
    assert_eq!(ended.status, 200, "{}", ended.text());
    assert_eq!(ended.member("state").as_str(), Some("attached"));
    assert_eq!(ended.member("requests"), Json::Arr(Vec::new()));
    // The second poll holds, and gets the next request.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!second.is_finished());
    put_request(&f, &id, 1, 1).await;
    let r = second.await.unwrap();
    assert_eq!(r.member("requests").as_array().unwrap().len(), 1);
    f.stop().await;
}

/// 5.22, 7.10: a poll with no open request ends after the long poll time of 25 s with `attached` and no request.
#[tokio::test]
async fn p5_22_a_poll_with_no_request_ends_after_25_s_with_attached() {
    let f = fixture().await;
    let id = ssh_run(&f, 1).await;
    let started = Instant::now();
    // The client of the common support waits 10 s at most: this test waits for the 25 s of the route.
    let mut stream = tokio::net::TcpStream::connect(f.addr).await.unwrap();
    let bytes = request_bytes(f.addr, &post(&id, &body(&CHANNEL, 0, "[]")));
    tokio::io::AsyncWriteExt::write_all(&mut stream, &bytes).await.unwrap();
    let mut out = Vec::new();
    tokio::time::timeout(Duration::from_secs(40), tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut out))
        .await
        .expect("the route answers within 40 s")
        .unwrap();
    let r = parse_response(&out);
    let took = started.elapsed();
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.member("state").as_str(), Some("attached"));
    assert_eq!(r.member("requests"), Json::Arr(Vec::new()));
    assert!(took >= Duration::from_secs(24) && took < Duration::from_secs(27), "{took:?}");
    f.stop().await;
}

/// 5.22: the page gets at most 200 requests in one answer, in rising `n`.
#[tokio::test]
async fn p5_22_one_answer_has_200_requests_at_most_in_rising_n() {
    let f = fixture().await;
    let id = ssh_run(&f, 1).await;
    for n in (1..=200u64).rev() {
        put_request(&f, &id, n, 0).await;
    }
    let r = poll(&f, &id, 0, "[]").await;
    let requests = r.member("requests");
    let numbers: Vec<Json> = requests.as_array().unwrap().iter().map(|q| q.as_object().unwrap()["n"].clone()).collect();
    assert_eq!(numbers, (1..=200).map(Json::Int).collect::<Vec<_>>());
    f.stop().await;
}

/// 3.20: the route asks only the question `access`; a request with no token is refused before the route.
#[tokio::test]
async fn p3_20_the_route_asks_only_the_question_access() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).runner()).await;
    let id = ssh_run(&f, 1).await;
    put_request(&f, &id, 1, 0).await;
    let r = f.as_user("alice", post(&id, &body(&CHANNEL, 0, "[]"))).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let asked = f.pdp.as_ref().unwrap().questions();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!((asked[0].action.as_str(), asked[0].subject.as_str()), ("access", "alice"));
    assert_eq!(f.send(post(&id, &body(&CHANNEL, 0, "[]"))).await.status, 401);
    f.stop().await;
}

/// 5.3: an instance with no runner has no route.
#[tokio::test]
async fn p5_22_an_instance_with_no_runner_has_no_route() {
    let f = start_fixture(Opts::open()).await;
    let id = ssh_run(&f, 1).await;
    let r = poll(&f, &id, 0, "[]").await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    f.stop().await;
}

/// 7.10: a body above the cap gives `413 payload_too_large`.
#[tokio::test]
async fn p5_22_a_body_above_the_cap_gives_payload_too_large() {
    let f = start_fixture(Opts::open().runner().tweak(|s| s.max_request_bytes = 512)).await;
    let id = ssh_run(&f, 1).await;
    let long = body(&CHANNEL, 0, &format!("[{}]", vec![r#"{"n":1,"refused":"replay"}"#; 40].join(",")));
    assert!(long.len() > 512);
    let r = f.send(post(&id, &long)).await;
    assert_eq!((r.status, r.error().as_str()), (413, "payload_too_large"), "{}", r.text());
    f.stop().await;
}
