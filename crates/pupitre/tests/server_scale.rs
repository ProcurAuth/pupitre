// SPDX-License-Identifier: MIT OR Apache-2.0
//! The sizes of 2.30 at their defaults: 64 inventories, 1,000 hosts in one inventory and 256
//! playbooks. The volume loads them, the tree lists them, and a write keeps its time.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use std::time::{Duration, Instant};

use pupitre::server::state::Settings;
use pupitre_core::folder::model::FolderLimits;
use server_common::access_support::Answer;
use server_common::*;

const SIZES: FolderLimits = FolderLimits {
    max_volume_files: 10_000,
    max_volume_bytes: 1 << 28,
    max_file_bytes: 1 << 20,
    max_file_depth: 8,
    max_inventories: 64,
    max_hosts_per_inventory: 1000,
    max_playbooks: 256,
    max_yaml_depth: 32,
};

fn sizes(s: &mut Settings) {
    s.folder_limits = SIZES;
}

fn seed_big(volume: &std::path::Path) {
    for i in 0..64 {
        let hosts: String = if i == 0 {
            (0..1000).map(|h| format!("        host-{h:04}:\n")).collect()
        } else {
            "        only-01:\n".to_string()
        };
        write_in(
            volume,
            &format!("inventories/env-{i:02}/hosts.yml"),
            &format!("---\nall:\n  children:\n    web:\n      hosts:\n{hosts}"),
        );
    }
    for p in 0..256 {
        write_in(
            volume,
            &format!("playbooks/play-{p:03}.yml"),
            &format!("---\n- name: play {p}\n  hosts: web\n  tasks: []\n"),
        );
    }
}

async fn big_fixture(authzen: bool) -> Fixture {
    let opts = if authzen { Opts::authzen(|_| Answer::yes()) } else { Opts::open() };
    // The fixture writes its own files: the folder is made before the load.
    let opts = opts.empty().tweak(sizes).before_load(seed_big);
    start_fixture(opts).await
}

#[tokio::test]
async fn p2_30_the_volume_loads_and_lists_the_sizes_of_the_limits() {
    let started = Instant::now();
    let f = big_fixture(false).await;
    let load = started.elapsed();
    assert!(load < Duration::from_secs(20), "the load took {load:?}");
    let r = f.get("/api/tree").await;
    assert_eq!(r.status, 200, "{}", r.text());
    let tree = r.json();
    let text = compact(&tree);
    assert!(text.contains("env-63") && text.contains("play-255"));
    assert!(text.contains("\"inventories\""));
    assert_eq!(f.state.volume.current().model.playbooks.len(), 256);
    assert_eq!(f.ops_get("/readyz").await.status, 200);
    f.stop().await;
}

#[tokio::test]
async fn p3_15_the_tree_filter_asks_one_question_for_each_inventory_at_the_size_of_the_limit() {
    let f = big_fixture(true).await;
    let started = Instant::now();
    let r = f.as_user("alice", Req::get("/api/tree")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    // The questions are the volume subtree, the volume node and one for each inventory.
    assert_eq!(f.pdp.as_ref().unwrap().questions().len(), 2 + 64);
    let took = started.elapsed();
    assert!(took < Duration::from_secs(10), "the tree took {took:?}");
    f.stop().await;
}

#[tokio::test]
async fn p5_17_a_write_in_a_large_volume_keeps_its_time() {
    let f = big_fixture(false).await;
    let started = Instant::now();
    let r = f
        .send(
            Req::post("/api/files")
                .json(r#"{"files":[{"path":"inventories/env-00/group_vars/all.yml","text":"---\nx: 1\n"}]}"#),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.text());
    let took = started.elapsed();
    assert!(took < Duration::from_secs(10), "the write took {took:?}");
    assert!(f.read_file("inventories/env-00/group_vars/all.yml").is_some());
    // A new playbook goes above `limits.max_playbooks`: the write is refused (2.30).
    let r = f
        .send(
            Req::post("/api/files")
                .json(r#"{"files":[{"path":"playbooks/extra.yml","text":"---\n- hosts: web\n  tasks: []\n"}]}"#),
        )
        .await;
    assert_eq!(r.status, 422, "{}", r.text());
    assert!(f.read_file("playbooks/extra.yml").is_none());
    f.stop().await;
}
