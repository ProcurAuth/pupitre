// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the node of a request (3.10), the answer for an unknown item (3.14), the display filter
//! (3.15), the question `access` (3.20), the pool of the link (3.5) and the order of the access
//! steps of 3.13, against a fake PDP on the loopback address.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod access_support;

use std::sync::Arc;
use std::time::Duration;

use access_support::*;
use pupitre::access::nodes::{file_node, files_nodes, pair_node, run_node, view_nodes};
use pupitre::access::{
    Access, AccessEvent, AnyAccess, AuthzenAccess, CachePolicy, DocumentFacts, MatchMode, Node, OpenAccess, Refusal,
};
use pupitre_core::action::Action;
use pupitre_core::folder::model::RelPath;

fn rel(text: &str) -> RelPath {
    RelPath::parse(text, 16).unwrap()
}

// ---- 3.10: the node of a request -----------------------------------------------------------

#[test]
fn p3_10_a_file_under_an_inventory_maps_to_the_node_of_that_inventory() {
    let dir = rel("inventories");
    let inventory = |name: &str| Node::Inventory { volume: "main".to_owned(), inventory: name.to_owned() };
    assert_eq!(file_node("main", &dir, &rel("inventories/production/hosts.yml")), inventory("production"));
    assert_eq!(file_node("main", &dir, &rel("inventories/production/group_vars/all.yml")), inventory("production"));
    // The folder need not exist: the name in the path makes the node, so `file.write` on it creates it.
    assert_eq!(file_node("main", &dir, &rel("inventories/new-one/hosts")), inventory("new-one"));
}

#[test]
fn p3_10_each_other_file_maps_to_the_volume_node() {
    let dir = rel("inventories");
    let volume = Node::Volume("main".to_owned());
    for path in [
        "playbooks/site.yml",
        "roles/web/tasks/main.yml",
        "ansible.cfg",
        // The inventory name in the position of the file is not a file under the inventory.
        "inventories/production",
        // A folder with the same start but another name.
        "inventories-old/production/hosts",
        // A name that breaks 2.1.
        "inventories/_hidden/hosts",
    ] {
        assert_eq!(file_node("main", &dir, &rel(path)), volume, "{path}");
    }
    // A nested `inventories_dir` works the same way.
    let nested = rel("env/inv");
    assert_eq!(
        file_node("main", &nested, &rel("env/inv/staging/hosts")),
        Node::Inventory { volume: "main".to_owned(), inventory: "staging".to_owned() }
    );
    assert_eq!(file_node("main", &nested, &rel("env/other/staging/hosts")), volume);
}

#[test]
fn p3_10_a_request_with_files_of_two_nodes_asks_one_question_for_each_node() {
    let dir = rel("inventories");
    let paths = [
        rel("inventories/staging/hosts"),
        rel("inventories/production/hosts"),
        rel("inventories/production/group_vars/all.yml"),
        rel("playbooks/site.yml"),
    ];
    let nodes = files_nodes("main", &dir, paths.iter());
    assert_eq!(nodes.len(), 3);
    assert!(nodes.contains(&node(VOLUME)));
    assert!(nodes.contains(&node("volume:main/inventory:production")));
    assert!(nodes.contains(&node("volume:main/inventory:staging")));
}

#[test]
fn p3_10_a_pair_view_asks_the_volume_node_and_the_inventory_node() {
    assert_eq!(view_nodes("main", "production"), [node(VOLUME), node(INVENTORY)]);
    assert_eq!(pair_node("main", "production", "site.yml"), node(PAIR));
    assert_eq!(run_node("main", "production"), node(INVENTORY));
}

// ---- 3.14: unknown and forbidden -----------------------------------------------------------

