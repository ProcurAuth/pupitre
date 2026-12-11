// SPDX-License-Identifier: MIT OR Apache-2.0
//! The read-only store (2.32) on the server: the three write routes (5.15 to 5.17), the rule of 3.13, the session
//! (5.8), the tree (5.9) and the action document (3.3, 3.12).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use pupitre_core::json::Json;
use server_common::access_support::{Answer, Mode, Question};
use server_common::*;

const VARS: &str = "inventories/production/group_vars/all.yml";
const BODY_PUT: &str = r#"{"text":"---\nansible_user: root\n"}"#;
const BODY_PATCH: &str = r#"{"target":{"yaml":["ansible_user"]},"value":"root"}"#;
const BODY_CREATE: &str = r#"{"files":[{"path":"playbooks/new.yml","text":"---\n"}]}"#;

fn put(path: &str, body: &str) -> Req {
    Req::put(&format!("/api/files?path={path}")).json(body)
}

fn patch(path: &str, body: &str) -> Req {
    Req::method(&format!("/api/files?path={path}"), "PATCH").json(body)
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

fn assert_read_only(r: &Resp) {
    assert_eq!((r.status, r.error().as_str()), (403, "read_only_store"), "{}", r.text());
    assert_eq!(r.member("message").as_str(), Some("The store is read-only."));
    assert_eq!(r.member("retryable"), Json::Bool(false));
    assert_eq!(r.text(), r#"{"error":"read_only_store","message":"The store is read-only.","retryable":false}"#);
}

/// The folder keeps its bytes and gets no `.history`.
fn assert_untouched(f: &Fixture) {
    for (path, text) in SEED {
        assert_eq!(f.read_file(path).as_deref(), Some(text), "{path}");
    }
    assert!(f.read_file("playbooks/new.yml").is_none());
    assert!(!f.volume.join(".history").exists(), "a read-only store makes no .history");
}

#[tokio::test]
async fn p3_13_in_the_mode_open_each_write_route_gives_read_only_store_at_once() {
    let f = start_fixture(Opts::open().read_only()).await;
    let etag = f.get(&format!("/api/files?path={VARS}")).await.etag();
    assert_read_only(&f.send(put(VARS, BODY_PUT).if_match(&etag)).await);
    assert_read_only(&f.send(put("playbooks/new.yml", BODY_PUT).create()).await);
    assert_read_only(&f.send(patch(VARS, BODY_PATCH)).await);
    assert_read_only(&f.send(Req::post("/api/files").json(BODY_CREATE)).await);
    assert_untouched(&f);
    // A read works as usual.
    let r = f.get(&format!("/api/files?path={VARS}")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    f.stop().await;
}

#[tokio::test]
async fn p3_13_the_decision_comes_before_the_validation_and_the_lookup() {
    let f = start_fixture(Opts::open().read_only()).await;
    // A text that breaks 2.4, a path in an excluded folder, a path that exists, a wrong etag: each gives the same
    // answer, because steps 9 and 10 never run.
    assert_read_only(&f.send(put(VARS, "{\"text\":\"a: [\\n\"}").create()).await);
    assert_read_only(&f.send(put("secrets/x.yml", BODY_PUT).create()).await);
    assert_read_only(&f.send(put("playbooks/none.yml", BODY_PUT).if_match(&"0".repeat(64))).await);
    assert_read_only(&f.send(patch("playbooks/none.yml", BODY_PATCH)).await);
    assert_read_only(&f.send(patch(VARS, r#"{"target":{"yaml":["ansible_user", "x"]},"value":"root"}"#)).await);
    let existing = r#"{"files":[{"path":"playbooks/site.yml","text":"---\n"}]}"#;
    assert_read_only(&f.send(Req::post("/api/files").json(existing)).await);
    let bad_path = r#"{"files":[{"path":"../x","text":"---\n"},{"path":"../x","text":"---\n"}]}"#;
    assert_read_only(&f.send(Req::post("/api/files").json(bad_path)).await);
    assert_untouched(&f);
    f.stop().await;
}

#[tokio::test]
async fn p3_13_the_steps_before_the_decision_keep_their_answers() {
    let f = start_fixture(Opts::open().read_only()).await;
    // Step 6: a body that is not JSON, a member that is not closed, a missing parameter.
    for req in [
        put(VARS, "not json").create(),
        put(VARS, r#"{"text":"x","more":1}"#).create(),
        patch(VARS, r#"{"value":1}"#),
        Req::post("/api/files").json("{}"),
        Req::put("/api/files").json(BODY_PUT).create(),
    ] {
        let r = f.send(req).await;
        assert_eq!((r.status, r.error().as_str()), (400, "bad_request"), "{}", r.text());
    }
    // Step 5: a body above `server.max_request_bytes`.
    let big = format!("{{\"text\":\"{}\"}}", "a".repeat(70_000));
    let r = f.send(put(VARS, &big).create()).await;
    assert_eq!((r.status, r.error().as_str()), (413, "payload_too_large"));
    // Step 2: a write from another site.
    let r = f.send(Req::post("/api/files").json(BODY_CREATE).header("Sec-Fetch-Site", "cross-site")).await;
    assert_eq!((r.status, r.error().as_str()), (403, "cross_site_request"));
    assert_untouched(&f);
    f.stop().await;
}

#[tokio::test]
async fn p3_13_a_route_of_a_feature_that_is_off_keeps_its_404() {
    // The routes of the runner are off without the runner: the read-only store does not change it (step 4).
    let f = start_fixture(Opts::open().read_only()).await;
    let r = f.get("/api/runs").await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    f.stop().await;
}

#[tokio::test]
async fn p3_13_in_the_mode_authzen_a_reader_gets_read_only_store_after_one_file_read_question_for_each_node() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).read_only()).await;
    let r = f.as_user("alice", put(VARS, BODY_PUT).create()).await;
    assert_read_only(&r);
    let r = f.as_user("alice", patch("playbooks/site.yml", BODY_PATCH)).await;
    assert_read_only(&r);
    let body = r#"{"files":[{"path":"playbooks/a.yml","text":"---\n"},{"path":"inventories/production/group_vars/z.yml","text":"---\n"},{"path":"inventories/fresh/hosts.yml","text":"---\n"}]}"#;
    assert_read_only(&f.as_user("alice", Req::post("/api/files").json(body)).await);
    let mut questions = asked(&f);
    // The question `file.write` never exists. The match is `node`.
    assert!(questions.iter().all(|q| q.starts_with("file.read ") && q.ends_with(" node")), "{questions:?}");
    let create: Vec<String> = questions.split_off(2);
    assert_eq!(
        questions,
        [
            "file.read service:pupitre/volume:main/inventory:production node",
            "file.read service:pupitre/volume:main node"
        ]
    );
    let mut create = create;
    create.sort();
    assert_eq!(
        create,
        [
            "file.read service:pupitre/volume:main node",
            "file.read service:pupitre/volume:main/inventory:fresh node",
            "file.read service:pupitre/volume:main/inventory:production node",
        ]
    );
    assert_untouched(&f);
    f.stop().await;
}

#[tokio::test]
async fn p3_13_a_kept_answer_never_serves_the_decision_of_a_write() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).read_only()).await;
    // A read keeps its answer. The write asks again, each time.
    let r = f.as_user("alice", Req::get(&format!("/api/files?path={VARS}"))).await;
    assert_eq!(r.status, 200);
    let before = asked(&f).len();
    for _ in 0..2 {
        assert_read_only(&f.as_user("alice", put(VARS, BODY_PUT).create()).await);
    }
    assert_eq!(asked(&f).len(), before + 2);
    f.stop().await;
}

#[tokio::test]
async fn p3_13_a_person_who_cannot_read_the_node_gets_the_forbidden_of_the_write_route() {
    // The subject reads the volume, not the inventory `staging`.
    let policy = |q: &Question| if q.resource.contains("inventory:staging") { Answer::no() } else { Answer::yes() };
    let f = start_fixture(Opts::authzen(policy).read_only()).await;
    let existing = f.as_user("alice", patch("inventories/staging/hosts.yml", BODY_PATCH)).await;
    let missing = f.as_user("alice", patch("inventories/staging/none.yml", BODY_PATCH)).await;
    assert_eq!((existing.status, existing.error().as_str()), (403, "forbidden"));
    assert_eq!(existing.member("action").as_str(), Some("file.write"));
    assert_eq!((existing.status, &existing.body), (missing.status, &missing.body));
    // The same bytes as a write with `storage.read_only = false`.
    let g = start_fixture(Opts::authzen(policy)).await;
    let writable = g.as_user("alice", patch("inventories/staging/hosts.yml", BODY_PATCH)).await;
    assert_eq!((writable.status, &writable.body), (existing.status, &existing.body));
    g.stop().await;
    // PUT and POST give the same refusal. A node that does not exist yet gives the same refusal too.
    let r = f.as_user("alice", put("inventories/staging/new.yml", BODY_PUT).create()).await;
    assert_eq!((r.status, &r.body), (existing.status, &existing.body));
    let body =
        r#"{"files":[{"path":"playbooks/a.yml","text":"---\n"},{"path":"inventories/staging/x.yml","text":"---\n"}]}"#;
    let r = f.as_user("alice", Req::post("/api/files").json(body)).await;
    assert_eq!((r.status, &r.body), (existing.status, &existing.body));
    // A node that the subject reads, on a file that does not exist: `read_only_store`, as on a file that exists.
    let r = f.as_user("alice", patch("inventories/production/none.yml", BODY_PATCH)).await;
    assert_read_only(&r);
    f.stop().await;
}

#[tokio::test]
async fn p3_13_a_failure_of_the_pdp_gives_503_and_not_read_only_store() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).read_only()).await;
    f.pdp.as_ref().unwrap().set_mode(Mode::Status(500));
    for req in [put(VARS, BODY_PUT).create(), patch(VARS, BODY_PATCH), Req::post("/api/files").json(BODY_CREATE)] {
        let r = f.as_user("alice", req).await;
        assert_eq!((r.status, r.error().as_str()), (503, "pdp_unavailable"), "{}", r.text());
        assert_eq!(r.member("retryable"), Json::Bool(true));
    }
    assert_untouched(&f);
    f.stop().await;
}

