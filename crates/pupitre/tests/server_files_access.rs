// SPDX-License-Identifier: MIT OR Apache-2.0
//! The decision of the file routes in the mode `authzen`: the order of 3.13, the same answer for an
//! unknown and a forbidden item (3.14), the node of a path (3.10) and the process rules.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use http::Method;
use pupitre_core::json::Json;
use server_common::access_support::{Answer, Mode, Question};
use server_common::*;

fn put(path: &str, text: &str) -> Req {
    Req::put(&format!("/api/files?path={path}")).json(&compact(&Json::object([("text", Json::str(text))])))
}

fn resources(f: &Fixture) -> Vec<String> {
    f.pdp
        .as_ref()
        .unwrap()
        .questions()
        .into_iter()
        .map(|q| format!("{} {} {}", q.action, q.resource, q.match_mode))
        .collect()
}

#[tokio::test]
async fn p3_10_a_write_asks_file_write_on_the_node_of_its_path() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    // A path of the volume: the volume node.
    let r = f.as_user("alice", put("playbooks/new.yml", "---\n").create()).await;
    assert_eq!(r.status, 201, "{}", r.text());
    // A path under an inventory: the inventory node, also when the inventory does not exist yet
    // (a write can create the item).
    let r = f.as_user("alice", put("inventories/fresh/hosts.yml", "---\nall:\n  hosts: {}\n").create()).await;
    assert_eq!(r.status, 201, "{}", r.text());
    // A file directly in the inventories folder maps to the volume node.
    let r = f.as_user("alice", put("inventories/stray.yml", "---\n").create()).await;
    assert_eq!(r.status, 201, "{}", r.text());
    assert_eq!(
        resources(&f),
        [
            "file.write service:pupitre/volume:main node",
            "file.write service:pupitre/volume:main/inventory:fresh node",
            "file.write service:pupitre/volume:main node"
        ]
    );
    f.stop().await;
}

#[tokio::test]
async fn p3_10_a_path_under_a_folder_that_breaks_2_1_maps_to_the_volume_node() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    let r = f.as_user("alice", Req::get("/api/files?path=inventories/_x/hosts.yml")).await;
    // The folder name breaks 2.1 for an inventory, but the path is valid: the file does not exist.
    assert_eq!(r.status, 404, "{}", r.text());
    assert_eq!(resources(&f), ["file.read service:pupitre/volume:main node"]);
    f.stop().await;
}

#[tokio::test]
async fn p3_10_a_create_of_files_of_two_nodes_asks_one_question_for_each_node() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    let body = r#"{"files":[{"path":"playbooks/a.yml","text":"---\n"},{"path":"playbooks/b.yml","text":"---\n"},{"path":"inventories/production/group_vars/z.yml","text":"---\n"}]}"#;
    let r = f.as_user("alice", Req::post("/api/files").json(body)).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let mut asked = resources(&f);
    asked.sort();
    assert_eq!(
        asked,
        [
            "file.write service:pupitre/volume:main node",
            "file.write service:pupitre/volume:main/inventory:production node"
        ]
    );
    // One `false` answer refuses the whole request and creates no file.
    let f2 = start_fixture(Opts::authzen(|q: &Question| {
        if q.resource.ends_with("inventory:production") { Answer::no() } else { Answer::yes() }
    }))
    .await;
    let r = f2.as_user("alice", Req::post("/api/files").json(body)).await;
    assert_eq!((r.status, r.error().as_str()), (403, "forbidden"));
    assert_eq!(r.member("action").as_str(), Some("file.write"));
    assert!(f2.read_file("playbooks/a.yml").is_none());
    f2.stop().await;
    f.stop().await;
}

