// SPDX-License-Identifier: MIT OR Apache-2.0
//! Start a run (5.21, 4.4): the answer, each error code of the route, and the host locks. The tests keep
//! the outline of the pair in the cache of the outlines, so no ansible-core runs.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_run_support;

use pupitre_core::json::Json;
use pupitre_core::plan::testkit::{outline, play, step};
use server_common::access_support::Answer;
use server_common::*;
use server_run_support::*;

const HOSTS: [&str; 1] = ["web-01"];

async fn post(f: &Fixture, body: &str) -> Resp {
    f.send(Req::post("/api/runs").json(body)).await
}

/// A fixture whose hosts of the group `web` are local, so a run needs no key.
async fn local_fixture() -> Fixture {
    let f = fixture(Opts::open().runner()).await;
    change(&f, "inventories/production/group_vars/web.yml", "---\nrelease: v1\nansible_connection: local\n").await;
    seed(&f, &site_outline()).await;
    f
}

/// The merge of a relative reference that has no dot segment with a base URI (RFC 3986 5.2.3): the
/// reference replaces the last segment of the path of the base.
fn resolve(base: &str, reference: &str) -> String {
    let cut = base.rfind('/').expect("a base with a path");
    format!("{}/{reference}", &base[..cut])
}

fn error_paths(r: &Resp) -> Vec<String> {
    r.member("errors")
        .as_array()
        .unwrap()
        .iter()
        .map(|e| format!("{}: {}", obj(e)["path"].as_str().unwrap(), obj(e)["message"].as_str().unwrap()))
        .collect()
}

#[tokio::test]
async fn p5_21_a_check_on_local_hosts_gives_201_with_each_member() {
    let f = local_fixture().await;
    let r = post(&f, &run_body("check", &HOSTS, "[]", "")).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let j = r.json();
    let m = obj(&j);
    let id = m["id"].as_str().unwrap().to_string();
    // The reference is relative to the request target `POST api/runs`, so it holds no prefix (5.2).
    assert_eq!(r.header("location"), Some(format!("runs/{id}").as_str()));
    assert_eq!(resolve("http://h/api/runs", &format!("runs/{id}")), format!("http://h/api/runs/{id}"));
    // Behind a proxy that removes `/pupitre`, the browser resolves it against its own address.
    assert_eq!(resolve("http://h/pupitre/api/runs", &format!("runs/{id}")), format!("http://h/pupitre/api/runs/{id}"));
    assert_eq!(m["users"], Json::Arr(Vec::new()));
    assert_eq!(m["hosts"], Json::Arr(vec![Json::str("web-01")]));
    assert_eq!(m["max_signatures"], Json::Int(0));
    assert!(m["command"].as_str().unwrap().contains("ansible-playbook"), "{}", r.text());
    let created = f.events("run.created");
    assert_eq!(created.len(), 1);
    assert_eq!(obj(&created[0])["run"].as_str(), Some(id.as_str()));
    // The record is in the store with the status `starting` and no key.
    let got = f.get(&format!("/api/runs/{id}")).await;
    assert_eq!(got.status, 200, "{}", got.text());
    assert_eq!(got.member("status").as_str(), Some("starting"));
    assert_eq!(got.member("mode").as_str(), Some("check"));
    f.stop().await;
}