#[tokio::test]
async fn p5_8_the_session_has_the_member_read_only() {
    let f = start_fixture(Opts::open().read_only()).await;
    let j = f.get("/api/session").await.json();
    assert_eq!(j.as_object().unwrap()["read_only"], Json::Bool(true));
    f.stop().await;
    let f = open_fixture().await;
    let j = f.get("/api/session").await.json();
    assert_eq!(j.as_object().unwrap()["read_only"], Json::Bool(false));
    f.stop().await;
}

#[tokio::test]
async fn p5_9_the_tree_has_history_keep_only_with_a_writable_store() {
    let f = start_fixture(Opts::open().read_only()).await;
    let r = f.get("/api/tree").await;
    assert_eq!(r.status, 200, "{}", r.text());
    let volume = r.member("volume");
    let v = volume.as_object().unwrap();
    assert!(!v.contains_key("history_keep"), "{}", r.text());
    // The other members stay.
    for name in ["id", "profile", "inventories_dir", "playbooks_dir", "revision", "counts", "refused_files"] {
        assert!(v.contains_key(name), "{name}");
    }
    f.stop().await;
    let f = open_fixture().await;
    let volume = f.get("/api/tree").await.member("volume");
    assert_eq!(volume.as_object().unwrap()["history_keep"], Json::Int(10));
    f.stop().await;
}

#[tokio::test]
async fn p3_12_the_action_document_has_no_file_write_with_a_read_only_store() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).runner().read_only()).await;
    let r = f.get("/.well-known/procurauth/actions").await;
    assert_eq!(r.status, 200, "{}", r.text());
    let names: Vec<String> = r
        .member("actions")
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_object().unwrap()["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(names, ["file.read", "run.check", "run.apply", "key.read", "key.write"]);
    assert!(r.body.len() < 8192);
    f.stop().await;
}

#[tokio::test]
async fn p3_15_the_tree_and_the_options_route_never_ask_file_write_with_a_read_only_store() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).read_only()).await;
    let r = f.as_user("alice", Req::get("/.well-known/procurauth/resources?type=inventory&parent=volume%3Amain")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let r = f.as_user("alice", Req::get("/api/tree")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let questions = asked(&f);
    assert!(!questions.is_empty());
    assert!(questions.iter().all(|q| !q.starts_with("file.write ")), "{questions:?}");
    f.stop().await;
}