#[tokio::test]
async fn p3_14_unknown_and_forbidden_give_the_same_403() {
    let (pdp, access) = start(|_| Answer::no());
    let s = subject(&access, "alice");
    let forbidden = access.decide(&s, &question(Action::FileRead, Some(INVENTORY)), CachePolicy::Fresh).await;
    let forbidden = forbidden.unwrap_err();
    let unknown = access.decide_unknown(&s, Action::FileRead).await;
    assert_eq!(forbidden, unknown);
    assert_eq!(forbidden, Refusal::Forbidden { action: "file.read" });
    // The bytes that the server renders come from the value and its text.
    assert_eq!(forbidden.to_string(), unknown.to_string());
    let a = pupitre::server::error::ApiError::forbidden("file.read");
    assert_eq!(a.body(), pupitre::server::error::ApiError::forbidden("file.read").body());
    // The two questions: the use action on the node, and the use action on the service.
    let q = pdp.questions();
    assert_eq!(q.len(), 2);
    assert_eq!(q[0].action, "file.read");
    assert_eq!(q[1].action, "file.read");
    assert_eq!(q[0].match_mode, "node");
    assert_eq!(q[1].match_mode, "node");
    assert_eq!(q[1].resource, "service:pupitre");
}

#[tokio::test]
async fn p3_14_a_true_answer_gives_not_found_and_a_failure_gives_503() {
    let (pdp, access) = start(|_| Answer::yes());
    let s = subject(&access, "alice");
    assert_eq!(access.decide_unknown(&s, Action::FileWrite).await, Refusal::NotFound);
    pdp.set_mode(Mode::Status(500));
    assert_eq!(access.decide_unknown(&s, Action::FileWrite).await, Refusal::PdpUnavailable);
    // A reason of the approvals gives the refusal of 3.19 for a node too: the same function.
    pdp.set_mode(Mode::Normal);
    pdp.set_policy(|_| Answer::no_because("approval_required"));
    assert_eq!(access.decide_unknown(&s, Action::RunApply).await, Refusal::ApprovalCannotWait);
}

#[tokio::test]
async fn p3_14_the_question_of_an_unknown_item_never_uses_or_keeps_a_kept_answer() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let mut c = config(&pdp.url());
    c.cache_ttl = Duration::from_secs(60);
    let access = AuthzenAccess::new(&c, FULL, 200).unwrap();
    let s = subject(&access, "alice");
    // Two questions of 3.14: two requests to the PDP.
    access.decide_unknown(&s, Action::FileRead).await;
    access.decide_unknown(&s, Action::FileRead).await;
    assert_eq!(pdp.questions().len(), 2);
    // It kept nothing: a read question on the service asks the PDP.
    access.decide(&s, &question(Action::FileRead, None), CachePolicy::MayUseKept).await.unwrap();
    assert_eq!(pdp.questions().len(), 3);
    // And a kept answer of a read question does not serve it.
    access.decide_unknown(&s, Action::FileRead).await;
    assert_eq!(pdp.questions().len(), 4);
}

#[tokio::test]
async fn p3_14_in_the_mode_open_an_unknown_item_gives_not_found_and_asks_nothing() {
    let access = AnyAccess::Open(OpenAccess);
    let s = access.authenticate(&[]).unwrap();
    assert_eq!(access.decide_unknown(&s, Action::RunApply).await, Refusal::NotFound);
}

#[tokio::test]
async fn p3_14_an_action_that_the_service_does_not_publish_gives_the_403() {
    // With `runner.enabled = false` a run read of an unknown run is not a route at all, but the
    // function must not ask the PDP for an action of the document that is absent.
    let pdp = FakePdp::start(|_| Answer::yes());
    let off = DocumentFacts { runner_enabled: false, server_key_store: false, max_hosts: 100, read_only: false };
    let access = AuthzenAccess::new(&config(&pdp.url()), off, 200).unwrap();
    let s = subject(&access, "alice");
    assert_eq!(access.decide_unknown(&s, Action::RunApply).await, Refusal::Forbidden { action: "run.apply" });
    assert!(pdp.evaluation_requests().is_empty());
}

// ---- 3.13: the order of the access steps ---------------------------------------------------

#[tokio::test]
async fn p3_13_step_3_a_bad_token_asks_the_pdp_no_question() {
    // Step 3 (the token) comes before step 8 (the decision): a request with no valid token never
    // reaches the PDP, so a caller cannot use the PDP as an oracle.
    let (pdp, access) = start(|_| Answer::yes());
    assert_eq!(access.authenticate(&[]), Err(Refusal::Unauthenticated));
    assert_eq!(access.authenticate(&[b"not.a.token"]), Err(Refusal::Unauthenticated));
    assert!(pdp.http_requests().is_empty());
    assert_eq!(pdp.connections(), 0);
}

