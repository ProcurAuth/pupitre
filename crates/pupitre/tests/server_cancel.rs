// SPDX-License-Identifier: MIT OR Apache-2.0
//! Stop a run (5.23, 4.29): the effect on each status, the answer, and the action that the route asks.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_run_support;

use pupitre_core::ids::RunId;
use pupitre_core::run::{RunMode, RunRecord, RunStatus};
use pupitre_core::time::UtcMillis;
use pupitre_store::RunStore;
use pupitre_store::conformance::harness::{holds, local_host, run_id, run_record_in};
use server_common::access_support::{Answer, Question};
use server_common::*;
use server_run_support::*;

fn record(n: u64, mode: RunMode) -> RunRecord {
    let mut r = run_record_in(n, "production", &["web-01"]);
    r.volume = pupitre_core::folder::model::VolumeId::parse("main").unwrap();
    r.mode = mode;
    r
}

async fn insert(f: &Fixture, r: &RunRecord) {
    f.state.runs.create_run(r, &holds(false, vec![local_host("web-01")], 100), None).await.unwrap();
}

async fn to_running(f: &Fixture, r: &RunRecord) {
    let mut next = r.clone();
    next.status = RunStatus::Running;
    next.node = Some("node-1".to_string());
    next.started_at = Some(UtcMillis(r.created_at.0 + 500));
    f.state.runs.update_run(RunStatus::Starting, &next, None).await.unwrap();
}

fn cancel_path(id: &RunId) -> String {
    format!("/api/runs/{id}/cancel")
}

async fn cancel(f: &Fixture, id: &RunId) -> Resp {
    f.send(Req::post(&cancel_path(id))).await
}

fn runner() -> Opts {
    Opts::open().runner()
}

/// 2.19, 3.14: a cancel of a run of another volume gives the `404` of an unknown run and changes nothing.
#[tokio::test]
async fn p3_14_a_cancel_of_a_run_of_another_volume_gives_404_and_changes_nothing() {
    let f = start_fixture(runner()).await;
    let mut foreign = record(3, RunMode::Apply);
    foreign.volume = pupitre_core::folder::model::VolumeId::parse("other").unwrap();
    insert(&f, &foreign).await;
    let r = cancel(&f, &foreign.id).await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"), "{}", r.text());
    let stored = f.state.runs.get_run(&foreign.id).await.unwrap();
    assert_eq!(stored.status, RunStatus::Starting, "the run did not change");
    assert!(f.events("run.cancel").is_empty());
    f.stop().await;
}

#[tokio::test]
async fn p4_29_a_run_with_no_node_is_canceled_at_once() {
    let f = start_fixture(runner()).await;
    let a = record(1, RunMode::Apply);
    insert(&f, &a).await;
    let r = cancel(&f, &a.id).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.member("status").as_str(), Some("canceled"));
    assert!(r.member("finished_at").as_str().is_some());
    assert!(r.member("counts").as_array().is_some(), "the answer is the record of 5.19");
    let stored = f.state.runs.get_run(&a.id).await.unwrap();
    assert_eq!(stored.status, RunStatus::Canceled);
    let lines = f.events("run.cancel");
    assert_eq!(lines.len(), 1);
    assert_eq!(obj(&lines[0])["run"].as_str(), Some(a.id.to_string().as_str()));
    // The run is final now.
    let again = cancel(&f, &a.id).await;
    assert_eq!((again.status, again.error().as_str()), (409, "run_finished"));
    // 6.30, 6.31: the cancel of a run with no node ends the run here, so this route writes the line `run.finished`
    // (with no node) and counts the run in `pupitre_runs_total`.
    let finished = f.events("run.finished");
    assert_eq!(finished.len(), 1, "{finished:?}");
    let line = obj(&finished[0]);
    assert_eq!(line["run"].as_str(), Some(a.id.to_string().as_str()));
    assert_eq!(line["status"].as_str(), Some("canceled"));
    assert!(!line.contains_key("node"), "the run had no node");
    let metrics = f.ops_get("/metrics").await.text();
    assert!(metrics.contains("pupitre_runs_total{mode=\"apply\",status=\"canceled\"} 1\n"), "{metrics}");
    f.stop().await;
}

#[tokio::test]
async fn p4_29_a_running_run_gets_a_stop_request_and_a_second_call_changes_nothing() {
    let f = start_fixture(runner()).await;
    let a = record(1, RunMode::Check);
    insert(&f, &a).await;
    to_running(&f, &a).await;
    let first = cancel(&f, &a.id).await;
    assert_eq!(first.status, 200, "{}", first.text());
    // The runner node ends the run later: the status stays `running` here.
    assert_eq!(first.member("status").as_str(), Some("running"));
    let second = cancel(&f, &a.id).await;
    assert_eq!(second.status, 200, "{}", second.text());
    assert_eq!(second.member("status").as_str(), Some("running"));
    assert_eq!(f.events("run.cancel").len(), 1, "only the first request is logged");
    f.stop().await;
}

#[tokio::test]
async fn p5_23_a_unknown_run_gives_404_and_the_route_takes_no_body() {
    let f = start_fixture(runner()).await;
    let r = cancel(&f, &run_id(9)).await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    let r = f.send(Req::post("/api/runs/not-an-id/cancel")).await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    f.stop().await;
}

#[tokio::test]
async fn p3_10_the_route_asks_the_action_of_the_run_mode_on_the_pair_of_the_run() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).runner()).await;
    let check = record(1, RunMode::Check);
    let apply = record(2, RunMode::Apply);
    insert(&f, &check).await;
    insert(&f, &apply).await;
    let pdp = f.pdp.as_ref().unwrap();
    pdp.clear();
    let r = f.as_user("alice", Req::post(&cancel_path(&check.id))).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let r = f.as_user("alice", Req::post(&cancel_path(&apply.id))).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let questions: Vec<Question> = pdp.questions();
    let asked: Vec<(&str, &str)> = questions.iter().map(|q| (q.action.as_str(), q.resource.as_str())).collect();
    let pair = "service:pupitre/volume:main/inventory:production/playbook:playbooks/site.yml";
    assert_eq!(asked, [("run.check", pair), ("run.apply", pair)]);
    f.stop().await;
}

#[tokio::test]
async fn p3_10_a_stop_the_pdp_refuses_gives_403_and_changes_nothing() {
    let policy = |q: &Question| if q.action == "run.apply" { Answer::no() } else { Answer::yes() };
    let f = start_fixture(Opts::authzen(policy).runner()).await;
    let apply = record(1, RunMode::Apply);
    insert(&f, &apply).await;
    let r = f.as_user("alice", Req::post(&cancel_path(&apply.id))).await;
    assert_eq!((r.status, r.error().as_str()), (403, "forbidden"), "{}", r.text());
    assert_eq!(r.member("action").as_str(), Some("run.apply"));
    assert_eq!(f.state.runs.get_run(&apply.id).await.unwrap().status, RunStatus::Starting);
    assert!(f.events("run.cancel").is_empty());
    // An unknown run gets the question of 3.14 with the PDP that says yes: 404.
    let r = f.as_user("alice", Req::post(&cancel_path(&run_id(9)))).await;
    assert_eq!(r.status, 404);
    f.stop().await;
}
