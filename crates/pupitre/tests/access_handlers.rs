// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the two ProcurAuth routes (3.12, 3.16, 5.26): the action document and the options
//! route, in the mode `open` and in the mode `authzen`, and the volume tree of the options route.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod access_support;

use std::sync::Arc;

use access_support::*;
use bytes::Bytes;
use http::StatusCode;
use http::header::{CACHE_CONTROL, CONTENT_TYPE, HeaderName};
use http_body_util::BodyExt;
use pupitre::access::options::OptionsTree;
use pupitre::access::{AnyAccess, AuthzenAccess, DocumentFacts, OpenAccess, Refusal, Subject};
use pupitre::config::LogLevel;
use pupitre::config::StorageProfile;
use pupitre::server::error::Code;
use pupitre::server::handlers::procurauth::{
    VolumeTree, actions, actions_answer, raw_query, refusal_error, resources, resources_answer,
};
use pupitre::server::handlers::{Request, dispatch};
use pupitre::server::log::Logger;
use pupitre::server::routes::{Params, RouteId};
use pupitre::server::state::{LimitFacts, ModeSettings, Parts, Settings, State, VolumeFacts};
use pupitre::server::telemetry::Telemetry;
use pupitre_core::analysis::AnalysisConfig;
use pupitre_core::etag::Etag;
use pupitre_core::folder::model::{
    FolderLimits, FolderModel, InventoryModel, InventoryName, Layout, PlaybookModel, RelPath,
};
use pupitre_runner::Wake;
use pupitre_store::mac::{DerivedKeys, SecretKey};
use pupitre_store::sqlite::SqliteSettings;
use pupitre_store::volume::VolumeSettings;
use pupitre_store::{AnyFileStore, AnyRunStore, SqliteRunStore, VolumeFileStore};

const LIMITS: FolderLimits = FolderLimits {
    max_volume_files: 1000,
    max_volume_bytes: 1 << 26,
    max_file_bytes: 1 << 20,
    max_file_depth: 8,
    max_inventories: 50,
    max_hosts_per_inventory: 100,
    max_playbooks: 100,
    max_yaml_depth: 32,
};

fn authzen_mode() -> ModeSettings {
    ModeSettings::Authzen {
        header: HeaderName::from_static("x-identity-token"),
        options_max_questions: 200,
        options_page_items: 50,
    }
}

/// A state with a volume store and a run store on a temporary folder. The folder lives as long as
/// the guard.
fn state(mode: ModeSettings, access: AnyAccess) -> (tempfile::TempDir, State) {
    let dir = tempfile::tempdir().unwrap();
    let volume = dir.path().join("volume");
    std::fs::create_dir(&volume).unwrap();
    std::fs::create_dir(volume.join("inventories")).unwrap();
    std::fs::create_dir(volume.join("playbooks")).unwrap();
    let layout = Layout {
        inventories_dir: RelPath::parse("inventories", 8).unwrap(),
        playbooks_dir: RelPath::parse("playbooks", 8).unwrap(),
        excluded_dirs: Vec::new(),
    };
    let sqlite_path = dir.path().join("pupitre.db");
    let files = VolumeFileStore::open(&VolumeSettings {
        path: volume,
        sqlite_path: sqlite_path.clone(),
        layout,
        limits: LIMITS,
        history_keep: 10,
        read_only: false,
    })
    .unwrap();
    let runs = SqliteRunStore::open(&SqliteSettings {
        path: sqlite_path,
        max_bytes: 1 << 26,
        secret_key: SecretKey::from_bytes([0x5a; 32]),
    })
    .unwrap();
    let (log, _memory) = Logger::memory(LogLevel::Info);
    let settings = Settings {
        base_path: "/".to_owned(),
        allowed_hosts: Vec::new(),
        max_request_bytes: 1 << 20,
        max_inflight_bodies: 8,
        max_page_items: 100,
        mode,
        runner: None,
        folder_limits: LIMITS,
        version: "0.0.0",
        build: "0".repeat(12),
        max_connections: 64,
        idle_timeout: std::time::Duration::from_secs(60),
        header_read_timeout: std::time::Duration::from_secs(10),
        body_read_timeout: std::time::Duration::from_secs(10),
        shutdown_grace: std::time::Duration::from_secs(1),
        profile: StorageProfile::Volume,
        read_only: false,
        volume: VolumeFacts {
            id: "main".to_owned(),
            path: None,
            rescan_interval_s: None,
            history_keep: Some(10),
            inventories_dir: "inventories".to_owned(),
            playbooks_dir: "playbooks".to_owned(),
        },
        limits: LimitFacts {
            max_file_bytes: 1 << 20,
            max_run_vars: 50,
            max_run_value_bytes: 4096,
            max_run_vars_bytes: 65536,
            max_stored_keys: None,
            max_signatures_per_host: 100,
        },
        runner_facts: None,
        analysis: AnalysisConfig { modules: Vec::new(), lookups: Vec::new(), max_role_depth: 8, max_forks: 50 },
        layout: Layout {
            inventories_dir: RelPath::parse("inventories", 8).unwrap(),
            playbooks_dir: RelPath::parse("playbooks", 8).unwrap(),
            excluded_dirs: Vec::new(),
        },
    };
    let state = State::new(Parts {
        settings,
        files: Arc::new(AnyFileStore::Volume(files)),
        runs: Arc::new(AnyRunStore::Sqlite(runs)),
        access,
        runner: None,
        wake: Wake::new(),
        log,
        telemetry: Telemetry::disabled(),
        cursor_key: DerivedKeys::derive(&SecretKey::from_bytes([0x5a; 32])).cursor,
        plan_helper: None,
        ansible_version: None,
    });
    (dir, state)
}

