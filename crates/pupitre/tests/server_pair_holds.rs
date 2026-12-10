// SPDX-License-Identifier: MIT OR Apache-2.0
//! The holders of a host on `POST /api/pair` (4.5): a live run holds its hosts when the store column
//! `holds` says it. An Apply holds. A Check holds when its pair has a task with `check_mode: false`. A plain
//! Check holds nothing. The route lists the live runs with `holds = true`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_plan_support;

use pupitre_core::json::Json;
use pupitre_core::run::RunMode;
use pupitre_store::conformance::harness::{holds, ssh_host};
use server_common::*;
use server_plan_support::*;

const PAIR: &str = r#"{"inventory":"production","playbook":"playbooks/site.yml"}"#;

fn held_by(j: &Json, host: &str) -> Option<String> {
    let targeted = j.as_object().unwrap()["targeted"].as_array().unwrap();
    let found = targeted.iter().find(|t| t.as_object().unwrap()["host"].as_str() == Some(host)).unwrap();
    found.as_object().unwrap()["held_by"].as_str().map(str::to_string)
}

/// 4.5: a live Check that holds its hosts is a holder, as an Apply is. A live Check that holds nothing is not.
#[tokio::test]
async fn p4_5_a_live_check_that_holds_its_hosts_is_a_holder() {
    let id = "pair-holds-check";
    let (f, _calls) = fixture_with_helper(id).await;
    // A plain Check on web-02: the keys are in the store, and the column `holds` is false.
    let mut plain = record(id, 1, &["web-02"]);
    plain.mode = RunMode::Check;
    store_run(&f, plain, &holds(false, vec![ssh_host("web-02", "10.0.0.2")], 10)).await;
    // A Check with `check_mode: false` on web-01.
    let mut holding = record(id, 2, &["web-01"]);
    holding.mode = RunMode::Check;
    store_run(&f, holding, &holds(true, vec![ssh_host("web-01", "10.0.0.1")], 10)).await;
    let j = f.send(Req::post("/api/pair").json(PAIR)).await.json();
    assert_eq!(held_by(&j, "web-01"), Some(run_of(2)));
    assert_eq!(held_by(&j, "web-02"), None);
    f.stop().await;
    forget(id);
}
