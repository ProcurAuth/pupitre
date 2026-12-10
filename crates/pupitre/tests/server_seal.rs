// SPDX-License-Identifier: MIT OR Apache-2.0
//! The seal key route (5.24): the answer with the key of the lease, `runner_unavailable` when no runner node holds the
//! lease, the question `access` of the mode `authzen`, and the form of the key (4.7, 11.11).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use std::time::Duration;

use pupitre_core::json::Json;
use pupitre_store::RunStore;
use pupitre_store::types::{LeaseOutcome, SealKey};
use server_common::access_support::Answer;
use server_common::*;

const TTL: Duration = Duration::from_secs(30);

fn key(byte: u8) -> SealKey {
    SealKey { key_id: format!("{byte:02x}").repeat(32), public_key: [byte; 32] }
}

async fn take_lease(f: &Fixture, holder: &str, key: &SealKey) -> u64 {
    match f.state.runs.acquire_lease(holder, TTL, key).await.expect("the acquire") {
        LeaseOutcome::Acquired { generation } => generation,
        other => panic!("the lease must be given, got {other:?}"),
    }
}

fn base64_decode(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    assert_eq!(text.len() % 4, 0, "{text}");
    let mut out = Vec::new();
    for chunk in text.as_bytes().chunks(4) {
        let pad = chunk.iter().filter(|b| **b == b'=').count();
        let mut n = 0u32;
        for b in chunk {
            let v = if *b == b'=' { 0 } else { ALPHABET.iter().position(|a| a == b).expect("a base64 character") };
            n = (n << 6) | u32::try_from(v).unwrap();
        }
        out.extend_from_slice(&n.to_be_bytes()[1..4 - pad]);
    }
    out
}

/// 5.24: the answer has the three members, with the key of the lease row.
#[tokio::test]
async fn p5_24_the_answer_gives_the_seal_key_of_the_lease() {
    let f = start_fixture(Opts::open().runner()).await;
    let published = key(0x5a);
    take_lease(&f, "node-a", &published).await;
    let r = f.get("/api/seal-key").await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.header("content-type"), Some("application/json; charset=utf-8"));
    assert_eq!(r.header("cache-control"), Some("no-store"));
    let j = r.json();
    let members: Vec<&String> = j.as_object().unwrap().keys().collect();
    assert_eq!(members, ["algorithm", "key_id", "public_key"]);
    assert_eq!(r.member("key_id").as_str(), Some(published.key_id.as_str()));
    assert_eq!(r.member("algorithm").as_str(), Some("x25519-hkdf-sha256-aes256gcm"));
    // 32 bytes as base64 text with padding: 44 characters.
    let text = r.member("public_key");
    let text = text.as_str().unwrap();
    assert_eq!(text.len(), 44);
    assert!(text.ends_with('='));
    assert_eq!(base64_decode(text), published.public_key.to_vec());
    f.stop().await;
}

/// 5.24: the answer has the members and the types of the example of the API.
#[tokio::test]
async fn p5_24_the_answer_has_the_members_of_the_example() {
    let example =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/api/examples/seal-key.json"))
            .expect("the example file");
    let example: serde_json::Value = serde_json::from_str(&example).unwrap();
    let f = start_fixture(Opts::open().runner()).await;
    take_lease(&f, "node-a", &key(1)).await;
    let r = f.get("/api/seal-key").await;
    let got: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
    let names = |v: &serde_json::Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&got), names(&example));
    for name in names(&example) {
        assert_eq!(got[&name].is_string(), example[&name].is_string(), "{name}");
    }
    assert_eq!(got["algorithm"], example["algorithm"]);
    f.stop().await;
}

/// 5.24: with no lease the route gives `503 runner_unavailable`, and the error is retryable (5.4).
#[tokio::test]
async fn p5_24_no_lease_gives_runner_unavailable() {
    let f = start_fixture(Opts::open().runner()).await;
    let r = f.get("/api/seal-key").await;
    assert_eq!(r.status, 503, "{}", r.text());
    assert_eq!(r.error(), "runner_unavailable");
    assert_eq!(r.member("retryable"), Json::Bool(true));
    f.stop().await;
}

/// 5.24, 2.21: a lease that has ended gives no key, and a new holder gives its own key.
#[tokio::test]
async fn p5_24_a_released_lease_gives_runner_unavailable_and_a_new_holder_gives_its_key() {
    let f = start_fixture(Opts::open().runner()).await;
    let first = take_lease(&f, "node-a", &key(1)).await;
    assert_eq!(f.get("/api/seal-key").await.status, 200);
    f.state.runs.release_lease("node-a", first).await.expect("the release");
    let r = f.get("/api/seal-key").await;
    assert_eq!((r.status, r.error().as_str()), (503, "runner_unavailable"));
    // The key changes with the holder: the page gets the new key and seals again (11.11).
    take_lease(&f, "node-b", &key(2)).await;
    let r = f.get("/api/seal-key").await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.member("key_id").as_str(), Some(key(2).key_id.as_str()));
    f.stop().await;
}

/// 5.3, 5.24: an instance with no runner has no route. The answer is `404`.
#[tokio::test]
async fn p5_24_an_instance_with_no_runner_has_no_route() {
    let f = start_fixture(Opts::open()).await;
    let r = f.get("/api/seal-key").await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    f.stop().await;
}

/// 3.20: the route asks only the question `access`. A refusal gives `403` with the action `access`.
#[tokio::test]
async fn p3_20_the_route_asks_only_the_question_access() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).runner()).await;
    take_lease(&f, "node-a", &key(3)).await;
    let r = f.as_user("alice", Req::get("/api/seal-key")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let asked = f.pdp.as_ref().unwrap().questions();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].action, "access");
    assert_eq!(asked[0].subject, "alice");
    // A request with no token is refused before the route.
    assert_eq!(f.get("/api/seal-key").await.status, 401);
    f.stop().await;
}

/// 3.20, 5.4: a refusal of the question `access` gives `403 forbidden` and no key.
#[tokio::test]
async fn p3_20_a_refusal_of_access_gives_no_key() {
    let f = start_fixture(Opts::authzen(|_| Answer::no()).runner()).await;
    take_lease(&f, "node-a", &key(3)).await;
    let r = f.as_user("bob", Req::get("/api/seal-key")).await;
    assert_eq!(r.status, 403, "{}", r.text());
    assert_eq!(r.member("action").as_str(), Some("access"));
    assert!(!r.text().contains(&key(3).key_id));
    f.stop().await;
}

/// 5.24: the route takes no query and no body. A method that is not GET gives `405`.
#[tokio::test]
async fn p5_24_the_route_is_get_only() {
    let f = start_fixture(Opts::open().runner()).await;
    take_lease(&f, "node-a", &key(1)).await;
    let r = f.send(Req::post("/api/seal-key")).await;
    assert_eq!((r.status, r.error().as_str()), (405, "method_not_allowed"));
    f.stop().await;
}
