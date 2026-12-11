// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the decision of one use (3.9, 3.10, 3.11, 3.18, 3.19) and of the answer cache (3.17)
//! against a fake PDP on the loopback address. Each test names the paragraph that it checks.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod access_support;

use std::sync::Arc;
use std::time::Duration;

use access_support::*;
use procurauth_pep::clock::ManualClock;
use pupitre::access::{
    Access, AccessEvent, AuthzenAccess, CachePolicy, DocumentFacts, Granted, HostsRefusal, MatchMode, PdpLink, Refusal,
    check_hosts,
};
use pupitre_core::action::Action;
use serde_json::json;

// ---- 3.18: the map of the answers ----------------------------------------------------------

#[tokio::test]
async fn p3_18_true_with_no_ceiling_lets_the_operation_run() {
    let (_pdp, access) = start(|_| Answer::yes());
    let s = subject(&access, "alice");
    let q = question(Action::FileRead, Some(INVENTORY));
    assert_eq!(access.decide(&s, &q, CachePolicy::Fresh).await, Ok(Granted { max_hosts: None }));
}

#[tokio::test]
async fn p3_18_true_with_max_hosts_on_a_run_action_gives_the_ceiling() {
    let (_pdp, access) = start(|_| Answer::yes().with_limit("max_hosts", 7));
    let s = subject(&access, "alice");
    for action in [Action::RunCheck, Action::RunApply] {
        let q = question(action, Some(PAIR));
        assert_eq!(access.decide(&s, &q, CachePolicy::Fresh).await, Ok(Granted { max_hosts: Some(7) }), "{action:?}");
    }
}

#[tokio::test]
async fn p3_18_false_gives_403_with_the_use_action_whatever_the_reason() {
    for reason in
        [None, Some("unknown_subject"), Some("invalid_resource"), Some("other_reason"), Some("budget_exceeded")]
    {
        let (_pdp, access) = start(move |_| match reason {
            // Pupitre declares no budget, but a valid `budget_exceeded` answer has `retry_after`.
            Some("budget_exceeded") => {
                Answer::raw(json!({"decision": false, "context": {"reason": "budget_exceeded", "retry_after": 12}}))
            }
            Some(r) => Answer::no_because(r),
            None => Answer::no(),
        });
        let s = subject(&access, "alice");
        let r = access.decide(&s, &question(Action::FileWrite, Some(VOLUME)), CachePolicy::Fresh).await;
        assert_eq!(r, Err(Refusal::Forbidden { action: "file.write" }), "{reason:?}");
    }
}

#[tokio::test]
async fn p3_18_budget_exceeded_without_retry_after_is_not_a_valid_answer() {
    let (_pdp, access) = start(|_| Answer::no_because("budget_exceeded"));
    let s = subject(&access, "alice");
    let r = access.decide(&s, &question(Action::FileRead, None), CachePolicy::Fresh).await;
    assert_eq!(r, Err(Refusal::PdpUnavailable));
}

#[tokio::test]
async fn p3_18_and_3_19_a_reason_of_the_approvals_gives_approval_cannot_wait() {
    for reason in ["approval_required", "approval_pending", "approval_denied", "approval_expired"] {
        let (_pdp, access) = start(move |_| Answer::no_because(reason));
        let s = subject(&access, "key:abc");
        let r = access.decide(&s, &question(Action::RunApply, Some(PAIR)), CachePolicy::Fresh).await;
        assert_eq!(r, Err(Refusal::ApprovalCannotWait), "{reason}");
    }
}

