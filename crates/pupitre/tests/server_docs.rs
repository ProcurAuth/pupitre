// SPDX-License-Identifier: MIT OR Apache-2.0
//! The code agrees with the tables of the specification, in both directions: the actions and the
//! nodes of 3.9, the action names of 3.12, the codes of 5.4, the routes of 5.7 with their rules,
//! and the headers of 7.5. A heading that the test does not find fails the test with its name.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use http::Method;
use pupitre::server::error::Code;
use pupitre::server::headers::{CSP, PERMISSIONS_POLICY, SECURITY_HEADERS, X_REQUEST_ID};
use pupitre::server::routes::{self, BodyKind, Listener, Query, Rule};
use pupitre_core::action::{Action, NodeType};

const ACCESS: &str = include_str!("../../../docs/03-access.md");
const API: &str = include_str!("../../../docs/05-api.md");
const SECURITY: &str = include_str!("../../../docs/07-security-and-limits.md");

/// The text of the section that starts at `heading` and ends at `next`.
fn section<'a>(text: &'a str, file: &str, heading: &str, next: &str) -> &'a str {
    let after = text.split(heading).nth(1).unwrap_or_else(|| panic!("the heading {heading:?} is not in {file}"));
    after.split(next).next().unwrap_or_else(|| panic!("the heading {next:?} is not in {file}"))
}

/// The cells of a table row.
fn cells(line: &str) -> Vec<String> {
    line.trim().trim_matches('|').split('|').map(|c| c.trim().to_string()).collect()
}

/// The text of a cell with no code marks.
fn plain(cell: &str) -> String {
    cell.replace('`', "")
}

/// The rows of the tables of a section whose first cell starts with a code mark.
fn code_rows(section: &str) -> Vec<Vec<String>> {
    section.lines().filter(|l| l.starts_with("| `")).map(cells).collect()
}

// ---- 3.9 and 3.12: the actions ----------------------------------------------------------------

/// The types of the node of an action, as the column Node of 3.9 writes them.
fn node_types_of_cell(cell: &str) -> Vec<NodeType> {
    let text = cell.split(" (").next().unwrap_or("");
    match text {
        "volume or inventory" => vec![NodeType::Volume, NodeType::Inventory],
        "pair" | "pair (playbook under inventory)" => vec![NodeType::Playbook],
        "service" => vec![NodeType::Service],
        other => panic!("3.9: the node {other:?} is not known to the test"),
    }
}

/// The types that the action document lists for a node: the node and each type above it.
fn chain_of(deepest: NodeType) -> Vec<NodeType> {
    let all = [NodeType::Service, NodeType::Volume, NodeType::Inventory, NodeType::Playbook];
    all.into_iter().take_while(|t| *t <= deepest).collect()
}

#[test]
fn p3_9_the_actions_and_their_nodes_match_both_ways() {
    let rows = code_rows(section(ACCESS, "docs/03-access.md", "### 3.9 The actions", "### 3.10"));
    let names: Vec<String> = rows.iter().map(|r| plain(&r[0])).collect();
    let code_names: Vec<&str> = Action::ALL.iter().map(|a| a.name()).collect();
    assert_eq!(names, code_names, "the rows of 3.9 and Action::ALL have the same names in the same order");
    for row in &rows {
        let action = Action::from_name(&plain(&row[0])).unwrap();
        let node_types = node_types_of_cell(&row[1]);
        let deepest = *node_types.iter().max().unwrap();
        assert_eq!(action.resource_types(), chain_of(deepest), "the types of {}", action.name());
    }
}