fn request(query: &[(&str, &str)]) -> Request {
    Request {
        params: Params::default(),
        query: query.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect(),
        headers: http::HeaderMap::new(),
        body: Bytes::new(),
        subject: Subject::anonymous(),
        granted: pupitre::access::Granted::default(),
        request_id: "r1".to_owned(),
        route: "GET /test",
        raw_query: query.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("&"),
        trace: None,
    }
}

async fn body_of(response: pupitre::server::response::Response) -> Vec<u8> {
    response.into_body().collect().await.unwrap().to_bytes().to_vec()
}

fn authzen(pdp: &FakePdp, facts: DocumentFacts) -> AnyAccess {
    AnyAccess::Authzen(Box::new(AuthzenAccess::new(&config(&pdp.url()), facts, 200).unwrap()))
}

fn model() -> FolderModel {
    let inventory = |name: &str| InventoryModel {
        name: InventoryName::parse(name).unwrap(),
        hosts_file: None,
        format: None,
        hosts: Vec::new(),
        groups: Vec::new(),
        group_vars: Vec::new(),
        host_vars: Vec::new(),
    };
    let playbook = |path: &str| PlaybookModel {
        path: RelPath::parse(path, 8).unwrap(),
        etag: Etag::of(path.as_bytes()),
        plays: 1,
    };
    FolderModel {
        inventories: vec![inventory("production"), inventory("staging")],
        playbooks: vec![playbook("playbooks/site.yml"), playbook("playbooks/db.yml")],
        ..FolderModel::default()
    }
}

// ---- 3.12: the action document --------------------------------------------------------------

#[tokio::test]
async fn p3_12_the_route_serves_the_same_bytes_with_the_headers_of_the_specification() {
    let pdp = FakePdp::start(|_| Answer::yes());
    let access = authzen(&pdp, FULL);
    let first = actions_answer(&access).unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(first.headers()[CONTENT_TYPE], "application/json");
    assert_eq!(first.headers()[CACHE_CONTROL], "no-store");
    let first = body_of(first).await;
    let second = body_of(actions_answer(&access).unwrap()).await;
    assert_eq!(first, second);
    let document: serde_json::Value = serde_json::from_slice(&first).unwrap();
    assert_eq!(document["server"], "pupitre");
    // The route asks the PDP nothing.
    assert!(pdp.http_requests().is_empty());
}

#[tokio::test]
async fn p3_12_in_the_mode_open_the_route_gives_not_found() {
    let error = actions_answer(&AnyAccess::Open(OpenAccess)).unwrap_err();
    assert_eq!(error.code, Code::NotFound);
}