#[tokio::test]
async fn p3_19_the_body_of_the_approval_refusal_is_fixed() {
    // The server renders the body from the code (5.4): exactly `{"error":"approval_cannot_wait"}`.
    let body = pupitre::server::error::ApiError::new(pupitre::server::error::Code::ApprovalCannotWait).body();
    assert_eq!(&body[..], br#"{"error":"approval_cannot_wait"}"#);
    assert_eq!(pupitre::server::error::Code::ApprovalCannotWait.status(), http::StatusCode::FORBIDDEN);
    assert_eq!(Refusal::ApprovalCannotWait.to_string(), "approval_cannot_wait");
}

#[tokio::test]
async fn p3_18_a_ceiling_that_the_action_does_not_list_gives_403_and_an_event() {
    // `max_hosts` on `file.read`, and a ceiling that the document does not declare.
    for (action, node_text, name) in [(Action::FileRead, INVENTORY, "max_hosts"), (Action::RunApply, PAIR, "max_rows")]
    {
        let (_pdp, access) = start(move |_| Answer::yes().with_limit(name, 5));
        let s = subject(&access, "alice");
        let r = access.decide(&s, &question(action, Some(node_text)), CachePolicy::Fresh).await;
        assert_eq!(r, Err(Refusal::Forbidden { action: action.name() }));
        let events = access.take_events();
        assert!(events.iter().any(|e| matches!(e, AccessEvent::CeilingUnenforceable { .. })), "{events:?}");
    }
}

#[tokio::test]
async fn p3_18_a_ceiling_below_its_minimum_gives_403() {
    let (_pdp, access) = start(|_| Answer::yes().with_limit("max_hosts", 0));
    let s = subject(&access, "alice");
    let r = access.decide(&s, &question(Action::RunApply, Some(PAIR)), CachePolicy::Fresh).await;
    assert_eq!(r, Err(Refusal::Forbidden { action: "run.apply" }));
    assert!(access.take_events().iter().any(|e| matches!(e, AccessEvent::CeilingUnenforceable { .. })));
}

#[tokio::test]
async fn p3_18_a_ceiling_that_is_not_an_integer_gives_503() {
    for value in [json!("5"), json!(1.5), json!(-1), json!(null)] {
        let v = value.clone();
        let (_pdp, access) =
            start(move |_| Answer::raw(json!({"decision": true, "context": {"limits": {"max_hosts": v}}})));
        let s = subject(&access, "alice");
        let r = access.decide(&s, &question(Action::RunApply, Some(PAIR)), CachePolicy::Fresh).await;
        assert_eq!(r, Err(Refusal::PdpUnavailable), "{value}");
    }
}

#[tokio::test]
async fn p3_18_a_pdp_that_fails_gives_503_and_a_log_event() {
    let (pdp, access) = start(|_| Answer::yes());
    let s = subject(&access, "alice");
    let q = question(Action::FileRead, Some(INVENTORY));
    // A status other than 200.
    pdp.set_mode(Mode::Status(500));
    assert_eq!(access.decide(&s, &q, CachePolicy::Fresh).await, Err(Refusal::PdpUnavailable));
    assert!(access.take_events().iter().any(|e| matches!(e, AccessEvent::PdpFailed { .. })));
    // A body that is not an answer.
    pdp.set_mode(Mode::Garbage);
    assert_eq!(access.decide(&s, &q, CachePolicy::Fresh).await, Err(Refusal::PdpUnavailable));
    let events = access.take_events();
    assert!(events.iter().any(|e| matches!(e, AccessEvent::PdpInvalidAnswer { .. })), "{events:?}");
    // A body of the right form with a decision that is not a boolean.
    pdp.set_mode(Mode::Normal);
    pdp.set_policy(|_| Answer::raw(json!({"decision": "yes"})));
    assert_eq!(access.decide(&s, &q, CachePolicy::Fresh).await, Err(Refusal::PdpUnavailable));
    // The PDP works again: no state of the failure stays.
    pdp.set_policy(|_| Answer::yes());
    assert!(access.decide(&s, &q, CachePolicy::Fresh).await.is_ok());
    assert!(access.counters().error >= 3);
}

#[tokio::test]
async fn p3_18_no_connection_and_a_timeout_give_503() {
    // No connection: a port that nobody listens on.
    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let access = AuthzenAccess::new(&config(&format!("http://{dead}")), FULL, 200).unwrap();
    let s = subject(&access, "alice");
    let q = question(Action::FileRead, None);
    assert_eq!(access.decide(&s, &q, CachePolicy::Fresh).await, Err(Refusal::PdpUnavailable));
    // A timeout: the PDP reads the request and never answers.
    let (pdp, access) = {
        let pdp = FakePdp::start(|_| Answer::yes());
        let mut c = config(&pdp.url());
        c.pdp_timeout = Duration::from_millis(300);
        let access = AuthzenAccess::new(&c, FULL, 200).unwrap();
        (pdp, access)
    };
    let s = subject(&access, "alice");
    pdp.set_mode(Mode::Hang);
    let started = std::time::Instant::now();
    assert_eq!(access.decide(&s, &q, CachePolicy::Fresh).await, Err(Refusal::PdpUnavailable));
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn p3_18_a_failure_never_gives_a_kept_answer_or_keeps_one() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let access = with_ttl(&pdp, 60, 100);
    let s = subject(&access, "alice");
    let q = question(Action::FileRead, Some(INVENTORY));
    pdp.set_mode(Mode::Status(503));
    assert_eq!(access.decide(&s, &q, CachePolicy::MayUseKept).await, Err(Refusal::PdpUnavailable));
    pdp.set_mode(Mode::Normal);
    pdp.clear();
    assert!(access.decide(&s, &q, CachePolicy::MayUseKept).await.is_ok());
    assert_eq!(pdp.questions().len(), 1, "the failure left no kept answer");
}

#[tokio::test]
async fn p3_18_the_credential_goes_in_authorization_bearer_and_the_subject_is_only_the_sub() {
    let (pdp, access) = start(|_| Answer::yes());
    let s = subject(&access, "key:9b1c04e2aa71f0c3");
    access.decide(&s, &question(Action::RunApply, Some(PAIR)), CachePolicy::Fresh).await.unwrap();
    let requests = pdp.evaluation_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].authorization.as_deref(), Some(&*format!("Bearer {CREDENTIAL}")));
    let body = &requests[0].body;
    assert_eq!(body["subject"], json!({"type": "user", "id": "key:9b1c04e2aa71f0c3"}));
    assert_eq!(body["action"], json!({"name": "run.apply"}));
    // The chain comes from the node, from the service to the parent (3.8).
    assert_eq!(body["resource"]["type"], "playbook");
    assert_eq!(body["resource"]["id"], "site.yml");
    assert_eq!(
        body["resource"]["properties"]["ancestors"],
        json!([
            {"type": "service", "id": "pupitre"},
            {"type": "volume", "id": "main"},
            {"type": "inventory", "id": "production"}
        ])
    );
    assert!(body["context"].get("usage").is_none());
    assert_eq!(pdp.questions()[0].resource, format!("service:pupitre/{PAIR}"));
}

