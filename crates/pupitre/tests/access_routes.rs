// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the rule of each route (3.9, 3.10, 3.20, 3.21): a route of the router has a rule or a
//! line of 3.20, and a route with no rule gives `403 forbidden` and asks nothing.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use pupitre::server::error::{ApiError, Code};
use pupitre::server::routes::{Listener, Rule, all, rule_of};
use pupitre_core::action::Action;

#[test]
fn p3_20_each_route_of_the_router_has_a_rule() {
    // A test of the server fails when a route of the router has neither an action nor a line of 3.20.
    for route in all() {
        assert!(rule_of(route.id).is_some(), "the route {} has no rule", route.label);
    }
}

#[test]
fn p3_20_the_routes_with_no_action_are_the_ones_of_the_section() {
    let mut no_action: Vec<&str> = all()
        .iter()
        .filter(|r| matches!(rule_of(r.id), Some(Rule::Access | Rule::Channel | Rule::NoToken | Rule::Options)))
        .map(|r| r.label.as_str())
        .collect();
    no_action.sort_unstable();
    assert_eq!(
        no_action,
        [
            "GET /",
            "GET /.well-known/procurauth/actions",
            "GET /.well-known/procurauth/resources",
            "GET /api/seal-key",
            "GET /api/session",
            "GET /livez",
            "GET /metrics",
            "GET /readyz",
            "GET /static/{build}/{file}",
            "POST /api/runs/{r}/signer",
        ]
    );
}

#[test]
fn p3_20_the_ops_routes_and_the_action_document_need_no_token() {
    for route in all() {
        let no_token = rule_of(route.id) == Some(Rule::NoToken);
        let ops = route.listener == Listener::Ops;
        let document = route.pattern == "/.well-known/procurauth/actions";
        assert_eq!(no_token, ops || document, "{}", route.label);
    }
}

#[test]
fn p3_9_each_route_with_an_action_uses_one_of_the_six_actions() {
    let mut seen = Vec::new();
    for route in all() {
        match rule_of(route.id).unwrap() {
            Rule::Use(action, _) => seen.push(action),
            Rule::RunByRequestMode | Rule::RunByRunMode => {
                seen.push(Action::RunCheck);
                seen.push(Action::RunApply);
            }
            _ => {}
        }
    }
    seen.sort();
    seen.dedup();
    assert_eq!(seen, Action::ALL.to_vec(), "a request never needs another action, and each action has a route");
}

#[test]
fn p3_21_a_forbidden_error_has_the_action_of_the_route_in_its_body() {
    let body = ApiError::forbidden("run.apply").body();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["error"], "forbidden");
    assert_eq!(v["action"], "run.apply");
    assert_eq!(Code::Forbidden.status(), http::StatusCode::FORBIDDEN);
}

#[test]
fn p3_21_the_codes_of_the_access_layer_have_the_statuses_of_the_table() {
    use http::StatusCode as S;
    for (code, status) in [
        (Code::Unauthenticated, S::UNAUTHORIZED),
        (Code::Forbidden, S::FORBIDDEN),
        (Code::ApprovalCannotWait, S::FORBIDDEN),
        (Code::CeilingExceeded, S::FORBIDDEN),
        (Code::ApplyDisabled, S::FORBIDDEN),
        (Code::WrongChannel, S::FORBIDDEN),
        (Code::NotFound, S::NOT_FOUND),
        (Code::InvalidOptionsRequest, S::BAD_REQUEST),
        (Code::PdpUnavailable, S::SERVICE_UNAVAILABLE),
    ] {
        assert_eq!(code.status(), status, "{}", code.as_str());
    }
}
