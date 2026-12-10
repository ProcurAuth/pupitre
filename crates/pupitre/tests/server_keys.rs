// SPDX-License-Identifier: MIT OR Apache-2.0
//! The stored keys (5.25, 11.5): the four routes, each error of the `PUT`, and the cases where the routes
//! do not exist.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_run_support;

use pupitre_core::json::Json;
use pupitre_runner::broker::known_hosts::base64_encode;
use server_common::access_support::{Answer, Question};
use server_common::*;
use server_run_support::{ed25519_key, obj};
use sha2::Digest;

/// The options of a fixture with the key store on.
fn store_on() -> Opts {
    Opts::open().runner().tweak(|s| {
        s.runner_facts.as_mut().unwrap().server_key_store = true;
        s.limits.max_stored_keys = Some(2);
    })
}

fn fingerprint_of(fill: u8) -> String {
    let digest = sha2::Sha256::digest(server_run_support::ed25519_blob(fill));
    format!("SHA256:{}", base64_encode(&digest).trim_end_matches('='))
}

/// A blob with the header of 11.5. The tests change one byte for a fault.
fn blob_of(name: &str, fill: u8) -> Vec<u8> {
    let digest = sha2::Sha256::digest(server_run_support::ed25519_blob(fill));
    let mut blob = Vec::new();
    blob.extend_from_slice(b"PUPK");
    blob.extend_from_slice(&[1, 1]);
    blob.extend_from_slice(&65_536u32.to_be_bytes());
    blob.extend_from_slice(&[3, 1]);
    blob.extend_from_slice(&[9u8; 16]);
    blob.push(1);
    blob.push(u8::try_from(name.len()).unwrap());
    blob.extend_from_slice(name.as_bytes());
    blob.extend_from_slice(&digest);
    blob.extend_from_slice(&(pupitre_core::time::UtcMillis::now().0 / 1000).to_be_bytes());
    blob.extend_from_slice(&[5u8; 12 + 32 + 16]);
    blob
}

fn body(fill: u8, blob: &[u8]) -> String {
    format!(
        r#"{{"type":"ed25519","public_key":"{}","fingerprint":"{}","blob":"{}"}}"#,
        ed25519_key(fill),
        fingerprint_of(fill),
        base64_encode(blob)
    )
}

async fn put(f: &Fixture, name: &str, text: &str) -> Resp {
    f.send(Req::put(&format!("/api/keys/{name}")).create().json(text)).await
}