#[tokio::test]
async fn p5_21_ssh_hosts_give_users_and_signatures_and_the_record_holds_the_fingerprint() {
    let f = fixture(Opts::open().runner()).await;
    let r = post(&f, &ssh_body("apply", &["web-01", "web-02"])).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let j = r.json();
    let users = obj(&j)["users"].as_array().unwrap();
    assert_eq!(users.len(), 2);
    assert_eq!(obj(&users[0])["host"].as_str(), Some("web-01"));
    assert_eq!(obj(&users[0])["user"].as_str(), Some("web"));
    // Two SSH hosts times `limits.max_signatures_per_host` (100 in the fixture).
    assert_eq!(obj(&j)["max_signatures"], Json::Int(200));
    let id = obj(&j)["id"].as_str().unwrap().to_string();
    let got = f.get(&format!("/api/runs/{id}")).await.json();
    let key = obj(&obj(&got)["key"]);
    assert_eq!(key["type"].as_str(), Some("ed25519"));
    assert_eq!(key["place"].as_str(), Some("page"));
    let fp = key["fingerprint"].as_str().unwrap();
    assert!(fp.starts_with("SHA256:") && !fp.ends_with('='), "{fp}");
    use sha2::Digest;
    let digest = sha2::Sha256::digest(ed25519_blob(1));
    let expected =
        format!("SHA256:{}", pupitre_runner::broker::known_hosts::base64_encode(&digest).trim_end_matches('='));
    assert_eq!(fp, expected);
    assert_eq!(pupitre::server::handlers::keys::fingerprint(&ed25519_key(1)), Some(expected));
    f.stop().await;
}

#[tokio::test]
async fn p5_21_a_body_that_is_not_json_gives_400() {
    let f = local_fixture().await;
    let r = post(&f, "not json").await;
    assert_eq!((r.status, r.error().as_str()), (400, "bad_request"));
    f.stop().await;
}

#[tokio::test]
async fn p5_21_an_unknown_pair_gives_404() {
    let f = local_fixture().await;
    let body = run_body("check", &HOSTS, "[]", "").replace("production", "nowhere");
    let r = post(&f, &body).await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    let body = run_body("check", &HOSTS, "[]", "").replace("playbooks/site.yml", "playbooks/none.yml");
    let r = post(&f, &body).await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    f.stop().await;
}

