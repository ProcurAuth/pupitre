// SPDX-License-Identifier: MIT OR Apache-2.0
//! The ops listener (5.27), the metrics (6.31), the poll of the volume (2.17) and the limits of
//! the folder (2.30).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use std::time::Duration;

use pupitre_core::json::Json;
use server_common::access_support::{Answer, Mode};
use server_common::*;

#[tokio::test]
async fn p5_27_livez_answers_ok_and_the_other_paths_are_not_found() {
    let f = open_fixture().await;
    let r = f.ops_get("/livez").await;
    assert_eq!((r.status, r.text().as_str()), (200, "ok"));
    let r = f.ops_get("/readyz").await;
    assert_eq!((r.status, r.text().as_str()), (200, "ok"));
    // The routes of the ops listener have no base path and no token. Other paths give 404.
    assert_eq!(f.ops_get("/api/session").await.status, 404);
    assert_eq!(f.ops_get("/").await.status, 404);
    let r = send(f.ops, Req::post("/livez")).await;
    assert_eq!(r.status, 405);
    let r = send(f.ops, Req::head("/livez")).await;
    assert_eq!(r.status, 200);
    assert!(r.body.is_empty());
    // The main listener has no ops route.
    assert_eq!(f.get("/livez").await.status, 404);
    assert_eq!(f.get("/metrics").await.status, 404);
    // The ops listener asks for no token in the mode `authzen`, and it has no host check.
    f.stop().await;
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    assert_eq!(f.ops_get("/livez").await.status, 200);
    let r = send_with_host(f.ops, "anything.example", Req::get("/readyz")).await;
    assert_eq!(r.status, 200);
    f.stop().await;
}

#[tokio::test]
async fn p5_27_readyz_gives_the_name_of_the_first_check_that_fails() {
    let f = open_fixture().await;
    f.state.set_store_ok(false);
    let r = f.ops_get("/readyz").await;
    assert_eq!((r.status, r.text().as_str()), (503, "store"));
    // The liveness probe is not affected.
    assert_eq!(f.ops_get("/livez").await.status, 200);
    f.state.set_store_ok(true);
    assert_eq!(f.ops_get("/readyz").await.status, 200);
    f.stop().await;
}

#[tokio::test]
async fn p5_27_the_volume_check_follows_the_limits_of_2_30() {
    let f = start_fixture(Opts::open().tweak(|s| s.folder_limits.max_volume_files = 8)).await;
    f.write_file("playbooks/x1.yml", "---\n");
    f.write_file("playbooks/x2.yml", "---\n");
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    let r = f.ops_get("/readyz").await;
    assert_eq!((r.status, r.text().as_str()), (503, "volume"));
    // The page keeps the last good state.
    assert_eq!(f.get("/api/tree").await.status, 200);
    // The operator removes the files: the next scan is within the limits.
    std::fs::remove_file(f.volume.join("playbooks/x1.yml")).unwrap();
    std::fs::remove_file(f.volume.join("playbooks/x2.yml")).unwrap();
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    assert_eq!(f.ops_get("/readyz").await.status, 200);
    f.stop().await;
}

/// 5.27: the check `volume` applies to the profile `postgres` too: the model of the folder is within the limits of
/// 2.30 in both profiles.
#[tokio::test]
async fn p5_27_the_volume_check_applies_to_the_profile_postgres_too() {
    let tweak = |s: &mut pupitre::server::state::Settings| {
        s.profile = pupitre::config::StorageProfile::Postgres;
        s.folder_limits.max_volume_files = 8;
    };
    let f = start_fixture(Opts::open().tweak(tweak)).await;
    f.write_file("playbooks/x1.yml", "---\n");
    f.write_file("playbooks/x2.yml", "---\n");
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    let r = f.ops_get("/readyz").await;
    assert_eq!((r.status, r.text().as_str()), (503, "volume"));
    f.stop().await;
}

