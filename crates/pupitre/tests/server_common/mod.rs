// SPDX-License-Identifier: MIT OR Apache-2.0
//! The harness of the tests of the server: a fixture with a real listener on `127.0.0.1`, a real
//! volume and run store in a temporary folder, the open access layer or the access layer of the
//! mode `authzen` on a fake PDP, and a small HTTP client.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../access_support/mod.rs"]
pub mod access_support;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use http::header::HeaderName;
use pupitre::access::{AnyAccess, AuthzenAccess, DocumentFacts, OpenAccess};
use pupitre::config::StorageProfile;
use pupitre::config::hosts::HostPattern;
use pupitre::server::log::{Logger, MemoryLog};
use pupitre::server::state::{
    LimitFacts, ModeSettings, Parts, PlanHelper, RunnerFacts, Settings, State, TestHelper, VolumeFacts,
};
use pupitre::server::telemetry::Telemetry;
use pupitre::server::{Running, start};
use pupitre_core::analysis::AnalysisConfig;
use pupitre_core::folder::model::{FolderLimits, Layout, RelPath};
use pupitre_core::json::{self, Json};
use pupitre_runner::Wake;
use pupitre_store::mac::{DerivedKeys, SecretKey};
use pupitre_store::sqlite::SqliteSettings;
use pupitre_store::volume::VolumeSettings;
use pupitre_store::{AnyFileStore, AnyRunStore, SqliteRunStore, VolumeFileStore};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use access_support::{Answer, FULL, FakePdp, Question, config, ed_key, token};

/// The limits of the folder in the tests.
pub const LIMITS: FolderLimits = FolderLimits {
    max_volume_files: 1000,
    max_volume_bytes: 1 << 26,
    max_file_bytes: 1 << 16,
    max_file_depth: 8,
    max_inventories: 50,
    max_hosts_per_inventory: 100,
    max_playbooks: 100,
    max_yaml_depth: 32,
};

/// The files of the volume that each fixture starts with.
pub const SEED: [(&str, &str); 7] = [
    ("ansible.cfg", "[defaults]\nforks = 5\n"),
    (
        "inventories/production/hosts.yml",
        "---\nall:\n  children:\n    web:\n      hosts:\n        web-01:\n        web-02:\n",
    ),
    ("inventories/production/group_vars/all.yml", "---\nansible_user: deploy\n"),
    ("inventories/production/group_vars/web.yml", "---\nrelease: v1\nansible_user: web\n"),
    ("inventories/production/host_vars/web-01.yml", "---\nrelease: v2\n"),
    ("inventories/staging/hosts.yml", "---\nall:\n  hosts:\n    stage-01:\n"),
    ("playbooks/site.yml", "---\n- name: update web\n  hosts: web\n  tasks: []\n"),
];

/// The identity of the fixtures of the mode `authzen`.
pub const SUBJECT: &str = "alice";

