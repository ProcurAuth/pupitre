// SPDX-License-Identifier: MIT OR Apache-2.0
//! The decision of the routes of 5.10 to 5.13 in the mode `authzen`: the nodes of 3.10, the order of
//! 3.13 (the shape, then the decision, then the validation, then the helper) and the same answer for an
//! unknown and a forbidden pair (3.14).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_plan_support;

use server_common::access_support::{Answer, Question};
use server_common::*;
use server_plan_support::*;

const Q: &str = "inventory=production&playbook=playbooks/site.yml";

fn authzen(id: &str, policy: impl Fn(&Question) -> Answer + Send + Sync + 'static) -> Opts {
    let name = id.to_string();
    let id = id.to_string();
    Opts::authzen(policy).runner().tweak(move |s| s.volume.id = id).helper(forwarder(&name))
}

/// The four routes of the pair `production` and `playbooks/site.yml`.
fn routes() -> Vec<(&'static str, Req)> {
    vec![
        ("pair", Req::post("/api/pair").json(r#"{"inventory":"production","playbook":"playbooks/site.yml"}"#)),
        ("plan", Req::get(&format!("/api/plan?{Q}"))),
        ("matrix", Req::get(&format!("/api/matrix?{Q}&hosts=web-01"))),
        ("options", Req::get(&format!("/api/options?{Q}&hosts=web-01"))),
    ]
}

fn asked(f: &Fixture) -> Vec<String> {
    f.pdp
        .as_ref()
        .unwrap()
        .questions()
        .into_iter()
        .map(|q| format!("{} {} {}", q.action, q.resource, q.match_mode))
        .collect()
}

#[tokio::test]
async fn p3_10_a_pair_route_asks_file_read_on_the_volume_node_then_on_the_inventory_node() {
    let id = "access-nodes";
    install(id, Ok(seed_outline()));
    let f = start_fixture(authzen(id, |_| Answer::yes())).await;
    for (name, req) in routes() {
        f.pdp.as_ref().unwrap().clear();
        let r = f.as_user("alice", req).await;
        assert_eq!(r.status, 200, "{name}: {}", r.text());
        assert_eq!(
            asked(&f),
            [
                format!("file.read service:pupitre/volume:{id} node"),
                format!("file.read service:pupitre/volume:{id}/inventory:production node")
            ],
            "{name}"
        );
    }
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p3_13_a_refusal_on_either_node_gives_403_before_the_helper_runs() {
    for refused in ["volume", "inventory"] {
        let id = format!("access-deny-{refused}");
        let calls = install(&id, Ok(seed_outline()));
        let node = refused.to_string();
        let f = start_fixture(authzen(&id, move |q| {
            let on_inventory = q.resource.contains("/inventory:");
            if (node == "inventory") == on_inventory { Answer::no() } else { Answer::yes() }
        }))
        .await;
        for (name, req) in routes() {
            let r = f.as_user("alice", req).await;
            assert_eq!((r.status, r.error()), (403, "forbidden".to_string()), "{refused} {name}: {}", r.text());
            assert_eq!(r.member("action").as_str(), Some("file.read"));
        }
        assert_eq!(count(&calls), 0);
        f.stop().await;
        forget(&id);
    }
}

#[tokio::test]
async fn p3_14_an_unknown_pair_and_a_forbidden_pair_give_the_same_403() {
    let id = "access-unknown";
    install(id, Ok(seed_outline()));
    // The PDP refuses the service node and the inventory `production`, and allows the rest.
    let f = start_fixture(authzen(id, |q| {
        if q.resource.contains("inventory:production") { Answer::no() } else { Answer::yes() }
    }))
    .await;
    let unknown_requests = [
        ("pair", Req::post("/api/pair").json(r#"{"inventory":"nowhere","playbook":"playbooks/site.yml"}"#)),
        ("plan", Req::get("/api/plan?inventory=nowhere&playbook=playbooks/site.yml")),
        ("matrix", Req::get("/api/matrix?inventory=nowhere&playbook=playbooks/site.yml&hosts=web-01")),
        ("options", Req::get("/api/options?inventory=nowhere&playbook=playbooks/site.yml")),
    ];
    // An unknown pair: the PDP says `true` to the question of 3.14 (the node is the service), so the
    // answer is 404.
    for (name, req) in unknown_requests {
        let r = f.as_user("alice", req).await;
        assert_eq!((r.status, r.error()), (404, "not_found".to_string()), "{name}: {}", r.text());
    }
    f.stop().await;
    forget(id);
    // The PDP says `false` to the question of 3.14: the answer of an unknown pair is the 403 of a
    // pair that the subject may not read.
    let id = "access-unknown-deny";
    install(id, Ok(seed_outline()));
    let f = start_fixture(authzen(id, |_| Answer::no())).await;
    let forbidden = f.as_user("alice", Req::get(&format!("/api/plan?{Q}"))).await;
    let unknown = f.as_user("alice", Req::get("/api/plan?inventory=nowhere&playbook=playbooks/site.yml")).await;
    assert_eq!(forbidden.status, 403);
    assert_eq!(unknown.status, forbidden.status);
    assert_eq!(unknown.body, forbidden.body);
    let strip = |r: &Resp| -> Vec<(String, String)> {
        r.headers
            .iter()
            .filter(|(n, _)| !n.eq_ignore_ascii_case("x-request-id") && !n.eq_ignore_ascii_case("date"))
            .cloned()
            .collect()
    };
    assert_eq!(strip(&unknown), strip(&forbidden));
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p3_13_the_shape_comes_before_the_decision_and_the_validation_after_it() {
    let id = "access-order";
    let calls = install(id, Ok(seed_outline()));
    let f = start_fixture(authzen(id, |_| Answer::no())).await;
    // A shape error: 400 with no question to the PDP.
    f.pdp.as_ref().unwrap().clear();
    let r = f.as_user("alice", Req::get("/api/plan?inventory=production")).await;
    assert_eq!(r.status, 400, "{}", r.text());
    assert!(asked(&f).is_empty(), "{:?}", asked(&f));
    // A host that the inventory lacks is a validation error: the refusal comes first.
    let r = f.as_user("alice", Req::get(&format!("/api/plan?{Q}&host=stage-01"))).await;
    assert_eq!(r.status, 403, "{}", r.text());
    assert_eq!(count(&calls), 0);
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p3_10_a_run_of_the_pair_needs_the_same_nodes() {
    let id = "access-run";
    let calls = install(id, Ok(seed_outline()));
    let f = start_fixture(authzen(id, |_| Answer::yes())).await;
    let rec = record(id, 1, &["web-01"]);
    store_run(&f, rec.clone(), &pupitre_store::conformance::harness::holds(false, vec![], 10)).await;
    f.pdp.as_ref().unwrap().clear();
    // The run has no stored plan: 404 after the decision.
    let r = f.as_user("alice", Req::get(&format!("/api/plan?{Q}&run={}", rec.id))).await;
    assert_eq!(r.status, 404, "{}", r.text());
    assert_eq!(asked(&f).len(), 2);
    assert_eq!(count(&calls), 0);
    f.stop().await;
    forget(id);
}
