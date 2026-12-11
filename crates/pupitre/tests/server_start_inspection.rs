// SPDX-License-Identifier: MIT OR Apache-2.0
//! 7.13 (6.15): an instance with `runner.enabled = true` forbids the inspection of its memory by a process of the same user
//! before its first check and its first child. The test is alone in its binary,
//! because the flag stays on the whole test process.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use pupitre::config::{CapturedEnvironment, LogLevel, load};
use pupitre::server::log::Logger;
use pupitre::server::startup::start_server;

const STORE_KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

fn child_reads_my_environment() -> bool {
    let path = format!("/proc/{}/environ", std::process::id());
    let out = std::process::Command::new("/bin/cat").arg(path).output().expect("start /bin/cat");
    out.status.success() && !out.stdout.is_empty()
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// The configuration of the runner node (the profile `volume` has one instance, which runs the runs) with files that
/// do not exist: the first check of the start of the runner fails.
fn config_text(dir: &std::path::Path) -> String {
    std::fs::write(dir.join("store-key"), STORE_KEY).unwrap();
    for sub in ["volume/playbooks", "volume/inventories", "work"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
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
  mode = "open"
}}
runner {{
  enabled                  = true
  execute                  = true
  secrets_dir              = "{secrets}"
  ansible_playbook         = "{playbook}"
  known_hosts_file         = "{known}"
  ssh_kex_policy           = "prefer"
  allow_apply_in_open_mode = true
  max_hosts                = 100
  work_dir                 = "{work}"
  ansible_python           = "{python}"
  path                     = "/usr/bin:/bin"
  run_timeout              = "2h"
  sandbox                  = "none"
  cgroup                   = "none"
  collections_paths        = []
  key_types                = ["ed25519"]
  key_require_passphrase   = true
  key_min_kdf_rounds       = 100
  server_key_store         = false
  browser_key_store        = true
  stored_key_max_age       = "720h"
}}
playbooks {{
  modules = ["ansible.builtin.debug"]
  lookups = []
}}
"#,
        main = free_port(),
        ops = free_port(),
        key = dir.join("store-key").display(),
        volume = dir.join("volume").display(),
        state = dir.join("state.db").display(),
        work = dir.join("work").display(),
        python = dir.join("no-python").display(),
        secrets = dir.join("secrets").display(),
        playbook = dir.join("no-ansible-playbook").display(),
        known = dir.join("known_hosts").display(),
    )
}

/// Before the fix, the flag came after the checks of the node: a start that failed a check kept a process that a child of
/// the same user could read. The instance with `runner.execute = false` never set it (it needs PostgreSQL: not tested
/// here).
#[tokio::test]
async fn p7_13_the_runner_forbids_the_inspection_before_its_checks() {
    assert!(child_reads_my_environment(), "before the start, a child of the same user reads the environment");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pupitre.hcl");
    std::fs::write(&file, config_text(dir.path())).unwrap();
    let loaded = load(&file, &CapturedEnvironment::from_pairs(std::iter::empty::<(String, String)>()))
        .unwrap_or_else(|e| panic!("{e:?}"));
    let (log, _mem) = Logger::memory(LogLevel::Debug);
    let Err(error) = start_server(&loaded, log).await else {
        panic!("the start must stop: the files of the runner are absent")
    };
    assert!(error.to_string().starts_with("runner."), "a check of the runner failed: {error}");
    assert!(!child_reads_my_environment(), "after the failed start, a child cannot read the environment");
}