#[tokio::test]
async fn p3_8_the_playbook_id_is_the_path_with_its_slash() {
    let (pdp, access) = start(|_| Answer::yes());
    let s = subject(&access, "alice");
    let q = question(Action::RunCheck, Some("volume:main/inventory:production/playbook:playbooks/site.yml"));
    access.decide(&s, &q, CachePolicy::Fresh).await.unwrap();
    let body = &pdp.evaluation_requests()[0].body;
    assert_eq!(body["resource"]["id"], "playbooks/site.yml");
}

#[tokio::test]
async fn p3_18_the_service_node_has_no_ancestors_and_the_match_subtree_never_runs_an_operation() {
    let (pdp, access) = start(|_| Answer::yes());
    let s = subject(&access, "alice");
    access.decide(&s, &question(Action::KeyWrite, None), CachePolicy::Fresh).await.unwrap();
    let body = &pdp.evaluation_requests()[0].body;
    assert_eq!(body["resource"]["type"], "service");
    assert_eq!(body["resource"]["id"], "pupitre");
    let none = body["resource"].get("properties").and_then(|p| p.get("ancestors"));
    assert!(none.is_none() || none == Some(&json!([])), "{body}");
    // A question with the match `subtree` is for the display only (P 4.4).
    pdp.clear();
    let q = pupitre::access::Question { action: Action::FileRead, node: node(VOLUME), match_mode: MatchMode::Subtree };
    assert_eq!(access.decide(&s, &q, CachePolicy::Fresh).await, Err(Refusal::Forbidden { action: "file.read" }));
    assert!(pdp.evaluation_requests().is_empty());
}

