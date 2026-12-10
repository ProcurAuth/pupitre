// SPDX-License-Identifier: MIT OR Apache-2.0
//! The reads of the runs (5.19, 5.20): the list, the record, the events and the output. The runs are in the
//! store as a runner node leaves them.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_run_support;

use pupitre_core::ids::RunId;
use pupitre_core::json::Json;
use pupitre_core::run::{HostStats, Place, RecordKey, RunMode, RunRecord, RunStatus};
use pupitre_core::time::UtcMillis;
use pupitre_store::RunStore;
use pupitre_store::conformance::harness::{holds, local_host, run_record_in};
use server_common::access_support::Answer;
use server_common::*;
use server_run_support::*;

fn stats(ok: u64, changed: u64, failed: u64) -> HostStats {
    HostStats { ok, changed, failed, ..HostStats::default() }
}

/// A record of the volume of the fixture. The number `n` orders the runs.
fn record(n: u64, hosts: &[&str]) -> RunRecord {
    let mut r = run_record_in(n, "production", hosts);
    r.volume = pupitre_core::folder::model::VolumeId::parse("main").unwrap();
    r
}

async fn insert(f: &Fixture, r: &RunRecord) {
    let hosts: Vec<_> = r.hosts.iter().map(|h| local_host(h.as_str())).collect();
    f.state.runs.create_run(r, &holds(false, hosts, 100), None).await.unwrap();
}

/// Move a run to `running`.
async fn start(f: &Fixture, r: &RunRecord) -> RunRecord {
    let mut next = r.clone();
    next.status = RunStatus::Running;
    next.node = Some("node-1".to_string());
    next.started_at = Some(UtcMillis(r.created_at.0 + 500));
    f.state.runs.update_run(RunStatus::Starting, &next, None).await.unwrap()
}

/// Move a run from `running` to a final status.
async fn finish(f: &Fixture, r: &RunRecord, status: RunStatus, change: impl FnOnce(&mut RunRecord)) -> RunRecord {
    let mut next = r.clone();
    next.status = status;
    next.finished_at = Some(UtcMillis(r.created_at.0 + 2000));
    change(&mut next);
    f.state.runs.update_run(RunStatus::Running, &next, None).await.unwrap()
}

async fn events(f: &Fixture, id: &RunId, first: u64, lines: &[&str]) {
    let lines: Vec<Vec<u8>> = lines.iter().map(|l| l.as_bytes().to_vec()).collect();
    f.state.runs.append_events(id, first, &lines, None).await.unwrap();
}

fn url(id: &RunId, tail: &str) -> String {
    format!("/api/runs/{id}{tail}")
}

const LIST: &str = "/api/runs?inventory=production&playbook=playbooks/site.yml";

fn host_state(j: &Json, i: usize, member: &str) -> String {
    obj(&obj(j)["hosts"].as_array().unwrap()[i])[member].as_str().unwrap().to_string()
}