#[tokio::test]
async fn p3_13_step_8_a_refused_use_stops_the_request_with_one_question_for_each_node() {
    // A request with the files of two nodes: the first refusal stops the request, and it gives the
    // use action of the route.
    let (pdp, access) = start(|q| if q.resource.ends_with("inventory:staging") { Answer::no() } else { Answer::yes() });
    let s = subject(&access, "alice");
    let dir = rel("inventories");
    let nodes = files_nodes("main", &dir, [rel("playbooks/site.yml"), rel("inventories/staging/hosts")].iter());
    let mut refusal = None;
    for n in nodes {
        let q = pupitre::access::Question { action: Action::FileWrite, node: n, match_mode: MatchMode::Node };
        if let Err(r) = access.decide(&s, &q, CachePolicy::Fresh).await {
            refusal = Some(r);
            break;
        }
    }
    assert_eq!(refusal, Some(Refusal::Forbidden { action: "file.write" }));
    assert_eq!(pdp.questions().len(), 2);
}

// ---- 3.20: the question `access` -----------------------------------------------------------

#[tokio::test]
async fn p3_20_the_question_access_is_asked_on_the_service() {
    let (pdp, access) = start(|q| if q.action == "access" { Answer::yes() } else { Answer::no() });
    let s = subject(&access, "alice");
    access.decide_access(&s).await.unwrap();
    let q = pdp.questions();
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].action, "access");
    assert_eq!(q[0].resource, "service:pupitre");
    assert!(!q[0].usage);
    assert_eq!(q[0].subject, "alice");
    assert_eq!(pdp.evaluation_requests()[0].body["subject"]["type"], "user");
}

#[tokio::test]
async fn p3_20_a_false_answer_gives_403_and_a_failure_gives_503() {
    let (pdp, access) = start(|_| Answer::no());
    let s = subject(&access, "alice");
    assert_eq!(access.decide_access(&s).await, Err(Refusal::Forbidden { action: "access" }));
    pdp.set_mode(Mode::Garbage);
    assert_eq!(access.decide_access(&s).await, Err(Refusal::PdpUnavailable));
    pdp.set_mode(Mode::Status(500));
    assert_eq!(access.decide_access(&s).await, Err(Refusal::PdpUnavailable));
}

#[tokio::test]
async fn p3_20_a_reason_of_the_approvals_for_access_is_an_answer_that_is_not_valid() {
    let (_pdp, access) = start(|_| Answer::no_because("approval_required"));
    let s = subject(&access, "alice");
    assert_eq!(access.decide_access(&s).await, Err(Refusal::PdpUnavailable));
    assert!(access.take_events().iter().any(|e| matches!(e, AccessEvent::PdpInvalidAnswer { .. })));
}

#[tokio::test]
async fn p3_20_a_true_answer_can_be_kept_but_a_false_answer_is_not() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let mut c = config(&pdp.url());
    c.cache_ttl = Duration::from_secs(60);
    let access = AuthzenAccess::new(&c, FULL, 200).unwrap();
    let s = subject(&access, "alice");
    access.decide_access(&s).await.unwrap();
    access.decide_access(&s).await.unwrap();
    assert_eq!(pdp.questions().len(), 1);
    // Another subject is another question.
    access.decide_access(&subject(&access, "bob")).await.unwrap();
    assert_eq!(pdp.questions().len(), 2);
    // A false answer is never kept: a later `true` shows at once.
    pdp.set_policy(|_| Answer::no());
    let carol = subject(&access, "carol");
    assert!(access.decide_access(&carol).await.is_err());
    pdp.set_policy(|_| Answer::yes());
    assert!(access.decide_access(&carol).await.is_ok());
}

// ---- 3.15: the display filter --------------------------------------------------------------

