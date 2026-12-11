// SPDX-License-Identifier: MIT OR Apache-2.0
//! The start of the server from a configuration file (6.27): the lines of the start log (6.22,
//! 6.30), the first load of the model and the stop. The configuration is the reference file of
//! the profile `volume`, with the paths of a temporary folder.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use std::path::Path;

use pupitre::config::{CapturedEnvironment, LogLevel, load};
use pupitre::server::log::Logger;
use pupitre::server::startup::start_server;
use server_common::*;

const STORE_KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

/// A port that no process uses now.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn config_text(dir: &Path, mode: &str) -> String {
    let key = dir.join("store-key");
    std::fs::write(&key, STORE_KEY).unwrap();
    let volume = dir.join("volume");
    std::fs::create_dir_all(volume.join("playbooks")).unwrap();
    std::fs::create_dir_all(volume.join("inventories")).unwrap();
    std::fs::write(volume.join("playbooks/site.yml"), "---\n- hosts: all\n  tasks: []\n").unwrap();
    format!(
        r#"
server {{
  listen     = "127.0.0.1:{main}"
  ops_listen = "127.0.0.1:{ops}"
  base_path  = "/"
}}
log {{
  level = "debug"
}}
telemetry {{
  enabled = false
}}
storage {{
  secret_key_file = "{key}"
  read_only       = false
  volume "web" {{
    path            = "{volume}"
    rescan_interval = "5s"
    inventories_dir = "inventories"
    playbooks_dir   = "playbooks"
    excluded_dirs   = ["secrets"]
    history_keep    = 100
  }}
  sqlite {{
    path      = "{state}"
    max_bytes = 4294967296
  }}
}}
access {{
  mode = "{mode}"
}}
runner {{
  enabled = false
}}
"#,
        main = free_port(),
        ops = free_port(),
        key = key.display(),
        volume = volume.display(),
        state = dir.join("state.db").display(),
    )
}

fn loaded(dir: &Path, text: &str) -> pupitre::config::LoadedConfig {
    let file = dir.join("pupitre.hcl");
    std::fs::write(&file, text).unwrap();
    match load(&file, &CapturedEnvironment::from_pairs(std::iter::empty::<(String, String)>())) {
        Ok(l) => l,
        Err(e) => panic!("{e:?}"),
    }
}

#[tokio::test]
async fn p6_27_the_start_logs_the_configuration_the_open_mode_and_the_start_then_the_stop() {
    let dir = tempfile::tempdir().unwrap();
    let text = config_text(dir.path(), "open");
    let l = loaded(dir.path(), &text);
    let (log, mem) = Logger::memory(LogLevel::Debug);
    let running = start_server(&l, log).await.unwrap();
    // The warning of the mode `open` (6.15), the effective configuration (6.22) and the start (6.27).
    assert_eq!(mem.events("access.mode_open").len(), 1);
    let config = mem.events("server.config");
    assert_eq!(config.len(), 1);
    let all = compact(&config[0]);
    assert!(!all.contains(STORE_KEY), "a secret is hidden in the start log");
    let start = mem.events("server.start");
    assert_eq!(start.len(), 1);
    let m = start[0].as_object().unwrap();
    assert_eq!(m["listen"].as_str(), Some(running.listen_addr.to_string().as_str()));
    assert_eq!(m["ops_listen"].as_str(), Some(running.ops_addr.to_string().as_str()));
    assert!(m["version"].as_str().is_some());
    // The order: the configuration, then the start.
    let names: Vec<String> = mem
        .lines()
        .iter()
        .filter_map(|l| l.as_object().and_then(|m| m["event"].as_str().map(str::to_string)))
        .filter(|n| ["server.config", "access.mode_open", "server.start"].contains(&n.as_str()))
        .collect();
    assert_eq!(names.last().map(String::as_str), Some("server.start"), "{names:?}");
    // The server answers, with the file of the volume loaded.
    let r = send(running.listen_addr, Req::get("/api/tree")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert!(r.text().contains("playbooks/site.yml"));
    assert_eq!(send(running.ops_addr, Req::get("/readyz")).await.status, 200);
    running.stop("SIGTERM").await;
    let stop = mem.events("server.stop");
    assert_eq!(stop.len(), 1);
    assert_eq!(stop[0].as_object().unwrap()["reason"].as_str(), Some("SIGTERM"));
}

#[tokio::test]
async fn p6_27_a_folder_above_a_limit_stops_the_start_in_the_profile_volume() {
    let dir = tempfile::tempdir().unwrap();
    let text = config_text(dir.path(), "open");
    let text = format!("{text}\nlimits {{\n  max_volume_files = 1\n}}\n");
    std::fs::write(dir.path().join("volume/playbooks/two.yml"), "---\n").unwrap();
    let l = loaded(dir.path(), &text);
    let (log, _mem) = Logger::memory(LogLevel::Debug);
    let Err(error) = start_server(&l, log).await else { panic!("the start must fail") };
    let text = error.to_string();
    assert!(text.contains("limits.max_volume_files"), "{text}");
}