#[tokio::test]
async fn p3_3_an_action_that_is_not_published_is_refused_with_no_question() {
    // `runner.enabled = false`: only `file.read` and `file.write` exist.
    let pdp = FakePdp::start(|_| Answer::yes());
    let off = DocumentFacts { runner_enabled: false, server_key_store: false, max_hosts: 100, read_only: false };
    let access = AuthzenAccess::new(&config(&pdp.url()), off, 200).unwrap();
    let s = subject(&access, "alice");
    for (action, node_text) in [
        (Action::RunApply, Some(PAIR)),
        (Action::RunCheck, Some(PAIR)),
        (Action::KeyRead, None),
        (Action::KeyWrite, None),
    ] {
        let r = access.decide(&s, &question(action, node_text), CachePolicy::Fresh).await;
        assert_eq!(r, Err(Refusal::Forbidden { action: action.name() }));
    }
    assert!(pdp.evaluation_requests().is_empty());
    assert!(access.decide(&s, &question(Action::FileRead, Some(VOLUME)), CachePolicy::Fresh).await.is_ok());
    // `runner.server_key_store = false`: the key actions are absent, the run actions are not.
    let pdp = FakePdp::start(|_| Answer::yes());
    let no_store = DocumentFacts { server_key_store: false, ..FULL };
    let access = AuthzenAccess::new(&config(&pdp.url()), no_store, 200).unwrap();
    let s = subject(&access, "alice");
    assert_eq!(
        access.decide(&s, &question(Action::KeyRead, None), CachePolicy::Fresh).await,
        Err(Refusal::Forbidden { action: "key.read" })
    );
    assert!(pdp.evaluation_requests().is_empty());
    assert!(access.decide(&s, &question(Action::RunApply, Some(PAIR)), CachePolicy::Fresh).await.is_ok());
}

// ---- 3.11: the ceiling max_hosts ------------------------------------------------------------

#[test]
fn p3_11_a_count_above_the_ceiling_of_the_answer_gives_ceiling_exceeded() {
    let granted = Granted { max_hosts: Some(5) };
    assert_eq!(check_hosts(&granted, 5, 100), Ok(()));
    assert_eq!(check_hosts(&granted, 6, 100), Err(HostsRefusal::CeilingExceeded { limit: 5 }));
    // The ceiling wins when both bounds are broken.
    assert_eq!(check_hosts(&granted, 101, 100), Err(HostsRefusal::CeilingExceeded { limit: 5 }));
}

#[test]
fn p3_11_a_count_above_runner_max_hosts_gives_limit_exceeded() {
    // No ceiling in the answer: only `runner.max_hosts` bounds the count.
    let none = Granted { max_hosts: None };
    assert_eq!(check_hosts(&none, 100, 100), Ok(()));
    assert_eq!(check_hosts(&none, 101, 100), Err(HostsRefusal::LimitExceeded { limit: 100 }));
    // A ceiling above `runner.max_hosts` does not raise it.
    let high = Granted { max_hosts: Some(500) };
    assert_eq!(check_hosts(&high, 101, 100), Err(HostsRefusal::LimitExceeded { limit: 100 }));
}

#[tokio::test]
async fn p3_11_the_ceiling_of_the_answer_reaches_the_check_of_the_count() {
    let (_pdp, access) = start(|_| Answer::yes().with_limit("max_hosts", 3));
    let s = subject(&access, "alice");
    let granted = access.decide(&s, &question(Action::RunApply, Some(PAIR)), CachePolicy::Fresh).await.unwrap();
    assert_eq!(check_hosts(&granted, 3, 100), Ok(()));
    assert_eq!(check_hosts(&granted, 4, 100), Err(HostsRefusal::CeilingExceeded { limit: 3 }));
}

