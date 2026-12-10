// SPDX-License-Identifier: MIT OR Apache-2.0
//! The tree (5.9) and its display filter in the mode `authzen` (3.15).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use pupitre_core::json::Json;
use server_common::access_support::{Answer, Mode, Question};
use server_common::*;

fn obj(j: &Json) -> &std::collections::BTreeMap<String, Json> {
    j.as_object().unwrap()
}

fn names(j: &Json, member: &str) -> Vec<String> {
    j.as_array().unwrap().iter().map(|i| obj(i)[member].as_str().unwrap().to_string()).collect()
}

async fn rescan(f: &Fixture) {
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
}

#[tokio::test]
async fn p5_9_the_tree_in_the_mode_open_has_each_member() {
    let f = open_fixture().await;
    let r = f.get("/api/tree").await;
    assert_eq!(r.status, 200, "{}", r.text());
    let j = r.json();
    let v = obj(&obj(&j)["volume"]);
    assert_eq!(v["id"].as_str(), Some("main"));
    assert_eq!(v["profile"].as_str(), Some("volume"));
    assert_eq!(v["path"].as_str(), Some("/srv/ansible"));
    assert_eq!(v["rescan_interval_s"], Json::Int(5));
    assert_eq!(v["history_keep"], Json::Int(10));
    assert_eq!(v["inventories_dir"].as_str(), Some("inventories"));
    assert_eq!(v["playbooks_dir"].as_str(), Some("playbooks"));
    assert!(v["revision"].as_int().is_some());
    let counts = obj(&v["counts"]);
    assert_eq!(counts["playbooks"], Json::Int(1));
    assert_eq!(counts["inventories"], Json::Int(2));
    assert_eq!(counts["roles"], Json::Int(0));
    assert_eq!(counts["files"], Json::Int(7));
    assert_eq!(counts["refused"], Json::Int(0));
    assert_eq!(v["refused_files"], Json::Arr(Vec::new()));
    let inv = &obj(&j)["inventories"];
    assert_eq!(names(inv, "name"), ["production", "staging"]);
    assert_eq!(names(inv, "hosts_file"), ["inventories/production/hosts.yml", "inventories/staging/hosts.yml"]);
    assert_eq!(names(&obj(&j)["playbooks"], "path"), ["playbooks/site.yml"]);
    f.stop().await;
}

#[tokio::test]
async fn p5_9_a_refused_file_is_counted_and_listed_with_its_rule_ids() {
    let f = open_fixture().await;
    f.write_file("roles/web/tasks/legacy.yml", "- name: x\n  ansible.builtin.shell: echo {{ \"{{\" }}\n  bad: [\n");
    rescan(&f).await;
    let j = f.get("/api/tree").await.json();
    let v = obj(&obj(&j)["volume"]);
    assert_eq!(obj(&v["counts"])["refused"], Json::Int(1));
    assert_eq!(obj(&v["counts"])["files"], Json::Int(8));
    let listed = v["refused_files"].as_array().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(obj(&listed[0])["path"].as_str(), Some("roles/web/tasks/legacy.yml"));
    assert!(!obj(&listed[0])["rules"].as_array().unwrap().is_empty());
    f.stop().await;
}

#[tokio::test]
async fn p5_9_the_revision_grows_with_a_change_of_the_folder() {
    let f = open_fixture().await;
    let before = obj(&obj(&f.get("/api/tree").await.json())["volume"])["revision"].as_int().unwrap();
    f.write_file("playbooks/db.yml", "---\n- name: db\n  hosts: all\n  tasks: []\n");
    rescan(&f).await;
    let j = f.get("/api/tree").await.json();
    let v = obj(&obj(&j)["volume"]);
    assert!(v["revision"].as_int().unwrap() > before);
    assert_eq!(names(&obj(&j)["playbooks"], "path"), ["playbooks/db.yml", "playbooks/site.yml"]);
    f.stop().await;
}