/// The settings of a server of the tests. `authzen` gives the mode and the header of the token.
pub fn settings(authzen: bool, runner: bool) -> Settings {
    let mode = if authzen {
        ModeSettings::Authzen {
            header: HeaderName::from_static("x-identity-token"),
            options_max_questions: 200,
            options_page_items: 50,
        }
    } else {
        ModeSettings::Open
    };
    let rel = |t: &str| RelPath::parse(t, 8).unwrap();
    Settings {
        base_path: "/".to_owned(),
        allowed_hosts: vec![HostPattern::parse("127.0.0.1").unwrap(), HostPattern::parse("localhost").unwrap()],
        max_request_bytes: 1 << 16,
        max_inflight_bodies: 8,
        max_page_items: 100,
        mode,
        runner: None,
        folder_limits: LIMITS,
        version: "0.1.1",
        build: "0123456789ab".to_owned(),
        max_connections: 64,
        idle_timeout: Duration::from_secs(30),
        header_read_timeout: Duration::from_secs(5),
        body_read_timeout: Duration::from_secs(5),
        shutdown_grace: Duration::from_secs(1),
        profile: StorageProfile::Volume,
        read_only: false,
        volume: VolumeFacts {
            id: "main".to_owned(),
            path: Some("/srv/ansible".to_owned()),
            rescan_interval_s: Some(5),
            history_keep: Some(10),
            inventories_dir: "inventories".to_owned(),
            playbooks_dir: "playbooks".to_owned(),
        },
        limits: LimitFacts {
            max_file_bytes: LIMITS.max_file_bytes,
            max_run_vars: 50,
            max_run_value_bytes: 4096,
            max_run_vars_bytes: 65536,
            max_stored_keys: None,
            max_signatures_per_host: 100,
        },
        runner_facts: runner.then(|| RunnerFacts {
            execute: false,
            allow_apply_in_open_mode: true,
            max_hosts: 100,
            forks: 5,
            run_timeout_s: 3600,
            ssh_sign_timeout_s: 60,
            signer_lost_grace_s: 120,
            key_types: vec![pupitre_core::run::KeyType::Ed25519],
            key_rsa_min_bits: None,
            key_require_passphrase: true,
            key_min_kdf_rounds: 16,
            server_key_store: false,
            browser_key_store: true,
            stored_key_max_age_s: Some(86_400),
        }),
        analysis: AnalysisConfig { modules: Vec::new(), lookups: Vec::new(), max_role_depth: 8, max_forks: 50 },
        layout: Layout {
            inventories_dir: rel("inventories"),
            playbooks_dir: rel("playbooks"),
            excluded_dirs: vec![rel("secrets")],
        },
    }
}

/// A change of the settings of a fixture.
pub type Tweak = Box<dyn FnOnce(&mut Settings)>;
/// The answer of the fake PDP to a question.
pub type Policy = Box<dyn Fn(&Question) -> Answer + Send + Sync + 'static>;

/// What a fixture needs.
pub struct Opts {
    pub authzen: bool,
    pub runner: bool,
    pub tweak: Option<Tweak>,
    pub seed: bool,
    pub policy: Option<Policy>,
    pub poll: Duration,
    pub telemetry: Option<(String, Duration, u32)>,
    pub before_load: Option<fn(&Path)>,
    /// The function in place of the helper of the plan (10.20), and the version of ansible-core (6.15).
    pub helper: Option<TestHelper>,
    pub ansible: Option<String>,
    /// `storage.read_only = true` (2.32).
    pub read_only: bool,
}

impl Opts {
    pub fn open() -> Opts {
        Opts {
            authzen: false,
            runner: false,
            tweak: None,
            seed: true,
            policy: None,
            poll: Duration::from_secs(3600),
            telemetry: None,
            before_load: None,
            helper: None,
            ansible: None,
            read_only: false,
        }
    }
    pub fn authzen(policy: impl Fn(&Question) -> Answer + Send + Sync + 'static) -> Opts {
        Opts {
            authzen: true,
            runner: false,
            tweak: None,
            seed: true,
            policy: Some(Box::new(policy)),
            poll: Duration::from_secs(3600),
            telemetry: None,
            before_load: None,
            helper: None,
            ansible: None,
            read_only: false,
        }
    }
    #[must_use]
    pub fn runner(mut self) -> Opts {
        self.runner = true;
        // The start checks of the real server give the helper and the version (6.15). The default helper of a
        // test fails with `spawn_failed`: a test that needs an outline fills the cache of the outlines, or puts
        // its own function with `helper`.
        if self.helper.is_none() {
            self.helper = Some(std::sync::Arc::new(|_files, _inventory, _playbook| {
                Err(pupitre_runner::PlanFailure { reason: pupitre_runner::PlanFailReason::SpawnFailed, limit: None })
            }));
        }
        if self.ansible.is_none() {
            self.ansible = Some("2.19.4".to_string());
        }
        self
    }
    /// A store with `storage.read_only = true` (2.32): the session, the tree, the action document and the store follow.
    #[must_use]
    pub fn read_only(mut self) -> Opts {
        self.read_only = true;
        self
    }
    /// Put a function in place of the helper of the plan (10.20).
    #[must_use]
    pub fn helper(mut self, helper: TestHelper) -> Opts {
        self.helper = Some(helper);
        self
    }
    /// The version of ansible-core that the start checks found (6.15).
    #[must_use]
    pub fn ansible(mut self, version: &str) -> Opts {
        self.ansible = Some(version.to_string());
        self
    }
    #[must_use]
    pub fn tweak(mut self, f: impl FnOnce(&mut Settings) + 'static) -> Opts {
        self.tweak = Some(Box::new(f));
        self
    }
    #[must_use]
    pub fn poll(mut self, every: Duration) -> Opts {
        self.poll = every;
        self
    }
    /// Make files in the folder before the first load.
    #[must_use]
    pub fn before_load(mut self, f: fn(&Path)) -> Opts {
        self.before_load = Some(f);
        self
    }
    /// Export the spans to `endpoint` every `interval`, with a queue of `max_queued` spans.
    #[must_use]
    pub fn telemetry(mut self, endpoint: &str, interval: Duration, max_queued: u32) -> Opts {
        self.telemetry = Some((endpoint.to_string(), interval, max_queued));
        self
    }
    #[must_use]
    pub fn empty(mut self) -> Opts {
        self.seed = false;
        self
    }
}

