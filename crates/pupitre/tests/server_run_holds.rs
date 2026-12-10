// SPDX-License-Identifier: MIT OR Apache-2.0
//! The holds of a run at its creation (4.5, 4.4 step 11) and a plan that fails at the creation
//! (10.20). The core function `lock_keys` gives the keys, and `check_holds` tells when a Check holds.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_run_support;

use pupitre_core::plan::testkit::{outline, play, step};
use pupitre_core::plan::types::StepFlag;
use server_common::*;
use server_run_support::*;

const HOSTS: [&str; 1] = ["web-01"];

async fn post(f: &Fixture, body: &str) -> Resp {
    f.send(Req::post("/api/runs").json(body)).await
}

/// 4.5: a Check whose outline has a task with `check_mode: false` holds its hosts. A second run that holds the
/// same host gets `409 host_busy`. A plain Check holds nothing: a second Check on the same host is accepted.
#[tokio::test]
async fn p4_5_a_check_with_a_task_that_has_check_mode_false_holds_its_hosts() {
    let f = bare_fixture(Opts::open().runner(), |s| s.max_parallel = 10).await;
    let mut holding = outline(
        vec![play(1, "web", vec![step("Install", "ansible.builtin.debug", "playbooks/site.yml", 4)])],
        Vec::new(),
    );
    holding.plays[0].steps[0].flags = vec![StepFlag::CheckModeOff];
    seed(&f, &holding).await;
    let body = ssh_body("check", &HOSTS);
    let first = post(&f, &body).await;
    assert_eq!(first.status, 201, "{}", first.text());
    let second = post(&f, &body).await;
    assert_eq!((second.status, second.error().as_str()), (409, "host_busy"), "{}", second.text());
    // The holder is the first run.
    let items = second.member("hosts");
    let item = obj(&items.as_array().unwrap()[0]).clone();
    assert_eq!(item["run"].as_str(), first.member("id").as_str());
    f.stop().await;

    let f = bare_fixture(Opts::open().runner(), |s| s.max_parallel = 10).await;
    seed(&f, &site_outline()).await;
    for _ in 0..2 {
        let r = post(&f, &body).await;
        assert_eq!(r.status, 201, "a plain Check holds nothing: {}", r.text());
    }
    f.stop().await;
}

/// 4.5: the two lock keys of an SSH host are `name:<host>` and `addr:<address>:<port>`, with the address in
/// lower case, also when it is the host name. Two hosts with the same address in two cases are one address.
#[tokio::test]
async fn p4_5_the_address_key_is_in_lower_case() {
    let f = bare_fixture(Opts::open().runner(), |s| s.max_parallel = 10).await;
    change(&f, "inventories/production/host_vars/web-01.yml", "---\nansible_host: Same.Example.TEST\n").await;
    change(&f, "inventories/production/host_vars/web-02.yml", "---\nansible_host: SAME.example.test\n").await;
    seed(&f, &site_outline()).await;
    // The same address and the same port, but a name that differs: the check of the ports refuses the pair of hosts
    // of one run (4.4 step 7) when the user is the same.
    let r = post(&f, &ssh_body("apply", &["web-01", "web-02"])).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"), "{}", r.text());
    // One host holds `addr:same.example.test:22`: another run on the other name is busy.
    let first = post(&f, &ssh_body("apply", &["web-01"])).await;
    assert_eq!(first.status, 201, "{}", first.text());
    let second = post(&f, &ssh_body("apply", &["web-02"])).await;
    assert_eq!((second.status, second.error().as_str()), (409, "host_busy"), "{}", second.text());
    f.stop().await;
}

/// 10.20: a plan that fails at the creation of a run gives `422 plan_failed` with the reason, and no
/// run is made. The cache of the outlines is empty and the helper of the fixture fails with `spawn_failed`.
#[tokio::test]
async fn p10_20_a_plan_that_fails_at_the_creation_gives_plan_failed() {
    let f = bare_fixture(Opts::open().runner(), |_| {}).await;
    let r = post(&f, &run_body("check", &HOSTS, "[]", "")).await;
    assert_eq!((r.status, r.error().as_str()), (422, "plan_failed"), "{}", r.text());
    assert_eq!(r.member("reason").as_str(), Some("spawn_failed"));
    assert_eq!(f.events("plan.failed").len(), 1);
    assert!(f.events("run.created").is_empty());
    f.stop().await;
}