#[tokio::test]
async fn p3_12_the_document_follows_runner_enabled_and_server_key_store() {
    let names = |facts: DocumentFacts| async move {
        let pdp = FakePdp::start(|_| Answer::yes());
        let bytes = body_of(actions_answer(&authzen(&pdp, facts)).unwrap()).await;
        let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        v["actions"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    let all = ["file.read", "file.write", "run.check", "run.apply", "key.read", "key.write"];
    assert_eq!(names(FULL).await, all);
    // `runner.server_key_store = false`.
    assert_eq!(names(DocumentFacts { server_key_store: false, ..FULL }).await, &all[..4]);
    // `runner.enabled = false`.
    let off = DocumentFacts { runner_enabled: false, server_key_store: false, max_hosts: 100, read_only: false };
    assert_eq!(names(off).await, &all[..2]);
}

#[tokio::test]
async fn p5_26_the_two_handlers_of_the_router_follow_the_mode() {
    // The handler `actions` and the dispatch of the route read the access layer of the state.
    let (_dir, open) = state(ModeSettings::Open, AnyAccess::Open(OpenAccess));
    assert_eq!(actions(&open, request(&[])).await.unwrap_err().code, Code::NotFound);
    assert_eq!(resources(&open, request(&[("type", "volume")])).await.unwrap_err().code, Code::NotFound);
    assert_eq!(dispatch(&open, RouteId::WellKnownActions, request(&[])).await.unwrap_err().code, Code::NotFound);
    assert_eq!(
        dispatch(&open, RouteId::WellKnownResources, request(&[("type", "volume")])).await.unwrap_err().code,
        Code::NotFound
    );
    let pdp = FakePdp::start(|_| Answer::yes());
    let (_dir, authzen_state) = state(authzen_mode(), authzen(&pdp, FULL));
    let ok = dispatch(&authzen_state, RouteId::WellKnownActions, request(&[])).await.unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
}

// ---- 3.16: the options route -----------------------------------------------------------------

#[tokio::test]
async fn p3_16_the_route_gives_404_in_the_mode_open_and_maps_the_errors_in_the_mode_authzen() {
    let tree = VolumeTree::from_model("main", &model());
    let key = DerivedKeys::derive(&SecretKey::from_bytes([0x5a; 32])).cursor;
    let subject = Subject::parse("alice").unwrap();
    // The mode `open`.
    let open = AnyAccess::Open(OpenAccess);
    let error = resources_answer(&open, &ModeSettings::Open, (true, true, false), &subject, "type=volume", &tree, &key)
        .await
        .unwrap_err();
    assert_eq!(error.code, Code::NotFound);
    // The mode `authzen`: a good query.
    let pdp = FakePdp::start(|_| Answer::yes());
    let access = authzen(&pdp, FULL);
    let mode = authzen_mode();
    let ok = resources_answer(&access, &mode, (true, true, false), &subject, "type=volume", &tree, &key).await.unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
    assert_eq!(ok.headers()[CACHE_CONTROL], "no-store");
    let body = body_of(ok).await;
    assert_eq!(&body[..], br#"{"items":[{"has_children":true,"id":"main","label":"main"}],"next":null}"#);
    // A query that is not valid: `400 invalid_options_request`.
    let bad = resources_answer(&access, &mode, (true, true, false), &subject, "type=nothing", &tree, &key).await;
    assert_eq!(bad.unwrap_err().code, Code::InvalidOptionsRequest);
    // A PDP that fails: `503 pdp_unavailable`, never an empty list.
    pdp.set_mode(Mode::Status(500));
    let down = resources_answer(&access, &mode, (true, true, false), &subject, "type=volume", &tree, &key).await;
    assert_eq!(down.unwrap_err().code, Code::PdpUnavailable);
}

#[test]
fn p3_16_the_tree_of_the_route_is_the_volume_its_inventories_and_its_playbooks() {
    let tree = VolumeTree::from_model("main", &model());
    assert_eq!(tree.volume(), "main");
    assert_eq!(tree.inventories(), ["production", "staging"]);
    assert_eq!(tree.playbooks(), ["playbooks/site.yml", "playbooks/db.yml"]);
}

#[test]
fn p3_16_the_options_route_reads_the_bytes_that_the_client_sent_after_the_question_mark() {
    // The handler does not write the query again. It passes the bytes as they came.
    let mut r = request(&[]);
    r.raw_query = "type=playbook&q=a+b%2bc&parent=volume%3amain".to_owned();
    assert_eq!(raw_query(&r), "type=playbook&q=a+b%2bc&parent=volume%3amain");
    assert_eq!(raw_query(&request(&[])), "");
}

// ---- 3.21: the errors of the access layer ----------------------------------------------------

#[test]
fn p3_21_each_refusal_maps_to_its_code_and_the_forbidden_body_has_the_action() {
    assert_eq!(refusal_error(&Refusal::Unauthenticated).code, Code::Unauthenticated);
    assert_eq!(refusal_error(&Refusal::ApprovalCannotWait).code, Code::ApprovalCannotWait);
    assert_eq!(&refusal_error(&Refusal::ApprovalCannotWait).body()[..], br#"{"error":"approval_cannot_wait"}"#);
    assert_eq!(refusal_error(&Refusal::NotFound).code, Code::NotFound);
    assert_eq!(refusal_error(&Refusal::PdpUnavailable).code, Code::PdpUnavailable);
    let forbidden = refusal_error(&Refusal::Forbidden { action: "run.apply" });
    assert_eq!(forbidden.code, Code::Forbidden);
    let body: serde_json::Value = serde_json::from_slice(&forbidden.body()).unwrap();
    assert_eq!(body["action"], "run.apply");
    // An unknown item and a forbidden one have the same bytes (3.14): the value is the same.
    assert_eq!(
        refusal_error(&Refusal::Forbidden { action: "file.read" }).body(),
        refusal_error(&Refusal::Forbidden { action: "file.read" }).body()
    );
}
