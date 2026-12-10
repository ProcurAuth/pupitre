// SPDX-License-Identifier: MIT OR Apache-2.0
//! The failures of the helper and the instance with no helper (10.20, 10.23, 5.4): no route answers
//! with a 500, and no route sends a line of the helper.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_plan_support;

use pupitre_runner::{PlanFailReason, PlanFailure};
use pupitre_store::RunStore;
use server_common::*;
use server_plan_support::*;

const Q: &str = "inventory=production&playbook=playbooks/site.yml";

/// One request for each of the four routes that need the outline.
async fn four(f: &Fixture) -> Vec<Resp> {
    vec![
        f.send(Req::post("/api/pair").json(r#"{"inventory":"production","playbook":"playbooks/site.yml"}"#)).await,
        f.get(&format!("/api/plan?{Q}")).await,
        f.get(&format!("/api/matrix?{Q}&hosts=web-01")).await,
        f.get(&format!("/api/options?{Q}&hosts=web-01")).await,
    ]
}

#[tokio::test]
async fn p10_20_a_plan_that_goes_over_a_limit_gives_limit_exceeded_with_the_key_of_the_limit() {
    for key in ["runner.plan.max_bytes", "runner.plan.max_files", "runner.plan.max_steps"] {
        let id = format!("failure-limit-{key}");
        install(
            &id,
            Err(PlanFailure {
                reason: PlanFailReason::Limit,
                limit: Some(Box::leak(key.to_string().into_boxed_str())),
            }),
        );
        let f = start_fixture(opts(&id)).await;
        for r in four(&f).await {
            assert_eq!((r.status, r.error()), (422, "limit_exceeded".to_string()), "{key}: {}", r.text());
            assert_eq!(r.member("limit").as_str(), Some(key));
            assert_eq!(r.member("retryable"), pupitre_core::json::Json::Bool(false));
        }
        // The event `plan.failed` has the reason and the key, and no run for a plan on demand (6.30).
        let logged = f.events("plan.failed");
        assert_eq!(logged.len(), 4, "{logged:?}");
        for event in &logged {
            let event = event.as_object().unwrap();
            assert_eq!(event["reason"].as_str(), Some("limit"));
            assert_eq!(event["limit"].as_str(), Some(key));
            assert!(!event.contains_key("run"), "{event:?}");
        }
        f.stop().await;
        forget(&id);
    }
}

/// 10.20: a plan that fails for a reason other than `limit` gives `422 plan_failed` with the reason, on
/// each of the four routes. The body holds no line of the helper. The log event `plan.failed` has the reason.
#[tokio::test]
async fn p10_20_each_other_reason_gives_plan_failed_with_the_reason_and_never_a_500() {
    let reasons = [
        PlanFailReason::SpawnFailed,
        PlanFailReason::SandboxFailed,
        PlanFailReason::Timeout,
        PlanFailReason::Memory,
        PlanFailReason::HelperError,
        PlanFailReason::InvalidOutput,
        PlanFailReason::UnsupportedAnsible,
    ];
    for reason in reasons {
        let id = format!("failure-{}", reason.name());
        install(&id, Err(PlanFailure { reason, limit: None }));
        let f = start_fixture(opts(&id)).await;
        for r in four(&f).await {
            assert_eq!((r.status, r.error()), (422, "plan_failed".to_string()), "{}: {}", reason.name(), r.text());
            assert_eq!(r.member("reason").as_str(), Some(reason.name()), "{}", r.text());
            assert_eq!(r.member("retryable"), pupitre_core::json::Json::Bool(false));
            assert!(!r.json().as_object().unwrap().contains_key("limit"), "{}", r.text());
        }
        let logged = f.events("plan.failed");
        assert_eq!(logged.len(), 4, "{logged:?}");
        for event in &logged {
            let event = event.as_object().unwrap();
            assert_eq!(event["reason"].as_str(), Some(reason.name()));
            assert!(!event.contains_key("run") && !event.contains_key("limit"), "{event:?}");
        }
        assert!(f.events("server.internal_error").is_empty());
        f.stop().await;
        forget(&id);
    }
}

/// The reason `limit` with no key is a defect of the helper: `500 internal_error`.
#[tokio::test]
async fn p10_20_the_reason_limit_with_no_key_is_an_internal_error() {
    let id = "failure-limit-no-key";
    install(id, Err(PlanFailure { reason: PlanFailReason::Limit, limit: None }));
    let f = start_fixture(opts(id)).await;
    for r in four(&f).await {
        assert_eq!((r.status, r.error()), (500, "internal_error".to_string()), "{}", r.text());
    }
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p10_20_an_instance_with_no_helper_gives_runner_unavailable_after_the_checks() {
    // `runner.enabled = false`: no helper.
    let f = start_fixture(Opts::open()).await;
    for r in four(&f).await {
        assert_eq!((r.status, r.error()), (503, "runner_unavailable".to_string()), "{}", r.text());
    }
    // The shape (400) and an unknown pair (404) come before the answer of the missing helper.
    let r = f.get("/api/plan?inventory=production").await;
    assert_eq!(r.status, 400, "{}", r.text());
    let r = f.get("/api/plan?inventory=nowhere&playbook=playbooks/site.yml").await;
    assert_eq!(r.status, 404, "{}", r.text());
    let r = f.get(&format!("/api/plan?{Q}&host=stage-01")).await;
    assert_eq!(r.status, 400, "{}", r.text());
    f.stop().await;
}

/// 6.12, 10.20: an instance with `runner.enabled = true` and `runner.execute = false` runs the helper:
/// the four routes answer with the outline. The fixture has `execute: false` in its facts.
#[tokio::test]
async fn p6_12_an_instance_with_no_execute_answers_the_four_routes_with_the_helper() {
    let id = "failure-no-execute";
    let calls = install(id, Ok(seed_outline()));
    let f = start_fixture(opts(id)).await;
    assert!(!f.state.settings.runner_facts.as_ref().unwrap().execute);
    for r in four(&f).await {
        assert_eq!(r.status, 200, "{}", r.text());
    }
    assert_eq!(count(&calls), 1, "the first answer fills the cache of the outlines");
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p10_23_an_outline_above_a_bound_that_the_cache_holds_gives_limit_exceeded() {
    use pupitre_core::plan::testkit::{play, step};
    let id = "failure-cached-limit";
    let (f, calls) = fixture_with_helper(id).await;
    // An entry of the cache with 5001 steps, above `runner.plan.max_steps = 5000` (10.24).
    let steps = (1..=5001).map(|n| step("s", "ansible.builtin.debug", "playbooks/site.yml", n)).collect();
    let mut big = seed_outline();
    big.plays = vec![play(1, "web", steps)];
    f.state.runs.put_outline(&key_of_seed(&f), &pupitre_core::plan::outline::outline_bytes(&big)).await.unwrap();
    let r = f.get(&format!("/api/plan?{Q}")).await;
    assert_eq!((r.status, r.error()), (422, "limit_exceeded".to_string()), "{}", r.text());
    assert_eq!(r.member("limit").as_str(), Some("runner.plan.max_steps"));
    assert_eq!(count(&calls), 0);
    f.stop().await;
    forget(id);
}

fn key_of_seed(f: &Fixture) -> [u8; 32] {
    use pupitre_core::etag::{parse_hex32, sha256_hex};
    use pupitre_core::plan::input::{COPY_PREFIX, HelperInput, InputLimits, cache_key};
    let limits = pupitre_runner::settings::PlanLimits::default();
    let input = HelperInput {
        hosts: Vec::new(),
        inventory: format!("{COPY_PREFIX}inventories/production/hosts.yml"),
        limits: InputLimits {
            max_bytes: limits.max_bytes,
            max_files: u64::from(limits.max_files),
            max_memory: limits.max_memory,
            max_steps: u64::from(limits.max_steps),
            max_uses_per_step: u64::from(limits.max_uses_per_step),
        },
        playbook: format!("{COPY_PREFIX}playbooks/site.yml"),
        values: Default::default(),
    };
    let snapshot = f.state.volume.current();
    parse_hex32(&cache_key(&input, &sha256_hex(pupitre_runner::plan::HELPER.as_bytes()), &snapshot.files)).unwrap()
}