/// A server on `127.0.0.1` with a real volume.
pub struct Fixture {
    pub addr: SocketAddr,
    pub ops: SocketAddr,
    pub state: Arc<State>,
    pub log: MemoryLog,
    pub pdp: Option<FakePdp>,
    pub volume: PathBuf,
    pub dir: tempfile::TempDir,
    running: Option<Running>,
}

pub async fn start_fixture(opts: Opts) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let volume = dir.path().join("volume");
    std::fs::create_dir(&volume).unwrap();
    if opts.seed {
        for (path, text) in SEED {
            write_in(&volume, path, text);
        }
    }
    if let Some(f) = opts.before_load {
        f(&volume);
    }
    let mut settings = settings(opts.authzen, opts.runner);
    if opts.read_only {
        settings.read_only = true;
        settings.volume.history_keep = None;
    }
    if let Some(tweak) = opts.tweak {
        tweak(&mut settings);
    }
    let sqlite_path = dir.path().join("pupitre.db");
    let files = VolumeFileStore::open(&VolumeSettings {
        path: volume.clone(),
        sqlite_path: sqlite_path.clone(),
        layout: settings.layout.clone(),
        limits: settings.folder_limits,
        history_keep: 10,
        read_only: opts.read_only,
    })
    .unwrap();
    let facts = DocumentFacts { read_only: opts.read_only, ..FULL };
    let secret = SecretKey::from_bytes([0x5a; 32]);
    let runs = SqliteRunStore::open(&SqliteSettings {
        path: sqlite_path,
        max_bytes: 1 << 26,
        secret_key: SecretKey::from_bytes([0x5a; 32]),
    })
    .unwrap();
    let (pdp, access) = match opts.policy {
        Some(policy) => {
            let pdp = FakePdp::start(policy);
            let access = AnyAccess::Authzen(Box::new(AuthzenAccess::new(&config(&pdp.url()), facts, 200).unwrap()));
            (Some(pdp), access)
        }
        None if opts.authzen => {
            let pdp = FakePdp::start(|_| Answer::yes());
            let access = AnyAccess::Authzen(Box::new(AuthzenAccess::new(&config(&pdp.url()), facts, 200).unwrap()));
            (Some(pdp), access)
        }
        None => (None, AnyAccess::Open(OpenAccess)),
    };
    let (logger, log) = Logger::memory(pupitre::config::LogLevel::Debug);
    let state = Arc::new(State::new(Parts {
        settings,
        files: Arc::new(AnyFileStore::Volume(files)),
        runs: Arc::new(AnyRunStore::Sqlite(runs)),
        access,
        runner: None,
        wake: Wake::new(),
        log: logger,
        telemetry: match &opts.telemetry {
            Some((_, _, max)) => Telemetry::enabled("pupitre-test", *max),
            None => Telemetry::disabled(),
        },
        cursor_key: DerivedKeys::derive(&secret).cursor,
        plan_helper: opts.helper.map(PlanHelper::Func),
        ansible_version: opts.ansible,
    }));
    state.volume.load(&state.files, &state.log).await.unwrap();
    let export = opts.telemetry.as_ref().map(|(endpoint, interval, max)| pupitre::config::TelemetryConfig::Enabled {
        otlp_endpoint: endpoint.clone(),
        ca_pem: None,
        service_name: "pupitre-test".to_string(),
        export_interval: *interval,
        max_queued_spans: *max,
    });
    let main = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ops = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let running = start(state.clone(), main, ops, opts.poll, export).await.unwrap();
    Fixture { addr: running.listen_addr, ops: running.ops_addr, state, log, pdp, volume, dir, running: Some(running) }
}