#[tokio::test]
async fn p5_19_the_list_gives_the_runs_of_the_pair_newest_first_with_the_host_states() {
    let f = start_fixture(Opts::open().runner()).await;
    let a = record(1, &["web-01", "web-02"]);
    let b = record(2, &["web-01"]);
    insert(&f, &a).await;
    insert(&f, &b).await;
    let running = start(&f, &a).await;
    finish(&f, &running, RunStatus::Failed, |r| {
        r.reason = Some(pupitre_core::run::RunReason::HostFailed);
        r.stats = Some([("web-01".to_string(), stats(3, 1, 0)), ("web-02".to_string(), stats(1, 0, 1))].into());
    })
    .await;
    let r = f.get(LIST).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let j = r.json();
    let items = obj(&j)["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(obj(&items[0])["id"].as_str(), Some(b.id.to_string().as_str()));
    assert_eq!(obj(&items[0])["status"].as_str(), Some("starting"));
    assert!(!obj(&items[0]).contains_key("reason") && !obj(&items[0]).contains_key("started_at"));
    assert_eq!(host_state(&items[0], 0, "state"), "pending");
    let first = obj(&items[1]);
    assert_eq!(first["status"].as_str(), Some("failed"));
    assert_eq!(first["reason"].as_str(), Some("host_failed"));
    assert!(first.contains_key("started_at") && first.contains_key("finished_at"));
    assert_eq!(first["mode"].as_str(), Some("apply"));
    assert_eq!(first["inventory"].as_str(), Some("production"));
    assert_eq!(first["playbook"].as_str(), Some("playbooks/site.yml"));
    assert_eq!(host_state(&items[1], 0, "state"), "changed");
    assert_eq!(host_state(&items[1], 1, "state"), "failed");
    assert!(obj(&j)["now"].as_str().is_some());
    assert!(!obj(&j).contains_key("next"));
    f.stop().await;
}

#[tokio::test]
async fn p5_6_the_list_pages_with_a_cursor_and_refuses_a_cursor_of_another_list() {
    let f = start_fixture(Opts::open().runner()).await;
    for n in 1..=3 {
        insert(&f, &record(n, &["web-01"])).await;
    }
    let first = f.get(&format!("{LIST}&limit=2")).await.json();
    let items = obj(&first)["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    let next = obj(&first)["next"].as_str().unwrap().to_string();
    let second = f.get(&format!("{LIST}&limit=2&after={next}")).await.json();
    let rest = obj(&second)["items"].as_array().unwrap();
    assert_eq!(rest.len(), 1);
    assert_eq!(obj(&rest[0])["id"].as_str(), Some(run_id_text(1).as_str()));
    assert!(!obj(&second).contains_key("next"));
    // The cursor is for one pair.
    let other = f.get(&format!("/api/runs?inventory=staging&playbook=playbooks/site.yml&limit=2&after={next}")).await;
    assert_eq!((other.status, other.error().as_str()), (400, "bad_request"));
    let bad = f.get(&format!("{LIST}&after=abc")).await;
    assert_eq!(bad.status, 400);
    f.stop().await;
}

fn run_id_text(n: u64) -> String {
    pupitre_store::conformance::harness::run_id(n).to_string()
}

#[tokio::test]
async fn p5_19_the_list_refuses_a_missing_parameter_and_an_unknown_inventory() {
    let f = start_fixture(Opts::open().runner()).await;
    for path in [
        "/api/runs",
        "/api/runs?inventory=production",
        "/api/runs?playbook=playbooks/site.yml",
        "/api/runs?inventory=production&playbook=playbooks/site.yml&limit=0",
        "/api/runs?inventory=production&playbook=playbooks/site.yml&limit=1000",
        "/api/runs?inventory=production&playbook=playbooks/site.yml&limit=x",
        "/api/runs?inventory=Bad%20Name&playbook=playbooks/site.yml",
    ] {
        let r = f.get(path).await;
        assert_eq!((r.status, r.error().as_str()), (400, "bad_request"), "{path}: {}", r.text());
    }
    let r = f.get("/api/runs?inventory=nowhere&playbook=playbooks/site.yml").await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    // A pair with no run gives an empty list.
    let r = f.get("/api/runs?inventory=staging&playbook=playbooks/site.yml").await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.member("items"), Json::Arr(Vec::new()));
    f.stop().await;
}

#[tokio::test]
async fn p4_27_a_live_host_is_pending_then_running_and_the_counts_come_from_its_events() {
    let f = start_fixture(Opts::open().runner()).await;
    let a = record(1, &["web-01", "web-02"]);
    insert(&f, &a).await;
    let live = start(&f, &a).await;
    let got = f.get(&url(&a.id, "")).await;
    assert_eq!(got.status, 200, "{}", got.text());
    let j = got.json();
    let counts = obj(&j)["counts"].as_array().unwrap();
    assert_eq!(obj(&counts[0])["state"].as_str(), Some("pending"));
    events(
        &f,
        &a.id,
        1,
        &[
            r#"{"v":1,"kind":"host_result","host":"web-01","task":"a","status":"changed","step":"s"}"#,
            r#"{"v":1,"kind":"host_result","host":"web-01","task":"b","status":"ok","step":"s"}"#,
            r#"{"v":1,"kind":"host_result","host":"web-01","task":"c","status":"skipped","step":"s"}"#,
            r#"{"v":1,"kind":"host_result","host":"web-01","task":"d","status":"failed","step":"s"}"#,
        ],
    )
    .await;
    let j = f.get(&url(&a.id, "")).await.json();
    let counts = obj(&j)["counts"].as_array().unwrap();
    let first = obj(&counts[0]);
    assert_eq!(first["host"].as_str(), Some("web-01"));
    assert_eq!(first["state"].as_str(), Some("running"));
    let c = obj(&first["counts"]);
    // `ok` counts the results `ok` and `changed`. `rescued` and `ignored` are 0 before `stats`.
    assert_eq!(c["ok"], Json::Int(2));
    assert_eq!(c["changed"], Json::Int(1));
    assert_eq!(c["skipped"], Json::Int(1));
    assert_eq!(c["failed"], Json::Int(1));
    assert_eq!(c["rescued"], Json::Int(0));
    assert_eq!(c["ignored"], Json::Int(0));
    assert_eq!(obj(&counts[1])["state"].as_str(), Some("pending"));
    // A final run with no `stats` shows the status of the last result, else `pending`.
    finish(&f, &live, RunStatus::Failed, |_| {}).await;
    let j = f.get(&url(&a.id, "")).await.json();
    let counts = obj(&j)["counts"].as_array().unwrap();
    assert_eq!(obj(&counts[0])["state"].as_str(), Some("failed"));
    assert_eq!(obj(&counts[1])["state"].as_str(), Some("pending"));
    f.stop().await;
}

/// 7.10: the read of the host results stops after 100,000 events. A result after the 100,000th event does not count.
/// The route of a pair reads with the same function (`server_pair.rs`).
#[tokio::test]
async fn p7_10_the_read_of_the_host_results_stops_after_100000_events() {
    let f = start_fixture(Opts::open().runner()).await;
    let a = record(1, &["web-01", "web-02"]);
    insert(&f, &a).await;
    let live = start(&f, &a).await;
    let filler = r#"{"v":1,"kind":"task","task":"t"}"#;
    let mut first = 1;
    for _ in 0..99 {
        events(&f, &a.id, first, &vec![filler; 1000]).await;
        first += 1000;
    }
    let mut last_page = vec![filler; 999];
    last_page.push(r#"{"v":1,"kind":"host_result","host":"web-01","task":"a","status":"ok","step":"s"}"#);
    events(&f, &a.id, first, &last_page).await;
    first += 1000;
    // The event 100,001 is after the bound.
    events(
        &f,
        &a.id,
        first,
        &[r#"{"v":1,"kind":"host_result","host":"web-02","task":"a","status":"failed","step":"s"}"#],
    )
    .await;
    let j = f.get(&url(&a.id, "")).await.json();
    let counts = obj(&j)["counts"].as_array().unwrap();
    assert_eq!(obj(&counts[0])["state"].as_str(), Some("running"));
    assert_eq!(obj(&counts[1])["state"].as_str(), Some("pending"));
    finish(&f, &live, RunStatus::Failed, |_| {}).await;
    f.stop().await;
}

#[tokio::test]
async fn p5_19_the_stats_give_the_counts_and_the_record_has_no_secret() {
    let f = start_fixture(Opts::open().runner()).await;
    let a = record(1, &["web-01"]);
    insert(&f, &a).await;
    let live = start(&f, &a).await;
    finish(&f, &live, RunStatus::Passed, |r| {
        r.stats = Some(
            [("web-01".to_string(), HostStats { ok: 5, changed: 2, rescued: 1, ignored: 3, ..HostStats::default() })]
                .into(),
        );
        r.exit_code = Some(0);
    })
    .await;
    let r = f.get(&url(&a.id, "")).await;
    let j = r.json();
    let m = obj(&j);
    for key in [
        "id",
        "mode",
        "volume",
        "inventory",
        "playbook",
        "hosts",
        "command",
        "status",
        "versions",
        "created_at",
        "counts",
    ] {
        assert!(m.contains_key(key), "{key}: {}", r.text());
    }
    let counts = obj(&obj(&m["counts"].as_array().unwrap()[0])["counts"]);
    assert_eq!(counts["ok"], Json::Int(5));
    assert_eq!(counts["rescued"], Json::Int(1));
    assert_eq!(counts["ignored"], Json::Int(3));
    assert_eq!(obj(&m["counts"].as_array().unwrap()[0])["state"].as_str(), Some("changed"));
    assert!(!m.contains_key("relay"));
    // The member `mac` has 128 characters (4.35). The record holds no vault password and no private key.
    assert_eq!(m["mac"].as_str().map(str::len), Some(128));
    for word in ["private", "sealed", "passphrase", "password"] {
        assert!(!r.text().contains(word), "{word}: {}", r.text());
    }
    f.stop().await;
}

#[tokio::test]
async fn p5_19_a_live_run_with_a_page_key_has_the_relay_member() {
    let f = start_fixture(Opts::open().runner()).await;
    let mut a = record(1, &["web-01"]);
    a.mode = RunMode::Check;
    a.key = Some(RecordKey {
        key_type: pupitre_core::run::KeyType::Ed25519,
        public_key: ed25519_key(1),
        fingerprint: "SHA256:abc".to_string(),
        place: Place::Page,
    });
    insert(&f, &a).await;
    start(&f, &a).await;
    // No poll yet: the relay is detached, and the stop time is the start plus 40 s plus the grace (120 s).
    let j = f.get(&url(&a.id, "")).await.json();
    let relay = obj(&obj(&j)["relay"]).clone();
    assert_eq!(relay["state"].as_str(), Some("detached"));
    assert_eq!(relay["stop_at"].as_str(), Some(UtcMillis(a.created_at.0 + 500 + 160_000).to_string().as_str()));
    // A key of the place `server` has no relay.
    let mut b = record(2, &["web-02"]);
    b.key = Some(RecordKey { place: Place::Server, ..a.key.clone().unwrap() });
    insert(&f, &b).await;
    start(&f, &b).await;
    let j = f.get(&url(&b.id, "")).await.json();
    assert!(!obj(&j).contains_key("relay"));
    f.stop().await;
}

#[tokio::test]
async fn p5_19_an_unknown_run_or_a_text_that_is_no_id_gives_404() {
    let f = start_fixture(Opts::open().runner()).await;
    for tail in ["", "/events", "/output"] {
        let r = f.get(&url(&run_id_of(9), tail)).await;
        assert_eq!((r.status, r.error().as_str()), (404, "not_found"), "{tail}");
        let r = f.get(&format!("/api/runs/not-an-id{tail}")).await;
        assert_eq!((r.status, r.error().as_str()), (404, "not_found"), "{tail}");
    }
    f.stop().await;
}

/// 2.19, 3.14: a record of another volume is no run of this volume. Each read of the run gives the `404` of an
/// unknown run, and the list of the pair does not show it. The node of a run comes from the volume of the
/// instance, so a run of another volume must never be read as a run of this one.
#[tokio::test]
async fn p3_14_a_run_of_another_volume_gives_404_on_each_read() {
    let f = start_fixture(Opts::open().runner()).await;
    let mut foreign = record(7, &["web-01"]);
    foreign.volume = pupitre_core::folder::model::VolumeId::parse("other").unwrap();
    insert(&f, &foreign).await;
    for tail in ["", "/events", "/output"] {
        let r = f.get(&url(&foreign.id, tail)).await;
        assert_eq!((r.status, r.error().as_str()), (404, "not_found"), "{tail}: {}", r.text());
    }
    f.stop().await;
}

fn run_id_of(n: u64) -> RunId {
    pupitre_store::conformance::harness::run_id(n)
}

#[tokio::test]
async fn p5_20_the_events_page_with_after_and_limit_and_tell_when_the_run_is_complete() {
    let f = start_fixture(Opts::open().runner()).await;
    let a = record(1, &["web-01"]);
    insert(&f, &a).await;
    let live = start(&f, &a).await;
    events(
        &f,
        &a.id,
        1,
        &[
            r#"{"v":1,"kind":"playbook_start","seq":1}"#,
            r#"{"v":1,"kind":"play_start","seq":2}"#,
            r#"{"v":1,"kind":"stats","seq":3}"#,
        ],
    )
    .await;
    let all = f.get(&url(&a.id, "/events")).await;
    assert_eq!(all.status, 200, "{}", all.text());
    assert_eq!(all.member("last_seq"), Json::Int(3));
    assert_eq!(all.member("complete"), Json::Bool(false));
    assert_eq!(all.member("truncated"), Json::Bool(false));
    assert_eq!(all.member("items").as_array().unwrap().len(), 3);
    let page = f.get(&url(&a.id, "/events?after=1&limit=1")).await;
    assert_eq!(page.member("last_seq"), Json::Int(2));
    assert_eq!(page.member("items").as_array().unwrap().len(), 1);
    // No line above `after`: `last_seq` equals `after`.
    let none = f.get(&url(&a.id, "/events?after=3")).await;
    assert_eq!(none.member("last_seq"), Json::Int(3));
    assert_eq!(none.member("items"), Json::Arr(Vec::new()));
    // A final run, and a page with fewer lines than the limit, is complete.
    finish(&f, &live, RunStatus::Passed, |r| r.events_truncated = Some(true)).await;
    let all = f.get(&url(&a.id, "/events")).await;
    assert_eq!(all.member("complete"), Json::Bool(true));
    assert_eq!(all.member("truncated"), Json::Bool(true));
    let full = f.get(&url(&a.id, "/events?limit=3")).await;
    assert_eq!(full.member("complete"), Json::Bool(false));
    for bad in ["after=x", "after=-1", "limit=0", "limit=101", "limit=x"] {
        let r = f.get(&url(&a.id, &format!("/events?{bad}"))).await;
        assert_eq!((r.status, r.error().as_str()), (400, "bad_request"), "{bad}");
    }
    f.stop().await;
}

#[tokio::test]
async fn p5_20_the_output_gives_the_bytes_from_the_offset_with_its_headers() {
    let f = start_fixture(Opts::open().runner()).await;
    let a = record(1, &["web-01"]);
    insert(&f, &a).await;
    let live = start(&f, &a).await;
    f.state.runs.append_output(&a.id, 0, b"0123456789", None).await.unwrap();
    let r = f.get(&url(&a.id, "/output")).await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body, b"0123456789");
    assert_eq!(r.header("content-type"), Some("application/octet-stream"));
    assert_eq!(r.header("x-pupitre-output-length"), Some("10"));
    assert_eq!(r.header("x-pupitre-run-complete"), Some("false"));
    assert_eq!(r.header("x-pupitre-output-truncated"), Some("false"));
    let r = f.get(&url(&a.id, "/output?offset=4&limit=3")).await;
    assert_eq!(r.body, b"456");
    assert_eq!(r.header("x-pupitre-output-length"), Some("10"));
    let r = f.get(&url(&a.id, "/output?offset=50")).await;
    assert_eq!(r.status, 200);
    assert!(r.body.is_empty());
    assert_eq!(r.header("x-pupitre-output-length"), Some("10"));
    finish(&f, &live, RunStatus::Passed, |r| r.output_truncated = Some(true)).await;
    let r = f.get(&url(&a.id, "/output")).await;
    assert_eq!(r.header("x-pupitre-run-complete"), Some("true"));
    assert_eq!(r.header("x-pupitre-output-truncated"), Some("true"));
    for bad in ["offset=x", "offset=-1", "limit=0", "limit=1048577", "limit=x"] {
        let r = f.get(&url(&a.id, &format!("/output?{bad}"))).await;
        assert_eq!((r.status, r.error().as_str()), (400, "bad_request"), "{bad}");
    }
    f.stop().await;
}

#[tokio::test]
async fn p3_14_the_run_reads_ask_file_read_on_the_inventory_and_an_unknown_run_follows_the_unknown_rule() {
    // The PDP refuses `file.read` on the inventory `production` only.
    let policy = |q: &server_common::access_support::Question| {
        if q.resource.ends_with("inventory:production") { Answer::no() } else { Answer::yes() }
    };
    let f = start_fixture(Opts::authzen(policy).runner()).await;
    let a = record(1, &["web-01"]);
    insert(&f, &a).await;
    for tail in ["", "/events", "/output"] {
        let r = f.as_user("alice", Req::get(&url(&a.id, tail))).await;
        assert_eq!((r.status, r.error().as_str()), (403, "forbidden"), "{tail}: {}", r.text());
        assert_eq!(r.member("action").as_str(), Some("file.read"));
    }
    let r = f.as_user("alice", Req::get(LIST)).await;
    assert_eq!((r.status, r.error().as_str()), (403, "forbidden"));
    // An unknown run: the question of 3.14 asks `file.read` on the service. A true answer gives 404.
    let r = f.as_user("alice", Req::get(&url(&run_id_of(9), ""))).await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"), "{}", r.text());
    f.stop().await;
    let f = start_fixture(Opts::authzen(|_| Answer::no()).runner()).await;
    let r = f.as_user("alice", Req::get(&url(&run_id_of(9), ""))).await;
    assert_eq!((r.status, r.error().as_str()), (403, "forbidden"), "{}", r.text());
    f.stop().await;
}

#[tokio::test]
async fn p3_3_the_run_routes_give_404_with_the_runner_off() {
    let f = open_fixture().await;
    for (method, path) in [
        ("GET", LIST.to_string()),
        ("GET", url(&run_id_of(1), "")),
        ("GET", url(&run_id_of(1), "/events")),
        ("GET", url(&run_id_of(1), "/output")),
        ("POST", url(&run_id_of(1), "/cancel")),
        ("POST", "/api/runs".to_string()),
    ] {
        let r = f.send(Req::method(&path, method)).await;
        assert_eq!((r.status, r.error().as_str()), (404, "not_found"), "{method} {path}: {}", r.text());
    }
    f.stop().await;
}
