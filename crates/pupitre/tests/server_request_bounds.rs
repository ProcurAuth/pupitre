// SPDX-License-Identifier: MIT OR Apache-2.0
//! The bounds of one request and the notes of the stores (7.10, 6.30, 6.31, 3.13): the budget of events that one
//! request reads for the state of the hosts, the count of the live runs for the metrics, the order of the check of the
//! run request, and the log event that the open of the volume leaves.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_plan_support;
mod server_run_support;

use std::collections::BTreeMap;
use std::path::Path;

use pupitre_core::ids::RunId;
use pupitre_core::json::Json;
use pupitre_core::run::{RunRecord, RunStatus};
use pupitre_core::time::UtcMillis;
use pupitre_store::RunStore;
use pupitre_store::conformance::harness::{holds, local_host, run_record_in};
use server_common::*;

fn obj(j: &Json) -> &BTreeMap<String, Json> {
    j.as_object().unwrap()
}

fn host_result(host: &str, seq: u64) -> Vec<u8> {
    format!(r#"{{"kind":"host_result","host":"{host}","task":"t","status":"ok","seq":{seq},"t":"2026-01-01T00:00:00.000Z"}}"#)
        .into_bytes()
}

/// Append `count` event lines to a run, from the event number 1. The line `at` (counted from 1) is the host result of
/// `host`, and each other line is a filler.
async fn append_events(f: &Fixture, id: &RunId, count: u64, at: Option<(u64, &str)>) {
    let filler = br#"{"kind":"task","seq":1}"#.to_vec();
    let mut first = 1;
    while first <= count {
        let last = (first + 999).min(count);
        let page: Vec<Vec<u8>> = (first..=last)
            .map(|n| match at {
                Some((line, host)) if line == n => host_result(host, n),
                _ => filler.clone(),
            })
            .collect();
        f.state.runs.append_events(id, first, &page, None).await.unwrap();
        first = last + 1;
    }
}

// ---- 7.10: one budget of events for each request ---------------------------------------------------

mod list {
    use super::*;

    fn record(n: u64, hosts: &[&str]) -> RunRecord {
        let mut r = run_record_in(n, "production", hosts);
        r.volume = pupitre_core::folder::model::VolumeId::parse("main").unwrap();
        r
    }

    async fn live(f: &Fixture, r: &RunRecord) {
        let hosts: Vec<_> = r.hosts.iter().map(|h| local_host(h.as_str())).collect();
        f.state.runs.create_run(r, &holds(false, hosts, 100), None).await.unwrap();
        let mut next = r.clone();
        next.status = RunStatus::Running;
        next.node = Some("node-1".to_string());
        next.started_at = Some(UtcMillis(r.created_at.0 + 500));
        f.state.runs.update_run(RunStatus::Starting, &next, None).await.unwrap();
    }

    /// 7.10: the budget of 100,000 events is for one request, and the runs of the page share it. The newest run reads
    /// 60,000 events. The next run has a host result at its event 50,000, which is the event 110,000 of the request,
    /// so the host of that run shows `pending`. Read alone, the same run shows its host result.
    #[tokio::test]
    async fn p7_10_the_runs_of_one_list_share_one_budget_of_100000_events() {
        let f = start_fixture(Opts::open().runner()).await;
        let (older, newer) = (record(1, &["web-01"]), record(2, &["web-02"]));
        live(&f, &older).await;
        live(&f, &newer).await;
        append_events(&f, &newer.id, 60_000, None).await;
        append_events(&f, &older.id, 50_000, Some((50_000, "web-01"))).await;
        let list = "/api/runs?inventory=production&playbook=playbooks/site.yml";
        let j = f.get(list).await.json();
        let items = obj(&j)["items"].as_array().unwrap();
        assert_eq!(obj(&items[0])["id"].as_str(), Some(newer.id.to_string().as_str()));
        let state =
            |item: &Json| obj(&obj(item)["hosts"].as_array().unwrap()[0])["state"].as_str().unwrap().to_string();
        assert_eq!(state(&items[0]), "pending", "the newest run has no host result");
        assert_eq!(state(&items[1]), "pending", "the host result is after the budget of the request");
        // The record of the run, read alone, has its own budget.
        let alone = f.get(&format!("/api/runs/{}", older.id)).await.json();
        let counts = obj(&alone)["counts"].as_array().unwrap();
        assert_eq!(obj(&counts[0])["state"].as_str(), Some("running"), "a request of one run reads its events");
        f.stop().await;
    }
}

mod pair {
    use super::*;
    use crate::server_plan_support::*;

    /// 7.10: the budget of 100,000 events is for one request, and the runs that decide the host states of a pair
    /// share it. The run of `web-01` has 60,000 events. The run of `web-02` has its host result at its event 50,000,
    /// which is the event 110,000 of the request, so `web-02` shows `pending`.
    #[tokio::test]
    async fn p7_10_the_hosts_of_one_pair_request_share_one_budget_of_100000_events() {
        let id = "request-bounds-pair";
        let (f, _calls) = fixture_with_helper(id).await;
        let mut first = record(id, 2, &["web-01"]);
        first.status = RunStatus::Lost;
        store_run(&f, first.clone(), &holds(false, vec![], 10)).await;
        let mut second = record(id, 1, &["web-02"]);
        second.status = RunStatus::Lost;
        store_run(&f, second.clone(), &holds(false, vec![], 10)).await;
        super::append_events(&f, &first.id, 60_000, Some((10, "web-01"))).await;
        super::append_events(&f, &second.id, 50_000, Some((50_000, "web-02"))).await;
        let body = r#"{"inventory":"production","playbook":"playbooks/site.yml"}"#;
        let j = f.send(Req::post("/api/pair").json(body)).await.json();
        let state_of = |host: &str| {
            let found =
                obj(&j)["targeted"].as_array().unwrap().iter().find(|t| obj(t)["host"].as_str() == Some(host)).unwrap();
            obj(found)["state"].as_str().unwrap().to_string()
        };
        assert_eq!(state_of("web-01"), "ok");
        assert_eq!(state_of("web-02"), "pending", "the host result is after the budget of the request");
        f.stop().await;
        forget(id);
    }
}

// ---- 6.31: the count of the live runs ----------------------------------------------------------------

/// 6.31, 7.10: the metric `pupitre_runs_live` counts the live runs with one read for each live status, and each read
/// has the bound of the route of a pair (1,024 runs). A store with 1,030 runs of the status `starting` gives 1,024.
#[tokio::test]
async fn p6_31_the_live_runs_are_counted_with_a_bound_for_each_status() {
    let f = start_fixture(Opts::open().runner()).await;
    for n in 1..=1030 {
        let mut r = run_record_in(n, "production", &["web-01"]);
        r.volume = pupitre_core::folder::model::VolumeId::parse("main").unwrap();
        f.state.runs.create_run(&r, &holds(false, vec![local_host("web-01")], 5000), None).await.unwrap();
    }
    let text = f.ops_get("/metrics").await.text();
    let line = text.lines().find(|l| l.starts_with("pupitre_runs_live ")).expect("the gauge");
    assert_eq!(line, "pupitre_runs_live 1024");
    f.stop().await;
}

// ---- 3.13: the order of the checks of the run request -------------------------------------------------

/// 3.13 step 6, 4.4 step 1: for `POST /api/runs`, step 6 checks the JSON syntax only. The server checks the members
/// after the decision of the use (step 8) and before the plan and the process rule (step 9). An Apply with a member
/// that is not valid, on an instance with `allow_apply_in_open_mode = false`, gives `422 invalid_run_request` and not
/// `403 apply_disabled`.
#[tokio::test]
async fn p3_13_a_member_that_is_not_valid_comes_before_the_process_rule() {
    use crate::server_run_support::*;
    let f = fixture(Opts::open().runner().tweak(|s| s.runner_facts.as_mut().unwrap().allow_apply_in_open_mode = false))
        .await;
    let post = |body: String| f.send(Req::post("/api/runs").json(&body));
    let r = post(run_body("apply", &["web-01"], "[]", r#""unknown":1"#)).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"), "{}", r.text());
    let r = post(ssh_body("apply", &["web-01"])).await;
    assert_eq!((r.status, r.error().as_str()), (403, "apply_disabled"), "{}", r.text());
    f.stop().await;
}

// ---- 6.30, 2.12: the note of the open of the volume ---------------------------------------------------

/// The seed of the folder of the test: more entries in `.history/` than the removal of leftover temporary files reads.
/// The limits of the fixture give a bound of 1,000 x (2 x 10 + 2) = 22,000 entries.
fn many_history_entries(volume: &Path) {
    let history = volume.join(".history");
    std::fs::create_dir_all(&history).unwrap();
    for n in 0..22_001 {
        std::fs::File::create(history.join(format!("f{n}"))).unwrap();
    }
}

/// 6.30, 2.12: when the removal of leftover temporary files reaches its bound at the open, the server writes one
/// event `volume.cleanup_cut` with the folder, at the start and with no request. A request does not write it again.
#[tokio::test]
async fn p6_30_the_cut_of_the_removal_of_temporary_files_is_one_log_event_at_the_start() {
    let f = start_fixture(Opts::open().before_load(many_history_entries)).await;
    let cut = f.events("volume.cleanup_cut");
    assert_eq!(cut.len(), 1, "{:?}", f.log.lines());
    assert_eq!(obj(&cut[0])["volume"].as_str(), Some("main"));
    assert_eq!(obj(&cut[0])["path"].as_str(), Some(".history"));
    assert_eq!(obj(&cut[0])["level"].as_str(), Some("warn"));
    assert_eq!(f.get("/api/tree").await.status, 200);
    assert_eq!(f.events("volume.cleanup_cut").len(), 1, "the note is taken once");
    f.stop().await;
}

/// 6.30: a folder that stays within the bound writes no event `volume.cleanup_cut`.
#[tokio::test]
async fn p6_30_a_folder_within_the_bound_writes_no_cut_event() {
    let f = open_fixture().await;
    assert!(f.events("volume.cleanup_cut").is_empty());
    f.stop().await;
}
