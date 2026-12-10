// SPDX-License-Identifier: MIT OR Apache-2.0
//! A run from the route to the end on the profile `volume` (4.7, 4.28, 4.29, 5.19 to 5.23): the server and a
//! runner node share the stores. The node has a fake process control and fake parts of a run, so no ansible-core
//! runs.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_run_support;

use std::time::Duration;

use pupitre_core::ids::RunId;
use pupitre_core::json::Json;
use pupitre_core::plan::testkit::{outline, play, step_with_uses, use_of};
use pupitre_core::run::RunStatus;
use pupitre_runner::process::Exit;
use pupitre_store::RunStore;
use server_common::*;
use server_run_support::executor_support::{pin_hosts, until};
use server_run_support::*;

const HOSTS: [&str; 1] = ["web-01"];
const STATS: &str = r#"{"v":1,"kind":"stats","hosts":{"web-01":{"changed":1,"failed":0,"ignored":0,"ok":2,"rescued":0,"skipped":0,"unreachable":0}}}"#;

async fn post(f: &Fixture, body: &str) -> Resp {
    f.send(Req::post("/api/runs").json(body)).await
}

fn run_id(r: &Resp) -> RunId {
    RunId::parse(r.member("id").as_str().unwrap()).unwrap()
}

/// A server and a node with local hosts, so a run needs no key.
async fn local() -> (Fixture, Node) {
    let f = fixture(Opts::open().runner()).await;
    change(&f, "inventories/production/group_vars/web.yml", "---\nrelease: v1\nansible_connection: local\n").await;
    seed(&f, &site_outline()).await;
    let node = start_node(&f).await;
    (f, node)
}