#[test]
fn p3_12_the_block_lists_the_actions_and_the_types_of_the_code() {
    let text = section(ACCESS, "docs/03-access.md", "### 3.12 The action document", "### 3.13");
    let block = text.split("```json\n").nth(1).expect("3.12 has a JSON block").split("```").next().unwrap();
    let doc: serde_json::Value = serde_json::from_str(block).unwrap();
    let listed: Vec<&str> = doc["actions"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap()).collect();
    let code_names: Vec<&str> = Action::ALL.iter().map(|a| a.name()).collect();
    assert_eq!(listed, code_names);
    for entry in doc["actions"].as_array().unwrap() {
        let action = Action::from_name(entry["name"].as_str().unwrap()).unwrap();
        let types: Vec<&str> =
            entry["resource_types"].as_array().unwrap().iter().map(|t| t.as_str().unwrap()).collect();
        let code_types: Vec<&str> = action.resource_types().iter().map(|t| t.name()).collect();
        assert_eq!(types, code_types, "{}", action.name());
        assert_eq!(entry["description"].as_str().unwrap(), action.description(), "{}", action.name());
        let limits: Vec<&str> = entry
            .get("limits")
            .map(|l| l.as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect())
            .unwrap_or_default();
        assert_eq!(limits, action.ceilings(), "{}", action.name());
    }
    let types: Vec<&str> =
        doc["resource_types"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(types, ["volume", "inventory", "playbook"]);
}

// ---- 5.4: the codes ---------------------------------------------------------------------------

#[test]
fn p5_4_the_codes_and_the_statuses_match_both_ways() {
    let rows: Vec<(u16, String)> = section(API, "docs/05-api.md", "### 5.4 Errors", "### 5.5")
        .lines()
        .filter(|l| l.starts_with("| 4") || l.starts_with("| 5"))
        .map(cells)
        .map(|c| (c[0].parse().unwrap(), plain(&c[1])))
        .collect();
    assert_eq!(rows.len(), Code::ALL.len(), "the table of 5.4 and Code::ALL have the same size");
    let spec_codes: Vec<&str> = rows.iter().map(|(_, c)| c.as_str()).collect();
    let code_codes: Vec<&str> = Code::ALL.iter().map(|c| c.as_str()).collect();
    assert_eq!(spec_codes, code_codes, "the same codes in the same order");
    for (status, code) in &rows {
        let found = Code::ALL.iter().find(|c| c.as_str() == code).unwrap_or_else(|| panic!("no code {code}"));
        assert_eq!(found.status().as_u16(), *status, "{code}");
    }
    for code in Code::ALL {
        // The message is a fixed English text with no value (5.4).
        assert!(code.message().ends_with('.'), "{}", code.as_str());
        // `retryable` is true only for the codes of 503, except `store_over_limit` (5.4).
        let expected = code.status().as_u16() == 503 && code.as_str() != "store_over_limit";
        assert_eq!(code.retryable(), expected, "{}", code.as_str());
        // `Retry-After: 1` is the header of `server_busy` only (5.4).
        assert_eq!(code.retry_after(), (code.as_str() == "server_busy").then_some(1), "{}", code.as_str());
    }
}

// ---- 5.7: the routes --------------------------------------------------------------------------

/// The names between code marks in a part of a cell, with no `?`.
fn names_of(text: &str) -> Vec<String> {
    text.split('`').skip(1).step_by(2).map(|n| n.trim_end_matches('?').to_string()).collect()
}

/// The part of the cell Request that names the query: from `Query` to the next full stop.
fn query_of(request: &str) -> Vec<String> {
    match request.find("Query") {
        None => Vec::new(),
        Some(i) => {
            let rest = &request[i + "Query".len()..];
            names_of(rest.split(". ").next().unwrap_or(""))
        }
    }
}

/// The two cells of the rule of a route, as 5.7 writes them: the action and the node. The text in
/// brackets at the end of the action cell is a reference, so the test drops it.
fn rule_cells(rule: Rule) -> (String, String) {
    match rule {
        Rule::NoToken => ("none, no token".to_string(), "none".to_string()),
        Rule::Access => ("none".to_string(), "none".to_string()),
        Rule::Channel => ("none: the channel".to_string(), "none".to_string()),
        Rule::Options => ("The questions of 3.16".to_string(), "none".to_string()),
        Rule::Use(action, node) => (action.name().to_string(), node.spec_text().to_string()),
        Rule::RunByRequestMode => ("run.check or run.apply".to_string(), "pair".to_string()),
        Rule::RunByRunMode => ("the action of the run mode".to_string(), "pair of the run".to_string()),
    }
}

fn without_reference(cell: &str) -> String {
    let text = plain(cell);
    match text.rfind(" (") {
        Some(i) if text.ends_with(')') => text[..i].to_string(),
        _ => text,
    }
}

#[test]
fn p5_7_each_route_is_in_the_router_with_its_action_node_query_and_body() {
    let rows = code_rows(section(API, "docs/05-api.md", "### 5.7 The route table", "### 5.8"));
    let router = routes::all();
    assert_eq!(rows.len(), router.len(), "the table of 5.7 and the router have the same count of routes");
    for (row, spec) in rows.iter().zip(router) {
        let label = plain(&row[0]);
        assert_eq!(label, spec.label, "the row and the route are in the same order");
        let rule = routes::rule_of(spec.id).unwrap_or_else(|| panic!("{label} has no rule"));
        let (action, node) = rule_cells(rule);
        assert_eq!(without_reference(&row[1]), action, "the action of {label}");
        assert_eq!(plain(&row[2]), node, "the node of {label}");
        // The query parameters.
        let query = query_of(&row[3]);
        match spec.query {
            Query::Names(names) => assert_eq!(query, names, "the query of {label}"),
            Query::Own => assert!(
                row[3].starts_with("Query of 3.16") || row[3] == "none",
                "{label}: a route that reads its own query has the text of 3.16 or none: {}",
                row[3]
            ),
        }
        // The body.
        let has_body = row[3].contains("Body") || row[3].starts_with("The run request");
        assert_eq!(spec.body == BodyKind::Json, has_body, "the body of {label}");
        // The listener (5.1): the last three rows are the ops listener.
        let ops = matches!(label.as_str(), "GET /livez" | "GET /readyz" | "GET /metrics");
        assert_eq!(spec.listener == Listener::Ops, ops, "the listener of {label}");
    }
}

/// 5.7: each code in the column Errors is a code of 5.4. The five routes that read a plan name `plan_failed`.
#[test]
fn p5_7_the_errors_column_names_codes_of_5_4_and_the_plan_routes_have_plan_failed() {
    let rows = code_rows(section(API, "docs/05-api.md", "### 5.7 The route table", "### 5.8"));
    for row in &rows {
        for code in names_of(&row[5]) {
            assert!(Code::ALL.iter().any(|c| c.as_str() == code), "{}: `{code}` is not a code of 5.4", plain(&row[0]));
        }
    }
    for label in ["POST /api/pair", "GET /api/plan", "GET /api/matrix", "GET /api/options", "POST /api/runs"] {
        let row = rows.iter().find(|r| plain(&r[0]) == label).unwrap_or_else(|| panic!("no row {label}"));
        assert!(names_of(&row[5]).iter().any(|c| c == "plan_failed"), "{label}: {}", row[5]);
    }
}

#[test]
fn p5_7_the_router_finds_each_route_of_the_table() {
    let rows = code_rows(section(API, "docs/05-api.md", "### 5.7 The route table", "### 5.8"));
    for row in rows {
        let label = plain(&row[0]);
        let (method, path) = label.split_once(' ').unwrap();
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        // Fill each variable of the pattern with a value.
        let concrete = path
            .replace("{r}", "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42")
            .replace("{name}", "deploy-key")
            .replace("{build}", "4e1c7a0b93d2")
            .replace("{file}", "js/main.js");
        let listener = if matches!(path, "/livez" | "/readyz" | "/metrics") { Listener::Ops } else { Listener::Main };
        match routes::route(listener, &method, concrete.trim_start_matches('/')) {
            routes::Matched::Route(spec, _) => assert_eq!(spec.label, label),
            other => panic!("{label}: {other:?}"),
        }
    }
}

// ---- 7.5: the headers -------------------------------------------------------------------------

#[test]
fn p7_5_the_security_headers_match_both_ways() {
    let rows = code_rows(section(SECURITY, "docs/07-security-and-limits.md", "### 7.5 Security headers", "### 7.6"));
    // Eight rows: seven with a fixed value, and `X-Request-Id`.
    assert_eq!(rows.len(), SECURITY_HEADERS.len() + 1);
    for (name, value) in SECURITY_HEADERS {
        let row = rows.iter().find(|r| plain(&r[0]) == name).unwrap_or_else(|| panic!("{name} is not in 7.5"));
        assert_eq!(plain(&row[1]), value, "{name}");
    }
    let id_row = rows.iter().find(|r| plain(&r[0]) == "X-Request-Id").expect("X-Request-Id is in 7.5");
    assert_eq!(id_row[1], "The id of the request");
    assert_eq!(X_REQUEST_ID.as_str(), "x-request-id");
    assert!(CSP.contains("worker-src 'self'"));
    assert_eq!(PERMISSIONS_POLICY, "camera=(), microphone=(), geolocation=(), payment=(), usb=()");
}

#[test]
fn p7_5_the_security_headers_are_on_each_answer_of_the_helper() {
    let mut h = http::HeaderMap::new();
    pupitre::server::headers::add_security_headers(&mut h);
    assert_eq!(h.len(), SECURITY_HEADERS.len());
    for (name, value) in SECURITY_HEADERS {
        assert_eq!(h.get(name).unwrap().to_str().unwrap(), value, "{name}");
    }
}