fn paths(r: &Resp) -> Vec<String> {
    r.member("errors").as_array().unwrap().iter().map(|e| obj(e)["path"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn p5_25_a_key_is_stored_listed_read_and_deleted() {
    let f = start_fixture(store_on()).await;
    let blob = blob_of("deploy", 1);
    let r = put(&f, "deploy", &body(1, &blob)).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let j = r.json();
    let m = obj(&j);
    assert_eq!(m["name"].as_str(), Some("deploy"));
    assert_eq!(m["type"].as_str(), Some("ed25519"));
    assert_eq!(m["fingerprint"].as_str(), Some(fingerprint_of(1).as_str()));
    assert_eq!(m["public_key"].as_str(), Some(ed25519_key(1).as_str()));
    assert_eq!(m["size"], Json::Int(i64::try_from(blob.len()).unwrap()));
    assert!(m["created_at"].as_str().is_some());
    assert!(!m.contains_key("blob"), "the answer of the PUT has no blob");
    let list = f.get("/api/keys").await;
    assert_eq!(list.status, 200, "{}", list.text());
    let items = list.member("items");
    let items = items.as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(obj(&items[0])["name"].as_str(), Some("deploy"));
    assert!(!obj(&items[0]).contains_key("blob"), "an item of the list has no blob");
    let got = f.get("/api/keys/deploy").await;
    assert_eq!(got.status, 200, "{}", got.text());
    assert_eq!(got.member("blob").as_str(), Some(base64_encode(&blob).as_str()));
    let lines = f.events("key.stored");
    assert_eq!(lines.len(), 1);
    assert_eq!(obj(&lines[0])["name"].as_str(), Some("deploy"));
    assert_eq!(obj(&lines[0])["action"].as_str(), Some("put"));
    let del = f.send(Req::delete("/api/keys/deploy")).await;
    assert_eq!((del.status, del.json()), (200, Json::Obj(std::collections::BTreeMap::new())));
    assert_eq!(f.events("key.stored").len(), 2);
    assert_eq!(obj(&f.events("key.stored")[1])["action"].as_str(), Some("delete"));
    let gone = f.get("/api/keys/deploy").await;
    assert_eq!((gone.status, gone.error().as_str()), (404, "not_found"));
    let again = f.send(Req::delete("/api/keys/deploy")).await;
    assert_eq!((again.status, again.error().as_str()), (404, "not_found"));
    f.stop().await;
}

#[tokio::test]
async fn p5_25_a_name_in_use_gives_409_and_the_cap_gives_limit_exceeded() {
    let f = start_fixture(store_on()).await;
    assert_eq!(put(&f, "one", &body(1, &blob_of("one", 1))).await.status, 201);
    let r = put(&f, "one", &body(1, &blob_of("one", 1))).await;
    assert_eq!((r.status, r.error().as_str()), (409, "already_exists"), "{}", r.text());
    assert_eq!(put(&f, "two", &body(2, &blob_of("two", 2))).await.status, 201);
    let r = put(&f, "three", &body(3, &blob_of("three", 3))).await;
    assert_eq!((r.status, r.error().as_str()), (422, "limit_exceeded"), "{}", r.text());
    assert_eq!(r.member("limit").as_str(), Some("limits.max_stored_keys"));
    f.stop().await;
}

#[tokio::test]
async fn p5_5_the_put_needs_exactly_one_form_of_if_none_match() {
    let f = start_fixture(store_on()).await;
    let text = body(1, &blob_of("deploy", 1));
    let r = f.send(Req::put("/api/keys/deploy").json(&text)).await;
    assert_eq!((r.status, r.error().as_str()), (428, "precondition_required"));
    let r = f.send(Req::put("/api/keys/deploy").if_match("abc").json(&text)).await;
    assert_eq!((r.status, r.error().as_str()), (400, "bad_request"));
    let r = f.send(Req::put("/api/keys/deploy").header("If-None-Match", "\"x\"").json(&text)).await;
    assert_eq!((r.status, r.error().as_str()), (400, "bad_request"));
    assert_eq!(f.get("/api/keys").await.member("items"), Json::Arr(Vec::new()));
    f.stop().await;
}

#[tokio::test]
async fn p5_25_the_put_gives_400_for_a_body_that_has_not_the_four_members() {
    let f = start_fixture(store_on()).await;
    let good = body(1, &blob_of("deploy", 1));
    for bad in [
        "not json".to_string(),
        "{}".to_string(),
        good.replace("\"type\":\"ed25519\",", ""),
        good.replace("\"blob\"", "\"extra\":1,\"blob\""),
        good.replace("\"type\":\"ed25519\"", "\"type\":5"),
        good.replace("ed25519\"", "dsa\""),
    ] {
        let r = put(&f, "deploy", &bad).await;
        assert_eq!((r.status, r.error().as_str()), (400, "bad_request"), "{bad}: {}", r.text());
    }
    // A name that breaks 2.1.
    let r = put(&f, "Bad%20Name", &good).await;
    assert_eq!((r.status, r.error().as_str()), (400, "bad_request"), "{}", r.text());
    f.stop().await;
}

#[tokio::test]
async fn p11_5_a_blob_with_a_wrong_header_gives_invalid_key_with_the_member_blob() {
    let f = start_fixture(store_on()).await;
    let good = blob_of("deploy", 1);
    let change = |at: usize, value: u8| {
        let mut blob = good.clone();
        blob[at] = value;
        blob
    };
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("magic", change(0, b'X')),
        ("version", change(4, 2)),
        ("kdf", change(5, 2)),
        ("m below 19456", {
            let mut b = good.clone();
            b[6..10].copy_from_slice(&19_455u32.to_be_bytes());
            b
        }),
        ("m above 262144", {
            let mut b = good.clone();
            b[6..10].copy_from_slice(&262_145u32.to_be_bytes());
            b
        }),
        ("t below 2", change(10, 1)),
        ("t above 10", change(10, 11)),
        ("p", change(11, 2)),
        ("aead", change(28, 2)),
        ("name in the header", blob_of("other", 1)),
        ("fingerprint in the header", blob_of("deploy", 2)),
        ("too short", good[..20].to_vec()),
        ("too long", vec![0u8; 8193]),
        ("created_at in the future", {
            let mut b = good.clone();
            let at = 30 + "deploy".len() + 32;
            b[at..at + 8].copy_from_slice(&(pupitre_core::time::UtcMillis::now().0 / 1000 + 1000).to_be_bytes());
            b
        }),
    ];
    for (what, blob) in cases {
        let r = put(&f, "deploy", &body(1, &blob)).await;
        assert_eq!((r.status, r.error().as_str()), (422, "invalid_key"), "{what}: {}", r.text());
        assert!(paths(&r).contains(&"blob".to_string()), "{what}: {}", r.text());
    }
    // A blob that is not base64.
    let text = body(1, &good).replace(&base64_encode(&good), "@@@");
    let r = put(&f, "deploy", &text).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_key"));
    // The edge sizes of the blob are valid: 8192 bytes.
    let mut edge = good.clone();
    edge.resize(8192, 0);
    assert_eq!(put(&f, "deploy", &body(1, &edge)).await.status, 201);
    assert!(f.get("/api/keys").await.member("items").as_array().unwrap().len() == 1);
    f.stop().await;
}

#[tokio::test]
async fn p5_25_a_wrong_fingerprint_a_wrong_type_or_a_bad_public_key_gives_invalid_key() {
    let f = start_fixture(store_on()).await;
    let blob = blob_of("deploy", 1);
    let wrong_fp = body(1, &blob).replace(&fingerprint_of(1), &fingerprint_of(2));
    let r = put(&f, "deploy", &wrong_fp).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_key"), "{}", r.text());
    assert!(paths(&r).contains(&"fingerprint".to_string()), "{}", r.text());
    // A type that `runner.key_types` does not list (the fixture lists ed25519 only).
    let ecdsa = body(1, &blob).replace("\"type\":\"ed25519\"", "\"type\":\"ecdsa-p256\"");
    let r = put(&f, "deploy", &ecdsa).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_key"), "{}", r.text());
    let bad_key = body(1, &blob).replace(&ed25519_key(1), "ssh-ed25519 AAAA");
    let r = put(&f, "deploy", &bad_key).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_key"), "{}", r.text());
    let commented = body(1, &blob).replace(&ed25519_key(1), &format!("{} me@example", ed25519_key(1)));
    let r = put(&f, "deploy", &commented).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_key"), "{}", r.text());
    assert_eq!(f.get("/api/keys").await.member("items"), Json::Arr(Vec::new()));
    f.stop().await;
}

#[tokio::test]
async fn p2_24_a_key_older_than_the_maximum_age_leaves_the_list() {
    let f = start_fixture(store_on().tweak(|s| {
        s.runner_facts.as_mut().unwrap().server_key_store = true;
        s.limits.max_stored_keys = Some(2);
        s.runner_facts.as_mut().unwrap().stored_key_max_age_s = Some(1);
    }))
    .await;
    assert_eq!(put(&f, "deploy", &body(1, &blob_of("deploy", 1))).await.status, 201);
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    assert_eq!(f.get("/api/keys").await.member("items"), Json::Arr(Vec::new()));
    let r = f.get("/api/keys/deploy").await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    f.stop().await;
}

#[tokio::test]
async fn p5_25_a_name_that_breaks_2_1_or_is_unknown_gives_404_on_get_and_delete() {
    let f = start_fixture(store_on()).await;
    for path in ["/api/keys/none", "/api/keys/Bad%20Name", "/api/keys/-x"] {
        let r = f.get(path).await;
        assert_eq!((r.status, r.error().as_str()), (404, "not_found"), "{path}");
        let r = f.send(Req::delete(path)).await;
        assert_eq!((r.status, r.error().as_str()), (404, "not_found"), "DELETE {path}");
    }
    f.stop().await;
}

#[tokio::test]
async fn p5_25_with_the_key_store_off_each_route_gives_404_and_asks_no_question() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).runner()).await;
    let text = body(1, &blob_of("deploy", 1));
    let pdp = f.pdp.as_ref().unwrap();
    let requests = [
        Req::get("/api/keys"),
        Req::get("/api/keys/deploy"),
        Req::put("/api/keys/deploy").create().json(&text),
        Req::delete("/api/keys/deploy"),
    ];
    for req in requests {
        let r = f.as_user("alice", req).await;
        assert_eq!((r.status, r.error().as_str()), (404, "not_found"), "{}", r.text());
    }
    assert!(pdp.questions().is_empty(), "a feature that is off asks nothing");
    f.stop().await;
    // The runner off gives the same.
    let f = open_fixture().await;
    let r = f.get("/api/keys").await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    f.stop().await;
}