fn passing() -> Script {
    Script {
        output: b"PLAY [web]\n".to_vec(),
        events: vec![r#"{"v":1,"kind":"play_start","play":"Web"}"#.to_string(), STATS.to_string()],
        exit: Some((Duration::from_millis(30), Exit::Code(0))),
        ..Script::default()
    }
}

#[tokio::test]
async fn p4_7_a_check_on_the_profile_volume_runs_to_passed() {
    let (f, mut node) = local().await;
    node.process.push(passing());
    let r = post(&f, &run_body("check", &HOSTS, "[]", "")).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let id = run_id(&r);
    let done = node.wait_status(&id, RunStatus::Passed).await;
    assert_eq!(done.mode.name(), "check");
    // The routes read what the node wrote.
    let got = f.get(&format!("/api/runs/{id}")).await;
    assert_eq!(got.status, 200, "{}", got.text());
    assert_eq!(got.member("status").as_str(), Some("passed"));
    let j = got.json();
    let counts = obj(&obj(&j)["counts"].as_array().unwrap()[0]).clone();
    assert_eq!(counts["host"].as_str(), Some("web-01"));
    assert_eq!(counts["state"].as_str(), Some("changed"));
    assert_eq!(obj(&counts["counts"])["ok"], Json::Int(2));
    assert_eq!(obj(&counts["counts"])["changed"], Json::Int(1));
    let events = f.get(&format!("/api/runs/{id}/events")).await;
    assert_eq!(events.status, 200, "{}", events.text());
    assert_eq!(events.member("complete"), Json::Bool(true));
    assert_eq!(events.member("last_seq"), Json::Int(2));
    let out = f.get(&format!("/api/runs/{id}/output")).await;
    assert_eq!(out.status, 200);
    assert_eq!(out.text(), "PLAY [web]\n");
    assert_eq!(out.header("x-pupitre-run-complete"), Some("true"));
    assert_eq!(out.header("x-pupitre-output-length"), Some("11"));
    let list = f.get("/api/runs?inventory=production&playbook=playbooks/site.yml").await;
    assert_eq!(list.status, 200, "{}", list.text());
    let j = list.json();
    let items = obj(&j)["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(obj(&items[0])["status"].as_str(), Some("passed"));
    node.stop().await;
    f.stop().await;
}

#[tokio::test]
async fn p4_7_an_apply_on_the_profile_volume_runs_to_failed_with_its_reason() {
    let (f, mut node) = local().await;
    node.process.push(Script::exits(2));
    let r = post(&f, &run_body("apply", &HOSTS, "[]", "")).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let id = run_id(&r);
    let done = node.wait_status(&id, RunStatus::Failed).await;
    assert_eq!(done.reason.map(|r| r.name()), Some("exit_code"));
    let got = f.get(&format!("/api/runs/{id}")).await;
    assert_eq!(got.member("mode").as_str(), Some("apply"));
    assert_eq!(got.member("reason").as_str(), Some("exit_code"));
    assert_eq!(got.member("exit_code"), Json::Int(2));
    node.stop().await;
    f.stop().await;
}

#[tokio::test]
async fn p4_29_a_stop_ends_a_running_run_and_a_second_stop_gives_run_finished() {
    let (f, mut node) = local().await;
    node.process.push(Script::runs());
    let r = post(&f, &run_body("apply", &HOSTS, "[]", "")).await;
    let id = run_id(&r);
    node.wait_status(&id, RunStatus::Running).await;
    let c = f.send(Req::post(&format!("/api/runs/{id}/cancel"))).await;
    assert_eq!(c.status, 200, "{}", c.text());
    let done = node.wait_status(&id, RunStatus::Canceled).await;
    assert!(done.finished_at.is_some());
    assert_eq!(f.events("run.cancel").len(), 1);
    let again = f.send(Req::post(&format!("/api/runs/{id}/cancel"))).await;
    assert_eq!((again.status, again.error().as_str()), (409, "run_finished"));
    node.stop().await;
    f.stop().await;
}

#[tokio::test]
async fn p4_5_a_second_apply_on_a_host_gives_host_busy_until_the_first_ends() {
    let f = fixture(Opts::open().runner()).await;
    let mut node = start_node(&f).await;
    pin_hosts(&node.root, &["web-01", "web-02"]);
    node.process.push(Script::runs());
    let first = post(&f, &ssh_body("apply", &HOSTS)).await;
    assert_eq!(first.status, 201, "{}", first.text());
    let id = run_id(&first);
    node.wait_status(&id, RunStatus::Running).await;
    let second = post(&f, &ssh_body("apply", &HOSTS)).await;
    assert_eq!((second.status, second.error().as_str()), (409, "host_busy"), "{}", second.text());
    let held = second.member("hosts");
    let item = obj(&held.as_array().unwrap()[0]).clone();
    assert_eq!(item["host"].as_str(), Some("web-01"));
    assert_eq!(item["run"].as_str(), Some(id.to_string().as_str()));
    // A plain Check holds nothing and never gets host_busy.
    node.process.push(Script::runs());
    let check = post(&f, &ssh_body("check", &HOSTS)).await;
    assert_eq!(check.status, 201, "{}", check.text());
    let check_id = run_id(&check);
    // The hold ends with the run.
    f.send(Req::post(&format!("/api/runs/{id}/cancel"))).await;
    node.wait_status(&id, RunStatus::Canceled).await;
    node.process.push(Script::runs());
    let third = post(&f, &ssh_body("apply", &HOSTS)).await;
    assert_eq!(third.status, 201, "{}", third.text());
    f.send(Req::post(&format!("/api/runs/{}/cancel", run_id(&third)))).await;
    f.send(Req::post(&format!("/api/runs/{check_id}/cancel"))).await;
    node.stop().await;
    f.stop().await;
}

#[tokio::test]
async fn p4_6_the_cap_counts_a_running_run_and_ends_with_the_run() {
    let f = fixture_with(Opts::open().runner(), |s| s.max_parallel = 1).await;
    change(&f, "inventories/production/group_vars/web.yml", "---\nansible_connection: local\n").await;
    seed(&f, &site_outline()).await;
    let mut node = start_node(&f).await;
    node.process.push(Script::runs());
    let first = post(&f, &run_body("check", &["web-01"], "[]", "")).await;
    assert_eq!(first.status, 201, "{}", first.text());
    let id = run_id(&first);
    node.wait_status(&id, RunStatus::Running).await;
    let busy = post(&f, &run_body("check", &["web-02"], "[]", "")).await;
    assert_eq!((busy.status, busy.error().as_str()), (409, "runner_busy"), "{}", busy.text());
    assert_eq!(busy.member("limit"), Json::Int(1));
    f.send(Req::post(&format!("/api/runs/{id}/cancel"))).await;
    node.wait_status(&id, RunStatus::Canceled).await;
    node.process.push(Script::passes());
    let next = post(&f, &run_body("check", &["web-02"], "[]", "")).await;
    assert_eq!(next.status, 201, "{}", next.text());
    node.wait_status(&run_id(&next), RunStatus::Passed).await;
    node.stop().await;
    f.stop().await;
}

/// The pair needs a vault password: a file that the hosts use holds a `!vault` value.
async fn vault_fixture() -> (Fixture, Node) {
    let f = fixture(Opts::open().runner()).await;
    change(
        &f,
        "inventories/production/group_vars/web.yml",
        "---\nansible_connection: local\nsecret: !vault |\n  $ANSIBLE_VAULT;1.1;AES256\n  6162636465666768696a6b6c6d6e6f70\n",
    )
    .await;
    seed(&f, &site_outline()).await;
    let node = start_node(&f).await;
    (f, node)
}

fn sealed_member(key_id: &str) -> String {
    let b64 = |n: usize| pupitre_runner::broker::known_hosts::base64_encode(&vec![7u8; n]);
    format!(r#""sealed":{{"key_id":"{key_id}","epk":"{}","nonce":"{}","ciphertext":"{}"}}"#, b64(32), b64(12), b64(32))
}

async fn current_key_id(f: &Fixture) -> String {
    until("the seal key exists", || async { f.state.runs.read_seal_key().await.unwrap().is_some() }).await;
    f.state.runs.read_seal_key().await.unwrap().unwrap().key_id
}

#[tokio::test]
async fn p4_4_a_pair_with_a_vault_needs_the_sealed_inputs_with_the_current_seal_key() {
    let (f, mut node) = vault_fixture().await;
    let key_id = current_key_id(&f).await;
    // No sealed inputs.
    let r = post(&f, &run_body("check", &HOSTS, "[]", "")).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"), "{}", r.text());
    assert!(r.text().contains("\"sealed\""), "{}", r.text());
    // Another seal key.
    let r = post(&f, &run_body("check", &HOSTS, "[]", &sealed_member(&"b".repeat(64)))).await;
    assert_eq!((r.status, r.error().as_str()), (409, "seal_key_changed"), "{}", r.text());
    // The current key: the run starts and the vault flag is set.
    node.process.push(Script::passes());
    let r = post(&f, &run_body("check", &HOSTS, "[]", &sealed_member(&key_id))).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let id = run_id(&r);
    let record = f.get(&format!("/api/runs/{id}")).await;
    assert_eq!(record.member("vault"), Json::Bool(true));
    assert!(!record.text().contains("sealed"), "the record holds no sealed input: {}", record.text());
    node.wait_status(&id, RunStatus::Passed).await;
    node.stop().await;
    f.stop().await;
}

#[tokio::test]
async fn p4_4_the_run_variables_follow_their_names_types_and_markers() {
    let f = bare_fixture(Opts::open().runner(), |_| {}).await;
    change(&f, "inventories/production/group_vars/web.yml", "---\nansible_connection: local\n").await;
    change(&f, "playbooks/site.yml", "---\n- name: update web\n  hosts: web\n  vars:\n    release: v1\n  tasks: []\n")
        .await;
    let used = outline(
        vec![play(1, "web", vec![step_with_uses("Show", "playbooks/site.yml", 4, vec![use_of("release")])])],
        Vec::new(),
    );
    seed(&f, &used).await;
    let ok = post(&f, &run_body("check", &HOSTS, r#"[{"name":"release","value":"v2"}]"#, "")).await;
    assert_eq!(ok.status, 201, "{}", ok.text());
    assert!(ok.member("command").as_str().unwrap().contains("release"), "{}", ok.text());
    let wrong_type = post(&f, &run_body("check", &HOSTS, r#"[{"name":"release","value":5}]"#, "")).await;
    assert_eq!((wrong_type.status, wrong_type.error().as_str()), (422, "invalid_run_request"), "{}", wrong_type.text());
    let marker = post(&f, &run_body("check", &HOSTS, r#"[{"name":"release","value":"{{ x }}"}]"#, "")).await;
    assert_eq!((marker.status, marker.error().as_str()), (422, "invalid_run_request"), "{}", marker.text());
    let twice =
        post(&f, &run_body("check", &HOSTS, r#"[{"name":"release","value":"a"},{"name":"release","value":"b"}]"#, ""))
            .await;
    assert_eq!((twice.status, twice.error().as_str()), (422, "invalid_run_request"), "{}", twice.text());
    f.stop().await;
}
