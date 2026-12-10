// SPDX-License-Identifier: MIT OR Apache-2.0
//! The outline cache of the routes of 5.10 to 5.13 (10.20, 2.26): one entry for each pair and set of
//! files, the miss on a change of a file, and the miss on another version of ansible-core.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_plan_support;

use std::collections::BTreeMap;

use pupitre_core::etag::{parse_hex32, sha256_hex};
use pupitre_core::plan::input::{COPY_PREFIX, HelperInput, InputLimits, cache_key};
use pupitre_runner::settings::PlanLimits;
use pupitre_store::RunStore;
use server_common::*;
use server_plan_support::*;

const PAIR: &str = r#"{"inventory":"production","playbook":"playbooks/site.yml"}"#;
const Q: &str = "inventory=production&playbook=playbooks/site.yml";

#[tokio::test]
async fn p10_20_one_cache_entry_serves_the_four_routes_for_any_hosts_and_values() {
    let id = "cache-one";
    let (f, calls) = fixture_with_helper(id).await;
    let post = |body: &str| Req::post("/api/pair").json(body);
    assert_eq!(f.send(post(PAIR)).await.status, 200);
    assert_eq!(count(&calls), 1, "a miss runs the helper one time");
    // Another selection of hosts, and a typed value: the helper input has none of them.
    let with_hosts = r#"{"inventory":"production","playbook":"playbooks/site.yml","hosts":["web-01"]}"#;
    assert_eq!(f.send(post(with_hosts)).await.status, 200);
    assert_eq!(f.get(&format!("/api/plan?{Q}")).await.status, 200);
    assert_eq!(f.get(&format!("/api/plan?{Q}&host=web-02")).await.status, 200);
    assert_eq!(f.get(&format!("/api/matrix?{Q}&hosts=web-01,web-02")).await.status, 200);
    assert_eq!(f.get(&format!("/api/options?{Q}&hosts=web-01")).await.status, 200);
    assert_eq!(count(&calls), 1, "the other requests read the cache");
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p10_20_a_change_of_a_file_is_a_miss() {
    let id = "cache-change";
    let (f, calls) = fixture_with_helper(id).await;
    assert_eq!(f.get(&format!("/api/plan?{Q}")).await.status, 200);
    assert_eq!(count(&calls), 1);
    // The key holds the SHA-256 of each file of the volume (2.26): a new text gives a new key.
    f.write_file("inventories/production/group_vars/web.yml", "---\nrelease: v3\n");
    f.state.volume.refresh(&f.state.files, &f.state.log).await.unwrap();
    assert_eq!(f.get(&format!("/api/plan?{Q}")).await.status, 200);
    assert_eq!(count(&calls), 2);
    assert_eq!(f.get(&format!("/api/plan?{Q}")).await.status, 200);
    assert_eq!(count(&calls), 2, "the new key is cached");
    f.stop().await;
    forget(id);
}

/// 2.26: The outline of another version of ansible-core is a miss. The helper of the test gives
/// the version 2.19.4. The start checks found the same version: the second request is a hit.
#[tokio::test]
async fn p2_26_an_outline_of_the_version_of_the_start_is_a_hit() {
    let id = "cache-version-hit";
    let calls = install(id, Ok(seed_outline()));
    let f = start_fixture(opts_with_version(id, "2.19.4")).await;
    assert_eq!(f.get(&format!("/api/plan?{Q}")).await.status, 200);
    assert_eq!(f.get(&format!("/api/plan?{Q}")).await.status, 200);
    assert_eq!(count(&calls), 1);
    f.stop().await;
    forget(id);
}

/// 2.26: The instance runs another version than the entry: the cached outline is not used. The entry
/// keeps the old version, so each request runs the helper again.
#[tokio::test]
async fn p2_26_an_outline_of_another_ansible_version_is_a_miss() {
    let id = "cache-version-miss";
    let calls = install(id, Ok(seed_outline()));
    let f = start_fixture(opts_with_version(id, "2.20.1")).await;
    assert_eq!(f.get(&format!("/api/plan?{Q}")).await.status, 200);
    assert_eq!(count(&calls), 1);
    assert_eq!(f.get(&format!("/api/plan?{Q}")).await.status, 200);
    assert_eq!(count(&calls), 2);
    assert_eq!(f.get(&format!("/api/plan?{Q}")).await.status, 200);
    assert_eq!(count(&calls), 3);
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p10_20_a_failed_plan_is_not_cached() {
    let id = "cache-failed";
    let calls =
        install(id, Err(pupitre_runner::PlanFailure { reason: pupitre_runner::PlanFailReason::Timeout, limit: None }));
    let f = start_fixture(opts(id)).await;
    assert_eq!(f.get(&format!("/api/plan?{Q}")).await.status, 422);
    assert_eq!(f.get(&format!("/api/plan?{Q}")).await.status, 422);
    assert_eq!(count(&calls), 2, "each request runs the helper again");
    // The helper recovers: the next request gives the outline.
    let calls = install(id, Ok(seed_outline()));
    assert_eq!(f.get(&format!("/api/plan?{Q}")).await.status, 200);
    assert_eq!(count(&calls), 1);
    f.stop().await;
    forget(id);
}

/// The key of the cache of the seed pair, as 10.20 and 2.26 define it.
fn key_of(f: &Fixture) -> [u8; 32] {
    let limits = PlanLimits::default();
    let input = HelperInput {
        hosts: Vec::new(),
        inventory: format!("{COPY_PREFIX}inventories/production/hosts.yml"),
        limits: InputLimits {
            max_bytes: limits.max_bytes,
            max_files: u64::from(limits.max_files),
            max_memory: limits.max_memory,
            max_steps: u64::from(limits.max_steps),
            max_uses_per_step: u64::from(limits.max_uses_per_step),
        },
        playbook: format!("{COPY_PREFIX}playbooks/site.yml"),
        values: BTreeMap::new(),
    };
    let snapshot = f.state.volume.current();
    let key = cache_key(&input, &sha256_hex(pupitre_runner::plan::HELPER.as_bytes()), &snapshot.files);
    parse_hex32(&key).unwrap()
}

#[tokio::test]
async fn p2_26_the_route_reads_the_entry_that_the_key_of_10_20_names() {
    let id = "cache-key";
    let (f, calls) = fixture_with_helper(id).await;
    // Store the outline under the key of the spec: the route finds it and runs no helper.
    let mut stored = seed_outline();
    stored.plays[0].name = "from the cache".to_string();
    f.state.runs.put_outline(&key_of(&f), &pupitre_core::plan::outline::outline_bytes(&stored)).await.unwrap();
    let j = f.get(&format!("/api/plan?{Q}")).await.json();
    assert_eq!(
        j.as_object().unwrap()["plays"].as_array().unwrap()[0].as_object().unwrap()["name"].as_str(),
        Some("from the cache")
    );
    assert_eq!(count(&calls), 0);
    f.stop().await;
    forget(id);
}

#[tokio::test]
async fn p2_26_an_entry_that_the_reader_refuses_is_a_miss() {
    let id = "cache-corrupt";
    let (f, calls) = fixture_with_helper(id).await;
    f.state.runs.put_outline(&key_of(&f), b"{\"not\":\"an outline\"}").await.unwrap();
    let r = f.get(&format!("/api/plan?{Q}")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(count(&calls), 1, "the helper runs again");
    f.stop().await;
    forget(id);
}