fn is(q: &Question, resource_end: &str, mode: &str) -> bool {
    q.action == "file.read" && q.resource.ends_with(resource_end) && q.match_mode == mode
}

#[tokio::test]
async fn p3_15_the_tree_asks_two_questions_and_one_for_each_inventory() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    let r = f.as_user("alice", Req::get("/api/tree")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let asked = f.pdp.as_ref().unwrap().questions();
    // The question `access` of 3.20 is not asked on this route: the route has an action.
    assert_eq!(asked.len(), 4, "{asked:?}");
    // The access layer may ask in any order: each question is there one time.
    for (end, mode) in [
        ("volume:main", "subtree"),
        ("volume:main", "node"),
        ("inventory:production", "subtree"),
        ("inventory:staging", "subtree"),
    ] {
        assert_eq!(asked.iter().filter(|q| is(q, end, mode)).count(), 1, "{end} {mode}: {asked:?}");
    }
    f.stop().await;
}

#[tokio::test]
async fn p3_15_the_playbooks_and_the_volume_data_need_file_read_on_the_volume_node() {
    // `subtree` is true on the volume and on `production`, but `node` is false on the volume.
    let policy = |q: &Question| {
        if q.match_mode == "subtree" && (q.resource.ends_with("volume:main") || q.resource.ends_with("production")) {
            Answer::yes()
        } else {
            Answer::no()
        }
    };
    let f = start_fixture(Opts::authzen(policy)).await;
    let r = f.as_user("alice", Req::get("/api/tree")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let j = r.json();
    let v = obj(&obj(&j)["volume"]);
    // Else the volume has only its id.
    assert_eq!(v.keys().map(String::as_str).collect::<Vec<_>>(), ["id"]);
    assert_eq!(names(&obj(&j)["inventories"], "name"), ["production"]);
    assert_eq!(obj(&j)["playbooks"], Json::Arr(Vec::new()));
    f.stop().await;
}

#[tokio::test]
async fn p3_15_an_inventory_without_the_right_is_not_listed_and_its_refused_files_are_not_counted() {
    let policy = |q: &Question| if q.resource.ends_with("inventory:staging") { Answer::no() } else { Answer::yes() };
    let f = start_fixture(Opts::authzen(policy)).await;
    f.write_file("inventories/staging/group_vars/bad.yml", "a: [\n");
    f.write_file("inventories/production/group_vars/bad.yml", "a: [\n");
    rescan(&f).await;
    let j = f.as_user("alice", Req::get("/api/tree")).await.json();
    assert_eq!(names(&obj(&j)["inventories"], "name"), ["production"]);
    let v = obj(&obj(&j)["volume"]);
    let counts = obj(&v["counts"]);
    assert_eq!(counts["inventories"], Json::Int(1));
    assert_eq!(counts["refused"], Json::Int(1));
    let listed = v["refused_files"].as_array().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(obj(&listed[0])["path"].as_str(), Some("inventories/production/group_vars/bad.yml"));
    // 7 seeded files and 2 bad files, less the 2 files of staging.
    assert_eq!(counts["files"], Json::Int(7));
    assert!(!r_text(&j).contains("staging"));
    f.stop().await;
}

/// 3.15: the filter keeps what the subject sees. A file directly in the inventories folder, and a refused file in
/// a folder whose name breaks the rule of an inventory name, are of the volume node, and the subject sees them. The
/// unit test `path_is_seen_keeps_only_the_inventories_that_the_subject_sees` in `handlers/tree.rs` covers a folder
/// that is no inventory of the model.
#[tokio::test]
async fn p3_15_a_refused_file_of_the_volume_node_is_shown_and_counted() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    f.write_file("inventories/production/group_vars/bad.yml", "a: [\n");
    f.write_file("inventories/_notes/bad.yml", "a: [\n");
    f.write_file("inventories/bad.yml", "a: [\n");
    rescan(&f).await;
    let j = f.as_user("alice", Req::get("/api/tree")).await.json();
    assert_eq!(names(&obj(&j)["inventories"], "name"), ["production", "staging"]);
    let v = obj(&obj(&j)["volume"]);
    let listed: Vec<&str> =
        v["refused_files"].as_array().unwrap().iter().map(|i| obj(i)["path"].as_str().unwrap()).collect();
    assert!(listed.contains(&"inventories/production/group_vars/bad.yml"), "{listed:?}");
    assert!(listed.contains(&"inventories/_notes/bad.yml"), "{listed:?}");
    // A file directly in the inventories folder is no refused file: it is a file of the volume, and the count has it.
    assert!(!listed.contains(&"inventories/bad.yml"), "{listed:?}");
    let counts = obj(&v["counts"]);
    assert_eq!(counts["refused"], Json::Int(i64::try_from(listed.len()).unwrap()));
    // 7 seeded files and 3 other files.
    assert_eq!(counts["files"], Json::Int(10));
    f.stop().await;
}

