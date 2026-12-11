// SPDX-License-Identifier: MIT OR Apache-2.0
//! The service under test of the series U of the ProcurAuth conformance suite (3.24, 8.12).
//!
//! The test `serve` is ignored: it serves until the script `tests/conformance/run.sh` stops it.
//! It is a small HTTP service that uses the access layer of Pupitre in the mode `authzen` and the
//! functions of the two ProcurAuth handlers. It has the routes that the profile
//! `tests/conformance/pep-profile.json` names: three routes of uses, the action document, the
//! options route and the reset route. It reads the profile of the runner, so that the keys, the
//! issuer, the credential and the address of the PDP have one source.
//!
//! The test `the_profile_matches_the_service` runs with the other tests. It checks that the
//! profile and the routes of this file agree.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http::header::HeaderName;
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use procurauth_core::jws::SigningKey;
use pupitre::access::{
    Access, AnyAccess, AuthzenAccess, CachePolicy, DocumentFacts, MatchMode, Node, Question, Subject, check_hosts,
};
use pupitre::config::{AuthzenConfig, Secret};
use pupitre::server::error::{ApiError, Code};
use pupitre::server::handlers::procurauth::{VolumeTree, actions_answer, refusal_error, resources_answer};
use pupitre::server::response::error_response;
use pupitre::server::state::ModeSettings;
use pupitre_core::action::Action;
use pupitre_core::etag::Etag;
use pupitre_core::folder::model::{FolderModel, InventoryModel, InventoryName, PlaybookModel, RelPath};
use pupitre_store::mac::{DerivedKey, DerivedKeys, SecretKey};
use serde_json::{Value, json};

const MAX_HOSTS: u64 = 100;
const OPTIONS_MAX_QUESTIONS: u32 = 200;
const OPTIONS_PAGE_ITEMS: u32 = 50;

/// The cursor key of the service (2.27, 3.16), from a fixed `storage.secret_key`.
fn cursor_key() -> DerivedKey {
    DerivedKeys::derive(&SecretKey::from_bytes([0x5a; 32])).cursor
}

/// The tree of the options route: the volume `main`, two inventories and two playbooks.
fn tree() -> VolumeTree {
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
    let model = FolderModel {
        inventories: vec![inventory("production"), inventory("staging")],
        playbooks: vec![playbook("site.yml"), playbook("db.yml")],
        ..FolderModel::default()
    };
    VolumeTree::from_model("main", &model)
}

struct State {
    config: AuthzenConfig,
    mode: ModeSettings,
    access: Mutex<Arc<AnyAccess>>,
}

impl State {
    fn access(&self) -> Arc<AnyAccess> {
        self.access.lock().unwrap().clone()
    }

    /// Build the access layer again: no kept answer stays (the reset route of the profile).
    fn reset(&self) {
        *self.access.lock().unwrap() = Arc::new(build(&self.config));
    }
}

fn build(config: &AuthzenConfig) -> AnyAccess {
    let facts = DocumentFacts { runner_enabled: true, server_key_store: true, max_hosts: MAX_HOSTS, read_only: false };
    AnyAccess::Authzen(Box::new(AuthzenAccess::new(config, facts, OPTIONS_MAX_QUESTIONS).unwrap()))
}

/// Read a file of the profile: the path starts at the folder of the profile. The text has no last line end.
fn read_file(dir: &Path, name: &str) -> String {
    let text = std::fs::read_to_string(dir.join(name)).unwrap();
    text.strip_suffix('\n').unwrap_or(&text).to_owned()
}