#[test]
fn p3_11_the_document_declares_the_ceiling_with_min_1_and_the_runner_bound() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let facts = DocumentFacts { max_hosts: 37, ..FULL };
    let access = AuthzenAccess::new(&config(&pdp.url()), facts, 200).unwrap();
    let v: serde_json::Value = serde_json::from_slice(access.action_document().unwrap()).unwrap();
    assert_eq!(v["limits"][0]["name"], "max_hosts");
    assert_eq!(v["limits"][0]["min"], 1);
    assert_eq!(v["limits"][0]["max"], 37);
    assert_eq!(v["limits"][0]["kind"], "ceiling");
    // The two run actions list the ceiling, the others do not.
    for a in v["actions"].as_array().unwrap() {
        let has = a.get("limits").is_some();
        assert_eq!(has, a["name"] == "run.check" || a["name"] == "run.apply", "{a}");
    }
}

// ---- 3.17: the cache policy ----------------------------------------------------------------

fn with_ttl(pdp: &FakePdp, ttl: u64, entries: u32) -> AuthzenAccess {
    let mut c = config(&pdp.url());
    c.cache_ttl = Duration::from_secs(ttl);
    c.cache_entries = entries;
    AuthzenAccess::new(&c, FULL, 200).unwrap()
}

#[tokio::test]
async fn p3_17_a_read_route_can_use_a_kept_answer() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let access = with_ttl(&pdp, 60, 100);
    let s = subject(&access, "alice");
    let q = question(Action::FileRead, Some(INVENTORY));
    access.decide(&s, &q, CachePolicy::MayUseKept).await.unwrap();
    access.take_events();
    access.decide(&s, &q, CachePolicy::MayUseKept).await.unwrap();
    assert_eq!(pdp.questions().len(), 1);
    // The second question is a kept answer: the event says it.
    let events = access.take_events();
    assert!(
        events.iter().any(|e| matches!(e, AccessEvent::Decision { cached: true, decision: true, .. })),
        "{events:?}"
    );
    assert_eq!(access.counters().cache_hits, 1);
}

#[tokio::test]
async fn p3_17_a_write_route_never_uses_a_kept_answer_and_keeps_none() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let access = with_ttl(&pdp, 60, 100);
    let s = subject(&access, "alice");
    let q = question(Action::FileWrite, Some(INVENTORY));
    // Two fresh questions: two requests to the PDP.
    access.decide(&s, &q, CachePolicy::Fresh).await.unwrap();
    access.decide(&s, &q, CachePolicy::Fresh).await.unwrap();
    assert_eq!(pdp.questions().len(), 2);
    // A fresh question keeps nothing: the next read question asks the PDP again.
    access.decide(&s, &q, CachePolicy::MayUseKept).await.unwrap();
    assert_eq!(pdp.questions().len(), 3);
    // A kept answer exists now, and a fresh question still asks the PDP.
    access.decide(&s, &q, CachePolicy::MayUseKept).await.unwrap();
    assert_eq!(pdp.questions().len(), 3);
    access.decide(&s, &q, CachePolicy::Fresh).await.unwrap();
    assert_eq!(pdp.questions().len(), 4);
}

#[tokio::test]
async fn p3_17_a_revoked_grant_stops_a_write_at_once_and_a_read_after_the_ttl() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let clock = ManualClock::at_seconds(now());
    let mut c = config(&pdp.url());
    c.cache_ttl = Duration::from_secs(30);
    let link = PdpLink::new(true, None, c.pdp_timeout, 4, 1 << 20, Duration::from_secs(5)).unwrap();
    let access = AuthzenAccess::with_transport(&c, FULL, 200, Arc::new(link), Arc::new(clock.clone())).unwrap();
    let s = subject(&access, "alice");
    let read = question(Action::FileRead, Some(INVENTORY));
    let write = question(Action::FileWrite, Some(INVENTORY));
    assert!(access.decide(&s, &read, CachePolicy::MayUseKept).await.is_ok());
    assert!(access.decide(&s, &write, CachePolicy::Fresh).await.is_ok());
    pdp.set_policy(|_| Answer::no());
    // The write stops at once. The read still has its kept answer.
    assert_eq!(access.decide(&s, &write, CachePolicy::Fresh).await, Err(Refusal::Forbidden { action: "file.write" }));
    assert!(access.decide(&s, &read, CachePolicy::MayUseKept).await.is_ok());
    // After the time to live, the read stops too.
    clock.advance_millis(31_000);
    assert_eq!(
        access.decide(&s, &read, CachePolicy::MayUseKept).await,
        Err(Refusal::Forbidden { action: "file.read" })
    );
}

