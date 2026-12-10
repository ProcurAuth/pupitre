// SPDX-License-Identifier: MIT OR Apache-2.0
//! The stored failure of a run and the problems of the plan on `GET /api/plan` (5.11, 10.19, 10.20): the answers of a stored failure are the answers of a failure on demand, and the member `problems`
//! lists the problems of the plan.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_plan_support;

use pupitre_core::json::Json;
use pupitre_core::plan::outline::{FAIL_REASONS, failed_plan_bytes, outline_bytes};
use pupitre_core::run::RunVarValue;
use pupitre_store::RunStore;
use server_common::*;
use server_plan_support::*;

const BASE: &str = "/api/plan?inventory=production&playbook=playbooks/site.yml";

/// Store a run of the pair with these bytes as its plan.
async fn run_with_plan(f: &Fixture, id: &str, n: u64, bytes: &[u8], vars: Vec<RunVarValue>) -> String {
    let mut rec = record(id, n, &["web-01"]);
    rec.vars = vars;
    store_run(f, rec.clone(), &pupitre_store::conformance::harness::holds(false, vec![], 10)).await;
    f.state.runs.put_plan(&rec.id, bytes, None).await.unwrap();
    rec.id.to_string()
}

/// 10.20: the stored failure of a run gives `422 plan_failed` with the reason, or `422 limit_exceeded`
/// with the key for the reason `limit`. A read writes no event `plan.failed` (6.30).
#[tokio::test]
async fn p10_20_a_run_with_a_stored_failure_gives_the_codes_of_a_failure_on_demand() {
    let id = "planrun-failure";
    let (f, calls) = fixture_with_helper(id).await;
    let mut n = 0;
    for reason in FAIL_REASONS.iter().filter(|r| **r != "limit") {
        n += 1;
        let run = run_with_plan(&f, id, n, &failed_plan_bytes(reason, None), Vec::new()).await;
        let r = f.get(&format!("{BASE}&run={run}")).await;
        assert_eq!((r.status, r.error()), (422, "plan_failed".to_string()), "{reason}: {}", r.text());
        assert_eq!(r.member("reason").as_str(), Some(*reason));
    }
    n += 1;
    let run = run_with_plan(&f, id, n, &failed_plan_bytes("limit", Some("runner.plan.max_files")), Vec::new()).await;
    let r = f.get(&format!("{BASE}&run={run}&host=web-01")).await;
    assert_eq!((r.status, r.error()), (422, "limit_exceeded".to_string()), "{}", r.text());
    assert_eq!(r.member("limit").as_str(), Some("runner.plan.max_files"));
    // The event `plan.failed` was written when the plan failed. A read of the stored failure writes no line.
    assert!(f.events("plan.failed").is_empty(), "{:?}", f.events("plan.failed"));
    assert_eq!(count(&calls), 0, "a stored failure runs no helper");
    f.stop().await;
    forget(id);
}

/// A stored failure that the reader refuses (an unknown member, a limit with no key, a key with no limit, an
/// unknown reason) is a defect of the store: `500 internal_error`.
#[tokio::test]
async fn p10_20_a_stored_failure_that_the_reader_refuses_is_an_internal_error() {
    let id = "planrun-bad-failure";
    let (f, _calls) = fixture_with_helper(id).await;
    let bad: [&[u8]; 4] = [
        br#"{"extra":1,"format":1,"reason":"timeout","status":"failed"}"#,
        br#"{"format":1,"reason":"limit","status":"failed"}"#,
        br#"{"format":1,"limit":"runner.plan.max_files","reason":"timeout","status":"failed"}"#,
        br#"{"format":1,"reason":"nonsense","status":"failed"}"#,
    ];
    for (n, bytes) in bad.iter().enumerate() {
        let run = run_with_plan(&f, id, n as u64 + 1, bytes, Vec::new()).await;
        let r = f.get(&format!("{BASE}&run={run}")).await;
        assert_eq!((r.status, r.error()), (500, "internal_error".to_string()), "{}", String::from_utf8_lossy(bytes));
    }
    f.stop().await;
    forget(id);
}

/// 5.11, 10.19: the answer has the member `problems`, in the form of 9.12, also with no `host`. The list
/// does not depend on `host`.
#[tokio::test]
async fn p5_11_the_answer_lists_the_problems_of_the_plan() {
    let id = "planrun-problems";
    let (f, _calls) = fixture_with_helper(id).await;
    let a = f.get(BASE).await.json();
    let b = f.get(&format!("{BASE}&host=web-01")).await.json();
    let list = a.as_object().unwrap()["problems"].as_array().unwrap();
    assert_eq!(list, b.as_object().unwrap()["problems"].as_array().unwrap());
    // The seed outline reads `nowhere`, and no layer defines it.
    assert_eq!(list.len(), 1, "{list:?}");
    let problem = list[0].as_object().unwrap();
    let members: Vec<&str> = problem.keys().map(String::as_str).collect();
    assert_eq!(members, ["change", "file", "line", "rule", "title"]);
    assert_eq!(problem["rule"].as_str(), Some("undefined"));
    assert_eq!(problem["file"].as_str(), Some("playbooks/site.yml"));
    f.stop().await;
    forget(id);
}

/// 5.11, 10.13: with `run`, the Run variables of the run are the layer `-e`. A name that the run sets is no
/// problem. The stored outline is the plan of the run.
#[tokio::test]
async fn p5_11_with_a_run_the_run_variables_are_the_layer_of_the_extra_variables() {
    let id = "planrun-extra";
    let (f, _calls) = fixture_with_helper(id).await;
    let bytes = outline_bytes(&seed_outline());
    let without = run_with_plan(&f, id, 1, &bytes, Vec::new()).await;
    let with =
        run_with_plan(&f, id, 2, &bytes, vec![RunVarValue { name: "nowhere".to_string(), value: Json::Int(1) }]).await;
    let problems = |j: Json| j.as_object().unwrap()["problems"].as_array().unwrap().len();
    assert_eq!(problems(f.get(&format!("{BASE}&run={without}")).await.json()), 1);
    assert_eq!(problems(f.get(&format!("{BASE}&run={with}")).await.json()), 0);
    f.stop().await;
    forget(id);
}

/// 10.19: a use that is guarded is no problem.
#[tokio::test]
async fn p10_19_a_guarded_use_is_no_problem() {
    use pupitre_core::plan::testkit::{step_with_uses, use_of};
    let id = "planrun-guarded";
    let mut outline = seed_outline();
    let mut guarded = use_of("nowhere");
    guarded.guarded = true;
    outline.plays[0].steps = vec![step_with_uses("t", "playbooks/site.yml", 5, vec![guarded])];
    install(id, Ok(outline));
    let f = start_fixture(opts(id)).await;
    let j = f.get(BASE).await.json();
    assert!(j.as_object().unwrap()["problems"].as_array().unwrap().is_empty());
    f.stop().await;
    forget(id);
}