fn inventories(names: &[&str]) -> Vec<(Node, Vec<Action>, MatchMode)> {
    names
        .iter()
        .map(|n| {
            (
                Node::Inventory { volume: "main".to_owned(), inventory: (*n).to_owned() },
                vec![Action::FileRead, Action::FileWrite],
                MatchMode::Subtree,
            )
        })
        .collect()
}

#[tokio::test]
async fn p3_15_the_display_asks_with_subtree_and_stops_at_the_first_true_answer() {
    let (pdp, access) = start(|q| {
        let sees_b_by_the_second_action = q.resource.ends_with("inventory:b") && q.action == "file.write";
        if sees_b_by_the_second_action || q.resource.ends_with("inventory:a") { Answer::yes() } else { Answer::no() }
    });
    let s = subject(&access, "alice");
    let v = access.visible(&s, &inventories(&["a", "b", "c"]), 50).await.unwrap();
    // `a` is seen with the first action, `b` with the second one, `c` with none.
    assert_eq!(v.visible, vec![0, 1]);
    assert_eq!(v.stopped_at, None);
    let q = pdp.questions();
    assert!(q.iter().all(|q| q.match_mode == "subtree"));
    let asked: Vec<(String, String)> = q.iter().map(|q| (q.action.clone(), q.resource.clone())).collect();
    let on = |name: &str| format!("service:pupitre/volume:main/inventory:{name}");
    // No second action for `a` after its `true` answer.
    assert!(!asked.contains(&("file.write".to_owned(), on("a"))));
    assert!(asked.contains(&("file.write".to_owned(), on("b"))));
    assert!(asked.contains(&("file.write".to_owned(), on("c"))));
    assert_eq!(q.len(), 5);
}

#[tokio::test]
async fn p3_15_the_budget_stops_the_walk_and_gives_the_place() {
    let (pdp, access) = start(|_| Answer::yes());
    let s = subject(&access, "alice");
    // Each item is seen with its first action: 1 question each. The budget is 4.
    let names = ["a", "b", "c", "d", "e", "f"];
    let v = access.visible(&s, &inventories(&names), 4).await.unwrap();
    assert_eq!(v.visible, vec![0, 1, 2, 3]);
    assert_eq!(v.stopped_at, Some(4));
    assert_eq!(pdp.questions().len(), 4);
}

#[tokio::test]
async fn p3_15_an_item_that_the_budget_cannot_end_is_not_listed_and_gives_the_place() {
    // Nothing is seen: each item needs 2 questions. The budget is 3: item 0 costs 2, item 1 is cut.
    let (pdp, access) = start(|_| Answer::no());
    let s = subject(&access, "alice");
    let v = access.visible(&s, &inventories(&["a", "b", "c"]), 3).await.unwrap();
    assert!(v.visible.is_empty());
    assert_eq!(v.stopped_at, Some(1));
    assert_eq!(pdp.questions().len(), 3);
}

#[tokio::test]
async fn p3_15_a_failure_of_the_pdp_gives_an_error_never_a_shorter_list() {
    let (pdp, access) = start(|_| Answer::yes());
    let s = subject(&access, "alice");
    pdp.set_mode(Mode::Status(500));
    assert_eq!(access.visible(&s, &inventories(&["a", "b"]), 50).await, Err(Refusal::PdpUnavailable));
    pdp.set_mode(Mode::Garbage);
    assert_eq!(access.visible(&s, &inventories(&["a", "b"]), 50).await, Err(Refusal::PdpUnavailable));
}

#[tokio::test]
async fn p3_15_a_list_of_runs_asks_the_match_node() {
    let (pdp, access) =
        start(|q| if q.resource.ends_with("inventory:production") { Answer::yes() } else { Answer::no() });
    let s = subject(&access, "alice");
    let items = vec![
        (node(INVENTORY), vec![Action::FileRead], MatchMode::Node),
        (node("volume:main/inventory:other"), vec![Action::FileRead], MatchMode::Node),
    ];
    let v = access.visible(&s, &items, 10).await.unwrap();
    assert_eq!(v.visible, vec![0]);
    assert!(pdp.questions().iter().all(|q| q.match_mode == "node" && q.action == "file.read"));
}