#[tokio::test]
async fn p5_27_the_runner_lease_check_is_for_a_node_that_executes() {
    let execute = |s: &mut pupitre::server::state::Settings| s.runner_facts.as_mut().unwrap().execute = true;
    let f = start_fixture(Opts::open().runner().tweak(execute)).await;
    let r = f.ops_get("/readyz").await;
    assert_eq!((r.status, r.text().as_str()), (503, "runner_lease"));
    f.state.set_runner_started(true);
    assert_eq!(f.ops_get("/readyz").await.status, 200);
    f.stop().await;
    // An instance with `runner.execute = false` has no such check.
    let f = start_fixture(Opts::open().runner()).await;
    assert_eq!(f.ops_get("/readyz").await.status, 200);
    f.stop().await;
}

#[tokio::test]
async fn p5_27_a_pdp_outage_never_changes_readyz() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    f.pdp.as_ref().unwrap().set_mode(Mode::Status(500));
    let r = f.as_user("alice", Req::get("/api/session")).await;
    assert_eq!(r.status, 503);
    assert_eq!(f.ops_get("/readyz").await.status, 200);
    assert_eq!(f.ops_get("/livez").await.status, 200);
    // The action document still answers during an outage (3.18).
    assert_eq!(f.get("/.well-known/procurauth/actions").await.status, 200);
    f.stop().await;
}

#[tokio::test]
async fn p2_17_the_poll_task_loads_an_external_change_and_logs_it() {
    let f = start_fixture(Opts::open().poll(Duration::from_millis(50))).await;
    f.write_file("playbooks/external.yml", "---\n- hosts: all\n  tasks: []\n");
    let state = f.state.clone();
    eventually("the poll loads the file", || {
        state.volume.current().model.playbooks.iter().any(|p| p.path.as_str() == "playbooks/external.yml")
    })
    .await;
    let lines = f.events("file.changed");
    assert!(
        lines.iter().any(|l| l.as_object().unwrap()["path"].as_str() == Some("playbooks/external.yml")),
        "{lines:?}"
    );
    assert_eq!(lines[0].as_object().unwrap()["volume"].as_str(), Some("main"));
    assert_eq!(f.ops_get("/readyz").await.status, 200);
    f.stop().await;
}

#[tokio::test]
async fn p6_30_a_file_that_the_store_does_not_read_is_listed_in_rescan_rejected() {
    let f = start_fixture(Opts::open().poll(Duration::from_millis(50))).await;
    std::os::unix::fs::symlink("/etc/hostname", f.volume.join("playbooks/link.yml")).unwrap();
    let state = f.state.clone();
    eventually("the file is refused", || {
        state.volume.current().model.refused.iter().any(|r| r.path == "playbooks/link.yml")
    })
    .await;
    let lines = f.events("volume.rescan_rejected");
    assert_eq!(lines.len(), 1, "one line for one change");
    let m = lines[0].as_object().unwrap();
    assert_eq!(m["path"].as_str(), Some("playbooks/link.yml"));
    assert_eq!(m["volume"].as_str(), Some("main"));
    // 6.30: `reason` is the id of the rule of 9.3 of the first problem of the file, not a Rust name.
    assert_eq!(m["reason"].as_str(), Some("F1"));
    // The refused file has a problem in the form of 9.12, with the rule F1.
    let r = f.get("/api/rules").await;
    let rules = r.member("rules");
    let f1 =
        rules.as_array().unwrap().iter().find(|x| x.as_object().unwrap()["id"].as_str() == Some("F1")).unwrap().clone();
    assert_eq!(f1.as_object().unwrap()["files"], Json::Arr(vec![Json::str("playbooks/link.yml")]));
    f.stop().await;
}

