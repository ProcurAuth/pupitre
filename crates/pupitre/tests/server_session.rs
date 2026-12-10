// SPDX-License-Identifier: MIT OR Apache-2.0
//! The session (5.8): the members, the members that depend on the keys, and the question `access`
//! of the mode `authzen` (3.20).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use pupitre_core::json::Json;
use pupitre_core::run::KeyType;
use server_common::access_support::{Answer, Mode};
use server_common::*;

fn obj(j: &Json) -> &std::collections::BTreeMap<String, Json> {
    j.as_object().unwrap()
}

#[tokio::test]
async fn p5_8_the_session_in_the_mode_open_without_the_runner() {
    let f = open_fixture().await;
    let r = f.get("/api/session").await;
    assert_eq!(r.status, 200, "{}", r.text());
    let j = r.json();
    let m = obj(&j);
    assert_eq!(m["version"].as_str(), Some("0.1.1"));
    assert_eq!(m["build"].as_str(), Some("0123456789ab"));
    assert_eq!(m["mode"].as_str(), Some("open"));
    assert_eq!(m["profile"].as_str(), Some("volume"));
    assert!(pupitre_core::time::UtcMillis::parse(m["now"].as_str().unwrap()).is_some());
    assert_eq!(m["runner"], Json::object([("enabled", Json::Bool(false))]));
    assert!(!m.contains_key("keys"));
    // The limits stay, with no `max_stored_keys`.
    let limits = obj(&m["limits"]);
    assert_eq!(limits["max_file_bytes"], Json::Int(65536));
    assert!(!limits.contains_key("max_stored_keys"));
    // No user name and no identity.
    assert!(!r.text().contains("alice"));
    f.stop().await;
}

#[tokio::test]
async fn p5_8_the_runner_members_and_the_keys_follow_the_configuration() {
    let f = start_fixture(Opts::open().runner()).await;
    let j = f.get("/api/session").await.json();
    let m = obj(&j);
    let runner = obj(&m["runner"]);
    assert_eq!(runner["enabled"], Json::Bool(true));
    assert_eq!(runner["execute"], Json::Bool(false));
    assert_eq!(runner["allow_apply"], Json::Bool(true));
    assert_eq!(runner["max_hosts"], Json::Int(100));
    assert_eq!(runner["forks"], Json::Int(5));
    assert_eq!(runner["run_timeout_s"], Json::Int(3600));
    assert_eq!(runner["ssh_sign_timeout_s"], Json::Int(60));
    assert_eq!(runner["signer_lost_grace_s"], Json::Int(120));
    let keys = obj(&m["keys"]);
    assert_eq!(keys["types"], Json::Arr(vec![Json::str("ed25519")]));
    // `rsa_min_bits` only when the types hold `rsa`.
    assert!(!keys.contains_key("rsa_min_bits"));
    assert_eq!(keys["require_passphrase"], Json::Bool(true));
    assert_eq!(keys["min_kdf_rounds"], Json::Int(16));
    assert_eq!(keys["server_store"], Json::Bool(false));
    assert_eq!(keys["browser_store"], Json::Bool(true));
    assert_eq!(keys["stored_max_age_s"], Json::Int(86_400));
    // `max_stored_keys` only with the server key store.
    assert!(!obj(&m["limits"]).contains_key("max_stored_keys"));
    f.stop().await;
}

#[tokio::test]
async fn p5_8_rsa_min_bits_and_max_stored_keys_appear_with_their_conditions() {
    let tweak = |s: &mut pupitre::server::state::Settings| {
        let r = s.runner_facts.as_mut().unwrap();
        r.key_types = vec![KeyType::Ed25519, KeyType::Rsa];
        r.key_rsa_min_bits = Some(3072);
        r.server_key_store = true;
        r.browser_key_store = false;
        s.limits.max_stored_keys = Some(32);
    };
    let f = start_fixture(Opts::open().runner().tweak(tweak)).await;
    let j = f.get("/api/session").await.json();
    let m = obj(&j);
    let keys = obj(&m["keys"]);
    assert_eq!(keys["rsa_min_bits"], Json::Int(3072));
    assert_eq!(keys["server_store"], Json::Bool(true));
    assert_eq!(keys["stored_max_age_s"], Json::Int(86_400));
    assert_eq!(obj(&m["limits"])["max_stored_keys"], Json::Int(32));
    f.stop().await;
}

#[tokio::test]
async fn p5_8_stored_max_age_is_absent_without_a_key_store() {
    let tweak = |s: &mut pupitre::server::state::Settings| {
        let r = s.runner_facts.as_mut().unwrap();
        r.browser_key_store = false;
        r.server_key_store = false;
        r.stored_key_max_age_s = None;
    };
    let f = start_fixture(Opts::open().runner().tweak(tweak)).await;
    let j = f.get("/api/session").await.json();
    assert!(!obj(&obj(&j)["keys"]).contains_key("stored_max_age_s"));
    f.stop().await;
}

