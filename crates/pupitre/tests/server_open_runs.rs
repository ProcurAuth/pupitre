// SPDX-License-Identifier: MIT OR Apache-2.0
//! The run routes in the mode `open` (3.22): no token, no question, and the process rule `apply_disabled`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_run_support;

use pupitre_core::plan::testkit::{outline, play, step};
use server_common::*;
use server_run_support::*;

const HOSTS: [&str; 1] = ["web-01"];

async fn post(f: &Fixture, body: &str) -> Resp {
    f.send(Req::post("/api/runs").json(body)).await
}

#[tokio::test]
async fn p3_22_an_apply_in_the_mode_open_gives_apply_disabled_when_the_key_is_false() {
    let f = fixture(Opts::open().runner().tweak(|s| s.runner_facts.as_mut().unwrap().allow_apply_in_open_mode = false))
        .await;
    let r = post(&f, &ssh_body("apply", &HOSTS)).await;
    assert_eq!((r.status, r.error().as_str()), (403, "apply_disabled"), "{}", r.text());
    // A check is fine, unless the pair has a play with `check_mode: false`.
    let r = post(&f, &ssh_body("check", &HOSTS)).await;
    assert_eq!(r.status, 201, "{}", r.text());
    f.stop().await;
}

#[tokio::test]
async fn p3_22_a_check_of_a_pair_with_check_mode_off_is_an_apply_for_the_mode_open() {
    let f = bare_fixture(
        Opts::open().runner().tweak(|s| s.runner_facts.as_mut().unwrap().allow_apply_in_open_mode = false),
        |_| {},
    )
    .await;
    let mut p = play(1, "web", vec![step("Install", "ansible.builtin.debug", "playbooks/site.yml", 4)]);
    p.check_mode_off = true;
    seed(&f, &outline(vec![p], Vec::new())).await;
    let r = post(&f, &ssh_body("check", &HOSTS)).await;
    assert_eq!((r.status, r.error().as_str()), (403, "apply_disabled"), "{}", r.text());
    f.stop().await;
}

/// 3.13: the plan comes before the process rule. An apply in the mode `open` with a plan that fails gives
/// `422 plan_failed`, not `403 apply_disabled`.
#[tokio::test]
async fn p3_13_the_plan_comes_before_the_process_rule() {
    let f = bare_fixture(
        Opts::open().runner().tweak(|s| s.runner_facts.as_mut().unwrap().allow_apply_in_open_mode = false),
        |_| {},
    )
    .await;
    let r = post(&f, &ssh_body("apply", &HOSTS)).await;
    assert_eq!((r.status, r.error().as_str()), (422, "plan_failed"), "{}", r.text());
    assert_eq!(r.member("reason").as_str(), Some("spawn_failed"));
    f.stop().await;
}

#[tokio::test]
async fn p3_22_an_apply_in_the_mode_open_runs_when_the_key_is_true() {
    let f = fixture(Opts::open().runner()).await;
    let r = post(&f, &ssh_body("apply", &HOSTS)).await;
    assert_eq!(r.status, 201, "{}", r.text());
    f.stop().await;
}

#[tokio::test]
async fn p3_22_the_mode_open_needs_no_token_and_ignores_one() {
    let f = fixture(Opts::open().runner()).await;
    let r = f.send(Req::post("/api/runs").json(&ssh_body("check", &HOSTS))).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let id = r.member("id").as_str().unwrap().to_string();
    // A header with a token that is not valid changes nothing: the mode `open` reads no token.
    let r = f.send(Req::get(&format!("/api/runs/{id}")).header("X-Identity-Token", "not-a-token")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let r = f.send(Req::post(&format!("/api/runs/{id}/cancel")).header("X-Identity-Token", "x")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    f.stop().await;
}

#[tokio::test]
async fn p5_26_the_procurauth_routes_give_404_in_the_mode_open() {
    let f = fixture(Opts::open().runner()).await;
    for path in ["/.well-known/procurauth/actions", "/.well-known/procurauth/resources"] {
        let r = f.get(path).await;
        assert_eq!((r.status, r.error().as_str()), (404, "not_found"), "{path}");
    }
    f.stop().await;
}