#[tokio::test]
async fn p3_9_the_routes_ask_key_read_or_key_write_on_the_service() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).runner().tweak(|s| {
        s.runner_facts.as_mut().unwrap().server_key_store = true;
        s.limits.max_stored_keys = Some(2);
    }))
    .await;
    let pdp = f.pdp.as_ref().unwrap();
    let blob = blob_of("deploy", 1);
    let text = body(1, &blob);
    let sequence = [
        (Req::put("/api/keys/deploy").create().json(&text), 201),
        (Req::get("/api/keys"), 200),
        (Req::get("/api/keys/deploy"), 200),
        (Req::delete("/api/keys/deploy"), 200),
    ];
    pdp.clear();
    for (req, status) in sequence {
        let r = f.as_user("alice", req).await;
        assert_eq!(r.status, status, "{}", r.text());
    }
    let asked: Vec<Question> = pdp.questions();
    let seen: Vec<(&str, &str)> = asked.iter().map(|q| (q.action.as_str(), q.resource.as_str())).collect();
    assert_eq!(
        seen,
        [
            ("key.write", "service:pupitre"),
            ("key.read", "service:pupitre"),
            ("key.read", "service:pupitre"),
            ("key.write", "service:pupitre"),
        ]
    );
    f.stop().await;
    // A refusal gives 403 with the action, and a refused write stores nothing.
    let policy = |q: &Question| if q.action == "key.write" { Answer::no() } else { Answer::yes() };
    let f = start_fixture(Opts::authzen(policy).runner().tweak(|s| {
        s.runner_facts.as_mut().unwrap().server_key_store = true;
        s.limits.max_stored_keys = Some(2);
    }))
    .await;
    let r = f.as_user("alice", Req::put("/api/keys/deploy").create().json(&text)).await;
    assert_eq!((r.status, r.error().as_str()), (403, "forbidden"), "{}", r.text());
    assert_eq!(r.member("action").as_str(), Some("key.write"));
    assert_eq!(f.as_user("alice", Req::get("/api/keys")).await.member("items"), Json::Arr(Vec::new()));
    f.stop().await;
}