/// The configuration of the access layer, from the profile of the runner.
fn config_of(profile: &Value, dir: &Path) -> AuthzenConfig {
    let pep = &profile["pep"];
    let mut keys = Vec::new();
    for key in pep["token"]["keys"].as_array().unwrap() {
        let signing = SigningKey::from_pkcs8_pem(&read_file(dir, key["file"].as_str().unwrap())).unwrap();
        keys.push(signing.public_key(key["kid"].as_str()).to_jwk());
    }
    AuthzenConfig {
        header: pep["token"]["header"].as_str().unwrap().to_owned(),
        issuer: pep["token"]["iss"].as_str().unwrap().to_owned(),
        audience: pep["service"].as_str().unwrap().to_owned(),
        public_keys: json!({"keys": keys}).to_string(),
        max_age: Duration::from_secs(pep["token"]["max_age_seconds"].as_u64().unwrap()),
        clock_skew: Duration::from_secs(pep["token"]["skew_seconds"].as_u64().unwrap()),
        pdp_url: format!("http://{}", pep["pdp"]["listen"].as_str().unwrap()),
        pdp_token: Secret::new(read_file(dir, pep["pdp"]["credential_file"].as_str().unwrap())),
        plain_http: true,
        pdp_ca_pem: None,
        pdp_timeout: Duration::from_secs(2),
        // The series U tests no kept answer of Pupitre, and a kept answer would hide a question.
        cache_ttl: Duration::ZERO,
        pdp_max_connections: 4,
        cache_entries: 100,
    }
}

fn mode_of(config: &AuthzenConfig) -> ModeSettings {
    ModeSettings::Authzen {
        header: HeaderName::from_bytes(config.header.to_ascii_lowercase().as_bytes()).unwrap(),
        options_max_questions: OPTIONS_MAX_QUESTIONS,
        options_page_items: OPTIONS_PAGE_ITEMS,
    }
}

fn profile_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance")
}

fn json_reply(status: StatusCode, body: &str) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("Content-Type", "application/json")
        .header("Cache-Control", "no-store")
        .body(Full::new(Bytes::from(body.to_owned())))
        .unwrap()
}

/// One use of an action on a node (3.10): the decision, then the ceiling of 3.11 for one host.
async fn use_route(
    access: &AnyAccess,
    subject: &Subject,
    action: Action,
    node: Node,
    policy: CachePolicy,
) -> Response<Full<Bytes>> {
    let question = Question { action, node, match_mode: MatchMode::Node };
    match access.decide(subject, &question, policy).await {
        Err(refusal) => error_response(&refusal_error(&refusal)),
        Ok(granted) => match check_hosts(&granted, 1, MAX_HOSTS) {
            Ok(()) => json_reply(StatusCode::OK, "{}"),
            Err(_) => error_response(&ApiError::new(Code::CeilingExceeded)),
        },
    }
}

async fn handle(state: Arc<State>, req: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    let access = state.access();
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let query = req.uri().query().unwrap_or("").to_owned();
    // The action document needs no token and asks nothing (3.12).
    if path == "/.well-known/procurauth/actions" {
        return Ok(match (&method, actions_answer(&access)) {
            (&Method::GET | &Method::HEAD, Ok(response)) => response,
            (_, Ok(_)) => error_response(&ApiError::new(Code::MethodNotAllowed)),
            (_, Err(error)) => error_response(&error),
        });
    }
    if path == "/conformance/reset" && method == Method::POST {
        state.reset();
        return Ok(json_reply(StatusCode::OK, "{}"));
    }
    // Each other route needs a valid token from the configured header (3.4).
    let values: Vec<&[u8]> = req.headers().get_all(state.config.header.as_str()).iter().map(|v| v.as_bytes()).collect();
    let subject = match access.authenticate(&values) {
        Ok(subject) => subject,
        Err(refusal) => return Ok(error_response(&refusal_error(&refusal))),
    };
    let reply = match (method.as_str(), path.as_str()) {
        ("GET", "/.well-known/procurauth/resources") => {
            match resources_answer(&access, &state.mode, (true, true, false), &subject, &query, &tree(), &cursor_key())
                .await
            {
                Ok(response) => response,
                Err(error) => error_response(&error),
            }
        }
        // A read route: a kept answer can serve (3.17).
        ("GET", "/conformance/plain") => {
            let node = Node::Inventory { volume: "main".to_owned(), inventory: "production".to_owned() };
            use_route(&access, &subject, Action::FileRead, node, CachePolicy::MayUseKept).await
        }
        // A run route: never a kept answer, and the ceiling `max_hosts` applies (3.10, 3.11).
        ("GET", "/conformance/ceiling") => {
            let node = Node::Playbook {
                volume: "main".to_owned(),
                inventory: "production".to_owned(),
                playbook: "site.yml".to_owned(),
            };
            use_route(&access, &subject, Action::RunApply, node, CachePolicy::Fresh).await
        }
        ("GET", "/conformance/service") => {
            use_route(&access, &subject, Action::KeyRead, Node::Service, CachePolicy::Fresh).await
        }
        _ => error_response(&ApiError::not_found()),
    };
    Ok(reply)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "serves until it is stopped: tests/conformance/run.sh starts it"]
