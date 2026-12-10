// SPDX-License-Identifier: MIT OR Apache-2.0
//! The host variables (5.12): the sections, the rows and the cells, the marks `overrides` and
//! `play_wins`, and the check of `hosts`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_plan_support;

use std::collections::BTreeMap;

use pupitre_core::json::Json;
use pupitre_core::plan::testkit::{set, text_value};
use pupitre_core::plan::types::SetSource;
use server_common::*;
use server_plan_support::*;

const BASE: &str = "/api/matrix?inventory=production&playbook=playbooks/site.yml";

fn obj(j: &Json) -> &BTreeMap<String, Json> {
    j.as_object().unwrap()
}

fn row<'a>(section: &'a Json, name: &str) -> &'a BTreeMap<String, Json> {
    let found = obj(section)["rows"].as_array().unwrap().iter().find(|r| obj(r)["name"].as_str() == Some(name));
    obj(found.unwrap_or_else(|| panic!("no row {name}")))
}

#[tokio::test]
async fn p5_12_the_answer_has_the_hosts_in_the_order_of_the_request_and_the_cells_of_the_winners() {
    let (f, _calls) = fixture_with_helper("matrix-members").await;
    let r = f.get(&format!("{BASE}&hosts=web-02,web-01")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.header("content-type"), Some("application/json; charset=utf-8"));
    let j = r.json();
    assert_eq!(obj(&j)["hosts"], Json::Arr(vec![Json::str("web-02"), Json::str("web-01")]));
    let sections = obj(&j)["sections"].as_array().unwrap();
    assert_eq!(sections.len(), 1, "{j:?}");
    let section = obj(&sections[0]);
    assert_eq!(section["kind"].as_str(), Some("group"));
    assert_eq!(section["label"].as_str(), Some("group_vars/web"));
    assert_eq!(section["path"].as_str(), Some("inventories/production/group_vars/"));
    let release = row(&sections[0], "release");
    assert_eq!(release["type"].as_str(), Some("text"));
    assert_eq!(release["description"], Json::Null);
    assert_eq!(release["hidden"], Json::Bool(false));
    let cells = obj(&release["cells"]);
    assert_eq!(cells.keys().map(String::as_str).collect::<Vec<_>>(), ["web-01", "web-02"]);
    let web01 = obj(&cells["web-01"]);
    assert_eq!(web01["value"].as_str(), Some("v2"));
    assert_eq!(web01["layer"].as_str(), Some("host_vars"));
    assert_eq!(web01["file"].as_str(), Some("inventories/production/host_vars/web-01.yml"));
    assert_eq!(web01["line"], Json::Int(2));
    let web02 = obj(&cells["web-02"]);
    assert_eq!(web02["value"].as_str(), Some("v1"));
    assert_eq!(web02["layer"].as_str(), Some("group_vars"));
    assert_eq!(web02["file"].as_str(), Some("inventories/production/group_vars/web.yml"));
    f.stop().await;
    forget("matrix-members");
}