#[tokio::test]
async fn p3_15_an_action_that_is_not_published_is_never_asked() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let off = DocumentFacts { runner_enabled: false, server_key_store: false, max_hosts: 100, read_only: false };
    let access = AuthzenAccess::new(&config(&pdp.url()), off, 200).unwrap();
    let s = subject(&access, "alice");
    let items = vec![(node(INVENTORY), vec![Action::RunCheck, Action::RunApply], MatchMode::Subtree)];
    let v = access.visible(&s, &items, 10).await.unwrap();
    assert!(v.visible.is_empty());
    assert!(pdp.questions().is_empty());
}

#[tokio::test]
async fn p3_15_the_tree_example_the_subject_sees_one_inventory_only() {
    // The example of 3.15: `file.read` on the inventory `staging` only. The volume is not visible
    // by `subtree`, and `staging` is.
    let (_pdp, access) =
        start(|q| if q.resource.ends_with("inventory:staging") { Answer::yes() } else { Answer::no() });
    let s = subject(&access, "alice");
    let items = vec![
        (node(VOLUME), vec![Action::FileRead], MatchMode::Subtree),
        (node("volume:main/inventory:production"), vec![Action::FileRead], MatchMode::Subtree),
        (node("volume:main/inventory:staging"), vec![Action::FileRead], MatchMode::Subtree),
    ];
    let v = access.visible(&s, &items, 10).await.unwrap();
    assert_eq!(v.visible, vec![2]);
}

// ---- 3.5: the pool -------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p3_5_a_task_that_waits_longer_than_the_timeout_for_a_place_fails_with_503() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let mut c = config(&pdp.url());
    c.pdp_max_connections = 1;
    c.pdp_timeout = Duration::from_millis(300);
    let access = Arc::new(AuthzenAccess::new(&c, FULL, 200).unwrap());
    let s = subject(&access, "alice");
    // Warm up: the first question reads the metadata.
    access.decide(&s, &question(Action::FileRead, None), CachePolicy::Fresh).await.unwrap();
    pdp.set_delay(Duration::from_millis(250));
    let mut tasks = Vec::new();
    for i in 0..3 {
        let (access, s) = (access.clone(), s.clone());
        tasks.push(tokio::spawn(async move {
            access
                .decide(
                    &s,
                    &question(Action::FileRead, Some(&format!("volume:main/inventory:e{i}"))),
                    CachePolicy::Fresh,
                )
                .await
        }));
    }
    let mut ok = 0;
    let mut unavailable = 0;
    for t in tasks {
        match t.await.unwrap() {
            Ok(_) => ok += 1,
            Err(Refusal::PdpUnavailable) => unavailable += 1,
            Err(other) => panic!("{other:?}"),
        }
    }
    assert!(ok >= 1 && unavailable >= 1, "ok {ok}, unavailable {unavailable}");
    assert!(
        access
            .take_events()
            .iter()
            .any(|e| matches!(e, AccessEvent::PdpFailed { error, .. } if error.contains("pool")))
    );
}

#[tokio::test]
async fn p3_5_the_link_keeps_its_connection_between_questions() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let access = AuthzenAccess::new(&config(&pdp.url()), FULL, 200).unwrap();
    let s = subject(&access, "alice");
    for i in 0..5 {
        access
            .decide(&s, &question(Action::FileRead, Some(&format!("volume:main/inventory:e{i}"))), CachePolicy::Fresh)
            .await
            .unwrap();
    }
    assert_eq!(pdp.connections(), 1);
}

#[tokio::test]
async fn p3_5_the_first_question_reads_the_metadata_of_the_pdp() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let access = AuthzenAccess::new(&config(&pdp.url()), FULL, 200).unwrap();
    let s = subject(&access, "alice");
    access.decide(&s, &question(Action::FileRead, None), CachePolicy::Fresh).await.unwrap();
    let paths: Vec<String> = pdp.http_requests().into_iter().map(|r| r.path).collect();
    assert_eq!(paths[0], "/.well-known/authzen-configuration");
    assert_eq!(paths[1], "/access/v1/evaluation");
}