#[tokio::test]
async fn p3_14_an_unknown_file_and_a_forbidden_file_give_the_same_answer() {
    // The subject has no right on the inventory `staging`: its files give `403` whether they exist or not.
    let policy = |q: &Question| if q.resource.contains("inventory:staging") { Answer::no() } else { Answer::yes() };
    let f = start_fixture(Opts::authzen(policy)).await;
    let existing = f.as_user("alice", Req::get("/api/files?path=inventories/staging/hosts.yml")).await;
    let missing = f.as_user("alice", Req::get("/api/files?path=inventories/staging/none.yml")).await;
    assert_eq!(existing.status, 403);
    assert_eq!(existing.status, missing.status);
    assert_eq!(existing.body, missing.body);
    assert_eq!(existing.member("action").as_str(), Some("file.read"));
    // A file that does not exist under a node that the subject can see gives 404 after a true answer.
    let r = f.as_user("alice", Req::get("/api/files?path=inventories/production/none.yml")).await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    f.stop().await;
}

#[tokio::test]
async fn p3_14_an_unknown_inventory_asks_the_action_on_the_service_with_no_kept_answer() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    let r = f.as_user("alice", Req::get("/api/files?path=inventories/nowhere/hosts.yml")).await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    // The question is on the service: the inventory is not a node that exists.
    assert_eq!(resources(&f), ["file.read service:pupitre node"]);
    let r = f.as_user("alice", Req::get("/api/files?path=inventories/nowhere/hosts.yml")).await;
    assert_eq!(r.status, 404);
    assert_eq!(resources(&f).len(), 2, "the question of 3.14 is never kept");
    f.stop().await;
    // With a `false` answer the same request gives 403, and the same bytes for any unknown name.
    let f = start_fixture(Opts::authzen(|_| Answer::no())).await;
    let a = f.as_user("alice", Req::get("/api/files?path=inventories/nowhere/hosts.yml")).await;
    let b = f.as_user("alice", Req::get("/api/files?path=inventories/other/hosts.yml")).await;
    assert_eq!(a.status, 403);
    assert_eq!(a.body, b.body);
    f.stop().await;
}

#[tokio::test]
async fn p3_13_a_subject_without_the_right_never_reaches_the_validation_of_a_file() {
    let f = start_fixture(Opts::authzen(|_| Answer::no())).await;
    // A text that is not valid: 403, not 422.
    let r = f.as_user("bob", put("playbooks/a.yml", "a: \u{0}\n").create()).await;
    assert_eq!((r.status, r.error().as_str()), (403, "forbidden"));
    assert_eq!(r.member("action").as_str(), Some("file.write"));
    // A text above the limit of a file and a path above the depth: 403.
    let r = f.as_user("bob", put("a/b/c/d/e/f/g/h/i.yml", "---\n").create()).await;
    assert_eq!(r.status, 403);
    // A path that exists, with a wrong etag: 403, never 409.
    let r = f.as_user("bob", put("ansible.cfg", "x").if_match(&"0".repeat(64))).await;
    assert_eq!(r.status, 403);
    // The shape of the request comes before the decision (3.13, step 6): a body that is not JSON gives 400.
    let r = f.as_user("bob", Req::put("/api/files?path=playbooks/a.yml").create().json("not json")).await;
    assert_eq!((r.status, r.error().as_str()), (400, "bad_request"));
    // The same for an edit: no value of the file is read.
    let r = f
        .as_user(
            "bob",
            Req::method("/api/files?path=ansible.cfg", "PATCH")
                .json(r#"{"target":{"cfg":{"section":"defaults","key":"forks"}},"value":"9","expected":"0"}"#),
        )
        .await;
    assert_eq!(r.status, 403);
    assert_eq!(f.read_file("ansible.cfg").as_deref(), Some("[defaults]\nforks = 5\n"));
    f.stop().await;
}

#[tokio::test]
async fn p3_13_the_order_of_the_first_steps() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    // Step 1 (the Host) before step 2 and step 3.
    let r = send_with_host(
        f.addr,
        "evil.example",
        Req::put("/api/files?path=a.yml").header("Sec-Fetch-Site", "cross-site"),
    )
    .await;
    assert_eq!(r.status, 421);
    // Step 2 (the write guard) before step 3 (the token): a cross-site write with no token gives 403.
    let r = f.send(Req::put("/api/files?path=a.yml").header("Sec-Fetch-Site", "cross-site").json("{}")).await;
    assert_eq!((r.status, r.error().as_str()), (403, "cross_site_request"));
    // Step 3 (the token) before step 4 (a feature that is off): 401, then 404 with no question.
    let r = f.get("/api/keys").await;
    assert_eq!((r.status, r.error().as_str()), (401, "unauthenticated"));
    let r = f.as_user("alice", Req::get("/api/keys")).await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    assert!(f.pdp.as_ref().unwrap().questions().is_empty(), "a feature that is off asks nothing");
    // The action document needs no token (3.4) and asks nothing.
    let r = f.get("/.well-known/procurauth/actions").await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert!(f.pdp.as_ref().unwrap().questions().is_empty());
    f.stop().await;
}

