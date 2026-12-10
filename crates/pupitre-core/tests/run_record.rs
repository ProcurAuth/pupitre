// SPDX-License-Identifier: MIT OR Apache-2.0
//! Golden bytes of a run record: the canonical form (2.9) and the two MAC inputs (2.22).
//! The expected texts are written by hand from the rules of 2.9 and 4.35. They are not made by
//! the code under test.

use std::collections::BTreeMap;

use pupitre_core::folder::model::{HostName, InventoryName, RelPath, VolumeId};
use pupitre_core::ids::RunId;
use pupitre_core::json::Json;
use pupitre_core::run::{RunMode, RunRecord, RunStatus, RunVarValue, Versions};
use pupitre_core::time::UtcMillis;

const CALLBACK: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn record() -> RunRecord {
    RunRecord {
        id: RunId::parse("0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42").unwrap(),
        mode: RunMode::Check,
        volume: VolumeId::parse("ops").unwrap(),
        inventory: InventoryName::parse("production").unwrap(),
        playbook: RelPath::parse("playbooks/site.yml", 12).unwrap(),
        inventory_path: RelPath::parse("inventories/production/hosts.yml", 12).unwrap(),
        hosts: vec![HostName::parse("web-01").unwrap()],
        users: BTreeMap::new(),
        vars: vec![
            RunVarValue { name: "app_port".into(), value: Json::Int(8080) },
            RunVarValue { name: "app_name".into(), value: Json::str("demo") },
        ],
        command: "ansible-playbook --check --diff".into(),
        options: vec![],
        key: None,
        channel_hash: None,
        vault: false,
        created_at: UtcMillis::parse("2026-12-01T10:00:00.000Z").unwrap(),
        versions: Versions {
            ansible: "2.19.4".into(),
            pupitre: "0.1.1".into(),
            callback: CALLBACK.into(),
            sandbox: "landlock".into(),
        },
        status: RunStatus::Passed,
        reason: None,
        run_hash: None,
        exit_code: Some(0),
        stats: None,
        kex: None,
        started_at: Some(UtcMillis::parse("2026-12-01T10:00:01.000Z").unwrap()),
        finished_at: Some(UtcMillis::parse("2026-12-01T10:00:09.500Z").unwrap()),
        node: Some("node-1".into()),
        output_truncated: None,
        events_truncated: None,
        mac: None,
    }
}

/// The immutable members, in the canonical form.
const IMMUTABLE: &str = r#"{
  "command": "ansible-playbook --check --diff",
  "created_at": "2026-12-01T10:00:00.000Z",
  "hosts": [
    "web-01"
  ],
  "id": "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42",
  "inventory": "production",
  "inventory_path": "inventories/production/hosts.yml",
  "mode": "check",
  "options": [],
  "playbook": "playbooks/site.yml",
  "users": {},
  "vars": [
    {
      "name": "app_port",
      "value": 8080
    },
    {
      "name": "app_name",
      "value": "demo"
    }
  ],
  "vault": false,
  "versions": {
    "ansible": "2.19.4",
    "callback": "@CB@",
    "pupitre": "0.1.1",
    "sandbox": "landlock"
  },
  "volume": "ops"
}
"#;

/// The state members, in the canonical form.
const STATE: &str = r#"{
  "exit_code": 0,
  "finished_at": "2026-12-01T10:00:09.500Z",
  "node": "node-1",
  "started_at": "2026-12-01T10:00:01.000Z",
  "status": "passed"
}
"#;

/// The whole record, in the canonical form.
const WHOLE: &str = r#"{
  "command": "ansible-playbook --check --diff",
  "created_at": "2026-12-01T10:00:00.000Z",
  "exit_code": 0,
  "finished_at": "2026-12-01T10:00:09.500Z",
  "hosts": [
    "web-01"
  ],
  "id": "0193a1f2-7c4e-7d10-8a3b-5c2e9f0d1a42",
  "inventory": "production",
  "inventory_path": "inventories/production/hosts.yml",
  "mode": "check",
  "node": "node-1",
  "options": [],
  "playbook": "playbooks/site.yml",
  "started_at": "2026-12-01T10:00:01.000Z",
  "status": "passed",
  "users": {},
  "vars": [
    {
      "name": "app_port",
      "value": 8080
    },
    {
      "name": "app_name",
      "value": "demo"
    }
  ],
  "vault": false,
  "versions": {
    "ansible": "2.19.4",
    "callback": "@CB@",
    "pupitre": "0.1.1",
    "sandbox": "landlock"
  },
  "volume": "ops"
}
"#;

#[test]
fn p2_9_the_canonical_bytes_of_a_record_are_the_golden_bytes() {
    let golden = WHOLE.replace("@CB@", CALLBACK);
    assert_eq!(String::from_utf8(record().canonical_bytes()).unwrap(), golden);
    assert!(golden.ends_with("}\n") && !golden.ends_with("\n\n"));
}

#[test]
fn p2_9_the_run_variables_keep_their_order() {
    // The list is not sorted: `app_port` comes before `app_name`.
    let text = String::from_utf8(record().canonical_bytes()).unwrap();
    assert!(text.find("app_port").unwrap() < text.find("app_name").unwrap());
}

#[test]
fn p2_22_the_immutable_mac_input_is_the_golden_bytes() {
    let expected = format!("pupitre run mac v1\n{}", IMMUTABLE.replace("@CB@", CALLBACK));
    assert_eq!(record().immutable_mac_input(), expected.as_bytes());
}

#[test]
fn p2_22_the_state_mac_input_is_the_golden_bytes() {
    let immutable_mac = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let expected = format!("pupitre run state mac v1\n{immutable_mac}\n{STATE}");
    assert_eq!(record().state_mac_input(immutable_mac), expected.as_bytes());
}

#[test]
fn p2_22_the_member_mac_is_in_neither_input() {
    let mut signed = record();
    signed.mac = Some("f".repeat(128));
    assert_eq!(signed.immutable_mac_input(), record().immutable_mac_input());
    assert_eq!(signed.state_mac_input("x"), record().state_mac_input("x"));
    let whole = String::from_utf8(signed.canonical_bytes()).unwrap();
    assert!(whole.contains(&format!("  \"mac\": \"{}\",\n", "f".repeat(128))));
}