async fn serve() {
    let profile_path = std::env::var("PUPITRE_CONFORMANCE_PROFILE")
        .expect("PUPITRE_CONFORMANCE_PROFILE names the profile of the runner");
    let listen =
        std::env::var("PUPITRE_CONFORMANCE_LISTEN").expect("PUPITRE_CONFORMANCE_LISTEN gives the address to serve");
    let profile_path = PathBuf::from(profile_path);
    let profile: Value = serde_json::from_slice(&std::fs::read(&profile_path).unwrap()).unwrap();
    let dir = profile_path.parent().unwrap().to_owned();
    let config = config_of(&profile, &dir);
    let state = Arc::new(State { access: Mutex::new(Arc::new(build(&config))), mode: mode_of(&config), config });
    let listener = tokio::net::TcpListener::bind(&listen).await.unwrap();
    println!("conformance service: listening on {listen}");
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        let state = state.clone();
        tokio::spawn(async move {
            let io = TokioIo::new(stream);
            let service = service_fn(move |req| handle(state.clone(), req));
            let _ = hyper::server::conn::http1::Builder::new().serve_connection(io, service).await;
        });
    }
}

/// The profile of the runner and the routes of this file agree, and the access layer builds from it.
#[test]
fn p3_24_the_profile_matches_the_service() {
    let dir = profile_dir();
    let profile: Value = serde_json::from_slice(&std::fs::read(dir.join("pep-profile.json")).unwrap()).unwrap();
    let config = config_of(&profile, &dir);
    assert_eq!(config.audience, "pupitre");
    let access = build(&config);
    assert!(access.action_document().is_some());
    let ops = &profile["pep"]["operations"];
    assert_eq!(ops["use_plain"]["path"], "/conformance/plain");
    assert_eq!(ops["use_ceiling"]["path"], "/conformance/ceiling");
    assert_eq!(ops["use_service"]["path"], "/conformance/service");
    assert_eq!(profile["pep"]["reset"]["path"], "/conformance/reset");
    // The first level of the options route has the type of the profile (3.16).
    assert_eq!(profile["pep"]["options_type"], "volume");
    // The operations name actions that the document publishes.
    let document: Value = serde_json::from_slice(access.action_document().unwrap()).unwrap();
    for op in ["use_plain", "use_ceiling", "use_service"] {
        let name = ops[op]["action"].as_str().unwrap();
        assert!(document["actions"].as_array().unwrap().iter().any(|a| a["name"] == name), "{op}: {name}");
    }
    // The ceiling of the profile is a limit of the document, and the value is the one the service runs with.
    assert_eq!(document["limits"][0]["name"], ops["use_ceiling"]["ceiling"]);
    assert_eq!(ops["use_ceiling"]["ceiling_value"], MAX_HOSTS);
    // Each operation names the node of its route and the chain of its ancestors (3.8).
    assert_eq!(ops["use_plain"]["resource_type"], "inventory");
    assert_eq!(ops["use_plain"]["resource_id"], "production");
    assert_eq!(
        ops["use_plain"]["ancestors"],
        json!([{"type": "service", "id": "pupitre"}, {"type": "volume", "id": "main"}])
    );
    assert_eq!(ops["use_ceiling"]["resource_type"], "playbook");
    assert_eq!(ops["use_ceiling"]["resource_id"], "site.yml");
    assert_eq!(
        ops["use_ceiling"]["ancestors"],
        json!([
            {"type": "service", "id": "pupitre"},
            {"type": "volume", "id": "main"},
            {"type": "inventory", "id": "production"}
        ])
    );
    assert_eq!(ops["use_service"]["action"], "key.read");
}