#[tokio::test]
async fn p3_22_allow_apply_is_the_key_in_the_mode_open_and_true_in_the_mode_authzen() {
    let tweak = |s: &mut pupitre::server::state::Settings| {
        s.runner_facts.as_mut().unwrap().allow_apply_in_open_mode = false;
    };
    let f = start_fixture(Opts::open().runner().tweak(tweak)).await;
    let j = f.get("/api/session").await.json();
    assert_eq!(obj(&obj(&j)["runner"])["allow_apply"], Json::Bool(false));
    f.stop().await;
    let tweak = |s: &mut pupitre::server::state::Settings| {
        s.runner_facts.as_mut().unwrap().allow_apply_in_open_mode = false;
    };
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).runner().tweak(tweak)).await;
    let j = f.as_user("alice", Req::get("/api/session")).await.json();
    assert_eq!(obj(&j)["mode"].as_str(), Some("authzen"));
    assert_eq!(obj(&obj(&j)["runner"])["allow_apply"], Json::Bool(true));
    f.stop().await;
}

#[tokio::test]
async fn p3_20_the_session_asks_only_the_question_access_in_the_mode_authzen() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    let r = f.as_user("alice", Req::get("/api/session")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let asked = f.pdp.as_ref().unwrap().questions();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].action, "access");
    assert_eq!(asked[0].subject, "alice");
    // The mode `open` has no token. The mode `authzen` refuses a request with none.
    let r = f.get("/api/session").await;
    assert_eq!(r.status, 401);
    assert_eq!(r.error(), "unauthenticated");
    f.stop().await;
}

#[tokio::test]
async fn p5_4_the_session_gives_403_with_the_action_access_when_the_pdp_says_no() {
    let f = start_fixture(Opts::authzen(|_| Answer::no())).await;
    let r = f.as_user("bob", Req::get("/api/session")).await;
    assert_eq!(r.status, 403);
    assert_eq!(r.error(), "forbidden");
    assert_eq!(r.member("action").as_str(), Some("access"));
    // The log has the decision and no token.
    let decisions = f.events("access.decision");
    assert_eq!(decisions.len(), 1);
    assert_eq!(obj(&decisions[0])["decision"].as_str(), Some("deny"));
    assert!(!f.log.text().contains(&token_for("bob")));
    f.stop().await;
}

#[tokio::test]
async fn p5_4_a_pdp_that_fails_gives_503_pdp_unavailable() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    f.pdp.as_ref().unwrap().set_mode(Mode::Status(500));
    let r = f.as_user("alice", Req::get("/api/session")).await;
    assert_eq!(r.status, 503);
    assert_eq!(r.error(), "pdp_unavailable");
    assert!(!f.events("access.pdp_failed").is_empty());
    f.stop().await;
}

#[tokio::test]
async fn p5_3_head_gives_the_headers_of_the_get_and_no_body() {
    let f = open_fixture().await;
    let get = f.get("/api/session").await;
    let head = f.send(Req::head("/api/session")).await;
    assert_eq!(head.status, 200);
    assert!(head.body.is_empty());
    assert_eq!(head.header("content-type"), get.header("content-type"));
    assert_eq!(head.header("cache-control"), Some("no-store"));
    f.stop().await;
}

#[tokio::test]
async fn p6_30_an_answer_that_is_not_valid_logs_pdp_invalid_answer_with_no_subject() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    f.pdp.as_ref().unwrap().set_mode(Mode::Garbage);
    let r = f.as_user("alice", Req::get("/api/session")).await;
    assert_eq!((r.status, r.error().as_str()), (503, "pdp_unavailable"));
    let lines = f.events("access.pdp_invalid_answer");
    assert_eq!(lines.len(), 1, "{lines:?}");
    let m = lines[0].as_object().unwrap();
    assert_eq!(m["level"].as_str(), Some("warn"));
    for key in ["action", "resource", "error"] {
        assert!(m.get(key).and_then(|v| v.as_str()).is_some(), "{key}");
    }
    assert!(!compact(&lines[0]).contains("alice"));
    f.stop().await;
}

#[tokio::test]
async fn p6_30_a_ceiling_that_the_action_does_not_list_logs_ceiling_unenforceable_and_refuses() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes().with_limit("unknown_ceiling", 3))).await;
    let r = f.as_user("alice", Req::get("/api/files?path=ansible.cfg")).await;
    assert_eq!((r.status, r.error().as_str()), (403, "forbidden"));
    let lines = f.events("access.ceiling_unenforceable");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].as_object().unwrap()["level"].as_str(), Some("warn"));
    f.stop().await;
}
