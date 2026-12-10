// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Ansible options (5.13): the effective options, the forced options and the connection card.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_plan_support;

use std::collections::BTreeMap;

use pupitre_core::json::Json;
use server_common::*;
use server_plan_support::*;

const BASE: &str = "/api/options?inventory=production&playbook=playbooks/site.yml";

fn obj(j: &Json) -> &BTreeMap<String, Json> {
    j.as_object().unwrap()
}

fn option<'a>(j: &'a Json, section: &str, key: &str) -> &'a BTreeMap<String, Json> {
    let found = obj(j)["options"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| obj(o)["section"].as_str() == Some(section) && obj(o)["key"].as_str() == Some(key));
    obj(found.unwrap_or_else(|| panic!("no option {section}.{key}")))
}

#[tokio::test]
async fn p5_13_the_answer_has_the_options_and_the_connection_card() {
    let (f, _calls) = fixture_with_helper("options-members").await;
    let r = f.get(&format!("{BASE}&hosts=web-02,web-01")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.header("content-type"), Some("application/json; charset=utf-8"));
    let j = r.json();
    assert_eq!(obj(&j).keys().map(String::as_str).collect::<Vec<_>>(), ["connection", "options"]);
    let members = [
        "choices",
        "default",
        "file",
        "forced",
        "in_effect",
        "key",
        "line",
        "meaning",
        "permitted",
        "section",
        "set",
        "source",
        "type",
        "value",
        "why",
    ];
    for o in obj(&j)["options"].as_array().unwrap() {
        assert_eq!(obj(o).keys().map(String::as_str).collect::<Vec<_>>(), members);
    }
    // `forks` is set by the file `ansible.cfg` of the folder, on line 2 (10.17).
    let forks = option(&j, "defaults", "forks");
    assert_eq!(forks["value"].as_str(), Some("5"));
    assert_eq!(forks["set"], Json::Bool(true));
    assert_eq!(forks["source"].as_str(), Some("file"));
    assert_eq!(forks["file"].as_str(), Some("ansible.cfg"));
    assert_eq!(forks["line"], Json::Int(2));
    assert_eq!(forks["forced"], Json::Bool(false));
    assert_eq!(forks["why"], Json::Null);
    assert_eq!(forks["in_effect"], Json::Bool(true));
    // 10.17: `forks` is permitted. A forced option and an option that no table names are not.
    assert_eq!(forks["permitted"], Json::Bool(true));
    assert_eq!(option(&j, "defaults", "host_key_checking")["permitted"], Json::Bool(false));
    assert_eq!(option(&j, "defaults", "cowpath")["permitted"], Json::Bool(false));
    assert_eq!(option(&j, "defaults", "remote_user")["permitted"], Json::Bool(true));
    // A forced option has the source `pupitre` and a reason (4.12).
    let forced = option(&j, "defaults", "host_key_checking");
    assert_eq!(forced["forced"], Json::Bool(true));
    assert_eq!(forced["source"].as_str(), Some("pupitre"));
    assert_eq!(forced["file"], Json::Null);
    assert_eq!(forced["line"], Json::Null);
    assert!(forced["why"].as_str().is_some_and(|w| !w.is_empty()));
    // An option that nothing sets has the default of ansible-core and is not in effect.
    let unset = option(&j, "ssh_connection", "pipelining");
    assert_eq!(
        (unset["set"].clone(), unset["source"].as_str(), unset["in_effect"].clone()),
        (Json::Bool(false), Some("default"), Json::Bool(false))
    );
    // The key `host_key_checking` of `[ssh_connection]` is a forced option with no row (4.12).
    let no_row = option(&j, "ssh_connection", "host_key_checking");
    assert_eq!((no_row["forced"].clone(), no_row["source"].as_str()), (Json::Bool(true), Some("pupitre")));
    // The connection card follows the order of `hosts`.
    let card = obj(&j)["connection"].as_array().unwrap();
    let hosts: Vec<&str> = card.iter().map(|c| obj(c)["host"].as_str().unwrap()).collect();
    assert_eq!(hosts, ["web-02", "web-01"]);
    let first = obj(&card[0]);
    assert_eq!(first["user"].as_str(), Some("web"));
    assert_eq!(first["key"].as_str(), Some("the key of the run"));
    assert_eq!(obj(&first["user_source"])["file"].as_str(), Some("inventories/production/group_vars/web.yml"));
    f.stop().await;
    forget("options-members");
}