/// 6.30, 2.17: a poll that fails writes `volume.poll_failed` with the volume and the error. It never writes
/// `runner.store_error`, the line of the runner loop.
#[tokio::test]
async fn p6_30_a_failed_poll_writes_volume_poll_failed_and_not_runner_store_error() {
    let f = start_fixture(Opts::open().poll(Duration::from_millis(50))).await;
    // A folder that the process cannot open: the walk of the poll fails.
    use std::os::unix::fs::PermissionsExt;
    let locked = f.volume.join("playbooks/locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let state = f.state.clone();
    eventually("the poll fails", || !state.store_ok()).await;
    eventually("the line is written", || !f.events("volume.poll_failed").is_empty()).await;
    let lines = f.events("volume.poll_failed");
    let m = lines[0].as_object().unwrap();
    assert_eq!(m["volume"].as_str(), Some("main"));
    assert_eq!(m["level"].as_str(), Some("error"));
    assert!(!m["error"].as_str().unwrap().is_empty());
    assert!(f.events("runner.store_error").is_empty());
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    f.stop().await;
}

fn sample(text: &str, name: &str) -> Option<f64> {
    text.lines().find(|l| l.starts_with(name)).and_then(|l| l.rsplit(' ').next()).and_then(|v| v.parse().ok())
}

#[tokio::test]
async fn p6_31_the_metrics_have_each_family_and_count_the_requests() {
    let f = open_fixture().await;
    assert_eq!(f.get("/api/session").await.status, 200);
    assert_eq!(f.get("/api/session").await.status, 200);
    assert_eq!(f.get("/api/files").await.status, 400);
    assert_eq!(f.get("/nothing").await.status, 404);
    let r = f.ops_get("/metrics").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), Some("text/plain; version=0.0.4; charset=utf-8"));
    let text = r.text();
    for family in [
        "pupitre_http_requests_total",
        "pupitre_http_request_seconds",
        "pupitre_pdp_requests_total",
        "pupitre_pdp_cache_hits_total",
        "pupitre_store_errors_total",
        "pupitre_runs_total",
        "pupitre_runs_live",
        "pupitre_runs_refused_total",
        "pupitre_signatures_total",
        "pupitre_volume_refused_files",
        "pupitre_plans_total",
        "pupitre_plan_seconds",
        "pupitre_telemetry_spans_dropped_total",
    ] {
        assert!(text.contains(&format!("# TYPE {family} ")), "{family}");
    }
    assert_eq!(
        sample(&text, "pupitre_http_requests_total{route=\"GET /api/session\",status=\"200\"}"),
        Some(2.0),
        "{text}"
    );
    assert_eq!(sample(&text, "pupitre_http_requests_total{route=\"GET /api/files\",status=\"400\"}"), Some(1.0));
    assert!(text.contains("pupitre_http_requests_total{route=\"unmatched\",status=\"404\"} 1"));
    assert_eq!(sample(&text, "pupitre_http_request_seconds_count{route=\"GET /api/session\"}"), Some(2.0));
    assert_eq!(sample(&text, "pupitre_volume_refused_files"), Some(0.0));
    assert_eq!(sample(&text, "pupitre_telemetry_spans_dropped_total"), Some(0.0));
    // No label holds a subject, a node, a host name or a value.
    assert!(!text.contains("alice") && !text.contains("web-01"));
    f.stop().await;
}

#[tokio::test]
async fn p6_31_the_metrics_follow_the_refused_files_and_the_questions_of_the_pdp() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    f.write_file("playbooks/bad.yml", "a: [\n");
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    assert_eq!(f.as_user("alice", Req::get("/api/files?path=ansible.cfg")).await.status, 200);
    let text = f.ops_get("/metrics").await.text();
    assert_eq!(sample(&text, "pupitre_volume_refused_files"), Some(1.0));
    assert_eq!(sample(&text, "pupitre_pdp_requests_total{result=\"allow\"}"), Some(1.0), "{text}");
    assert_eq!(sample(&text, "pupitre_pdp_requests_total{result=\"deny\"}"), Some(0.0));
    f.pdp.as_ref().unwrap().set_mode(Mode::Status(500));
    assert_eq!(f.as_user("alice", Req::get("/api/files?path=ansible.cfg")).await.status, 503);
    let text = f.ops_get("/metrics").await.text();
    assert_eq!(sample(&text, "pupitre_pdp_requests_total{result=\"error\"}"), Some(1.0));
    f.stop().await;
}

#[tokio::test]
async fn p6_31_runs_live_is_zero_when_the_runner_is_off() {
    let f = open_fixture().await;
    let text = f.ops_get("/metrics").await.text();
    assert_eq!(sample(&text, "pupitre_runs_live"), Some(0.0));
    f.stop().await;
}
