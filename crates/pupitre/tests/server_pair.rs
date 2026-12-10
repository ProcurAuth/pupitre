// SPDX-License-Identifier: MIT OR Apache-2.0
//! The pair (5.10): the members of the answer, the check of the request, the host states (4.27), the
//! holder of a host (4.5), the caps and the problems of the plan (10.19).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_plan_support;

use std::collections::BTreeMap;

use pupitre_core::json::Json;
use pupitre_core::plan::testkit::play;
use pupitre_core::plan::types::StepFlag;
use pupitre_core::run::RunStatus;
use pupitre_store::RunStore;
use pupitre_store::conformance::harness::{holds, local_host, ssh_host};
use server_common::*;
use server_plan_support::*;

const PAIR: &str = r#"{"inventory":"production","playbook":"playbooks/site.yml"}"#;

fn pair(body: &str) -> Req {
    Req::post("/api/pair").json(body)
}

fn obj(j: &Json) -> &BTreeMap<String, Json> {
    j.as_object().unwrap()
}

fn names(j: &Json) -> Vec<&str> {
    j.as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect()
}

fn targeted_of<'a>(j: &'a Json, host: &str) -> &'a BTreeMap<String, Json> {
    let found = obj(j)["targeted"].as_array().unwrap().iter().find(|t| obj(t)["host"].as_str() == Some(host));
    obj(found.unwrap_or_else(|| panic!("no targeted host {host}")))
}

#[tokio::test]
async fn p5_10_the_answer_has_the_members_of_the_specification() {
    let (f, _calls) = fixture_with_helper("pair-members").await;
    let r = f.send(pair(PAIR)).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.header("content-type"), Some("application/json; charset=utf-8"));
    assert_eq!(r.header("cache-control"), Some("no-store"));
    let j = r.json();
    let members: Vec<&str> = obj(&j).keys().map(String::as_str).collect();
    assert_eq!(
        members,
        [
            "holds_hosts",
            "hosts_unreadable",
            "hosts_vars",
            "plays",
            "problems_count",
            "refused_files",
            "state",
            "targeted",
            "used_files",
            "variables",
            "vault_needed"
        ]
    );
    assert_eq!(obj(&j)["state"].as_str(), Some("idle"));
    let hosts: Vec<&str> =
        obj(&j)["targeted"].as_array().unwrap().iter().map(|t| obj(t)["host"].as_str().unwrap()).collect();
    assert_eq!(hosts, ["web-01", "web-02"], "the inventory order");
    let web01 = targeted_of(&j, "web-01");
    assert_eq!(web01["groups"], Json::Arr(vec![Json::str("web")]));
    assert_eq!(web01["connection"].as_str(), Some("ssh"));
    assert_eq!(web01["state"], Json::Null);
    assert_eq!(web01["held_by"], Json::Null);
    assert_eq!(web01["last_failed"], Json::Bool(false));
    assert_eq!(obj(&j)["hosts_vars"], Json::Arr(Vec::new()));
    assert_eq!(obj(&j)["hosts_unreadable"], Json::Bool(false));
    assert_eq!(obj(&j)["vault_needed"], Json::Bool(false));
    assert_eq!(obj(&j)["holds_hosts"], Json::Bool(false));
    let play0 = obj(&obj(&j)["plays"].as_array().unwrap()[0]);
    assert_eq!(play0["hosts_expr"].as_str(), Some("web"));
    assert_eq!(play0["name"].as_str(), Some("Play 1"), "the name comes from the outline");
    assert_eq!(play0["file"].as_str(), Some("playbooks/site.yml"));
    assert_eq!(play0["forks"], Json::Int(5));
    let forks_source = obj(&play0["forks_source"]);
    assert_eq!(forks_source["source"].as_str(), Some("file"));
    assert_eq!(forks_source["file"].as_str(), Some("ansible.cfg"));
    assert_eq!(forks_source["line"], Json::Int(2));
    let batches: Vec<Vec<&str>> = play0["batches"].as_array().unwrap().iter().map(names).collect();
    assert_eq!(batches, [["web-01", "web-02"]]);
    let used: Vec<&str> =
        obj(&j)["used_files"].as_array().unwrap().iter().map(|u| obj(u)["path"].as_str().unwrap()).collect();
    assert!(used.contains(&"playbooks/site.yml"), "{used:?}");
    assert_eq!(obj(&j)["refused_files"], Json::Arr(Vec::new()));
    f.stop().await;
    forget("pair-members");
}

