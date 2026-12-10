// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rules (5.18): the data of the Rules page, and its decision `file.read` on the volume node.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use pupitre_core::json::Json;
use server_common::access_support::{Answer, Question};
use server_common::*;

fn obj(j: &Json) -> &std::collections::BTreeMap<String, Json> {
    j.as_object().unwrap()
}

#[tokio::test]
async fn p5_18_the_members_of_the_rules_page() {
    let tweak = |s: &mut pupitre::server::state::Settings| {
        s.analysis.modules = vec!["ansible.builtin.copy".to_owned(), "ansible.builtin.template".to_owned()];
        s.analysis.lookups = vec!["env".to_owned()];
    };
    let f = start_fixture(Opts::open().tweak(tweak)).await;
    let r = f.get("/api/rules").await;
    assert_eq!(r.status, 200, "{}", r.text());
    let j = r.json();
    let m = obj(&j);
    for key in ["rules", "modules", "lookups", "forbidden_keywords", "refused_variables", "pupitre_variables", "layout"]
    {
        assert!(m.contains_key(key), "{key}");
    }
    // The lists of the configuration, in the order of the configuration.
    assert_eq!(m["modules"], Json::Arr(vec![Json::str("ansible.builtin.copy"), Json::str("ansible.builtin.template")]));
    assert_eq!(m["lookups"], Json::Arr(vec![Json::str("env")]));
    let first = obj(&m["rules"].as_array().unwrap()[0]);
    for key in ["id", "name", "why", "change", "files"] {
        assert!(first.contains_key(key), "{key}");
    }
    assert_eq!(first["id"].as_str(), Some("A1"));
    assert_eq!(first["files"], Json::Arr(Vec::new()));
    let kw = obj(&m["forbidden_keywords"].as_array().unwrap()[0]);
    assert!(kw.contains_key("keyword") && kw.contains_key("rule") && kw.contains_key("why"));
    let pv = obj(&m["pupitre_variables"].as_array().unwrap()[0]);
    for key in ["name", "type", "meaning", "read"] {
        assert!(pv.contains_key(key), "{key}");
    }
    let layout = obj(&m["layout"]);
    let entries = layout["entries"].as_array().unwrap();
    assert!(entries.iter().all(|e| obj(e).contains_key("path") && obj(e).contains_key("meaning")));
    assert!(entries.iter().any(|e| obj(e)["path"].as_str().is_some_and(|p| p.starts_with("inventories"))));
    f.stop().await;
}

#[tokio::test]
async fn p5_18_files_of_a_rule_list_the_paths_that_have_a_problem_of_that_rule() {
    let f = open_fixture().await;
    f.write_file("inventories/production/group_vars/bad.yml", "a: [\n");
    f.write_file("playbooks/bad2.yml", "b: [\n");
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    let j = f.get("/api/rules").await.json();
    let rules = obj(&j)["rules"].as_array().unwrap();
    let with_files: Vec<(&str, Vec<&str>)> = rules
        .iter()
        .filter(|r| !obj(r)["files"].as_array().unwrap().is_empty())
        .map(|r| {
            (
                obj(r)["id"].as_str().unwrap(),
                obj(r)["files"].as_array().unwrap().iter().map(|p| p.as_str().unwrap()).collect(),
            )
        })
        .collect();
    assert_eq!(with_files.len(), 1, "{with_files:?}");
    // One rule has both paths, in byte order.
    assert_eq!(with_files[0].1, ["inventories/production/group_vars/bad.yml", "playbooks/bad2.yml"]);
    // The page shows a file once for a rule that finds it two times.
    f.stop().await;
}

/// 9.3 A17: an option of the folder `ansible.cfg` that is neither forced nor permitted gives A17 on that file.
#[tokio::test]
async fn p9_3_a17_lists_ansible_cfg_when_it_sets_an_option_that_is_not_permitted() {
    let f = open_fixture().await;
    f.write_file("ansible.cfg", "[defaults]\ncowpath = /usr/bin/perl\n");
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    let j = f.get("/api/rules").await.json();
    let rules = obj(&j)["rules"].as_array().unwrap();
    let a17 = rules.iter().find(|r| obj(r)["id"].as_str() == Some("A17")).expect("rule A17");
    assert_eq!(obj(a17)["files"], Json::Arr(vec![Json::str("ansible.cfg")]));
    f.stop().await;
}

#[tokio::test]
async fn p5_18_the_route_needs_file_read_on_the_volume_node() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes())).await;
    let r = f.as_user("alice", Req::get("/api/rules")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let asked = f.pdp.as_ref().unwrap().questions();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].action, "file.read");
    assert_eq!(asked[0].resource, "service:pupitre/volume:main");
    assert_eq!(asked[0].match_mode, "node");
    f.stop().await;
    let f =
        start_fixture(Opts::authzen(|q: &Question| if q.action == "file.read" { Answer::no() } else { Answer::yes() }))
            .await;
    let r = f.as_user("bob", Req::get("/api/rules")).await;
    assert_eq!((r.status, r.error().as_str()), (403, "forbidden"));
    assert_eq!(r.member("action").as_str(), Some("file.read"));
    f.stop().await;
}