pub async fn open_fixture() -> Fixture {
    start_fixture(Opts::open()).await
}

/// The token of the identity `sub` for the mode `authzen`.
pub fn token_for(sub: &str) -> String {
    token(&ed_key(), Some("ed-1"), sub)
}

/// The header of the token.
pub const TOKEN_HEADER: &str = "X-Identity-Token";

pub fn write_in(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

impl Fixture {
    /// A request with the token of `SUBJECT`.
    pub async fn send(&self, req: Req) -> Resp {
        send(self.addr, req).await
    }
    pub async fn get(&self, path: &str) -> Resp {
        send(self.addr, Req::get(path)).await
    }
    /// A request with the token of `sub` (the mode `authzen`).
    pub async fn as_user(&self, sub: &str, req: Req) -> Resp {
        send(self.addr, req.header(TOKEN_HEADER, &token_for(sub))).await
    }
    pub async fn ops_get(&self, path: &str) -> Resp {
        send(self.ops, Req::get(path)).await
    }
    /// The file as the folder holds it.
    pub fn read_file(&self, rel: &str) -> Option<String> {
        std::fs::read_to_string(self.volume.join(rel)).ok()
    }
    /// Write a file in the folder, as an external change.
    pub fn write_file(&self, rel: &str, text: &str) {
        write_in(&self.volume, rel, text);
    }
    /// The lines of the log with this event.
    pub fn events(&self, name: &str) -> Vec<Json> {
        self.log.events(name)
    }
    pub async fn stop(mut self) {
        if let Some(running) = self.running.take() {
            running.stop("test").await;
        }
    }
}

/// A request of the tests.
#[derive(Clone)]
pub struct Req {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    content_type: bool,
}

impl Req {
    fn new(method: &str, path: &str) -> Req {
        Req { method: method.into(), path: path.into(), headers: Vec::new(), body: None, content_type: true }
    }
    pub fn get(path: &str) -> Req {
        Req::new("GET", path)
    }
    pub fn head(path: &str) -> Req {
        Req::new("HEAD", path)
    }
    pub fn post(path: &str) -> Req {
        Req::new("POST", path)
    }
    pub fn put(path: &str) -> Req {
        Req::new("PUT", path)
    }
    pub fn delete(path: &str) -> Req {
        Req::new("DELETE", path)
    }
    pub fn method(path: &str, method: &str) -> Req {
        Req::new(method, path)
    }
    #[must_use]
    pub fn header(mut self, name: &str, value: &str) -> Req {
        self.headers.push((name.into(), value.into()));
        self
    }
    /// The identity token of the fake access layer.
    #[must_use]
    pub fn token(self, token: &str) -> Req {
        self.header(TOKEN_HEADER, token)
    }
    /// A JSON body, with `Content-Type: application/json`.
    #[must_use]
    pub fn json(mut self, text: &str) -> Req {
        self.body = Some(text.as_bytes().to_vec());
        self
    }
    /// A body with no `Content-Type`.
    #[must_use]
    pub fn raw_body(mut self, bytes: &[u8]) -> Req {
        self.body = Some(bytes.to_vec());
        self.content_type = false;
        self
    }
    #[must_use]
    pub fn if_match(self, etag: &str) -> Req {
        self.header("If-Match", &format!("\"{etag}\""))
    }
    #[must_use]
    pub fn create(self) -> Req {
        self.header("If-None-Match", "*")
    }
}

/// A response of the tests.
#[derive(Debug, Clone)]
pub struct Resp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Resp {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
    pub fn headers_named(&self, name: &str) -> Vec<&str> {
        self.headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()).collect()
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    /// The body as JSON. A body can hold `null` (5.3): the value is `Json::Null`.
    pub fn json(&self) -> Json {
        let value: serde_json::Value =
            serde_json::from_slice(&self.body).unwrap_or_else(|e| panic!("{e}: {}", self.text()));
        to_json(&value)
    }
    /// The member of a JSON object body.
    pub fn member(&self, name: &str) -> Json {
        self.json()
            .as_object()
            .and_then(|m| m.get(name))
            .cloned()
            .unwrap_or_else(|| panic!("no {name}: {}", self.text()))
    }
    /// The code of an error body.
    pub fn error(&self) -> String {
        self.member("error").as_str().unwrap_or_default().to_string()
    }
    /// The ETag header without its quotes.
    pub fn etag(&self) -> String {
        self.header("etag").unwrap_or_default().trim_matches('"').to_string()
    }
}

pub fn parse_response(raw: &[u8]) -> Resp {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .unwrap_or_else(|| panic!("no head in {:?}", String::from_utf8_lossy(raw)));
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let body = raw[split + 4..].to_vec();
    let mut lines = head.lines();
    let status = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
    let headers =
        lines.filter_map(|l| l.split_once(':')).map(|(n, v)| (n.trim().to_string(), v.trim().to_string())).collect();
    Resp { status, headers, body }
}

/// Send raw bytes and read the answer to the end of the connection.
pub async fn raw(addr: SocketAddr, bytes: &[u8]) -> Resp {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(bytes).await.unwrap();
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut out)).await;
    parse_response(&out)
}