/// 3.15, 3.10: the filter keeps what the subject sees. Each folder of the inventories folder with a valid name is an
/// inventory of the model, so the list of what the subject sees is the only filter. The subject has the right on the
/// volume and on `production` and `staging`, and has no right on `ghost`: the tree does not list the refused file of
/// `ghost`, does not count its files, and does not name it.
#[tokio::test]
async fn p3_15_an_inventory_that_the_subject_does_not_see_is_not_listed_and_not_counted() {
    let policy = |q: &Question| if q.resource.ends_with("inventory:ghost") { Answer::no() } else { Answer::yes() };
    let f = start_fixture(Opts::authzen(policy)).await;
    f.write_file("inventories/ghost/hosts.yml", "---\nall:\n  hosts:\n    ghost-01:\n");
    f.write_file("inventories/ghost/group_vars/bad.yml", "a: [\n");
    f.write_file("inventories/production/group_vars/bad.yml", "a: [\n");
    rescan(&f).await;
    let j = f.as_user("alice", Req::get("/api/tree")).await.json();
    assert_eq!(names(&obj(&j)["inventories"], "name"), ["production", "staging"], "ghost is not seen");
    let v = obj(&obj(&j)["volume"]);
    let counts = obj(&v["counts"]);
    assert_eq!(counts["inventories"], Json::Int(2));
    assert_eq!(counts["refused"], Json::Int(1));
    let listed = v["refused_files"].as_array().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(obj(&listed[0])["path"].as_str(), Some("inventories/production/group_vars/bad.yml"));
    // The 7 seeded files and 1 bad file of `production`: the 2 files of `ghost` are not counted.
    assert_eq!(counts["files"], Json::Int(8));
    assert!(!r_text(&j).contains("ghost"));
    f.stop().await;
}

fn r_text(j: &Json) -> String {
    String::from_utf8(pupitre_core::json::to_compact(j)).unwrap()
}

#[tokio::test]
async fn p3_15_a_subject_with_no_right_gets_403_forbidden_with_file_read() {
    let f = start_fixture(Opts::authzen(|_| Answer::no())).await;
    let r = f.as_user("bob", Req::get("/api/tree")).await;
    assert_eq!(r.status, 403);
    assert_eq!(r.error(), "forbidden");
    assert_eq!(r.member("action").as_str(), Some("file.read"));
    assert!(!r.text().contains("production"));
    f.stop().await;
}

#[tokio::test]
async fn p5_4_a_pdp_that_fails_gives_503_for_the_tree_and_never_a_short_list() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    f.pdp.as_ref().unwrap().set_mode(Mode::Status(500));
    let r = f.as_user("alice", Req::get("/api/tree")).await;
    assert_eq!(r.status, 503);
    assert_eq!(r.error(), "pdp_unavailable");
    f.stop().await;
}