#[tokio::test]
async fn p5_13_with_no_hosts_the_connection_card_is_empty_and_the_options_are_there() {
    let (f, _calls) = fixture_with_helper("options-nohosts").await;
    let j = f.get(BASE).await.json();
    assert_eq!(obj(&j)["connection"], Json::Arr(Vec::new()));
    assert!(!obj(&j)["options"].as_array().unwrap().is_empty());
    f.stop().await;
    forget("options-nohosts");
}

#[tokio::test]
async fn p5_13_the_connection_card_has_6_rows_at_most_and_no_row_for_a_local_host() {
    let id = "options-cap";
    install(id, Ok(seed_outline()));
    let f = start_fixture(opts(id)).await;
    let hosts: Vec<String> = (1..=8).map(|n| format!("        web-{n:02}:\n")).collect();
    f.write_file(
        "inventories/production/hosts.yml",
        &format!("---\nall:\n  children:\n    web:\n      hosts:\n{}", hosts.concat()),
    );
    f.write_file("inventories/production/host_vars/web-03.yml", "---\nansible_connection: local\n");
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    let list: Vec<String> = (1..=8).map(|n| format!("web-{n:02}")).collect();
    let j = f.get(&format!("{BASE}&hosts={}", list.join(","))).await.json();
    let card: Vec<&str> =
        obj(&j)["connection"].as_array().unwrap().iter().map(|c| obj(c)["host"].as_str().unwrap()).collect();
    // The local host web-03 has no row. The other 7 hosts give 6 rows.
    assert_eq!(card, ["web-01", "web-02", "web-04", "web-05", "web-06", "web-07"]);
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_13_the_shape_of_the_query_gives_400() {
    let (f, _calls) = fixture_with_helper("options-shape").await;
    for query in [
        "/api/options?playbook=playbooks/site.yml",
        "/api/options?inventory=production",
        "/api/options?inventory=production&playbook=playbooks/site.yml&hosts=",
        "/api/options?inventory=production&playbook=playbooks/site.yml&hosts=web-01,web-01",
        "/api/options?inventory=production&playbook=playbooks/site.yml&hosts=_bad",
        "/api/options?inventory=production&playbook=playbooks/site.yml&extra=1",
        "/api/options?inventory=production&playbook=playbooks/site.yml&hosts=stage-01",
    ] {
        let r = f.get(query).await;
        assert_eq!((r.status, r.error()), (400, "bad_request".to_string()), "{query}: {}", r.text());
    }
    f.stop().await;
    forget("options-shape");
}

#[tokio::test]
async fn p5_13_more_hosts_than_runner_max_hosts_gives_limit_exceeded() {
    let id = "options-bound";
    install(id, Ok(seed_outline()));
    let f = start_fixture(opts(id).tweak({
        let id = id.to_string();
        move |s| {
            s.volume.id = id;
            s.runner_facts.as_mut().unwrap().max_hosts = 1;
        }
    }))
    .await;
    let r = f.get(&format!("{BASE}&hosts=web-01,web-02")).await;
    assert_eq!((r.status, r.error()), (422, "limit_exceeded".to_string()), "{}", r.text());
    assert_eq!(r.member("limit").as_str(), Some("runner.max_hosts"));
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p5_13_a_version_of_ansible_core_that_the_catalog_lacks_gives_plan_failed_unsupported_ansible() {
    let id = "options-version";
    let mut outline = seed_outline();
    outline.ansible = "1.0.0".to_string();
    install(id, Ok(outline));
    let f = start_fixture(opts(id)).await;
    let r = f.get(&format!("{BASE}&hosts=web-01")).await;
    assert_eq!((r.status, r.error()), (422, "plan_failed".to_string()), "{}", r.text());
    assert_eq!(r.member("reason").as_str(), Some("unsupported_ansible"));
    f.stop().await;
    forget(id);
}