#[tokio::test]
async fn p5_12_a_cell_marks_overrides_and_play_wins() {
    let id = "matrix-marks";
    let mut outline = seed_outline();
    let mut defaults = set(
        1,
        SetSource::RoleDefault,
        "roles/app/defaults/main.yml",
        vec![("release", 1, text_value("v0")), ("port", 2, text_value("80"))],
    );
    defaults.role = Some("app".to_string());
    outline.sets =
        vec![defaults, set(2, SetSource::PlayVars, "playbooks/site.yml", vec![("release", 4, text_value("play"))])];
    outline.plays[0].sets = vec![1, 2];
    install(id, Ok(outline));
    let f = start_fixture(opts(id)).await;
    let j = f.get(&format!("{BASE}&hosts=web-01,web-02")).await.json();
    let sections = obj(&j)["sections"].as_array().unwrap();
    let role = &sections[0];
    assert_eq!(obj(role)["kind"].as_str(), Some("role"));
    assert_eq!(obj(role)["label"].as_str(), Some("app defaults"));
    assert_eq!(obj(role)["path"].as_str(), Some("roles/app/defaults/"));
    // A variable that only the role defines.
    let port = obj(&obj(&row(role, "port")["cells"])["web-01"]).clone();
    assert_eq!(port["layer"].as_str(), Some("role_defaults"));
    assert_eq!(port["overrides"], Json::Bool(false));
    assert_eq!(port["play_wins"], Json::Bool(false));
    // A host layer wins over the role default, and the play defines the name too.
    let release = row(role, "release");
    let web01 = obj(&obj(&release["cells"])["web-01"]);
    assert_eq!(
        (web01["layer"].as_str(), web01["overrides"].clone(), web01["play_wins"].clone()),
        (Some("host_vars"), Json::Bool(true), Json::Bool(true))
    );
    // A group layer is no host layer: `overrides` stays false.
    let web02 = obj(&obj(&release["cells"])["web-02"]);
    assert_eq!(
        (web02["layer"].as_str(), web02["overrides"].clone(), web02["play_wins"].clone()),
        (Some("group_vars"), Json::Bool(false), Json::Bool(true))
    );
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_12_a_host_that_does_not_define_a_variable_has_no_cell_for_it() {
    let id = "matrix-nocell";
    // A row is a name that the plan reads (10.13): the step reads `only_here`.
    let mut outline = seed_outline();
    outline.plays[0].steps.push(pupitre_core::plan::testkit::step_with_uses(
        "read it",
        "playbooks/site.yml",
        7,
        vec![pupitre_core::plan::testkit::use_of("only_here")],
    ));
    install(id, Ok(outline));
    let f = start_fixture(opts(id)).await;
    f.write_file("inventories/production/host_vars/web-01.yml", "---\nrelease: v2\nonly_here: 7\n");
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    let j = f.get(&format!("{BASE}&hosts=web-01,web-02")).await.json();
    let all_rows: Vec<&Json> =
        obj(&j)["sections"].as_array().unwrap().iter().flat_map(|s| obj(s)["rows"].as_array().unwrap()).collect();
    let only = all_rows.iter().find(|r| obj(r)["name"].as_str() == Some("only_here")).expect("the row only_here");
    assert_eq!(obj(&obj(only)["cells"]).keys().map(String::as_str).collect::<Vec<_>>(), ["web-01"]);
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_12_the_shape_of_the_query_gives_400() {
    let (f, _calls) = fixture_with_helper("matrix-shape").await;
    for query in [
        "/api/matrix?inventory=production&playbook=playbooks/site.yml",
        "/api/matrix?inventory=production&playbook=playbooks/site.yml&hosts=",
        "/api/matrix?inventory=production&playbook=playbooks/site.yml&hosts=web-01,",
        "/api/matrix?inventory=production&playbook=playbooks/site.yml&hosts=web-01,web-01",
        "/api/matrix?inventory=production&playbook=playbooks/site.yml&hosts=_bad",
        "/api/matrix?playbook=playbooks/site.yml&hosts=web-01",
        "/api/matrix?inventory=production&hosts=web-01",
        "/api/matrix?inventory=production&playbook=playbooks/site.yml&hosts=web-01&extra=1",
        // A host that the inventory lacks: a validation error after the decision.
        "/api/matrix?inventory=production&playbook=playbooks/site.yml&hosts=stage-01",
    ] {
        let r = f.get(query).await;
        assert_eq!((r.status, r.error()), (400, "bad_request".to_string()), "{query}: {}", r.text());
    }
    f.stop().await;
    forget("matrix-shape");
}

#[tokio::test]
async fn p5_12_more_hosts_than_runner_max_hosts_gives_limit_exceeded() {
    let id = "matrix-bound";
    install(id, Ok(seed_outline()));
    let f = start_fixture(opts(id).tweak({
        let id = id.to_string();
        move |s| {
            s.volume.id = id;
            s.runner_facts.as_mut().unwrap().max_hosts = 1;
        }
    }))
    .await;
    let r = f.get(&format!("{BASE}&hosts=web-01,web-02")).await;
    assert_eq!((r.status, r.error()), (422, "limit_exceeded".to_string()), "{}", r.text());
    assert_eq!(r.member("limit").as_str(), Some("runner.max_hosts"));
    assert_eq!(f.get(&format!("{BASE}&hosts=web-01")).await.status, 200);
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_12_an_unknown_pair_gives_404_and_the_helper_does_not_run() {
    let (f, calls) = fixture_with_helper("matrix-unknown").await;
    let r = f.get("/api/matrix?inventory=nowhere&playbook=playbooks/site.yml&hosts=web-01").await;
    assert_eq!((r.status, r.error()), (404, "not_found".to_string()), "{}", r.text());
    assert_eq!(count(&calls), 0);
    f.stop().await;
    forget("matrix-unknown");
}
