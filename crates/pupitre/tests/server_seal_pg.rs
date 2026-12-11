// SPDX-License-Identifier: MIT OR Apache-2.0
//! The seal key route on PostgreSQL (5.24, 2.21, 7.12): the instance of the page reads the key that another instance
//! published, and a lease row with a wrong MAC gives `503 runner_unavailable`. The tests call the handler on a state
//! with the PostgreSQL run store. They need a database: run them as `tests/ci/store-pg.sh` does (`ignored` else).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::header::HeaderMap;
use pupitre::access::{AnyAccess, Granted, OpenAccess, Subject};
use pupitre::server::error::Code;
use pupitre::server::handlers::{Request, seal_key};
use pupitre::server::log::Logger;
use pupitre::server::routes::Params;
use pupitre::server::state::{Parts, State};
use pupitre::server::telemetry::Telemetry;
use pupitre_runner::Wake;
use pupitre_store::conformance::harness::{Profile, RunHarness, SECRET};
use pupitre_store::mac::{DerivedKeys, SecretKey};
use pupitre_store::types::{LeaseOutcome, SealKey};
use pupitre_store::volume::VolumeSettings;
use pupitre_store::{AnyFileStore, RunStore, VolumeFileStore};

const TTL: Duration = Duration::from_secs(30);

fn request() -> Request {
    Request {
        params: Params::default(),
        query: Vec::new(),
        headers: HeaderMap::new(),
        body: Bytes::new(),
        subject: Subject::anonymous(),
        granted: Granted::default(),
        request_id: "r1".to_string(),
        route: "GET /api/seal-key",
        raw_query: String::new(),
        trace: None,
    }
}

/// A state with the PostgreSQL run store of the harness, as a second instance (the instance of the page).
async fn page_instance(harness: &RunHarness, dir: &std::path::Path) -> State {
    let settings = server_common::settings(false, true);
    let volume = dir.join("volume");
    for folder in ["inventories", "playbooks"] {
        std::fs::create_dir_all(volume.join(folder)).unwrap();
    }
    let files = VolumeFileStore::open(&VolumeSettings {
        path: volume,
        sqlite_path: dir.join("pupitre.db"),
        layout: settings.layout.clone(),
        limits: settings.folder_limits,
        history_keep: 10,
        read_only: false,
    })
    .unwrap();
    let runs = harness.reopen(&SECRET).await.expect("a second instance");
    let (logger, _log) = Logger::memory(pupitre::config::LogLevel::Debug);
    State::new(Parts {
        settings,
        files: Arc::new(AnyFileStore::Volume(files)),
        runs: Arc::new(runs),
        access: AnyAccess::Open(OpenAccess),
        runner: None,
        wake: Wake::new(),
        log: logger,
        telemetry: Telemetry::disabled(),
        cursor_key: DerivedKeys::derive(&SecretKey::from_bytes(SECRET)).cursor,
        plan_helper: None,
        ansible_version: None,
    })
}

/// 5.24, 7.12: the instance of the page gives the key of the runner node that holds the lease. A row with a wrong MAC
/// gives `runner_unavailable`. A lease that has ended gives it too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p5_24_pg_the_page_instance_reads_the_key_and_refuses_a_wrong_mac() {
    let harness = RunHarness::open(Profile::Postgres).await;
    let dir = tempfile::tempdir().unwrap();
    let state = page_instance(&harness, dir.path()).await;
    // No runner node holds the lease.
    let error = seal_key::get(&state, request()).await.unwrap_err();
    assert_eq!(error.code, Code::RunnerUnavailable);
    // The runner node takes the lease and publishes its key.
    let key = SealKey { key_id: "ab".repeat(32), public_key: [7; 32] };
    assert!(matches!(harness.store.acquire_lease("node-a", TTL, &key).await, Ok(LeaseOutcome::Acquired { .. })));
    let response = seal_key::get(&state, request()).await.expect("the key");
    assert_eq!(response.status(), 200);
    // A person writes another key id in the row: the MAC no longer matches (2.21).
    harness.change_outside("UPDATE leases SET seal_key_id = 'forged'").await.expect("the outside write");
    let error = seal_key::get(&state, request()).await.unwrap_err();
    assert_eq!(error.code, Code::RunnerUnavailable);
    // The same for the public key, after a new acquire that writes a good MAC.
    harness.store.acquire_lease("node-a", TTL, &key).await.expect("a new acquire writes a good MAC");
    assert!(seal_key::get(&state, request()).await.is_ok());
    harness
        .change_outside("UPDATE leases SET seal_public_key = decode(repeat('00', 32), 'hex')")
        .await
        .expect("the outside write");
    let error = seal_key::get(&state, request()).await.unwrap_err();
    assert_eq!(error.code, Code::RunnerUnavailable);
    harness.store.acquire_lease("node-a", TTL, &key).await.expect("a new acquire writes a good MAC");
    assert!(seal_key::get(&state, request()).await.is_ok());
    // A lease that has ended gives no key.
    harness.advance(TTL + Duration::from_secs(1)).await;
    let error = seal_key::get(&state, request()).await.unwrap_err();
    assert_eq!(error.code, Code::RunnerUnavailable);
}
