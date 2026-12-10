// SPDX-License-Identifier: MIT OR Apache-2.0
//! The plan (5.11): the outline of a pair, `uses` with and without `host`, and the plan of a run.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_plan_support;

use std::collections::BTreeMap;

use pupitre_core::json::Json;
use pupitre_core::plan::outline::outline_bytes;
use pupitre_core::plan::testkit::{play, step_with_uses, use_of};
use pupitre_store::RunStore;
use server_common::*;
use server_plan_support::*;

const BASE: &str = "/api/plan?inventory=production&playbook=playbooks/site.yml";

fn obj(j: &Json) -> &BTreeMap<String, Json> {
    j.as_object().unwrap()
}

fn steps_of(j: &Json) -> Vec<&BTreeMap<String, Json>> {
    obj(j)["plays"].as_array().unwrap().iter().flat_map(|p| obj(p)["steps"].as_array().unwrap()).map(obj).collect()
}

#[tokio::test]
async fn p5_11_the_answer_is_the_outline_of_10_8() {
    let (f, _calls) = fixture_with_helper("plan-outline").await;
    let r = f.get(BASE).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.header("content-type"), Some("application/json; charset=utf-8"));
    assert_eq!(r.header("cache-control"), Some("no-store"));
    let j = r.json();
    let members: Vec<&str> = obj(&j).keys().map(String::as_str).collect();
    assert_eq!(members, ["ansible", "files", "format", "playbook", "plays", "problems", "reserved", "sets", "status"]);
    assert_eq!(obj(&j)["ansible"].as_str(), Some("2.19.4"));
    assert_eq!(obj(&j)["playbook"].as_str(), Some("playbooks/site.yml"));
    assert_eq!(obj(&j)["status"].as_str(), Some("complete"));
    assert_eq!(obj(&j)["plays"].as_array().unwrap().len(), 1);
    f.stop().await;
    forget("plan-outline");
}

#[tokio::test]
async fn p5_11_with_no_host_the_steps_have_no_uses_and_with_a_host_they_have_them() {
    let (f, _calls) = fixture_with_helper("plan-uses").await;
    let without = f.get(BASE).await.json();
    let steps = steps_of(&without);
    assert_eq!(steps.len(), 2);
    assert!(steps.iter().all(|s| !s.contains_key("uses")), "{without:?}");
    let with = f.get(&format!("{BASE}&host=web-01")).await.json();
    let steps = steps_of(&with);
    let names: Vec<Vec<&str>> = steps
        .iter()
        .map(|s| s["uses"].as_array().unwrap().iter().map(|u| obj(u)["name"].as_str().unwrap()).collect())
        .collect();
    assert_eq!(names, [["release"], ["nowhere"]]);
    f.stop().await;
    forget("plan-uses");
}

#[tokio::test]
async fn p5_11_the_shape_of_the_query_gives_400() {
    let (f, _calls) = fixture_with_helper("plan-shape").await;
    for query in [
        "/api/plan",
        "/api/plan?inventory=production",
        "/api/plan?playbook=playbooks/site.yml",
        "/api/plan?inventory=_bad&playbook=playbooks/site.yml",
        "/api/plan?inventory=production&playbook=../site.yml",
        &format!("{BASE}&host=_bad"),
        &format!("{BASE}&run=not-an-id"),
        &format!("{BASE}&extra=1"),
        &format!("{BASE}&host=web-01&host=web-02"),
    ] {
        let r = f.get(query).await;
        assert_eq!((r.status, r.error()), (400, "bad_request".to_string()), "{query}: {}", r.text());
    }
    // A host that the inventory lacks is a validation error after the decision.
    let r = f.get(&format!("{BASE}&host=stage-01")).await;
    assert_eq!((r.status, r.error()), (400, "bad_request".to_string()), "{}", r.text());
    f.stop().await;
    forget("plan-shape");
}