/// The bytes of a request of the tests, with the header `Host` of `addr`.
pub fn request_bytes(addr: SocketAddr, req: &Req) -> Vec<u8> {
    request_bytes_with_host(&addr.to_string(), req)
}

/// The bytes of a request of the tests, with a given value of the header `Host`.
pub fn request_bytes_with_host(host: &str, req: &Req) -> Vec<u8> {
    let mut text = format!("{} {} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n", req.method, req.path);
    let has = |n: &str| req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(n));
    for (k, v) in &req.headers {
        text.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(body) = &req.body {
        if req.content_type && !has("content-type") {
            text.push_str("Content-Type: application/json\r\n");
        }
        text.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    text.push_str("\r\n");
    let mut bytes = text.into_bytes();
    if let Some(body) = &req.body {
        bytes.extend_from_slice(body);
    }
    bytes
}

/// Send a request and read the answer.
pub async fn send(addr: SocketAddr, req: Req) -> Resp {
    let mut resp = raw(addr, &request_bytes(addr, &req)).await;
    if req.method == "HEAD" {
        resp.body.clear();
    }
    resp
}

/// Send a request with a given value of the header `Host` and read the answer.
pub async fn send_with_host(addr: SocketAddr, host: &str, req: Req) -> Resp {
    let mut resp = raw(addr, &request_bytes_with_host(host, &req)).await;
    if req.method == "HEAD" {
        resp.body.clear();
    }
    resp
}

/// Send a request, close the write side of the connection at once, and read nothing. The client
/// is gone before the server answers.
pub async fn send_and_half_close(addr: SocketAddr, req: Req) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(&request_bytes(addr, &req)).await.unwrap();
    stream.shutdown().await.unwrap();
    drop(stream);
}

/// Wait until the condition holds, at most two seconds.
pub async fn eventually<F: Fn() -> bool>(what: &str, f: F) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{what}");
}

/// A compact JSON text from a value.
pub fn compact(value: &Json) -> String {
    String::from_utf8(json::to_compact(value)).unwrap()
}

/// A `serde_json` value as a `Json`, with `null` kept.
pub fn to_json(value: &serde_json::Value) -> Json {
    match value {
        serde_json::Value::Null => Json::Null,
        serde_json::Value::Bool(b) => Json::Bool(*b),
        serde_json::Value::Number(n) => Json::Int(n.as_i64().unwrap_or_else(|| panic!("not an integer: {n}"))),
        serde_json::Value::String(s) => Json::Str(s.clone()),
        serde_json::Value::Array(a) => Json::Arr(a.iter().map(to_json).collect()),
        serde_json::Value::Object(o) => Json::Obj(o.iter().map(|(k, v)| (k.clone(), to_json(v))).collect()),
    }
}