#[tokio::test]
async fn p5_10_the_ssh_user_is_the_winner_of_ansible_user_with_its_place() {
    let (f, _calls) = fixture_with_helper("pair-user").await;
    let j = f.send(pair(PAIR)).await.json();
    // `group_vars/web.yml` wins over `group_vars/all.yml` (10.13, 10.16).
    let web01 = targeted_of(&j, "web-01");
    assert_eq!(web01["user"].as_str(), Some("web"));
    let source = obj(&web01["user_source"]);
    assert_eq!(source["file"].as_str(), Some("inventories/production/group_vars/web.yml"));
    assert_eq!(source["line"], Json::Int(3));
    f.stop().await;
    forget("pair-user");
}

#[tokio::test]
async fn p5_10_absent_hosts_mean_all_targeted_hosts_and_an_empty_list_means_no_host() {
    let (f, _calls) = fixture_with_helper("pair-hosts").await;
    let one =
        f.send(pair(r#"{"inventory":"production","playbook":"playbooks/site.yml","hosts":["web-02"]}"#)).await.json();
    let play0 = obj(&obj(&one)["plays"].as_array().unwrap()[0]).clone();
    let batches: Vec<Vec<&str>> = play0["batches"].as_array().unwrap().iter().map(names).collect();
    assert_eq!(batches, [["web-02"]]);
    // `targeted` lists all targeted hosts, not the selected ones (5.10).
    assert_eq!(obj(&one)["targeted"].as_array().unwrap().len(), 2);
    let none = f.send(pair(r#"{"inventory":"production","playbook":"playbooks/site.yml","hosts":[]}"#)).await.json();
    let play0 = obj(&obj(&none)["plays"].as_array().unwrap()[0]).clone();
    let selected: usize = play0["batches"].as_array().unwrap().iter().map(|b| b.as_array().unwrap().len()).sum();
    assert_eq!(selected, 0);
    assert_eq!(obj(&none)["targeted"].as_array().unwrap().len(), 2);
    f.stop().await;
    forget("pair-hosts");
}

#[tokio::test]
async fn p5_10_the_shape_of_the_request_gives_400() {
    let (f, calls) = fixture_with_helper("pair-shape").await;
    for body in [
        "",
        "[]",
        "{",
        r#"{"playbook":"playbooks/site.yml"}"#,
        r#"{"inventory":"production"}"#,
        r#"{"inventory":"production","playbook":"playbooks/site.yml","extra":1}"#,
        r#"{"inventory":1,"playbook":"playbooks/site.yml"}"#,
        r#"{"inventory":"_bad","playbook":"playbooks/site.yml"}"#,
        r#"{"inventory":"production","playbook":"../site.yml"}"#,
        r#"{"inventory":"production","playbook":"playbooks/site.yml","hosts":"web-01"}"#,
        r#"{"inventory":"production","playbook":"playbooks/site.yml","hosts":["web-01","web-01"]}"#,
        r#"{"inventory":"production","playbook":"playbooks/site.yml","hosts":[1]}"#,
        r#"{"inventory":"production","playbook":"playbooks/site.yml","vars":{}}"#,
        r#"{"inventory":"production","playbook":"playbooks/site.yml","vars":[{"name":"a"}]}"#,
        r#"{"inventory":"production","playbook":"playbooks/site.yml","vars":[{"name":"a","value":1,"x":1}]}"#,
        r#"{"inventory":"production","playbook":"playbooks/site.yml","vars":[{"name":"a","value":1},{"name":"a","value":2}]}"#,
    ] {
        let r = f.send(pair(body)).await;
        assert_eq!((r.status, r.error()), (400, "bad_request".to_string()), "{body}: {}", r.text());
    }
    // A shape error comes before the helper (3.13).
    assert_eq!(count(&calls), 0);
    f.stop().await;
    forget("pair-shape");
}

#[tokio::test]
async fn p5_10_a_host_that_the_inventory_lacks_gives_400() {
    let (f, _calls) = fixture_with_helper("pair-nohost").await;
    let r = f.send(pair(r#"{"inventory":"production","playbook":"playbooks/site.yml","hosts":["stage-01"]}"#)).await;
    assert_eq!((r.status, r.error()), (400, "bad_request".to_string()), "{}", r.text());
    f.stop().await;
    forget("pair-nohost");
}

#[tokio::test]
async fn p5_10_a_name_that_feeds_no_hosts_pattern_gives_400() {
    let (f, _calls) = fixture_with_helper("pair-novar").await;
    let r = f
        .send(pair(
            r#"{"inventory":"production","playbook":"playbooks/site.yml","vars":[{"name":"release","value":"v9"}]}"#,
        ))
        .await;
    assert_eq!((r.status, r.error()), (400, "bad_request".to_string()), "{}", r.text());
    f.stop().await;
    forget("pair-novar");
}

#[tokio::test]
async fn p5_10_a_typed_value_feeds_the_hosts_pattern() {
    let id = "pair-pattern";
    let mut outline = seed_outline();
    outline.plays = vec![play(1, "{{ target_group }}", outline.plays[0].steps.clone())];
    install(id, Ok(outline));
    let f = start_fixture(opts(id)).await;
    f.write_file("playbooks/site.yml", "---\n- name: update\n  hosts: \"{{ target_group }}\"\n  tasks: []\n");
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    // No value: the pattern cannot be read (10.10).
    let j = f.send(pair(PAIR)).await.json();
    assert_eq!(obj(&j)["hosts_unreadable"], Json::Bool(true));
    assert_eq!(obj(&j)["hosts_vars"], Json::Arr(vec![Json::str("target_group")]));
    assert_eq!(obj(&j)["targeted"], Json::Arr(Vec::new()));
    // With the value, the group is read.
    let body =
        r#"{"inventory":"production","playbook":"playbooks/site.yml","vars":[{"name":"target_group","value":"web"}]}"#;
    let j = f.send(pair(body)).await.json();
    assert_eq!(obj(&j)["hosts_unreadable"], Json::Bool(false));
    let hosts: Vec<&str> =
        obj(&j)["targeted"].as_array().unwrap().iter().map(|t| obj(t)["host"].as_str().unwrap()).collect();
    assert_eq!(hosts, ["web-01", "web-02"]);
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_10_the_typed_values_have_the_bounds_of_the_limits() {
    let id = "pair-bounds";
    install(id, Ok(seed_outline()));
    let f = start_fixture(opts(id).tweak({
        let id = id.to_string();
        move |s| {
            s.volume.id = id;
            s.limits.max_run_vars = 1;
            s.limits.max_run_value_bytes = 8;
            s.limits.max_run_vars_bytes = 12;
        }
    }))
    .await;
    let body = |vars: &str| format!(r#"{{"inventory":"production","playbook":"playbooks/site.yml","vars":{vars}}}"#);
    let limit_of = |r: &Resp| (r.status, r.error(), r.member("limit").as_str().unwrap().to_string());
    // The count: two values with a bound of one.
    let r = f.send(pair(&body(r#"[{"name":"a","value":1},{"name":"b","value":2}]"#))).await;
    assert_eq!(limit_of(&r), (422, "limit_exceeded".to_string(), "limits.max_run_vars".to_string()));
    // The bytes of one value.
    let r = f.send(pair(&body(r#"[{"name":"a","value":"0123456789"}]"#))).await;
    assert_eq!(limit_of(&r), (422, "limit_exceeded".to_string(), "limits.max_run_value_bytes".to_string()));
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_10_the_bytes_of_all_values_have_a_bound() {
    let id = "pair-bytes";
    install(id, Ok(seed_outline()));
    let f = start_fixture(opts(id).tweak({
        let id = id.to_string();
        move |s| {
            s.volume.id = id;
            s.limits.max_run_vars = 5;
            s.limits.max_run_value_bytes = 100;
            s.limits.max_run_vars_bytes = 10;
        }
    }))
    .await;
    let body = r#"{"inventory":"production","playbook":"playbooks/site.yml","vars":[{"name":"a","value":"123456"},{"name":"b","value":"123456"}]}"#;
    let r = f.send(pair(body)).await;
    assert_eq!((r.status, r.error()), (422, "limit_exceeded".to_string()), "{}", r.text());
    assert_eq!(r.member("limit").as_str(), Some("limits.max_run_vars_bytes"));
    f.stop().await;
    forget(id);
}

/// 4.2: both routes measure the bytes of the variables file of 4.14, with the names, not the sum of the compact
/// values. The limit that is one byte below the file refuses; the limit that is equal to the file does not.
#[tokio::test]
async fn p4_2_the_pair_measures_the_bytes_of_the_variables_file() {
    let vars = [pupitre_core::run::RunVarValue { name: "a".into(), value: pupitre_core::json::Json::str("123") }];
    let file_bytes = pupitre_core::cmdline::vars_file_bytes(&vars).unwrap().len() as u64;
    assert!(file_bytes > 5, "the file has more bytes than the compact value");
    for (limit, refused) in [(file_bytes - 1, true), (file_bytes, false)] {
        let id = "pair-file-bytes";
        install(id, Ok(seed_outline()));
        let f = start_fixture(opts(id).tweak({
            let id = id.to_string();
            move |s| {
                s.volume.id = id;
                s.limits.max_run_vars_bytes = limit;
            }
        }))
        .await;
        let body = r#"{"inventory":"production","playbook":"playbooks/site.yml","vars":[{"name":"a","value":"123"}]}"#;
        let r = f.send(pair(body)).await;
        if refused {
            assert_eq!((r.status, r.error()), (422, "limit_exceeded".to_string()), "{}", r.text());
            assert_eq!(r.member("limit").as_str(), Some("limits.max_run_vars_bytes"));
        } else {
            assert_ne!(r.status, 422, "{}", r.text());
        }
        f.stop().await;
        forget(id);
    }
}

#[tokio::test]
async fn p5_10_the_state_is_idle_or_the_status_of_the_newest_run_of_the_pair() {
    let (f, _calls) = fixture_with_helper("pair-state").await;
    let id = "pair-state";
    // A run of another playbook does not change the state of the pair.
    let mut other = record(id, 1, &["web-01"]);
    other.playbook = path("playbooks/other.yml");
    other.status = RunStatus::Failed;
    store_run(&f, other.clone(), &holds(false, vec![], 10)).await;
    assert_eq!(obj(&f.send(pair(PAIR)).await.json())["state"].as_str(), Some("idle"));
    let mut old = record(id, 2, &["web-01"]);
    old.status = RunStatus::Failed;
    store_run(&f, old.clone(), &holds(false, vec![], 10)).await;
    let mut new = record(id, 3, &["web-01"]);
    new.status = RunStatus::Passed;
    store_run(&f, new.clone(), &holds(false, vec![], 10)).await;
    assert_eq!(obj(&f.send(pair(PAIR)).await.json())["state"].as_str(), Some("passed"));
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_10_the_state_of_a_host_follows_the_stats_of_the_newest_run_with_the_host() {
    let id = "pair-hoststate";
    let (f, _calls) = fixture_with_helper(id).await;
    // The newest run with web-01 is a run of another playbook: 4.27 says any playbook.
    let older = finished(
        record(id, 1, &["web-01", "web-02"]),
        RunStatus::Failed,
        &[("web-01", stats(3, 1, 0, 0)), ("web-02", stats(0, 0, 1, 0))],
    );
    store_run(&f, older.clone(), &holds(false, vec![], 10)).await;
    let mut newer = finished(record(id, 2, &["web-01"]), RunStatus::Failed, &[("web-01", stats(0, 0, 0, 2))]);
    newer.playbook = path("playbooks/other.yml");
    store_run(&f, newer.clone(), &holds(false, vec![], 10)).await;
    let j = f.send(pair(PAIR)).await.json();
    let web01 = targeted_of(&j, "web-01");
    assert_eq!(web01["state"].as_str(), Some("unreachable"));
    assert_eq!(web01["last_failed"], Json::Bool(true));
    let web02 = targeted_of(&j, "web-02");
    assert_eq!(web02["state"].as_str(), Some("failed"));
    assert_eq!(web02["last_failed"], Json::Bool(true));
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_10_the_stats_give_the_final_state_in_the_order_of_4_27() {
    let id = "pair-stats";
    let (f, _calls) = fixture_with_helper(id).await;
    // failed over unreachable over changed over ok over skipped.
    let record1 = finished(
        record(id, 1, &["web-01", "web-02"]),
        RunStatus::Passed,
        &[("web-01", stats(5, 2, 0, 0)), ("web-02", stats(0, 0, 0, 0))],
    );
    store_run(&f, record1.clone(), &holds(false, vec![], 10)).await;
    let j = f.send(pair(PAIR)).await.json();
    assert_eq!(targeted_of(&j, "web-01")["state"].as_str(), Some("changed"));
    assert_eq!(targeted_of(&j, "web-02")["state"].as_str(), Some("skipped"));
    assert_eq!(targeted_of(&j, "web-02")["last_failed"], Json::Bool(false));
    f.stop().await;
    forget(id);
}

fn host_result(host: &str, status: &str, seq: u64) -> Vec<u8> {
    format!(r#"{{"kind":"host_result","host":"{host}","task":"t","status":"{status}","seq":{seq},"t":"2026-01-01T00:00:00.000Z"}}"#)
        .into_bytes()
}

#[tokio::test]
async fn p5_10_a_live_run_shows_pending_or_running_and_a_final_run_with_no_stats_shows_its_last_result() {
    let id = "pair-events";
    let (f, _calls) = fixture_with_helper(id).await;
    let mut live = record(id, 1, &["web-01", "web-02"]);
    live.status = RunStatus::Running;
    store_run(&f, live.clone(), &holds(false, vec![], 10)).await;
    f.state.runs.append_events(&live.id, 1, &[host_result("web-01", "ok", 1)], None).await.unwrap();
    let j = f.send(pair(PAIR)).await.json();
    assert_eq!(targeted_of(&j, "web-01")["state"].as_str(), Some("running"));
    assert_eq!(targeted_of(&j, "web-02")["state"].as_str(), Some("pending"));
    assert_eq!(obj(&j)["state"].as_str(), Some("running"));
    f.stop().await;
    forget(id);
    // A final run with no `stats` event: the status of the last host result of the host.
    let id = "pair-events-final";
    let (f, _calls) = fixture_with_helper(id).await;
    let mut done = record(id, 1, &["web-01", "web-02"]);
    done.status = RunStatus::Lost;
    store_run(&f, done.clone(), &holds(false, vec![], 10)).await;
    let lines = [host_result("web-01", "ok", 1), host_result("web-01", "failed", 2), host_result("web-02", "ok", 3)];
    f.state.runs.append_events(&done.id, 1, &lines, None).await.unwrap();
    let j = f.send(pair(PAIR)).await.json();
    assert_eq!(targeted_of(&j, "web-01")["state"].as_str(), Some("failed"));
    assert_eq!(targeted_of(&j, "web-02")["state"].as_str(), Some("ok"));
    f.stop().await;
    forget(id);
}

/// 7.10: the route reads 100,000 events at most for the state of a host in a run with no `stats`.
#[tokio::test]
async fn p7_10_the_state_of_a_host_reads_100000_events_at_most() {
    let id = "pair-events-bound";
    let (f, _calls) = fixture_with_helper(id).await;
    let mut done = record(id, 1, &["web-01", "web-02"]);
    done.status = RunStatus::Lost;
    store_run(&f, done.clone(), &holds(false, vec![], 10)).await;
    let filler = br#"{"kind":"task","seq":1}"#.to_vec();
    let mut first = 1;
    for _ in 0..99 {
        f.state.runs.append_events(&done.id, first, &vec![filler.clone(); 1000], None).await.unwrap();
        first += 1000;
    }
    let mut page = vec![filler; 999];
    page.push(host_result("web-01", "ok", 100_000));
    f.state.runs.append_events(&done.id, first, &page, None).await.unwrap();
    first += 1000;
    f.state.runs.append_events(&done.id, first, &[host_result("web-02", "ok", 100_001)], None).await.unwrap();
    let j = f.send(pair(PAIR)).await.json();
    assert_eq!(targeted_of(&j, "web-01")["state"].as_str(), Some("ok"));
    assert_eq!(targeted_of(&j, "web-02")["state"].as_str(), Some("pending"));
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_10_held_by_names_the_live_apply_run_that_holds_the_host() {
    let id = "pair-held";
    let (f, _calls) = fixture_with_helper(id).await;
    // A run that ended holds nothing: it comes first, so the live runs do not meet it as a holder.
    let mut ended = record(id, 3, &["web-01"]);
    ended.status = RunStatus::Passed;
    store_run(&f, ended.clone(), &holds(true, vec![ssh_host("web-01", "10.0.0.1")], 10)).await;
    // The host web-01 by its name key, and the host web-02 by its address key only.
    let by_name = record(id, 1, &["web-01"]);
    store_run(&f, by_name.clone(), &holds(true, vec![ssh_host("web-01", "10.0.0.1")], 10)).await;
    let by_address = record(id, 2, &["other"]);
    store_run(&f, by_address.clone(), &holds(true, vec![ssh_host("other", "web-02")], 10)).await;
    let j = f.send(pair(PAIR)).await.json();
    assert_eq!(targeted_of(&j, "web-01")["held_by"].as_str(), Some(run_of(1).as_str()));
    assert_eq!(targeted_of(&j, "web-02")["held_by"].as_str(), Some(run_of(2).as_str()));
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_10_a_host_with_connection_local_has_no_user_and_no_holder() {
    let id = "pair-local";
    install(id, Ok(seed_outline()));
    let f = start_fixture(opts(id)).await;
    f.write_file("inventories/production/host_vars/web-02.yml", "---\nansible_connection: local\n");
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    let local = record(id, 1, &["web-02"]);
    store_run(&f, local.clone(), &holds(true, vec![local_host("web-02")], 10)).await;
    let j = f.send(pair(PAIR)).await.json();
    let web02 = targeted_of(&j, "web-02");
    assert_eq!(web02["connection"].as_str(), Some("local"));
    assert_eq!(web02["user"], Json::Null);
    assert_eq!(web02["user_source"], Json::Null);
    assert_eq!(web02["held_by"], Json::Null);
    f.stop().await;
    forget(id);
}

/// 5.10: `problems_count` counts the problems of the analysis (9.12) only. A problem of the plan (10.19)
/// is not in the count: `GET /api/plan` lists it (5.11).
#[tokio::test]
async fn p5_10_the_count_of_problems_does_not_count_the_problems_of_the_plan() {
    let id = "pair-problems";
    let (f, _calls) = fixture_with_helper(id).await;
    // The seed outline reads `nowhere`, and no layer defines it: one problem `undefined` of the plan (10.19).
    let plan = f.get("/api/plan?inventory=production&playbook=playbooks/site.yml").await.json();
    assert_eq!(obj(&plan)["problems"].as_array().unwrap().len(), 1);
    let j = f.send(pair(PAIR)).await.json();
    assert_eq!(obj(&j)["problems_count"], Json::Int(0));
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_10_the_count_of_problems_has_the_problems_of_the_analysis_of_the_used_files() {
    let id = "pair-analysis";
    let (f, _calls) = fixture_with_helper(id).await;
    // A refused vars file that the playbook uses.
    f.write_file("inventories/production/group_vars/web.yml", "---\nrelease: [\n");
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    let j = f.send(pair(PAIR)).await.json();
    let refused = obj(&j)["refused_files"].as_array().unwrap();
    assert!(
        refused.iter().any(|r| obj(r)["path"].as_str() == Some("inventories/production/group_vars/web.yml")),
        "{j:?}"
    );
    assert!(matches!(obj(&j)["problems_count"], Json::Int(n) if n >= 1));
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_10_holds_hosts_is_true_for_a_task_with_check_mode_false() {
    let id = "pair-holds";
    let mut outline = seed_outline();
    outline.plays[0].steps[0].flags = vec![StepFlag::CheckModeOff];
    install(id, Ok(outline));
    let f = start_fixture(opts(id)).await;
    let j = f.send(pair(PAIR)).await.json();
    assert_eq!(obj(&j)["holds_hosts"], Json::Bool(true));
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_10_a_pair_with_more_than_64_plays_gives_limit_exceeded() {
    let id = "pair-plays";
    let mut outline = seed_outline();
    outline.plays = (1..=65).map(|n| play(n, "web", Vec::new())).collect();
    install(id, Ok(outline));
    let f = start_fixture(opts(id)).await;
    let r = f.send(pair(PAIR)).await;
    assert_eq!((r.status, r.error()), (422, "limit_exceeded".to_string()), "{}", r.text());
    assert_eq!(r.member("limit").as_str(), Some("plays in a pair answer"));
    f.stop().await;
    forget(id);
    // A pair with exactly 64 plays is within the bound.
    let id = "pair-plays-64";
    let mut outline = seed_outline();
    outline.plays = (1..=64).map(|n| play(n, "web", Vec::new())).collect();
    install(id, Ok(outline));
    let f = start_fixture(opts(id)).await;
    let r = f.send(pair(PAIR)).await;
    assert_eq!(r.status, 200, "{}", r.text());
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_10_the_variables_are_the_run_variables_of_the_first_play() {
    let id = "pair-variables";
    let (f, _calls) = fixture_with_helper(id).await;
    f.write_file("playbooks/site.yml", "---\n- name: update web\n  hosts: web\n  vars:\n    mode: fast\n  tasks: []\n");
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    let j = f.send(pair(PAIR)).await.json();
    let rows = obj(&j)["variables"].as_array().unwrap();
    let mode = rows.iter().map(obj).find(|r| r["name"].as_str() == Some("mode")).expect("the variable mode");
    assert_eq!(mode["kind"].as_str(), Some("play"));
    assert_eq!(mode["type"].as_str(), Some("text"));
    assert_eq!(mode["value"].as_str(), Some("fast"));
    assert_eq!(mode["file"].as_str(), Some("playbooks/site.yml"));
    assert_eq!(mode["line"], Json::Int(5));
    assert_eq!(mode["read_only"], Json::Bool(false));
    assert_eq!(mode["hidden"], Json::Bool(false));
    // The key path in the form `yaml` of 5.16: the first play of the file, `vars`, the name.
    assert_eq!(mode["path"], Json::Arr(vec![Json::Int(0), Json::str("vars"), Json::str("mode")]));
    f.stop().await;
    forget(id);
}