#[tokio::test]
async fn p3_17_an_answer_with_a_reason_of_the_approvals_is_never_kept() {
    // P 10.1: a PEP never keeps an answer with a reason of P 17.1. The library at the pinned commit
    // keeps it, so the layer drops it.
    let pdp = FakePdp::start(|_| Answer::no_because("approval_required"));
    let access = with_ttl(&pdp, 60, 100);
    let s = subject(&access, "alice");
    let q = question(Action::FileRead, Some(INVENTORY));
    assert_eq!(access.decide(&s, &q, CachePolicy::MayUseKept).await, Err(Refusal::ApprovalCannotWait));
    // The owner removes the `confirm`: the next question sees it at once.
    pdp.set_policy(|_| Answer::yes());
    assert!(access.decide(&s, &q, CachePolicy::MayUseKept).await.is_ok());
    assert_eq!(pdp.questions().len(), 2);
    // A plain answer is still kept.
    assert!(access.decide(&s, &q, CachePolicy::MayUseKept).await.is_ok());
    assert_eq!(pdp.questions().len(), 2);
}

#[tokio::test]
async fn p3_17_cache_ttl_zero_keeps_no_answer() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let access = with_ttl(&pdp, 0, 100);
    let s = subject(&access, "alice");
    let q = question(Action::FileRead, Some(INVENTORY));
    access.decide(&s, &q, CachePolicy::MayUseKept).await.unwrap();
    access.decide(&s, &q, CachePolicy::MayUseKept).await.unwrap();
    assert_eq!(pdp.questions().len(), 2);
}

#[tokio::test]
async fn p3_17_a_full_cache_keeps_no_new_answer() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let access = with_ttl(&pdp, 60, 1);
    let s = subject(&access, "alice");
    let a = question(Action::FileRead, Some("volume:main/inventory:a"));
    let b = question(Action::FileRead, Some("volume:main/inventory:b"));
    access.decide(&s, &a, CachePolicy::MayUseKept).await.unwrap();
    access.decide(&s, &b, CachePolicy::MayUseKept).await.unwrap();
    access.decide(&s, &b, CachePolicy::MayUseKept).await.unwrap();
    // `b` was never kept: 3 questions. `a` is still kept: no 4th question.
    assert_eq!(pdp.questions().len(), 3);
    access.decide(&s, &a, CachePolicy::MayUseKept).await.unwrap();
    assert_eq!(pdp.questions().len(), 3);
}

#[tokio::test]
async fn p3_17_the_key_has_the_subject_the_action_the_resource_and_the_match() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let access = with_ttl(&pdp, 60, 100);
    let alice = subject(&access, "alice");
    let bob = subject(&access, "bob");
    let q = question(Action::FileRead, Some(INVENTORY));
    access.decide(&alice, &q, CachePolicy::MayUseKept).await.unwrap();
    // Another subject, another action, another node: each one is a new question.
    access.decide(&bob, &q, CachePolicy::MayUseKept).await.unwrap();
    access.decide(&alice, &question(Action::FileWrite, Some(INVENTORY)), CachePolicy::MayUseKept).await.unwrap();
    access
        .decide(&alice, &question(Action::FileRead, Some("volume:main/inventory:staging")), CachePolicy::MayUseKept)
        .await
        .unwrap();
    assert_eq!(pdp.questions().len(), 4);
    // The display question has the match `subtree`: it does not use the kept `node` answer.
    let items = vec![(node(INVENTORY), vec![Action::FileRead], MatchMode::Subtree)];
    access.visible(&alice, &items, 10).await.unwrap();
    assert_eq!(pdp.questions().len(), 5);
    assert_eq!(pdp.questions()[4].match_mode, "subtree");
}