#[tokio::test]
async fn p3_12_head_of_the_action_document_has_the_headers_of_the_get_and_no_body() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    let get = f.get("/.well-known/procurauth/actions").await;
    let head = f.send(Req::head("/.well-known/procurauth/actions")).await;
    assert_eq!(head.status, 200);
    assert!(head.body.is_empty());
    assert_eq!(head.header("content-length"), Some(get.body.len().to_string().as_str()));
    assert_eq!(head.header("content-type"), get.header("content-type"));
    f.stop().await;
}

#[tokio::test]
async fn p3_20_a_route_with_no_rule_gives_403_and_writes_access_no_rule() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    let e = pupitre::server::pipeline::refuse_no_rule(&f.state, &Method::GET, "GET /api/other", "r-1");
    assert_eq!(e.code, pupitre::server::error::Code::Forbidden);
    let lines = f.events("access.no_rule");
    assert_eq!(lines.len(), 1);
    let m = lines[0].as_object().unwrap();
    assert_eq!(m["method"].as_str(), Some("GET"));
    assert_eq!(m["route"].as_str(), Some("GET /api/other"));
    assert_eq!(m["request_id"].as_str(), Some("r-1"));
    assert!(f.pdp.as_ref().unwrap().questions().is_empty());
    f.stop().await;
}

/// 3.20: a table of rules that lacks the rule of a route fails closed. The answer is `403 forbidden` with the
/// action `none`, the server asks nothing and it writes `access.no_rule` with the route.
#[tokio::test]
async fn p3_20_a_route_table_that_lacks_a_rule_fails_closed_and_logs_access_no_rule() {
    use pupitre::server::routes::{self, RouteId};
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    let lacking = |id: RouteId| if id == RouteId::FilePut { None } else { routes::rule_of(id) };
    // The route that lacks a rule: fail closed.
    let err = pupitre::server::pipeline::rule_or_refuse(
        &f.state,
        lacking,
        RouteId::FilePut,
        &Method::PUT,
        "PUT /api/files",
        "r-2",
    )
    .expect_err("a route with no rule has no answer");
    assert_eq!(err.code, pupitre::server::error::Code::Forbidden);
    let lines = f.events("access.no_rule");
    assert_eq!(lines.len(), 1);
    let m = lines[0].as_object().unwrap();
    assert_eq!(m["method"].as_str(), Some("PUT"));
    assert_eq!(m["route"].as_str(), Some("PUT /api/files"));
    assert_eq!(m["request_id"].as_str(), Some("r-2"));
    // A route that has a rule gets it, and the guard writes nothing.
    let rule = pupitre::server::pipeline::rule_or_refuse(
        &f.state,
        lacking,
        RouteId::FileGet,
        &Method::GET,
        "GET /api/files",
        "r-3",
    );
    assert!(rule.is_ok());
    assert_eq!(f.events("access.no_rule").len(), 1);
    assert!(f.pdp.as_ref().unwrap().questions().is_empty());
    f.stop().await;
}

#[tokio::test]
async fn p3_18_a_pdp_that_fails_gives_503_and_a_write_does_nothing() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    f.pdp.as_ref().unwrap().set_mode(Mode::Status(500));
    let r = f.as_user("alice", put("playbooks/a.yml", "---\n").create()).await;
    assert_eq!((r.status, r.error().as_str()), (503, "pdp_unavailable"));
    assert!(f.read_file("playbooks/a.yml").is_none());
    assert!(!f.events("access.pdp_failed").is_empty());
    f.stop().await;
}

