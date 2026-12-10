// SPDX-License-Identifier: MIT OR Apache-2.0
//! The range of `runner.max_hosts` is 1 to 1,000 (6.12). The largest run must fit each bound that depends on the count of
//! hosts: the run record (4.35), the file `ssh.json` (4.22), the input of the signer (4.23) and the line `stats` (4.27).

use std::collections::BTreeMap;
use std::time::Duration;

use pupitre_core::folder::model::HostName;
use pupitre_core::json;
use pupitre_core::run::{HostStats, MAX_RECORD_BYTES};
use pupitre_core::time::UtcMillis;
use pupitre_runner::broker::config::{MAX_FILE_BYTES, SshFile, SshHost};
use pupitre_runner::events::{CallbackEvent, read_line, stats_line_bound};
use pupitre_runner::settings::{KexPolicy, MAX_HOSTS};
use pupitre_runner::signer::protocol::MAX_HOSTS as SIGNER_MAX_HOSTS;
use pupitre_store::conformance::harness::run_record;

/// The longest host name of the model: 100 bytes (2.1). The count is `MAX_HOSTS`.
fn names() -> Vec<String> {
    (0..MAX_HOSTS).map(|i| format!("h{i:04}-{}", "a".repeat(94))).collect()
}

fn counts() -> HostStats {
    HostStats {
        changed: 123_456,
        failed: 123_456,
        ignored: 123_456,
        ok: 123_456,
        rescued: 123_456,
        skipped: 123_456,
        unreachable: 123_456,
    }
}

/// 6.12: the range ends at 1,000, and the broker and the signer read the same constant.
#[test]
fn p6_12_max_hosts_is_1000_for_the_broker_and_the_signer() {
    assert_eq!(MAX_HOSTS, 1_000);
    assert_eq!(SIGNER_MAX_HOSTS, MAX_HOSTS);
    assert_eq!(pupitre_runner::broker::config::MAX_HOSTS, MAX_HOSTS);
}

/// 4.35: a run record of 1,000 hosts with names of 100 bytes, a user of 32 bytes for each host and the counts of each
/// host is at most 1 MiB. Before the change, the range was 1 to 10,000 and such a record had no room.
#[test]
fn p4_35_the_largest_run_record_fits_one_mebibyte() {
    let names = names();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut record = run_record(1, &refs);
    record.users = names.iter().map(|n| (n.clone(), "u".repeat(32))).collect();
    record.stats = Some(names.iter().map(|n| (n.clone(), counts())).collect());
    assert_eq!(record.hosts.len(), MAX_HOSTS);
    let bytes = json::to_canonical(&record.to_json());
    assert!(bytes.len() <= MAX_RECORD_BYTES, "the record has {} bytes of {MAX_RECORD_BYTES}", bytes.len());
}

/// 4.22: `ssh.json` with 1,000 hosts, a name of 100 bytes and an address of 253 bytes for each, fits `MAX_FILE_BYTES`
/// and reads back. A file with 1,001 hosts is refused.
#[test]
fn p4_22_the_ssh_file_of_the_largest_run_fits_its_cap() {
    let file = |count: usize| SshFile {
        run: "r1".into(),
        public_key: vec![0, 0, 0, 11, b's', b's', b'h'],
        run_end: UtcMillis(1_700_000_000_000),
        connect_timeout: Duration::from_secs(10),
        sign_timeout: Duration::from_secs(60),
        kex_policy: KexPolicy::Prefer,
        max_sessions: 10,
        ports: vec![22, 2222],
        known_hosts_file: "/etc/pupitre/known_hosts".into(),
        sockets: "/run/pupitre/r1/ssh".into(),
        hosts: (0..count)
            .map(|i| SshHost {
                index: u32::try_from(i).unwrap(),
                host: format!("h{i:04}-{}", "a".repeat(94)),
                address: format!("{}.{}.{}.{}", "b".repeat(63), "c".repeat(63), "d".repeat(63), "e".repeat(61)),
                port: 22,
                user: "u".repeat(32),
            })
            .collect(),
    };
    let full = file(MAX_HOSTS);
    let bytes = full.to_canonical();
    assert!(bytes.len() <= MAX_FILE_BYTES, "ssh.json has {} bytes of {MAX_FILE_BYTES}", bytes.len());
    assert_eq!(SshFile::parse(&bytes).unwrap(), full);
    let too_many = file(MAX_HOSTS + 1).to_canonical();
    assert!(SshFile::parse(&too_many).unwrap_err().contains("at most 1000 hosts"));
}

/// 4.27: the line `stats` of 1,000 hosts with names of 100 bytes fits the bound `runner.max_hosts` x 512 + 65,536,
/// and the reader takes it. The bound of the key `runner.max_hosts` = 1 does not hold a run of 1,000 hosts.
#[test]
fn p4_27_the_stats_line_of_the_largest_run_fits_its_bound() {
    let hosts: BTreeMap<String, HostStats> = names().into_iter().map(|n| (n, counts())).collect();
    assert!(hosts.keys().all(|n| HostName::parse(n).is_ok()));
    let line = json::to_compact(&CallbackEvent::Stats { hosts }.to_json());
    let bound = usize::try_from(stats_line_bound(u32::try_from(MAX_HOSTS).unwrap())).unwrap();
    assert!(line.len() <= bound, "the line has {} bytes of {bound}", line.len());
    assert!(matches!(read_line(&line, bound), Some(CallbackEvent::Stats { .. })));
    assert!(line.len() > usize::try_from(stats_line_bound(1)).unwrap());
}
