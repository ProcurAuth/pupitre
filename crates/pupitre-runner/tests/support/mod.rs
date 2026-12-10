// SPDX-License-Identifier: MIT OR Apache-2.0
//! The builders that the tests of the run files share. A test file uses a part of them.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use pupitre_core::folder::model::{HostName, InventoryName, RelPath, VolumeId};
use pupitre_core::ids::RunId;
use pupitre_core::run::{RunMode, RunRecord, RunStatus, Versions};
use pupitre_core::time::UtcMillis;
use pupitre_runner::settings::{CgroupMode, KexPolicy, PlanLimits, SandboxMode, Settings};

/// A valid relative path.
pub fn rel(text: &str) -> RelPath {
    RelPath::parse(text, 16).expect("a valid path")
}

/// The settings of a runner node whose folders are below `work`.
pub fn settings(work: &Path) -> Settings {
    Settings {
        enabled: true,
        execute: true,
        allow_apply_in_open_mode: false,
        max_hosts: 1000,
        max_parallel: 1,
        runs_keep: 10_000,
        work_dir: work.to_path_buf(),
        secrets_dir: work.join("secrets"),
        ansible_playbook: "/opt/ansible/bin/ansible-playbook".into(),
        ansible_python: "/opt/ansible/bin/python3".into(),
        path: "/usr/local/bin:/usr/bin:/bin".into(),
        known_hosts_file: "/etc/pupitre/ssh/known_hosts".into(),
        run_timeout: Duration::from_secs(7200),
        forks: 5,
        cancel_grace: Duration::from_secs(30),
        lease_ttl: None,
        input_ttl: None,
        max_log_bytes: 16 << 20,
        max_events: 100_000,
        max_event_bytes: 65_536,
        sandbox: SandboxMode::NoSandbox,
        sandbox_read_paths: Vec::new(),
        cgroup: CgroupMode::NoCgroup,
        run_max_pids: 1024,
        run_max_memory: 4_294_967_296,
        ssh_ports: vec![22],
        ssh_connect_timeout: Duration::from_secs(10),
        ssh_kex_policy: KexPolicy::Prefer,
        ssh_sign_timeout: Duration::from_secs(60),
        signer_lost_grace: Duration::from_secs(600),
        collections_paths: vec!["/srv/ansible/collections".into()],
        key_types: vec![pupitre_core::run::KeyType::Ed25519],
        key_rsa_min_bits: None,
        stored_key_max_age: None,
        key_require_passphrase: true,
        key_min_kdf_rounds: 16,
        server_key_store: false,
        browser_key_store: false,
        plan: PlanLimits::default(),
    }
}

/// A record of a run in the inventory `production` with the hosts `web-01` and `db-01`.
pub fn record() -> RunRecord {
    RunRecord {
        id: RunId::from_parts(1_800_000_000_000, [7; 10]),
        mode: RunMode::Apply,
        volume: VolumeId::parse("ops").expect("a valid volume id"),
        inventory: InventoryName::parse("production").expect("a valid inventory name"),
        playbook: rel("playbooks/site.yml"),
        inventory_path: rel("inventories/production/hosts.yml"),
        hosts: ["web-01", "db-01"].iter().map(|h| HostName::parse(h).expect("a valid host name")).collect(),
        users: BTreeMap::new(),
        vars: Vec::new(),
        command: "ansible-playbook playbooks/site.yml".to_string(),
        options: Vec::new(),
        key: None,
        channel_hash: None,
        vault: false,
        created_at: UtcMillis(1_800_000_000_000),
        versions: Versions {
            ansible: "2.19.4".to_string(),
            pupitre: "0.1.1".to_string(),
            callback: "b".repeat(64),
            sandbox: "landlock".to_string(),
        },
        status: RunStatus::Starting,
        reason: None,
        run_hash: None,
        exit_code: None,
        stats: None,
        kex: None,
        started_at: None,
        finished_at: None,
        node: None,
        output_truncated: None,
        events_truncated: None,
        mac: None,
    }
}