#[tokio::test]
async fn p3_21_the_vars_view_needs_file_read_on_the_volume_and_the_inventory_of_the_view() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    let url = "/api/files?path=inventories/production/group_vars/web.yml&inventory=production&playbook=playbooks/site.yml&host=web-01";
    let r = f.as_user("alice", Req::get(url)).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let asked = resources(&f);
    assert!(
        asked.contains(&"file.read service:pupitre/volume:main/inventory:production node".to_string()),
        "{asked:?}"
    );
    f.stop().await;
    // An inventory of the view that the subject cannot read: 403.
    let policy = |q: &Question| if q.resource.ends_with("inventory:staging") { Answer::no() } else { Answer::yes() };
    let f = start_fixture(Opts::authzen(policy)).await;
    let url = "/api/files?path=inventories/production/group_vars/web.yml&inventory=staging&playbook=playbooks/site.yml&host=stage-01";
    let r = f.as_user("alice", Req::get(url)).await;
    assert_eq!(r.status, 403, "{}", r.text());
    f.stop().await;
}

#[tokio::test]
async fn p6_30_each_decision_is_logged_with_the_subject_and_no_token() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    let r = f.as_user("alice", Req::get("/api/files?path=ansible.cfg")).await;
    assert_eq!(r.status, 200);
    let lines = f.events("access.decision");
    assert_eq!(lines.len(), 1);
    let m = lines[0].as_object().unwrap();
    assert_eq!(m["subject"].as_str(), Some("alice"));
    assert_eq!(m["action"].as_str(), Some("file.read"));
    assert_eq!(m["decision"].as_str(), Some("allow"));
    assert!(m["request_id"].as_str().is_some());
    assert!(!f.log.text().contains(&token_for("alice")));
    f.stop().await;
}

fn request_of(route: &'static str) -> pupitre::server::handlers::Request {
    pupitre::server::handlers::Request {
        params: pupitre::server::routes::Params::default(),
        query: Vec::new(),
        headers: http::HeaderMap::new(),
        body: bytes::Bytes::new(),
        subject: pupitre::access::Subject::anonymous(),
        granted: pupitre::access::Granted::default(),
        request_id: "r-9".to_owned(),
        route,
        raw_query: String::new(),
        trace: None,
    }
}

/// 6.30, 5.4: a defect writes `server.internal_error` with the route and the detail. The answer has no detail.
#[tokio::test]
async fn p6_30_a_defect_writes_server_internal_error_with_the_route_and_the_detail() {
    let f = start_fixture(Opts::open()).await;
    let request = request_of("PATCH /api/files");
    let e = pupitre::server::ctx::internal(&f.state, &request, "the reader gave no line");
    assert_eq!(e.code, pupitre::server::error::Code::InternalError);
    let lines = f.events("server.internal_error");
    assert_eq!(lines.len(), 1);
    let m = lines[0].as_object().unwrap();
    assert_eq!(m["level"].as_str(), Some("error"));
    assert_eq!(m["route"].as_str(), Some("PATCH /api/files"));
    assert_eq!(m["detail"].as_str(), Some("the reader gave no line"));
    assert_eq!(m["request_id"].as_str(), Some("r-9"));
    f.stop().await;
}

/// 6.30, 5.4: a call to the store that gives `store_unavailable` writes `store.unavailable` with the method
/// and the detail.
#[tokio::test]
async fn p6_30_an_unavailable_store_writes_store_unavailable_with_the_method_and_the_detail() {
    let f = start_fixture(Opts::open()).await;
    let request = request_of("GET /api/files");
    let cause = pupitre_store::StoreError::Unavailable("the disk is gone".to_owned());
    let e = pupitre::server::ctx::store_error(&f.state, &request, "get", &cause);
    assert_eq!(e.code, pupitre::server::error::Code::StoreUnavailable);
    let lines = f.events("store.unavailable");
    assert_eq!(lines.len(), 1);
    let m = lines[0].as_object().unwrap();
    assert_eq!(m["level"].as_str(), Some("warn"));
    assert_eq!(m["method"].as_str(), Some("get"));
    assert!(m["detail"].as_str().unwrap().contains("the disk is gone"));
    assert_eq!(m["request_id"].as_str(), Some("r-9"));
    f.stop().await;
}