#[tokio::test]
async fn p5_11_an_unknown_inventory_or_playbook_gives_404() {
    let (f, calls) = fixture_with_helper("plan-unknown").await;
    for query in [
        "/api/plan?inventory=nowhere&playbook=playbooks/site.yml",
        "/api/plan?inventory=production&playbook=playbooks/nowhere.yml",
    ] {
        let r = f.get(query).await;
        assert_eq!((r.status, r.error()), (404, "not_found".to_string()), "{query}: {}", r.text());
    }
    assert_eq!(count(&calls), 0, "the helper does not run for an unknown pair");
    f.stop().await;
    forget("plan-unknown");
}

/// Store the outline `outline` as the plan of the run `n` of the pair.
async fn store_plan(f: &Fixture, id: &str, n: u64, outline: &pupitre_core::plan::types::Outline) -> String {
    let rec = record(id, n, &["web-01"]);
    store_run(f, rec.clone(), &pupitre_store::conformance::harness::holds(false, vec![], 10)).await;
    f.state.runs.put_plan(&rec.id, &outline_bytes(outline), None).await.unwrap();
    rec.id.to_string()
}

#[tokio::test]
async fn p5_11_with_a_run_the_plays_and_the_steps_are_those_that_the_run_stored() {
    let id = "plan-run";
    let (f, calls) = fixture_with_helper(id).await;
    let mut stored = seed_outline();
    stored.plays =
        vec![play(1, "web", vec![step_with_uses("a stored step", "playbooks/site.yml", 9, vec![use_of("release")])])];
    let run = store_plan(&f, id, 1, &stored).await;
    let j = f.get(&format!("{BASE}&run={run}&host=web-01")).await.json();
    let steps = steps_of(&j);
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0]["name"].as_str(), Some("a stored step"));
    assert!(steps[0].contains_key("uses"));
    assert_eq!(count(&calls), 0, "the plan of a run comes from the store, not from the helper");
    // With no `host`, the stored steps have no `uses` either.
    let j = f.get(&format!("{BASE}&run={run}")).await.json();
    assert!(steps_of(&j).iter().all(|s| !s.contains_key("uses")));
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_11_a_run_that_does_not_belong_to_the_pair_gives_404() {
    let id = "plan-other-run";
    let (f, _calls) = fixture_with_helper(id).await;
    let outline = seed_outline();
    // A run of another playbook, a run of another inventory, a run of another volume, a run with no
    // stored plan and a run that does not exist.
    let mut other_playbook = record(id, 1, &["web-01"]);
    other_playbook.playbook = path("playbooks/other.yml");
    store_run(&f, other_playbook.clone(), &pupitre_store::conformance::harness::holds(false, vec![], 10)).await;
    f.state.runs.put_plan(&other_playbook.id, &outline_bytes(&outline), None).await.unwrap();
    let mut other_inventory = pupitre_store::conformance::harness::run_record_in(2, "staging", &["stage-01"]);
    other_inventory.volume = record(id, 2, &[]).volume;
    store_run(&f, other_inventory.clone(), &pupitre_store::conformance::harness::holds(false, vec![], 10)).await;
    f.state.runs.put_plan(&other_inventory.id, &outline_bytes(&outline), None).await.unwrap();
    let mut other_volume = record(id, 3, &["web-01"]);
    other_volume.volume = pupitre_core::folder::model::VolumeId::parse("elsewhere").unwrap();
    store_run(&f, other_volume.clone(), &pupitre_store::conformance::harness::holds(false, vec![], 10)).await;
    f.state.runs.put_plan(&other_volume.id, &outline_bytes(&outline), None).await.unwrap();
    let no_plan = record(id, 4, &["web-01"]);
    store_run(&f, no_plan.clone(), &pupitre_store::conformance::harness::holds(false, vec![], 10)).await;
    for run in [other_playbook.id, other_inventory.id, other_volume.id, no_plan.id]
        .map(|r| r.to_string())
        .into_iter()
        .chain([run_of(99)])
    {
        let r = f.get(&format!("{BASE}&run={run}")).await;
        assert_eq!((r.status, r.error()), (404, "not_found".to_string()), "{run}: {}", r.text());
    }
    f.stop().await;
    forget(id);
}