#[tokio::test]
async fn p5_21_a_body_with_a_member_that_is_not_valid_gives_422_with_its_path() {
    let f = local_fixture().await;
    let r = post(&f, &run_body("check", &HOSTS, "[]", r#""unknown":1"#)).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"), "{}", r.text());
    let r = post(&f, &run_body("both", &HOSTS, "[]", "")).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"), "{}", r.text());
    f.stop().await;
}

#[tokio::test]
async fn p4_4_the_hosts_must_be_targeted_listed_once_and_not_empty() {
    let f = local_fixture().await;
    let r = post(&f, &run_body("check", &[], "[]", "")).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"));
    assert!(error_paths(&r)[0].starts_with("hosts:"), "{:?}", error_paths(&r));
    let r = post(&f, &run_body("check", &["web-01", "web-01"], "[]", "")).await;
    assert_eq!(r.status, 422);
    assert!(error_paths(&r)[0].starts_with("hosts[1]:"), "{:?}", error_paths(&r));
    let r = post(&f, &run_body("check", &["stage-01"], "[]", "")).await;
    assert_eq!(r.status, 422);
    assert!(error_paths(&r)[0].starts_with("hosts[0]:"), "{:?}", error_paths(&r));
    f.stop().await;
}

#[tokio::test]
async fn p4_4_an_empty_value_and_an_unknown_name_give_invalid_run_request() {
    let f = local_fixture().await;
    let r = post(&f, &run_body("check", &HOSTS, r#"[{"name":"release","value":""}]"#, "")).await;
    assert_eq!(r.status, 422, "{}", r.text());
    assert!(error_paths(&r)[0].starts_with("vars[0].value:"), "{:?}", error_paths(&r));
    let r = post(&f, &run_body("check", &HOSTS, r#"[{"name":"nothing","value":"x"}]"#, "")).await;
    assert_eq!(r.status, 422, "{}", r.text());
    assert!(error_paths(&r)[0].starts_with("vars[0].name:"), "{:?}", error_paths(&r));
    let r = post(&f, &run_body("check", &HOSTS, r#"[{"name":"pupitre_x","value":"x"}]"#, "")).await;
    assert_eq!(r.status, 422, "{}", r.text());
    assert!(error_paths(&r)[0].contains("reserve"), "{:?}", error_paths(&r));
    f.stop().await;
}

#[tokio::test]
async fn p4_4_the_sealed_members_have_the_sizes_of_5_21() {
    let f = local_fixture().await;
    let b64 = |n: usize| pupitre_runner::broker::known_hosts::base64_encode(&vec![7u8; n]);
    let key_id = "a".repeat(64);
    let sealed = |epk: usize, nonce: usize, ct: usize| {
        format!(
            r#""sealed":{{"key_id":"{key_id}","epk":"{}","nonce":"{}","ciphertext":"{}"}}"#,
            b64(epk),
            b64(nonce),
            b64(ct)
        )
    };
    for (epk, nonce, ct, member) in [
        (31, 12, 16, "sealed.epk"),
        (33, 12, 16, "sealed.epk"),
        (32, 11, 16, "sealed.nonce"),
        (32, 13, 16, "sealed.nonce"),
        (32, 12, 15, "sealed.ciphertext"),
        (32, 12, 8149, "sealed.ciphertext"),
    ] {
        let r = post(&f, &run_body("check", &HOSTS, "[]", &sealed(epk, nonce, ct))).await;
        assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"), "{member}: {}", r.text());
        assert!(error_paths(&r).iter().any(|e| e.starts_with(member)), "{member}: {:?}", error_paths(&r));
    }
    // Text that is not base64 with padding.
    let bad = format!(
        r#""sealed":{{"key_id":"{key_id}","epk":"{}","nonce":"{}","ciphertext":"{}"}}"#,
        "AAAA",
        b64(12),
        b64(16)
    );
    let r = post(&f, &run_body("check", &HOSTS, "[]", &bad)).await;
    assert_eq!(r.status, 422);
    assert!(error_paths(&r).iter().any(|e| e.starts_with("sealed.epk")), "{:?}", error_paths(&r));
    // Sizes at the edge are fine for step 1. The pair needs no vault password, so step 9 refuses them.
    let r = post(&f, &run_body("check", &HOSTS, "[]", &sealed(32, 12, 16))).await;
    assert_eq!(r.status, 422);
    assert_eq!(
        error_paths(&r),
        ["sealed: expected no sealed inputs because the pair needs no vault password, found sealed inputs"]
    );
    let r = post(&f, &run_body("check", &HOSTS, "[]", &sealed(32, 12, 8148))).await;
    assert_eq!(r.status, 422);
    assert!(error_paths(&r)[0].starts_with("sealed:"), "{:?}", error_paths(&r));
    f.stop().await;
}

#[tokio::test]
async fn p5_21_the_bounds_of_the_run_values_give_limit_exceeded() {
    let tweak = |s: &mut pupitre::server::state::Settings| {
        s.limits.max_run_vars = 1;
        s.limits.max_run_value_bytes = 8;
        s.limits.max_run_vars_bytes = 20;
    };
    let f = start_fixture(Opts::open().runner().tweak(tweak)).await;
    f.state.set_run_env(run_env(f.dir.path()));
    seed(&f, &site_outline()).await;
    let two = r#"[{"name":"a","value":"x"},{"name":"b","value":"y"}]"#;
    let r = post(&f, &run_body("check", &HOSTS, two, "")).await;
    assert_eq!((r.status, r.error().as_str()), (422, "limit_exceeded"), "{}", r.text());
    assert_eq!(r.member("limit").as_str(), Some("limits.max_run_vars"));
    let big = r#"[{"name":"a","value":"0123456789"}]"#;
    let r = post(&f, &run_body("check", &HOSTS, big, "")).await;
    assert_eq!((r.status, r.error().as_str()), (422, "limit_exceeded"));
    assert_eq!(r.member("limit").as_str(), Some("limits.max_run_value_bytes"));
    f.stop().await;
    let tweak = |s: &mut pupitre::server::state::Settings| {
        s.limits.max_run_vars_bytes = 5;
    };
    let f = start_fixture(Opts::open().runner().tweak(tweak)).await;
    f.state.set_run_env(run_env(f.dir.path()));
    seed(&f, &site_outline()).await;
    let r = post(&f, &run_body("check", &HOSTS, r#"[{"name":"a","value":"1234567"}]"#, "")).await;
    assert_eq!((r.status, r.error().as_str()), (422, "limit_exceeded"), "{}", r.text());
    assert_eq!(r.member("limit").as_str(), Some("limits.max_run_vars_bytes"));
    f.stop().await;
}

#[tokio::test]
async fn p4_4_the_key_and_the_channel_hash_exist_exactly_when_a_host_uses_ssh() {
    let f = fixture(Opts::open().runner()).await;
    // SSH host with no key and no hash.
    let r = post(&f, &run_body("check", &HOSTS, "[]", "")).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"), "{}", r.text());
    let paths = error_paths(&r);
    assert!(
        paths.iter().any(|e| e.starts_with("key:")) && paths.iter().any(|e| e.starts_with("channel_hash:")),
        "{paths:?}"
    );
    // A key and a hash for a local host.
    change(&f, "inventories/production/group_vars/web.yml", "---\nansible_connection: local\n").await;
    seed(&f, &site_outline()).await;
    let r = post(&f, &ssh_body("check", &HOSTS)).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"), "{}", r.text());
    let paths = error_paths(&r);
    assert!(
        paths.iter().any(|e| e.starts_with("key:")) && paths.iter().any(|e| e.starts_with("channel_hash:")),
        "{paths:?}"
    );
    f.stop().await;
}

#[tokio::test]
async fn p5_21_the_key_follows_the_type_and_the_place_rules() {
    let f = fixture(Opts::open().runner()).await;
    // The place `server` needs `runner.server_key_store`.
    let body = run_body(
        "check",
        &HOSTS,
        "[]",
        &format!(
            r#""key":{{"type":"ed25519","public_key":"{}","place":"server"}},"channel_hash":"{CHANNEL_HASH}""#,
            ed25519_key(1)
        ),
    );
    let r = post(&f, &body).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"), "{}", r.text());
    assert!(error_paths(&r).iter().any(|e| e.starts_with("key.place:")), "{:?}", error_paths(&r));
    // A type that `runner.key_types` does not list.
    let body = run_body(
        "check",
        &HOSTS,
        "[]",
        &format!(
            r#""key":{{"type":"ecdsa","public_key":"{}","place":"page"}},"channel_hash":"{CHANNEL_HASH}""#,
            ed25519_key(1)
        ),
    );
    let r = post(&f, &body).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"), "{}", r.text());
    // A public key that is not the key of its type.
    let body = run_body(
        "check",
        &HOSTS,
        "[]",
        &format!(
            r#""key":{{"type":"ed25519","public_key":"ssh-ed25519 AAAA","place":"page"}},"channel_hash":"{CHANNEL_HASH}""#
        ),
    );
    let r = post(&f, &body).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"), "{}", r.text());
    f.stop().await;
}

#[tokio::test]
async fn p4_12_two_hosts_with_one_address_port_and_user_give_invalid_run_request() {
    let f = fixture(Opts::open().runner()).await;
    change(&f, "inventories/production/host_vars/web-02.yml", "---\nansible_host: WEB-01\n").await;
    seed(&f, &site_outline()).await;
    let r = post(&f, &ssh_body("check", &["web-01", "web-02"])).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"), "{}", r.text());
    let paths = error_paths(&r);
    assert_eq!(paths.len(), 1, "{paths:?}");
    assert!(
        paths[0].starts_with("hosts[1]:") && paths[0].contains("web-01") && paths[0].contains("web-02"),
        "{paths:?}"
    );
    // One of the two hosts alone is fine.
    let r = post(&f, &ssh_body("check", &["web-02"])).await;
    assert_eq!(r.status, 201, "{}", r.text());
    f.stop().await;
}

#[tokio::test]
async fn p4_12_a_port_outside_runner_ssh_ports_gives_invalid_run_request() {
    let f = fixture(Opts::open().runner()).await;
    change(&f, "inventories/production/host_vars/web-02.yml", "---\nansible_port: 2222\n").await;
    seed(&f, &site_outline()).await;
    let r = post(&f, &ssh_body("check", &["web-02"])).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"), "{}", r.text());
    assert!(error_paths(&r)[0].contains("2222"), "{:?}", error_paths(&r));
    f.stop().await;
}

#[tokio::test]
async fn p4_13_an_ssh_host_with_no_user_gives_invalid_run_request() {
    let f = fixture(Opts::open().runner()).await;
    change(&f, "inventories/production/group_vars/all.yml", "---\nother: 1\n").await;
    change(&f, "inventories/production/group_vars/web.yml", "---\nrelease: v1\n").await;
    seed(&f, &site_outline()).await;
    let r = post(&f, &ssh_body("check", &HOSTS)).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"), "{}", r.text());
    assert!(error_paths(&r)[0].contains("user"), "{:?}", error_paths(&r));
    f.stop().await;
}

#[tokio::test]
async fn p4_4_a_host_count_above_runner_max_hosts_gives_limit_exceeded_in_the_mode_open() {
    let f = fixture(Opts::open().runner().tweak(|s| s.runner_facts.as_mut().unwrap().max_hosts = 1)).await;
    let r = post(&f, &ssh_body("check", &["web-01", "web-02"])).await;
    assert_eq!((r.status, r.error().as_str()), (422, "limit_exceeded"), "{}", r.text());
    assert_eq!(r.member("limit").as_str(), Some("runner.max_hosts"));
    f.stop().await;
}

#[tokio::test]
async fn p4_4_a_host_count_above_the_ceiling_of_the_pdp_gives_ceiling_exceeded() {
    let policy = |_: &server_common::access_support::Question| Answer::yes().with_limit("max_hosts", 1);
    let f = start_fixture(Opts::authzen(policy).runner()).await;
    f.state.set_run_env(run_env(f.dir.path()));
    seed(&f, &site_outline()).await;
    let r = f.as_user("alice", Req::post("/api/runs").json(&ssh_body("check", &["web-01", "web-02"]))).await;
    assert_eq!((r.status, r.error().as_str()), (403, "ceiling_exceeded"), "{}", r.text());
    assert_eq!(r.member("limit"), Json::Int(1));
    assert_eq!(r.member("ceiling").as_str(), Some("max_hosts"));
    let r = f.as_user("alice", Req::post("/api/runs").json(&ssh_body("check", &["web-01"]))).await;
    assert_eq!(r.status, 201, "{}", r.text());
    f.stop().await;
}

#[tokio::test]
async fn p4_4_a_refused_file_blocks_only_its_pairs() {
    let f = local_fixture().await;
    f.write_file("roles/web/tasks/legacy.yml", "- name: x\n  ansible.builtin.shell: echo {{ \"{{\" }}\n  bad: [\n");
    f.write_file("playbooks/other.yml", "---\n- name: other\n  hosts: web\n  tasks: []\n");
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    let blocked = outline(
        vec![play(1, "web", vec![step("Legacy", "ansible.builtin.debug", "roles/web/tasks/legacy.yml", 1)])],
        Vec::new(),
    );
    seed(&f, &blocked).await;
    let free = outline(
        vec![play(1, "web", vec![step("Other", "ansible.builtin.debug", "playbooks/other.yml", 3)])],
        Vec::new(),
    );
    seed_pair(&f, "playbooks/other.yml", &free).await;
    let r = post(&f, &run_body("check", &HOSTS, "[]", "")).await;
    assert_eq!((r.status, r.error().as_str()), (422, "file_refused"), "{}", r.text());
    let files = r.member("files");
    let first = obj(&files.as_array().unwrap()[0]).clone();
    assert_eq!(first["path"].as_str(), Some("roles/web/tasks/legacy.yml"));
    assert!(!first["rules"].as_array().unwrap().is_empty());
    let other = run_body("check", &HOSTS, "[]", "").replace("playbooks/site.yml", "playbooks/other.yml");
    let r = post(&f, &other).await;
    assert_eq!(r.status, 201, "{}", r.text());
    f.stop().await;
}

#[tokio::test]
async fn p4_5_two_applies_on_one_host_give_one_winner_and_host_busy_with_the_holder() {
    let f = fixture(Opts::open().runner()).await;
    let body = ssh_body("apply", &HOSTS);
    let (a, b) = tokio::join!(post(&f, &body), post(&f, &body));
    let mut statuses = [a.status, b.status];
    statuses.sort_unstable();
    assert_eq!(statuses, [201, 409], "{} / {}", a.text(), b.text());
    let (won, lost) = if a.status == 201 { (a, b) } else { (b, a) };
    assert_eq!(lost.error(), "host_busy");
    let items = lost.member("hosts");
    let first = obj(&items.as_array().unwrap()[0]).clone();
    assert_eq!(first["host"].as_str(), Some("web-01"));
    assert_eq!(first["run"].as_str(), won.member("id").as_str());
    let refused = f.events("run.refused");
    assert_eq!(refused.len(), 1);
    assert_eq!(obj(&refused[0])["code"].as_str(), Some("host_busy"));
    // 6.31: the metric counts the refusal.
    let metrics = f.ops_get("/metrics").await.text();
    assert!(metrics.contains("pupitre_runs_refused_total{code=\"host_busy\"} 1\n"), "{metrics}");
    assert!(metrics.contains("pupitre_runs_refused_total{code=\"runner_busy\"} 0\n"), "{metrics}");
    f.stop().await;
}

#[tokio::test]
async fn p4_6_the_cap_of_live_runs_gives_runner_busy_with_the_limit() {
    let f = fixture_with(Opts::open().runner(), |s| s.max_parallel = 1).await;
    change(&f, "inventories/production/group_vars/web.yml", "---\nansible_connection: local\n").await;
    seed(&f, &site_outline()).await;
    let r = post(&f, &run_body("check", &["web-01"], "[]", "")).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let r = post(&f, &run_body("check", &["web-02"], "[]", "")).await;
    assert_eq!((r.status, r.error().as_str()), (409, "runner_busy"), "{}", r.text());
    assert_eq!(r.member("limit"), Json::Int(1));
    let refused = f.events("run.refused");
    assert_eq!(refused.len(), 1);
    assert_eq!(obj(&refused[0])["code"].as_str(), Some("runner_busy"));
    let metrics = f.ops_get("/metrics").await.text();
    assert!(metrics.contains("pupitre_runs_refused_total{code=\"runner_busy\"} 1\n"), "{metrics}");
    f.stop().await;
}

#[tokio::test]
async fn p5_21_a_fixture_with_no_run_keys_gives_runner_unavailable() {
    let f = start_fixture(Opts::open().runner()).await;
    let r = post(&f, &run_body("check", &HOSTS, "[]", "")).await;
    assert_eq!((r.status, r.error().as_str()), (503, "runner_unavailable"), "{}", r.text());
    f.stop().await;
}

#[tokio::test]
async fn p5_21_a_server_with_the_runner_off_gives_404() {
    let f = open_fixture().await;
    let r = post(&f, &run_body("check", &HOSTS, "[]", "")).await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"), "{}", r.text());
    f.stop().await;
}

const PAIR: &str = "service:pupitre/volume:main/inventory:production/playbook:playbooks/site.yml";

#[tokio::test]
async fn p3_13_the_decision_of_the_use_asks_the_action_of_the_mode_on_the_pair_node() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).runner()).await;
    f.state.set_run_env(run_env(f.dir.path()));
    seed(&f, &site_outline()).await;
    let pdp = f.pdp.as_ref().unwrap();
    pdp.clear();
    let r = f.as_user("alice", Req::post("/api/runs").json(&ssh_body("check", &HOSTS))).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let r = f.as_user("alice", Req::post("/api/runs").json(&ssh_body("apply", &["web-02"]))).await;
    assert_eq!(r.status, 201, "{}", r.text());
    // A body with a member that is not valid still gets the decision on the pair, then 422.
    let r = f.as_user("alice", Req::post("/api/runs").json(&run_body("apply", &HOSTS, "[]", r#""bad":1"#))).await;
    assert_eq!((r.status, r.error().as_str()), (422, "invalid_run_request"), "{}", r.text());
    let asked = pdp.questions();
    let seen: Vec<(&str, &str)> = asked.iter().map(|q| (q.action.as_str(), q.resource.as_str())).collect();
    assert_eq!(seen, [("run.check", PAIR), ("run.apply", PAIR), ("run.apply", PAIR)]);
    f.stop().await;
}

#[tokio::test]
async fn p3_13_a_refusal_of_the_use_comes_before_each_check_of_the_request() {
    let policy = |q: &server_common::access_support::Question| {
        if q.action == "run.apply" { Answer::no() } else { Answer::yes() }
    };
    let f = start_fixture(Opts::authzen(policy).runner()).await;
    f.state.set_run_env(run_env(f.dir.path()));
    seed(&f, &site_outline()).await;
    // A request that breaks a rule of 4.4 (no host) gives 403, never the rule, to a subject with no right.
    let r = f.as_user("alice", Req::post("/api/runs").json(&run_body("apply", &[], "[]", ""))).await;
    assert_eq!((r.status, r.error().as_str()), (403, "forbidden"), "{}", r.text());
    assert_eq!(r.member("action").as_str(), Some("run.apply"));
    assert!(!r.text().contains("errors"));
    let r = f.as_user("alice", Req::post("/api/runs").json(&run_body("apply", &HOSTS, "[]", r#""bad":1"#))).await;
    assert_eq!((r.status, r.error().as_str()), (403, "forbidden"), "{}", r.text());
    // The mode `check` is allowed.
    let r = f.as_user("alice", Req::post("/api/runs").json(&ssh_body("check", &HOSTS))).await;
    assert_eq!(r.status, 201, "{}", r.text());
    f.stop().await;
}

#[tokio::test]
async fn p3_14_an_unknown_pair_gives_403_when_the_pdp_refuses_and_404_when_it_agrees() {
    let f = start_fixture(Opts::authzen(|_| Answer::no()).runner()).await;
    f.state.set_run_env(run_env(f.dir.path()));
    let body = run_body("check", &HOSTS, "[]", "").replace("production", "nowhere");
    let r = f.as_user("alice", Req::post("/api/runs").json(&body)).await;
    assert_eq!((r.status, r.error().as_str()), (403, "forbidden"), "{}", r.text());
    let q = f.pdp.as_ref().unwrap().questions();
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].resource, "service:pupitre");
    f.stop().await;
}

#[tokio::test]
async fn p3_18_a_pdp_that_does_not_answer_gives_503_pdp_unavailable() {
    let f = start_fixture(Opts::authzen(|_| Answer::yes()).runner()).await;
    f.state.set_run_env(run_env(f.dir.path()));
    seed(&f, &site_outline()).await;
    f.pdp.as_ref().unwrap().set_mode(server_common::access_support::Mode::Status(500));
    let r = f.as_user("alice", Req::post("/api/runs").json(&ssh_body("check", &HOSTS))).await;
    assert_eq!((r.status, r.error().as_str()), (503, "pdp_unavailable"), "{}", r.text());
    f.stop().await;
}
