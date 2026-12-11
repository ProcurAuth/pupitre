// SPDX-License-Identifier: MIT OR Apache-2.0
//! Real tests of the SSH broker and of the signer (4.22, 4.23, 4.24, 5.22, 8.12 rows "Broker and signer", "Signer and
//! relay" and "Post-quantum key exchange"). They start the binary `pupitre` with the commands `ssh-signer` and
//! `ssh-broker` against real OpenSSH servers, and use the OpenSSH client `ssh`, `scp` and `sftp` as the processes of
//! the child.
//!
//! The test plays the runner node and the page. The runner node side is the product code: `SshHelpers::start` writes
//! `ssh.json`, starts the two processes, sends the start frame to the signer and waits for `ready`. `SshHelpers::attach`
//! writes the line of the child and starts the relay `Link`. The page side is a client that calls the handler of the
//! route `POST /api/runs/{r}/signer` (5.22) in a loop, signs the data of each request with a run key that the test makes
//! at test time, and sends the signature with its next poll. The key never goes to the runner node: only the page holds
//! it (11.1). The relay is the run store of the profile `volume` or of the profile `postgres` (2.25).
//!
//! `tests/ci/broker-real.sh` runs this binary in a throwaway container with no network. The container holds the
//! OpenSSH server and client, and the script sets `PUPITRE_BROKER_LAB`. The tests start their own `sshd` processes on
//! `127.0.0.1`: one with its default configuration (it has `mlkem768x25519-sha256` in OpenSSH 10), and others with one
//! classical method only. Without the variable, each test of the lab prints a notice and ends, so `cargo test` passes
//! where no lab exists. In the lab a test that cannot prove its fact fails: it never skips. One test needs no lab: the
//! page instance of the tests reads the run of the tests (3.14), so the page gets the sign requests.
//!
//! The variable has the value `landlock` or `none`: the sandbox mode of the signer and of the broker
//! (`runner.sandbox`). The variable `PUPITRE_BROKER_PROFILE` has the value `volume` (default) or `postgres`: the run
//! store that holds the relay. With `postgres` the script gives the variables of `tests/ci/store-pg.sh`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use http::Method;
use pupitre::access::{AnyAccess, Granted, OpenAccess, Subject};
use pupitre::server::handlers::{Request, signer};
use pupitre::server::log::Logger;
use pupitre::server::routes::{self, Listener, Matched};
use pupitre::server::state::{Parts, State};
use pupitre::server::telemetry::Telemetry;
use pupitre_core::folder::model::VolumeId;
use pupitre_core::ids::RunId;
use pupitre_core::run::{KexMethod, KeyType, Place, RecordKey, RunRecord};
use pupitre_runner::broker::known_hosts::{base64_decode, base64_encode};
use pupitre_runner::broker::socket;
use pupitre_runner::cgroup::RunIdentity;
use pupitre_runner::child::RunFolders;
use pupitre_runner::child::sandbox;
use pupitre_runner::executor::broker::SshHelpers;
use pupitre_runner::executor::{Helpers, LogSink, Options, RunCtx};
use pupitre_runner::process::{ProcessIdentity, boot_id, read_stat};
use pupitre_runner::settings::{CgroupMode, KexPolicy, PlanLimits, SandboxMode, Settings};
use pupitre_runner::signer::wire::{Reader, Writer};
use pupitre_runner::{Relay, Wake};
use pupitre_store::conformance::harness::{Profile, RunHarness, SECRET, holds, run_record, ssh_host};
use pupitre_store::mac::{DerivedKeys, SecretKey};
use pupitre_store::store::{AnyRunStore, RunStore};
use pupitre_store::types::{Fence, LeaseOutcome, SealKey, SignRequestRow};
use pupitre_store::volume::VolumeSettings;
use pupitre_store::{AnyFileStore, VolumeFileStore};
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use sha2::{Digest, Sha256};

/// The variable that the script sets in the lab.
const LAB_VARIABLE: &str = "PUPITRE_BROKER_LAB";

/// The variable that names the binary `pupitre` in the lab. Else the binary of this build runs.
const BINARY_VARIABLE: &str = "PUPITRE_BROKER_BIN";

fn pupitre_binary() -> PathBuf {
    std::env::var_os(BINARY_VARIABLE).map_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_pupitre")), PathBuf::from)
}

/// The SSH user of each host.
const USER: &str = "deploy";

/// How long a test waits for the end of a command of the child.
const WAIT: Duration = Duration::from_secs(60);

/// One `sshd` of the lab: the name of the host in `known_hosts`, the port and the extra lines of
/// its configuration.
struct Sshd {
    name: &'static str,
    port: u16,
    extra: &'static str,
}

/// The `sshd` processes of the lab. `web-01` and `db-01` have the default key exchange methods of
/// the installed OpenSSH. `old-01` and `ecdh-01` have one classical method. `rekey-01` starts a
/// key exchange after 1 MiB. `bad-01` has a key that `known_hosts` does not pin. `out-01` is a
/// host that no run of the tests names.
const SSHDS: [Sshd; 7] = [
    Sshd { name: "web-01", port: 2201, extra: "" },
    Sshd { name: "db-01", port: 2202, extra: "" },
    Sshd { name: "old-01", port: 2203, extra: "KexAlgorithms curve25519-sha256\n" },
    Sshd { name: "ecdh-01", port: 2204, extra: "KexAlgorithms ecdh-sha2-nistp256\n" },
    Sshd { name: "rekey-01", port: 2205, extra: "RekeyLimit 1M\n" },
    Sshd { name: "bad-01", port: 2206, extra: "" },
    Sshd { name: "out-01", port: 2207, extra: "" },
];

/// The ports of the proxies of the downgrade tests: the proxy that changes both lists, and the
/// proxy that changes the list of the host only. Both forward to `web-01`.
const PROXY_BOTH: u16 = 2208;
const PROXY_HOST: u16 = 2209;

/// The lab: the folders, the run key, the `sshd` processes and the `known_hosts` file.
struct Lab {
    root: PathBuf,
    sandbox: SandboxMode,
    key: Arc<RunKey>,
    known_hosts: PathBuf,
    ports: Vec<u16>,
    // The processes of the lab stay until the container ends.
    _sshds: Vec<Child>,
}

fn lab() -> Option<&'static Lab> {
    static LAB: OnceLock<Lab> = OnceLock::new();
    let Some(mode) = std::env::var_os(LAB_VARIABLE) else {
        eprintln!(
            "broker_real: {LAB_VARIABLE} is not set: the lab of tests/ci/broker-real.sh is absent, nothing was checked"
        );
        return None;
    };
    Some(LAB.get_or_init(|| Lab::start(&mode.to_string_lossy())))
}

fn must<T, E: std::fmt::Display>(result: Result<T, E>, what: &str) -> T {
    match result {
        Ok(v) => v,
        Err(e) => panic!("{what}: {e}"),
    }
}

fn run_command(program: &str, args: &[&str]) {
    let output = must(Command::new(program).args(args).stdin(Stdio::null()).output(), program);
    assert!(
        output.status.success(),
        "{program} {args:?}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

impl Lab {
    fn start(mode: &str) -> Lab {
        let sandbox = match mode {
            "landlock" => SandboxMode::Landlock,
            "none" => SandboxMode::NoSandbox,
            other => panic!("{LAB_VARIABLE}: expected \"landlock\" or \"none\", found {other:?}"),
        };
        // A short path: the socket of a host has to fit in 108 bytes.
        let root = std::env::temp_dir().join(format!("pbr{}", std::process::id()));
        must(std::fs::create_dir_all(&root), "the folder of the lab");
        let key = Arc::new(RunKey::generate());
        let authorized = root.join("authorized_keys");
        must(std::fs::write(&authorized, key.authorized_line()), "authorized_keys");
        let mut known_hosts = String::new();
        let mut sshds = Vec::new();
        let mut ports = Vec::new();
        // The key that `bad-01` shows is not the key that `known_hosts` pins for it.
        let stranger = root.join("stranger");
        run_command(
            "/usr/bin/ssh-keygen",
            &["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", &stranger.to_string_lossy()],
        );
        for sshd in &SSHDS {
            let dir = root.join(sshd.name);
            must(std::fs::create_dir_all(&dir), "the folder of a host");
            let host_key = dir.join("host_key");
            run_command(
                "/usr/bin/ssh-keygen",
                &["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", &host_key.to_string_lossy()],
            );
            let pinned =
                if sshd.name == "bad-01" { stranger.with_extension("pub") } else { host_key.with_extension("pub") };
            let public = must(std::fs::read_to_string(&pinned), "a public host key");
            let mut fields = public.split_whitespace();
            let (kind, blob) = (fields.next().unwrap_or(""), fields.next().unwrap_or(""));
            known_hosts.push_str(&format!("{} {kind} {blob}\n", sshd.name));
            if sshd.name == "web-01" {
                // The proxies forward to `web-01`: their host names pin its key.
                known_hosts.push_str(&format!("proxy-both {kind} {blob}\nproxy-host {kind} {blob}\n"));
            }
            let config = format!(
                "Port {port}\nListenAddress 127.0.0.1\nHostKey {key}\nPidFile {pid}\nAuthorizedKeysFile {auth}\n\
                 PasswordAuthentication no\nKbdInteractiveAuthentication no\nPubkeyAuthentication yes\nUsePAM no\n\
                 StrictModes no\nAllowUsers {USER}\nSubsystem sftp internal-sftp\nLogLevel DEBUG1\n\
                 MaxStartups 200:30:400\nMaxSessions 100\nPerSourcePenalties no\n{extra}",
                port = sshd.port,
                key = host_key.display(),
                pid = dir.join("sshd.pid").display(),
                auth = authorized.display(),
                extra = sshd.extra,
            );
            let config_file = dir.join("sshd_config");
            must(std::fs::write(&config_file, config), "the configuration of a host");
            let log = must(std::fs::File::create(dir.join("sshd.log")), "the log of a host");
            let child = must(
                Command::new("/usr/sbin/sshd")
                    .args(["-D", "-e", "-f"])
                    .arg(&config_file)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(log)
                    .spawn(),
                "sshd",
            );
            sshds.push(child);
            ports.push(sshd.port);
        }
        ports.extend([PROXY_BOTH, PROXY_HOST]);
        let known = root.join("known_hosts");
        must(std::fs::write(&known, known_hosts), "known_hosts");
        let lab = Lab { root, sandbox, key, known_hosts: known, ports, _sshds: sshds };
        for sshd in &SSHDS {
            let marker = format!("Server listening on 127.0.0.1 port {}", sshd.port);
            let start = Instant::now();
            while !lab.sshd_log(sshd.name).contains(&marker) {
                assert!(
                    start.elapsed() < Duration::from_secs(20),
                    "sshd {} did not listen:\n{}",
                    sshd.name,
                    lab.sshd_log(sshd.name)
                );
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        lab
    }

    fn sshd_log(&self, name: &str) -> String {
        std::fs::read_to_string(self.root.join(name).join("sshd.log")).unwrap_or_default()
    }

    /// The count of lines of the log of a host that have a text.
    fn sshd_log_count(&self, name: &str, text: &str) -> usize {
        self.sshd_log(name).lines().filter(|l| l.contains(text)).count()
    }

    fn settings(&self, policy: KexPolicy) -> Settings {
        Settings {
            enabled: true,
            execute: true,
            allow_apply_in_open_mode: false,
            max_hosts: 1000,
            max_parallel: 1,
            runs_keep: 10_000,
            work_dir: self.root.join("w"),
            secrets_dir: self.root.join("s"),
            ansible_playbook: "/usr/bin/ansible-playbook".into(),
            ansible_python: "/usr/bin/python3".into(),
            path: "/usr/bin:/bin".into(),
            known_hosts_file: self.known_hosts.clone(),
            run_timeout: Duration::from_secs(300),
            forks: 5,
            cancel_grace: Duration::from_secs(5),
            lease_ttl: None,
            input_ttl: None,
            max_log_bytes: 16 << 20,
            max_events: 100_000,
            max_event_bytes: 65_536,
            sandbox: self.sandbox,
            sandbox_read_paths: Vec::new(),
            cgroup: CgroupMode::NoCgroup,
            run_max_pids: 1024,
            run_max_memory: 4_294_967_296,
            ssh_ports: self.ports.clone(),
            ssh_connect_timeout: Duration::from_secs(10),
            ssh_kex_policy: policy,
            ssh_sign_timeout: Duration::from_secs(60),
            signer_lost_grace: Duration::from_secs(600),
            collections_paths: Vec::new(),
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

    /// The port of a host of the lab or of a proxy.
    fn port_of(&self, name: &str) -> u16 {
        match name {
            "proxy-both" => PROXY_BOTH,
            "proxy-host" => PROXY_HOST,
            other => {
                SSHDS.iter().find(|s| s.name == other).map(|s| s.port).unwrap_or_else(|| panic!("no host {other}"))
            }
        }
    }
}

/// The key of the run: an Ed25519 key that the test makes. Only the page client holds it.
struct RunKey {
    pair: Ed25519KeyPair,
}

impl RunKey {
    fn generate() -> RunKey {
        let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).expect("the random source works");
        RunKey { pair: Ed25519KeyPair::from_pkcs8(document.as_ref()).expect("ring reads its own document") }
    }

    /// The public key in the SSH wire form.
    fn public_blob(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.text("ssh-ed25519").string(self.pair.public_key().as_ref());
        w.into_bytes()
    }

    /// The type and the base64 key, with one space (the form of `RecordKey.public_key`).
    fn public_line(&self) -> String {
        format!("ssh-ed25519 {}", base64_encode(&self.public_blob()))
    }

    /// The line of an `authorized_keys` file.
    fn authorized_line(&self) -> String {
        format!("{}\n", self.public_line())
    }

    /// The signature blob (`string "ssh-ed25519"`, `string signature`) over data.
    fn sign(&self, data: &[u8]) -> Vec<u8> {
        let mut w = Writer::new();
        w.text("ssh-ed25519").string(self.pair.sign(data).as_ref());
        w.into_bytes()
    }
}

/// The runtime of the product code that the tests start: the relay and the page client run on it.
fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("a runtime")
    })
}

/// The run store of the tests: the profile of the variable.
fn profile() -> Profile {
    match std::env::var("PUPITRE_BROKER_PROFILE").as_deref() {
        Ok("postgres") => Profile::Postgres,
        Ok("volume") | Err(_) => Profile::Volume,
        Ok(other) => panic!("PUPITRE_BROKER_PROFILE: expected \"volume\" or \"postgres\", found {other:?}"),
    }
}

const CHANNEL: [u8; 32] = [0x42; 32];

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The request of the route for a run, with the body of 5.22.
fn page_request(id: &RunId, after: u64, replies: &str) -> Request {
    let Matched::Route(_, params) = routes::route(Listener::Main, &Method::POST, &format!("api/runs/{id}/signer"))
    else {
        panic!("the route exists");
    };
    let text = format!(r#"{{"channel":"{}","after":{after},"replies":{replies}}}"#, base64_encode(&CHANNEL));
    Request {
        params,
        query: Vec::new(),
        headers: http::header::HeaderMap::new(),
        body: bytes::Bytes::from(text),
        subject: Subject::anonymous(),
        granted: Granted::default(),
        request_id: "page".to_string(),
        route: "POST /api/runs/{r}/signer",
        raw_query: String::new(),
        trace: None,
    }
}

/// The record of a run of the lab: the hosts with their user, the public key of the run and the hash of the channel.
/// The volume is the volume of the page instance (`page_state`). The route of 5.22 reads only a run of the volume of
/// its instance, and gives `404` for a run of another volume (3.14). With another volume the page gets no request, so
/// each connection of the broker waits for its signature until `runner.ssh_sign_timeout`.
fn lab_record(hosts: &[&str], key: &RunKey) -> RunRecord {
    let mut record = run_record(1, hosts);
    record.volume = must(VolumeId::parse(&server_common::settings(false, true).volume.id), "the volume of the page");
    record.key = Some(RecordKey {
        key_type: KeyType::Ed25519,
        public_key: key.public_line(),
        fingerprint: "SHA256:test".to_string(),
        place: Place::Page,
    });
    record.channel_hash = Some(hex(&Sha256::digest(CHANNEL)));
    for name in hosts {
        record.users.insert((*name).to_string(), USER.to_string());
    }
    record
}

/// The state of the page instance, on the run store.
fn page_state(runs: Arc<AnyRunStore>, dir: &std::path::Path) -> State {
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
    let (logger, _log) = Logger::memory(pupitre::config::LogLevel::Debug);
    State::new(Parts {
        settings,
        files: Arc::new(AnyFileStore::Volume(files)),
        runs,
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

/// One request that the page client got.
#[derive(Debug, Clone)]
struct Seen {
    n: u64,
    host: String,
    user: String,
    algorithm: String,
    /// When the poll gave the request, and when the client wrote the reply for the next poll.
    got: Instant,
    signed: Instant,
}

/// The page client: it polls the route of 5.22, signs each request with the key of the run and sends the signature
/// with its next poll. It stops with the run (`done`) or when the test aborts it.
struct Page {
    task: tokio::task::JoinHandle<()>,
    seen: Arc<Mutex<Vec<Seen>>>,
    /// The count of the error answers of the route, and the last one. The client polls again after an error, so the
    /// message of a failed test tells why the page signed nothing.
    errors: Arc<Mutex<(u64, Option<String>)>>,
}

impl Page {
    fn start(state: Arc<State>, id: RunId, key: Arc<RunKey>) -> Page {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let errors = Arc::new(Mutex::new((0u64, None)));
        let failed = errors.clone();
        let task = runtime().spawn(async move {
            let (mut after, mut replies) = (0u64, "[]".to_string());
            loop {
                let response = match signer::post(&state, page_request(&id, after, &replies)).await {
                    Ok(response) => response,
                    Err(e) => {
                        {
                            let mut failed = failed.lock().unwrap_or_else(PoisonError::into_inner);
                            failed.0 += 1;
                            failed.1 = Some(format!("{e:?}"));
                        }
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                };
                let bytes = http_body_util::BodyExt::collect(response.into_body()).await.ok().unwrap().to_bytes();
                let answer: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                if answer["state"] == "done" {
                    return;
                }
                let mut out = Vec::new();
                for request in answer["requests"].as_array().unwrap() {
                    let got = Instant::now();
                    let n = request["n"].as_u64().unwrap();
                    let data = base64_decode(request["data"].as_str().unwrap().as_bytes()).unwrap();
                    let signature = key.sign(&data);
                    log.lock().unwrap_or_else(PoisonError::into_inner).push(Seen {
                        n,
                        host: request["host"].as_str().unwrap().to_string(),
                        user: request["user"].as_str().unwrap().to_string(),
                        algorithm: request["algorithm"].as_str().unwrap().to_string(),
                        got,
                        signed: Instant::now(),
                    });
                    out.push(format!(r#"{{"n":{n},"signature":"{}"}}"#, base64_encode(&signature)));
                    after = after.max(n);
                }
                replies = format!("[{}]", out.join(","));
            }
        });
        Page { task, seen, errors }
    }

    /// The error answers of the route: their count and the last one.
    fn errors(&self) -> String {
        let errors = self.errors.lock().unwrap_or_else(PoisonError::into_inner);
        match &errors.1 {
            Some(last) => format!("{} error answers, the last one {last}", errors.0),
            None => "no error answer".to_string(),
        }
    }

    fn stop(&self) {
        self.task.abort();
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Where the child connects, and what the run is.
struct RunOptions {
    /// The address of each host in the record (the value of `ansible_host`).
    address: &'static str,
    /// Start the page client with the run. A test that needs a relay with no page sets it to false.
    page: bool,
}

impl Default for RunOptions {
    fn default() -> RunOptions {
        RunOptions { address: "127.0.0.1", page: true }
    }
}

/// The runner node side of a run: the helpers of the product, the page client and the child.
struct Run {
    folders: RunFolders,
    helpers: Mutex<SshHelpers>,
    page: Option<Page>,
    state: Arc<State>,
    id: RunId,
    key: Arc<RunKey>,
    broker_pid: u32,
    signer_pid: u32,
    kex: Mutex<BTreeMap<String, KexMethod>>,
    log: Arc<Mutex<Vec<String>>>,
    hosts: Vec<String>,
    arguments: String,
    work: PathBuf,
    // The stores and the folders stay as long as the run.
    _store: Arc<AnyRunStore>,
    _harness: RunHarness,
    _dir: tempfile::TempDir,
}

impl Run {
    /// Start the signer and the broker for the hosts of a run with the code of the runner node, and wait for the line
    /// `ready` (4.22 steps 1 to 8). The index of a host is its place in `hosts`. The page client polls from the start.
    fn start(lab: &Lab, id: &str, hosts: &[&str], policy: KexPolicy) -> Run {
        Run::start_with(lab, id, hosts, policy, &RunOptions::default())
    }

    fn start_with(lab: &Lab, id: &str, hosts: &[&str], policy: KexPolicy, options: &RunOptions) -> Run {
        let settings = lab.settings(policy);
        let folders = RunFolders::of(&settings, id);
        // A new run has new folders: a socket of an earlier run with the same id would stay.
        for dir in [&folders.run, &folders.secrets] {
            let _ = std::fs::remove_dir_all(dir);
        }
        for dir in [&folders.run, &folders.secrets, &folders.ssh_dir()] {
            must(std::fs::create_dir_all(dir), "a folder of the run");
        }
        let work = folders.run.join("work");
        must(std::fs::create_dir_all(&work), "the work folder");
        // The folder of the sockets has the mode 0700 (4.18).
        must(
            std::fs::set_permissions(folders.ssh_dir(), std::os::unix::fs::PermissionsExt::from_mode(0o700)),
            "the mode of the folder of the sockets",
        );
        must(std::fs::write(folders.run.join("cgroup.json"), RunIdentity::NoCgroup.to_file()), "cgroup.json");
        must(sandbox::write_rules(&settings, &folders), "sandbox.json");

        let dir = must(tempfile::tempdir(), "a temporary folder");
        let rt = runtime();
        let (harness, store, page_store) = rt.block_on(async {
            let harness = RunHarness::open(profile()).await;
            let store = Arc::new(harness.reopen(&SECRET).await.expect("the instance of the runner node"));
            // In the profile `volume` the relay is the memory of one process: the page shares the instance.
            let page_store = match profile() {
                Profile::Postgres => Arc::new(harness.reopen(&SECRET).await.expect("the instance of the page")),
                Profile::Volume => store.clone(),
            };
            (harness, store, page_store)
        });
        // The record, and the address of each host in its lock.
        let record = lab_record(hosts, &lab.key);
        let mut locks = Vec::new();
        for name in hosts {
            let mut lock = ssh_host(name, options.address);
            lock.addr_key = Some(format!("addr:{}:{}", options.address, lab.port_of(name)));
            locks.push(lock);
        }
        let id_of_run = record.id;
        let fence = rt.block_on(async {
            store.create_run(&record, &holds(false, locks, 100), None).await.expect("the run is created");
            let key = SealKey { key_id: "ab".repeat(32), public_key: [7; 32] };
            let Ok(LeaseOutcome::Acquired { generation }) =
                store.acquire_lease("node-a", Duration::from_secs(3600), &key).await
            else {
                panic!("the lease is given");
            };
            Fence { holder: "node-a".to_string(), generation }
        });
        let files_dir = dir.path().join("files");
        for folder in ["inventories", "playbooks"] {
            must(std::fs::create_dir_all(files_dir.join(folder)), "the volume");
        }
        let files = AnyFileStore::Volume(must(
            VolumeFileStore::open(&VolumeSettings {
                path: files_dir,
                sqlite_path: dir.path().join("files.db"),
                layout: server_common::settings(false, true).layout,
                limits: server_common::settings(false, true).folder_limits,
                history_keep: 10,
                read_only: false,
            }),
            "the file store",
        ));
        let (sink, _events) = LogSink::memory();
        let run_options = Options { own_binary: pupitre_binary(), log: sink.clone(), ..Options::default() };

        // The log of the broker: its standard error is a pipe that a thread reads.
        let (reader, writer) = must(std::io::pipe(), "a pipe");
        let log = Arc::new(Mutex::new(Vec::new()));
        {
            let log = log.clone();
            std::thread::spawn(move || {
                use std::io::BufRead;
                for line in std::io::BufReader::new(reader).lines().map_while(Result::ok) {
                    log.lock().unwrap_or_else(PoisonError::into_inner).push(line);
                }
            });
        }
        let started = rt.block_on(async {
            let ctx = RunCtx {
                settings: &settings,
                record: &record,
                folders: &folders,
                files: &files,
                runs: &store,
                fence: &fence,
                log: &sink,
                options: &run_options,
            };
            SshHelpers::start_with_broker_stderr(&ctx, 64, Stdio::from(writer)).await
        });
        let helpers = match started {
            Ok(helpers) => helpers,
            Err(failure) => panic!("the helpers did not start: {failure:?}; log {:?}", log.lock().unwrap()),
        };
        let pid_of = |name: &str| -> u32 {
            let text = must(std::fs::read_to_string(folders.run.join(name)), name);
            let value: serde_json::Value = must(serde_json::from_str(&text), name);
            value["pid"].as_u64().and_then(|p| u32::try_from(p).ok()).unwrap_or_else(|| panic!("{name}: {text:?}"))
        };
        let (signer_pid, broker_pid) = (pid_of("signer.pid"), pid_of("broker.pid"));
        let state = Arc::new(page_state(page_store, dir.path()));
        let page = options.page.then(|| {
            let _guard = rt.enter();
            Page::start(state.clone(), id_of_run, lab.key.clone())
        });
        let arguments = pupitre_runner::child::broker::ssh_args(&folders.secrets);
        Run {
            folders,
            helpers: Mutex::new(helpers),
            page,
            state,
            id: id_of_run,
            key: lab.key.clone(),
            broker_pid,
            signer_pid,
            kex: Mutex::new(BTreeMap::new()),
            log,
            hosts: hosts.iter().map(|h| (*h).to_string()).collect(),
            arguments,
            work,
            _store: store,
            _harness: harness,
            _dir: dir,
        }
    }

    /// Start the page client, when the run started with none.
    fn start_page(&mut self) {
        let _guard = runtime().enter();
        self.page = Some(Page::start(self.state.clone(), self.id, self.key.clone()));
    }

    /// Stop the page client: the relay becomes `detached` 40 s after the last poll (4.24).
    fn stop_page(&mut self) {
        if let Some(page) = self.page.take() {
            page.stop();
        }
    }

    /// Give the broker the pid and the start time of the child, and start the relay (4.22 step 7).
    fn start_child(&mut self, script: &str) -> Child {
        let script_file = self.work.join("script.sh");
        must(std::fs::write(&script_file, script), "the script of the child");
        let child = must(
            Command::new("/bin/sh")
                .arg(&script_file)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", &self.work)
                .env("SSHARGS", &self.arguments)
                .current_dir(&self.work)
                .stdin(Stdio::null())
                .stdout(std::fs::File::create(self.work.join("stdout")).expect("stdout file"))
                .stderr(std::fs::File::create(self.work.join("stderr")).expect("stderr file"))
                .spawn(),
            "the child",
        );
        let start_time = read_stat(child.id()).map(|(_, s)| s).expect("the child has a stat line");
        let identity = ProcessIdentity { pid: child.id(), start_time, boot_id: must(boot_id(), "boot_id") };
        let _guard = runtime().enter();
        must(self.helpers.lock().unwrap_or_else(PoisonError::into_inner).attach(&identity), "attach");
        child
    }

    /// The end of the run for the relay: `STATE` `done` goes to the signer and to the broker (4.24).
    fn finish_relay(&self) {
        let helpers = self.helpers.lock().unwrap_or_else(PoisonError::into_inner);
        helpers.link().expect("the child started").finish();
    }

    /// The port of a host of the run, for the script.
    fn port(&self, lab: &Lab, name: &str) -> u16 {
        assert!(self.hosts.iter().any(|h| h == name) || name == "out-01", "{name} is not a host of the run");
        lab.port_of(name)
    }

    /// The method of each host that the runner node got, with the rule of 4.22.
    fn kex(&self) -> BTreeMap<String, KexMethod> {
        let mut seen = self.kex.lock().unwrap_or_else(PoisonError::into_inner);
        let taken = self.helpers.lock().unwrap_or_else(PoisonError::into_inner).take_kex();
        seen.extend(taken);
        seen.clone()
    }

    /// The count of the frames `KEX` of the broker.
    fn kex_frames(&self) -> u64 {
        self.helpers.lock().unwrap_or_else(PoisonError::into_inner).kex_frames()
    }

    /// The requests that the page got.
    fn requests(&self) -> Vec<Seen> {
        self.page.as_ref().map(|p| p.seen.lock().unwrap_or_else(PoisonError::into_inner).clone()).unwrap_or_default()
    }

    fn sign_requests(&self) -> usize {
        self.requests().len()
    }

    /// The error answers that the page client got from the route.
    fn page_errors(&self) -> String {
        self.page.as_ref().map_or_else(|| "no page client".to_string(), Page::errors)
    }

    fn log_lines(&self) -> Vec<String> {
        self.log.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.work.join(name)).unwrap_or_default()
    }

    /// Wait for a file of the work folder.
    fn wait_for(&self, name: &str, timeout: Duration) -> bool {
        let start = Instant::now();
        while !self.work.join(name).exists() {
            if start.elapsed() > timeout {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        true
    }

    /// Wait for the end of the child, then for the end of the broker (4.22: the broker ends when the child ends).
    /// The answer is the exit code of the broker. The pid file of the broker tells its process: the runner node of
    /// the product owns the process, so the test reads `/proc`.
    fn finish(&mut self, mut child: Child) -> i32 {
        let start = Instant::now();
        loop {
            if must(child.try_wait(), "the child").is_some() {
                break;
            }
            if start.elapsed() > WAIT {
                let _ = child.kill();
                panic!(
                    "the child did not end in {WAIT:?}; stderr {:?}; log {:?}; page: {}",
                    self.read("stderr"),
                    self.log_lines(),
                    self.page_errors()
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let start = Instant::now();
        loop {
            if !process_alive(self.broker_pid) {
                // The relay reads the last frames after the broker ended.
                std::thread::sleep(Duration::from_millis(500));
                return 0;
            }
            if start.elapsed() > Duration::from_secs(20) {
                panic!("the broker did not end after the child; log {:?}", self.log_lines());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// A process that is alive and no zombie. The runner node of the product owns the processes (it does not wait for
/// them in this test), so an ended broker is a zombie until the runtime reaps it.
fn process_alive(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(text) => !text.rsplit(')').next().unwrap_or("").trim_start().starts_with(['Z', 'X']),
        Err(_) => false,
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop_page();
        for pid in [self.broker_pid, self.signer_pid] {
            if process_alive(pid) {
                let _ = Command::new("/bin/kill").args(["-KILL", &pid.to_string()]).status();
            }
        }
    }
}

// The commands of the child.

/// A command of the child on a host: the SSH arguments of 4.12, with the user and the port of the
/// host. The address is `127.0.0.1`, as in `ssh.json`.
fn ssh_on(port: u16, command: &str) -> String {
    ssh_to("127.0.0.1", port, command)
}

/// A command of the child on a host with a given address.
fn ssh_to(address: &str, port: u16, command: &str) -> String {
    format!("ssh $SSHARGS -o User={USER} -p {port} {address} '{command}'")
}

fn kex_of(pairs: &[(&str, KexMethod)]) -> BTreeMap<String, KexMethod> {
    pairs.iter().map(|(h, m)| ((*h).to_string(), *m)).collect()
}

fn broker_lines_with(run: &Run, reason: &str) -> usize {
    let needle = format!("\"reason\":\"{reason}\"");
    run.log_lines().iter().filter(|l| l.contains("\"event\":\"run.ssh\"") && l.contains(&needle)).count()
}

// The tests.

/// 3.14, 5.22: the page instance of the lab gets the sign request of the run of the lab. The route gives `404` for a
/// run of another volume. With a record of another volume the page signs nothing, and each session of the child waits
/// until `runner.ssh_sign_timeout` with no log line of the broker. This test needs no lab: each `cargo test` runs it.
#[test]
fn p5_22_the_page_of_the_lab_gets_the_sign_request_of_the_run_of_the_lab() {
    runtime().block_on(async {
        let harness = RunHarness::open(Profile::Volume).await;
        let store = Arc::new(harness.reopen(&SECRET).await.expect("the instance of the runner node"));
        let key = RunKey::generate();
        let record = lab_record(&["web-01"], &key);
        let lock = ssh_host("web-01", "127.0.0.1");
        store.create_run(&record, &holds(false, vec![lock], 100), None).await.expect("the run is created");
        // The data of a user authentication of 11.9, as the signer writes it to the relay.
        let mut data = Writer::new();
        data.string(&[1; 32]).u8(50).text(USER).text("ssh-connection").text("publickey").bool(true);
        data.text("ssh-ed25519").string(&key.public_blob());
        let row = SignRequestRow { n: 1, host_index: 0, data: data.into_bytes() };
        let relay = Relay::new(store.clone());
        relay.put_request(&record.id, &row, Duration::from_secs(60), None).await.expect("the request is in the relay");
        let dir = must(tempfile::tempdir(), "a temporary folder");
        let state = page_state(store, dir.path());
        let response = match signer::post(&state, page_request(&record.id, 0, "[]")).await {
            Ok(response) => response,
            Err(e) => panic!("the route refused the run of the lab: {e:?}"),
        };
        let bytes = http_body_util::BodyExt::collect(response.into_body()).await.ok().unwrap().to_bytes();
        let answer: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(answer["state"], "attached", "{answer}");
        let requests = answer["requests"].as_array().unwrap();
        assert_eq!(requests.len(), 1, "{answer}");
        assert_eq!(requests[0]["n"], 1, "{answer}");
        assert_eq!(requests[0]["host"], "web-01", "{answer}");
        assert_eq!(requests[0]["user"], USER, "{answer}");
        assert_eq!(requests[0]["algorithm"], "ssh-ed25519", "{answer}");
    });
}

/// 8.12 row "Broker and signer": a session reaches each host of the run and no other host. `ssh`
/// computes `%C` itself (4.12), so the socket name of the broker is the name of OpenSSH. The
/// runner node gets `KEX` for each host. `scp` and `sftp` use the same sockets.
#[test]
fn p8_12_a_session_reaches_each_host_of_the_run_and_no_other() {
    let Some(lab) = lab() else { return };
    let mut run = Run::start(lab, "r1", &["web-01", "db-01"], KexPolicy::Prefer);
    let (web, db, out) = (run.port(lab, "web-01"), run.port(lab, "db-01"), lab.port_of("out-01"));
    let script = format!(
        "{web_cmd} > web.out 2> web.err; echo $? > web.code\n\
         {db_cmd} > db.out 2> db.err; echo $? > db.code\n\
         {out_cmd} > out.out 2> out.err; echo $? > out.code\n\
         echo upload > up.txt\n\
         scp $SSHARGS -P {web} up.txt {USER}@127.0.0.1:/tmp/pbr-up-{web} > scp.out 2>&1; echo $? > scp.code\n\
         printf 'ls /\\n' > batch.txt\n\
         sftp $SSHARGS -P {db} -b batch.txt {USER}@127.0.0.1 > sftp.out 2>&1; echo $? > sftp.code\n",
        web_cmd = ssh_on(web, "echo reached ${SSH_CONNECTION##* }"),
        db_cmd = ssh_on(db, "echo reached ${SSH_CONNECTION##* }"),
        out_cmd = ssh_on(out, "echo reached ${SSH_CONNECTION##* }"),
    );
    let child = run.start_child(&script);
    let code = run.finish(child);
    assert_eq!(code, 0, "the broker ends with 0; log {:?}", run.log_lines());
    assert_eq!(run.read("web.out").trim(), format!("reached {web}"), "stderr {}", run.read("web.err"));
    assert_eq!(run.read("db.out").trim(), format!("reached {db}"), "stderr {}", run.read("db.err"));
    assert_eq!(run.read("web.code").trim(), "0");
    assert_eq!(run.read("db.code").trim(), "0");
    // A host that is not in the file has no socket: `ssh` tries a direct connection, which
    // `ProxyCommand=false` ends (4.12). The server of that host sees no connection.
    assert_ne!(run.read("out.code").trim(), "0", "a host of no run is reached");
    assert!(run.read("out.out").is_empty(), "{}", run.read("out.out"));
    assert_eq!(lab.sshd_log_count("out-01", "Connection from"), 0, "{}", lab.sshd_log("out-01"));
    assert_eq!(lab.sshd_log_count("out-01", "Accepted"), 0);
    // `scp` and `sftp` use the sockets of the same hosts.
    assert_eq!(run.read("scp.code").trim(), "0", "{}", run.read("scp.out"));
    assert_eq!(run.read("sftp.code").trim(), "0", "{}", run.read("sftp.out"));
    assert_eq!(std::fs::read_to_string(format!("/tmp/pbr-up-{web}")).unwrap_or_default().trim(), "upload");
    assert!(lab.sshd_log_count("web-01", "Accepted publickey") >= 1, "{}", lab.sshd_log("web-01"));
    assert!(lab.sshd_log_count("db-01", "Accepted publickey") >= 1, "{}", lab.sshd_log("db-01"));
    // The signer got one request for each connection, and no more. The page saw the user and the algorithm.
    let seen = run.requests();
    assert!(seen.len() >= 2, "{seen:?}");
    assert!(seen.iter().all(|r| r.user == USER && r.algorithm == "ssh-ed25519"), "{seen:?}");
    assert!(seen.iter().any(|r| r.host == "web-01") && seen.iter().any(|r| r.host == "db-01"), "{seen:?}");
    // The numbers of the requests rise by one (4.24).
    assert_eq!(seen.iter().map(|r| r.n).collect::<Vec<_>>(), (1..=seen.len() as u64).collect::<Vec<_>>());
    // 4.22 "The method of each host": the key exchanges of the default servers are post-quantum.
    assert_eq!(
        run.kex(),
        kex_of(&[("web-01", KexMethod::Mlkem768X25519Sha256), ("db-01", KexMethod::Mlkem768X25519Sha256)])
    );
}

/// 8.12: a process of another run gets no answer. The broker closes the connection of a peer that
/// is not a process of its run: the runner node itself, and the child of another run. The child
/// of the run reaches its host with the same socket.
#[test]
fn p8_12_a_process_of_another_run_gets_no_answer() {
    let Some(lab) = lab() else { return };
    let mut run_a = Run::start(lab, "ra", &["web-01"], KexPolicy::Prefer);
    let mut run_b = Run::start(lab, "rb", &["web-01"], KexPolicy::Prefer);
    let web = lab.port_of("web-01");
    // The sockets of run A have names that `ssh` computes in the same way for the same host.
    let child_a = run_a.start_child(&format!(
        "while [ ! -f go ]; do sleep 0.1; done\n{} > ok.out 2> ok.err; echo $? > ok.code\n",
        ssh_on(web, "echo reached ${SSH_CONNECTION##* }")
    ));
    // The child of run B tries the socket of run A.
    let argument_a = run_a.arguments.clone();
    let child_b = run_b.start_child(&format!(
        "SSHARGS='{argument_a}'\n{} > other.out 2> other.err; echo $? > other.code\n",
        ssh_on(web, "echo reached ${SSH_CONNECTION##* }")
    ));
    let code_b = run_b.finish(child_b);
    assert_eq!(code_b, 0);
    assert_ne!(
        run_b.read("other.code").trim(),
        "0",
        "the child of another run reached a host: {}",
        run_b.read("other.out")
    );
    assert!(run_b.read("other.out").is_empty());
    // The test process, which is not a descendant of the child of run A, also gets no answer.
    let outsider = Command::new("/usr/bin/ssh")
        .args(run_a.arguments.split(' '))
        .args(["-o", &format!("User={USER}"), "-p", &web.to_string(), "127.0.0.1", "echo reached"])
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .expect("ssh starts");
    assert!(!outsider.status.success());
    assert!(outsider.stdout.is_empty(), "{}", String::from_utf8_lossy(&outsider.stdout));
    assert!(run_a.sign_requests() == 0, "a refused peer opened a connection");
    assert!(broker_lines_with(&run_a, "peer") >= 1, "log {:?}", run_a.log_lines());
    // The child of run A passes the same rule.
    must(std::fs::write(run_a.work.join("go"), b""), "go");
    let code_a = run_a.finish(child_a);
    assert_eq!(code_a, 0);
    assert_eq!(run_a.read("ok.out").trim(), format!("reached {web}"), "{}", run_a.read("ok.err"));
}

/// 8.12: a host key that is not pinned stops the connection, with the reason `host_key`. The
/// signer gets no request, and the runner node gets no `KEX`.
#[test]
fn p8_12_a_host_key_that_is_not_pinned_stops_the_connection() {
    let Some(lab) = lab() else { return };
    let mut run = Run::start(lab, "r2", &["bad-01"], KexPolicy::Prefer);
    let port = run.port(lab, "bad-01");
    let child = run.start_child(&format!("{} > out 2> err; echo $? > code\n", ssh_on(port, "echo reached")));
    assert_eq!(run.finish(child), 0);
    assert_ne!(run.read("code").trim(), "0");
    assert!(run.read("out").is_empty(), "the host was reached: {}", run.read("out"));
    assert_eq!(run.sign_requests(), 0, "the signer got a request for a host with a key that is not pinned");
    assert!(run.kex().is_empty(), "{:?}", run.kex());
    assert!(broker_lines_with(&run, "host_key") >= 1, "log {:?}", run.log_lines());
    assert_eq!(lab.sshd_log_count("bad-01", "Accepted"), 0);
}

/// 8.12 "Post-quantum key exchange": an `sshd` of OpenSSH 10 with its default configuration. The
/// broker and the server agree on `mlkem768x25519-sha256`, and the record gets that name. The
/// server tells the method in its own log: it is not only the claim of the broker.
#[test]
fn p8_12_a_default_sshd_gets_mlkem768x25519_sha256() {
    let Some(lab) = lab() else { return };
    for policy in [KexPolicy::Prefer, KexPolicy::Require] {
        let before = lab.sshd_log_count("web-01", "kex: algorithm: mlkem768x25519-sha256");
        let mut run = Run::start(lab, "r3", &["web-01"], policy);
        let port = run.port(lab, "web-01");
        let child = run.start_child(&format!("{} > out 2> err; echo $? > code\n", ssh_on(port, "echo reached")));
        assert_eq!(run.finish(child), 0);
        assert_eq!(
            run.read("code").trim(),
            "0",
            "{policy:?}: {}\nbroker {:?}\nsshd {}",
            run.read("err"),
            run.log_lines(),
            lab.sshd_log("web-01")
        );
        assert_eq!(run.kex(), kex_of(&[("web-01", KexMethod::Mlkem768X25519Sha256)]), "{policy:?}");
        assert!(run.sign_requests() >= 1);
        let after = lab.sshd_log_count("web-01", "kex: algorithm: mlkem768x25519-sha256");
        assert_eq!(after, before + 1, "{policy:?}: the server did not name the method\n{}", lab.sshd_log("web-01"));
    }
}

/// 8.12: an `sshd` with only `curve25519-sha256`. With `prefer` the record gets
/// `curve25519-sha256`. With `require` the session fails with the reason `kex`, no `KEX` goes
/// out, and the signer gets no request. A server with only `ecdh-sha2-nistp256` stands for an
/// older server: with `prefer` the record gets the first classical method that it has.
#[test]
fn p8_12_a_classical_only_sshd_gets_a_classical_method_with_prefer_and_the_reason_kex_with_require() {
    let Some(lab) = lab() else { return };
    for (host, method, name) in [
        ("old-01", KexMethod::Curve25519Sha256, "curve25519-sha256"),
        ("ecdh-01", KexMethod::EcdhSha2Nistp256, "ecdh-sha2-nistp256"),
    ] {
        let mut run = Run::start(lab, "r4", &[host], KexPolicy::Prefer);
        let port = run.port(lab, host);
        let child = run.start_child(&format!("{} > out 2> err; echo $? > code\n", ssh_on(port, "echo reached")));
        assert_eq!(run.finish(child), 0);
        assert_eq!(run.read("code").trim(), "0", "{host}: {}", run.read("err"));
        assert_eq!(run.kex(), kex_of(&[(host, method)]), "{host}");
        assert!(lab.sshd_log(host).contains(&format!("kex: algorithm: {name}")), "{}", lab.sshd_log(host));

        let mut run = Run::start(lab, "r5", &[host], KexPolicy::Require);
        let child = run.start_child(&format!("{} > out 2> err; echo $? > code\n", ssh_on(port, "echo reached")));
        assert_eq!(run.finish(child), 0);
        assert_ne!(run.read("code").trim(), "0", "{host}: a host without the method was reached");
        assert!(run.read("out").is_empty());
        assert!(run.kex().is_empty(), "{host}: {:?}", run.kex());
        assert_eq!(run.sign_requests(), 0, "{host}: the signer got a request");
        assert!(broker_lines_with(&run, "kex") >= 1, "{host}: log {:?}", run.log_lines());
        assert!(run.read("err").contains("kex"), "{host}: the message holds the reason: {}", run.read("err"));
    }
}

/// 4.24: a host that starts a key exchange on an open connection gets a new `KEX`. The server
/// `rekey-01` starts one after 1 MiB. The count of its own `kex: algorithm` lines matches the
/// count of the messages.
#[test]
fn p4_24_a_key_exchange_of_the_host_on_an_open_connection_sends_another_kex() {
    let Some(lab) = lab() else { return };
    let mut run = Run::start(lab, "r6", &["rekey-01"], KexPolicy::Prefer);
    let port = run.port(lab, "rekey-01");
    let child = run.start_child(&format!(
        "{} > first.out 2> first.err; touch first\n\
         sleep 1\n\
         ssh $SSHARGS -o User={USER} -p {port} 127.0.0.1 'head -c 6000000 /dev/zero' | wc -c > big.out 2> big.err\n\
         sleep 1\n\
         {} > last.out 2> last.err\n",
        ssh_on(port, "echo reached"),
        ssh_on(port, "echo reached"),
    ));
    assert_eq!(run.finish(child), 0, "stderr {}", run.read("big.err"));
    assert_eq!(run.read("big.out").trim(), "6000000", "{}", run.read("big.err"));
    assert_eq!(run.read("last.out").trim(), "reached", "{}", run.read("last.err"));
    let log = lab.sshd_log("rekey-01");
    let exchanges = log.lines().filter(|l| l.contains("kex: algorithm: mlkem768x25519-sha256")).count();
    assert!(exchanges >= 2, "the server started no second key exchange:\n{log}");
    // The rule of 4.22 keeps one method for the host, and the broker sent a frame for each key exchange.
    assert_eq!(run.kex(), kex_of(&[("rekey-01", KexMethod::Mlkem768X25519Sha256)]));
    let frames = usize::try_from(run.kex_frames()).unwrap();
    assert!(frames >= 2, "{frames} frames");
    // Each key exchange is a message, unless two ended before the runner node read the first.
    assert!(frames <= exchanges, "{frames} frames for {exchanges} key exchanges");
}

/// 4.24 `STATE`: while the relay is `detached`, a session that needs a connection waits. At
/// `attached` it goes on. After `done` the broker accepts no new session, also on a host with an
/// open connection.
#[test]
fn p4_24_the_state_of_the_relay_holds_and_stops_the_sessions() {
    let Some(lab) = lab() else { return };
    // The page client does not poll yet, so the relay is `detached` from the start (4.24).
    let mut run = Run::start_with(
        lab,
        "r7",
        &["web-01", "db-01"],
        KexPolicy::Prefer,
        &RunOptions { page: false, ..RunOptions::default() },
    );
    let (web, db) = (run.port(lab, "web-01"), run.port(lab, "db-01"));
    // The servers of the lab serve all the tests: count the accepted connections from here.
    let accepted_before = lab.sshd_log_count("web-01", "Accepted publickey");
    // The frames come after the line of the child (4.22 step 7). The child waits for `go1`, `go2`
    // and `go3`, so each `STATE` reaches the broker before the session that it concerns.
    let child = run.start_child(&format!(
        "while [ ! -f go1 ]; do sleep 0.1; done\n\
         {first} > one.out 2> one.err; echo $? > one.code; touch one\n\
         while [ ! -f go2 ]; do sleep 0.1; done\n\
         {web_again} > two.out 2> two.err; echo $? > two.code; touch two\n\
         {db_new} > three.out 2> three.err; echo $? > three.code; touch three\n",
        first = ssh_on(web, "echo reached"),
        web_again = ssh_on(web, "echo reached"),
        db_new = ssh_on(db, "echo reached"),
    ));
    std::thread::sleep(Duration::from_millis(500));
    must(std::fs::write(run.work.join("go1"), b""), "go1");
    std::thread::sleep(Duration::from_secs(3));
    assert!(!run.work.join("one").exists(), "a session got its connection while the relay was detached");
    assert_eq!(run.sign_requests(), 0, "the broker opened a connection while the relay was detached");
    assert_eq!(lab.sshd_log_count("web-01", "Accepted publickey"), accepted_before);
    // The first poll of the page client makes the relay `attached`.
    run.start_page();
    assert!(run.wait_for("one", WAIT), "the session did not go on at attached");
    assert_eq!(run.read("one.out").trim(), "reached", "{}", run.read("one.err"));
    run.finish_relay();
    run.stop_page();
    std::thread::sleep(Duration::from_millis(500));
    must(std::fs::write(run.work.join("go2"), b""), "go2");
    assert!(run.wait_for("three", WAIT));
    assert_ne!(run.read("two.code").trim(), "0", "a session was accepted after done: {}", run.read("two.out"));
    assert_ne!(run.read("three.code").trim(), "0", "a connection was opened after done: {}", run.read("three.out"));
    assert!(run.read("two.out").is_empty() && run.read("three.out").is_empty());
    assert_eq!(run.finish(child), 0);
}

// The downgrade proxy.

/// The names of a list of the `SSH_MSG_KEXINIT` that the proxy removes.
const PQ_NAME: &str = "mlkem768x25519-sha256";

/// Remove the name of the post-quantum method from the list of key exchange methods of a
/// `SSH_MSG_KEXINIT` payload.
fn without_pq(payload: &[u8]) -> Vec<u8> {
    let mut r = Reader::new(payload);
    let message = r.u8().expect("a KEXINIT");
    let cookie = r.take(16).expect("a cookie");
    let names = r.name_list().expect("a list of methods");
    let kept: Vec<&str> = names.into_iter().filter(|n| *n != PQ_NAME).collect();
    let mut w = Writer::new();
    w.u8(message).raw(cookie).name_list(&kept).raw(r.rest());
    w.into_bytes()
}

/// Read the line of the version of one side, with its line end.
fn read_version_line(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut line = Vec::new();
    loop {
        let mut byte = [0u8; 1];
        stream.read_exact(&mut byte)?;
        line.push(byte[0]);
        if byte[0] == b'\n' || line.len() > 255 {
            return Ok(line);
        }
    }
}

/// Copy one direction. The version line, then the first packet, which is `SSH_MSG_KEXINIT` (the
/// strict mode of OpenSSH requires it), and then the bytes as they come. With `rewrite`, the
/// proxy sends the first packet again without the name of the PQ method, with a new length and a
/// new padding.
fn copy_direction(mut from: TcpStream, mut to: TcpStream, rewrite: bool) -> std::io::Result<()> {
    let version = read_version_line(&mut from)?;
    to.write_all(&version)?;
    let mut length = [0u8; 4];
    from.read_exact(&mut length)?;
    let total = u32::from_be_bytes(length) as usize;
    if total == 0 || total > 35_000 {
        return Err(std::io::Error::other("a first packet that no KEXINIT has"));
    }
    let mut packet = vec![0u8; total];
    from.read_exact(&mut packet)?;
    let padding = packet[0] as usize;
    let payload = packet[1..total - padding].to_vec();
    if rewrite && payload.first() == Some(&20) {
        let payload = without_pq(&payload);
        let mut pad = 8 - ((5 + payload.len()) % 8);
        if pad < 4 {
            pad += 8;
        }
        let mut out = Vec::new();
        out.extend_from_slice(&u32::try_from(1 + payload.len() + pad).unwrap_or(0).to_be_bytes());
        out.push(u8::try_from(pad).unwrap_or(4));
        out.extend_from_slice(&payload);
        out.extend(std::iter::repeat_n(0u8, pad));
        to.write_all(&out)?;
    } else {
        to.write_all(&length)?;
        to.write_all(&packet)?;
    }
    std::io::copy(&mut from, &mut to)?;
    Ok(())
}

/// A proxy between the broker and `web-01`. The packets of the key exchange are not encrypted, so
/// the proxy changes them. With `both`, it changes the list of each side: the broker and the host
/// then choose a classical method, and each side hashes another list. Without it, it changes the
/// list of the host only. The proxy runs until the process ends.
fn start_proxy(listen: u16, target: u16, both: bool) -> Arc<AtomicBool> {
    let listener = must(TcpListener::bind(("127.0.0.1", listen)), "the port of the proxy");
    let seen = Arc::new(AtomicBool::new(false));
    let flag = seen.clone();
    std::thread::spawn(move || {
        for client in listener.incoming().map_while(Result::ok) {
            flag.store(true, Ordering::SeqCst);
            let Ok(host) = TcpStream::connect(("127.0.0.1", target)) else { continue };
            let (Ok(client_read), Ok(host_read)) = (client.try_clone(), host.try_clone()) else { continue };
            // When one side ends, the proxy closes the other side, as a plain forwarder does.
            let (host_end, client_end) = (host.try_clone(), client.try_clone());
            std::thread::spawn(move || {
                let _ = copy_direction(client_read, host, both);
                if let Ok(host) = host_end {
                    let _ = host.shutdown(std::net::Shutdown::Both);
                }
            });
            std::thread::spawn(move || {
                let _ = copy_direction(host_read, client, true);
                if let Ok(client) = client_end {
                    let _ = client.shutdown(std::net::Shutdown::Both);
                }
            });
        }
    });
    seen
}

/// 8.12 and 4.22: a proxy removes `mlkem768x25519-sha256` from the lists of the broker and of the
/// host. Both choose `curve25519-sha256`, but each of them hashes the list that it got. The
/// signature of the host then does not verify: the reason is `host_key`, and the signer gets no
/// request. A proxy that changes the list of the host only leaves the host with the PQ method
/// and the broker with a classical one: the host ends the connection, and the reason is `connect`.
#[test]
fn p8_12_a_proxy_that_removes_the_pq_name_gives_host_key_and_no_sign_request() {
    let Some(lab) = lab() else { return };
    static PROXIES: OnceLock<(Arc<AtomicBool>, Arc<AtomicBool>)> = OnceLock::new();
    let (both_seen, host_seen) = PROXIES.get_or_init(|| {
        (start_proxy(PROXY_BOTH, lab.port_of("web-01"), true), start_proxy(PROXY_HOST, lab.port_of("web-01"), false))
    });
    // Both lists changed: the signature does not verify.
    let mut run = Run::start(lab, "r8", &["proxy-both"], KexPolicy::Prefer);
    let port = run.port(lab, "proxy-both");
    let child = run.start_child(&format!("{} > out 2> err; echo $? > code\n", ssh_on(port, "echo reached")));
    assert_eq!(run.finish(child), 0);
    assert!(both_seen.load(Ordering::SeqCst), "the connection did not go through the proxy");
    assert_ne!(run.read("code").trim(), "0", "the session worked through a downgrade");
    assert!(run.read("out").is_empty());
    assert_eq!(run.sign_requests(), 0, "the signer got a request after a downgrade");
    assert!(run.kex().is_empty(), "{:?}", run.kex());
    assert!(broker_lines_with(&run, "host_key") >= 1, "log {:?}", run.log_lines());
    // The list of the host only: the host ends the connection before its reply.
    let mut run = Run::start(lab, "r9", &["proxy-host"], KexPolicy::Prefer);
    let port = run.port(lab, "proxy-host");
    let child = run.start_child(&format!("{} > out 2> err; echo $? > code\n", ssh_on(port, "echo reached")));
    assert_eq!(run.finish(child), 0);
    assert!(host_seen.load(Ordering::SeqCst));
    assert_ne!(run.read("code").trim(), "0");
    assert_eq!(run.sign_requests(), 0);
    assert!(run.kex().is_empty());
    assert!(broker_lines_with(&run, "connect") >= 1, "log {:?}", run.log_lines());
}

/// 4.22 step 6: the socket of a host has the name `%C` of the client, for the hosts of the lab. The
/// name that `ssh -G` prints with the same arguments equals the name of the broker. This is the
/// test that "both sides compute the same name" (4.12).
#[test]
fn p4_12_the_name_of_the_broker_is_the_c_of_the_client() {
    let Some(lab) = lab() else { return };
    let run = Run::start(lab, "r10", &["web-01", "db-01"], KexPolicy::Prefer);
    let local = socket::local_host_name().expect("this machine has a name");
    for name in ["web-01", "db-01"] {
        let port = lab.port_of(name);
        let output = must(
            Command::new("/usr/bin/ssh")
                .args(run.arguments.split(' '))
                .args(["-G", "-o", &format!("User={USER}"), "-p", &port.to_string(), "127.0.0.1"])
                .env_clear()
                .stdin(Stdio::null())
                .output(),
            "ssh -G",
        );
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        let line = text.lines().find(|l| l.starts_with("controlpath ")).expect("a controlpath line");
        let expected = run.folders.ssh_dir().join(socket::socket_name(&local, "127.0.0.1", port, USER));
        assert_eq!(line, format!("controlpath {}", expected.display()));
        assert!(expected.exists(), "the broker listens on {}", expected.display());
    }
}

/// 4.22 steps 1 to 8: the runner node starts both processes with the binary of the product. The signer and the
/// broker are two processes of the commands `ssh-signer` and `ssh-broker`, each one in a new session. With the sandbox
/// on, each one has a seccomp filter and `no_new_privs` (4.20). The pid files name them (4.29).
#[test]
fn p4_22_the_binary_starts_the_signer_and_the_broker_under_the_sandbox() {
    let Some(lab) = lab() else { return };
    let mut run = Run::start(lab, "r11", &["web-01"], KexPolicy::Prefer);
    let status_of = |pid: u32| std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let field = |text: &str, name: &str| {
        text.lines().find_map(|l| l.strip_prefix(name)).map(|v| v.trim().to_string()).unwrap_or_default()
    };
    for (pid, command) in [(run.signer_pid, "ssh-signer"), (run.broker_pid, "ssh-broker")] {
        assert!(process_alive(pid), "{command} is not alive");
        let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
        let words: Vec<String> = cmdline
            .split(|b| *b == 0)
            .map(|w| String::from_utf8_lossy(w).into_owned())
            .filter(|w| !w.is_empty())
            .collect();
        assert_eq!(words.get(1).map(String::as_str), Some(command), "{words:?}");
        assert_eq!(words.first().map(PathBuf::from), Some(pupitre_binary()), "{words:?}");
        let status = status_of(pid);
        // The process called `setsid`: it leads its own session and group (4.20 step 1).
        let (stat_pid, stat_session) = {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            let after =
                stat.rsplit(')').next().unwrap_or("").split_whitespace().map(str::to_string).collect::<Vec<_>>();
            (after.get(2).cloned().unwrap_or_default(), after.get(3).cloned().unwrap_or_default())
        };
        assert_eq!(
            (stat_pid.as_str(), stat_session.as_str()),
            (pid.to_string().as_str(), pid.to_string().as_str()),
            "{command}"
        );
        if matches!(lab.sandbox, SandboxMode::Landlock) {
            assert_eq!(field(&status, "NoNewPrivs:"), "1", "{command}: {status}");
            assert_eq!(field(&status, "Seccomp:"), "2", "{command}: {status}");
        }
    }
    // Neither process holds a file of a private key: the run folder has no private key (11.1).
    for entry in std::fs::read_dir(&run.folders.run).unwrap().flatten() {
        let text = std::fs::read(entry.path()).unwrap_or_default();
        assert!(!String::from_utf8_lossy(&text).contains("PRIVATE KEY"), "{}", entry.path().display());
    }
    // A session works with both processes under the sandbox.
    let port = lab.port_of("web-01");
    let child = run.start_child(&format!("{} > out 2> err; echo $? > code\n", ssh_on(port, "echo reached")));
    assert_eq!(run.finish(child), 0);
    assert_eq!(run.read("code").trim(), "0", "{}\nbroker {:?}", run.read("err"), run.log_lines());
    assert_eq!(run.read("out").trim(), "reached");
    assert!(run.sign_requests() >= 1);
    // After the end of the child the broker ends, and the signer ends with `STATE` `done` (4.22, 4.24).
    let start = Instant::now();
    while process_alive(run.signer_pid) && start.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!process_alive(run.signer_pid), "the signer did not end with the broker");
}

/// 4.12: OpenSSH lower-cases the host name before it computes `%C`, so a host with an upper-case `ansible_host` has
/// the same socket as its lower-case form. The record holds `UPPER-HOST.LAB`. The script of the lab writes this name
/// in the file `/etc/hosts` of the container with the address `127.0.0.1`, in upper case (the lab has no DNS). The
/// broker is a static glibc binary: its resolver reads that file through the source `files`, which glibc 2.34 and
/// later holds inside the binary, so the lab needs no NSS module. The broker connects with the name of the record, in
/// the same case as the file. The child asks for the upper-case and for the lower-case form, and both reach the host
/// through one socket.
#[test]
fn p4_12_an_upper_case_ansible_host_names_the_same_socket_as_its_lower_case_form() {
    let Some(lab) = lab() else { return };
    const UPPER: &str = "UPPER-HOST.LAB";
    const LOWER: &str = "upper-host.lab";
    let mut run = Run::start_with(
        lab,
        "r12",
        &["web-01"],
        KexPolicy::Prefer,
        &RunOptions { address: UPPER, ..RunOptions::default() },
    );
    let port = lab.port_of("web-01");
    let local = socket::local_host_name().expect("this machine has a name");
    let sockets: Vec<String> = std::fs::read_dir(run.folders.ssh_dir())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(sockets, [socket::socket_name(&local, LOWER, port, USER)], "{sockets:?}");
    assert_eq!(
        socket::socket_name(&local, UPPER, port, USER),
        socket::socket_name(&local, LOWER, port, USER),
        "the name of the broker folds the case of the host"
    );
    // `ssh -G` computes the same name from the upper-case form: the client lower-cases the host first.
    let output = must(
        Command::new("/usr/bin/ssh")
            .args(run.arguments.split(' '))
            .args(["-G", "-o", &format!("User={USER}"), "-p", &port.to_string(), UPPER])
            .env_clear()
            .stdin(Stdio::null())
            .output(),
        "ssh -G",
    );
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let expected = run.folders.ssh_dir().join(socket::socket_name(&local, LOWER, port, USER));
    assert!(text.lines().any(|l| l == format!("controlpath {}", expected.display())), "{text}");
    let child = run.start_child(&format!(
        "{upper} > upper.out 2> upper.err; echo $? > upper.code\n{lower} > lower.out 2> lower.err; echo $? > lower.code\n",
        upper = ssh_to(UPPER, port, "echo reached"),
        lower = ssh_to(LOWER, port, "echo reached"),
    ));
    assert_eq!(run.finish(child), 0);
    assert_eq!(run.read("upper.code").trim(), "0", "{}\nbroker {:?}", run.read("upper.err"), run.log_lines());
    assert_eq!(run.read("lower.code").trim(), "0", "{}\nbroker {:?}", run.read("lower.err"), run.log_lines());
    assert_eq!(run.read("upper.out").trim(), "reached");
    assert_eq!(run.read("lower.out").trim(), "reached");
}

/// 4.24: the time of a session through the whole path. The broker keeps one connection for each host and shares it
/// between the sessions, so a new connection is the only event that asks the signer. The test runs 5 hosts, with 3
/// sessions one after the other on each. The first session of a host opens the connection: the broker asks the signer, the
/// signer asks the relay, the runner node writes the request, the page client polls, signs and replies with its next poll,
/// and the answer goes back. The next sessions use the connection and ask no signature. The difference between the two
/// times is the cost of the connection, and it holds the round trip of the signature. The test prints the times. The rule is
/// loose: a first session ends in 5 s at most, and a request waits less than 1 s on the page side. The relay polls the
/// store every 200 ms (2.25), so a few hundred milliseconds are the cost of the design.
#[test]
fn p4_24_the_sign_round_trip_through_the_relay_is_measured() {
    let Some(lab) = lab() else { return };
    let hosts = ["web-01", "db-01", "old-01", "ecdh-01", "rekey-01"];
    let mut run = Run::start(lab, "r13", &hosts, KexPolicy::Prefer);
    let mut script = String::new();
    for host in hosts {
        let port = lab.port_of(host);
        for i in 0..3 {
            script.push_str(&format!(
                "read t0 _ < /proc/uptime\n{} > {host}-{i}.out 2> {host}-{i}.err; echo $? > {host}-{i}.code\n\
                 read t1 _ < /proc/uptime\necho $t0 $t1 > {host}-{i}.time\n",
                ssh_on(port, "echo reached")
            ));
        }
    }
    let child = run.start_child(&script);
    assert_eq!(run.finish(child), 0);
    let (mut first, mut next) = (Vec::new(), Vec::new());
    for host in hosts {
        for i in 0..3 {
            let name = format!("{host}-{i}");
            assert_eq!(run.read(&format!("{name}.code")).trim(), "0", "{name}: {}", run.read(&format!("{name}.err")));
            // `/proc/uptime` has a resolution of 10 ms, and the read of it needs no process.
            let times: Vec<f64> = run
                .read(&format!("{name}.time"))
                .split_whitespace()
                .map(|t| t.parse().expect("a time in seconds"))
                .collect();
            let ms = ((times[1] - times[0]) * 1000.0).round() as u64;
            if i == 0 { first.push(ms) } else { next.push(ms) }
        }
    }
    let seen = run.requests();
    assert_eq!(seen.len(), hosts.len(), "one request for each connection: {seen:?}");
    let page_leg: Vec<u128> = seen.iter().map(|r| r.signed.duration_since(r.got).as_millis()).collect();
    let mean = |v: &[u64]| v.iter().sum::<u64>() / v.len() as u64;
    eprintln!(
        "broker_real: first session of a host (connection and signature) min {} ms, mean {} ms, max {} ms; \
         next sessions mean {} ms, max {} ms; page side (poll answer to signature) max {} ms; profile {:?}",
        first.iter().min().unwrap(),
        mean(&first),
        first.iter().max().unwrap(),
        mean(&next),
        next.iter().max().unwrap(),
        page_leg.iter().max().unwrap(),
        profile()
    );
    assert!(*first.iter().max().unwrap() < 5_000, "a first session took too long: {first:?}");
    assert!(page_leg.iter().all(|ms| *ms < 1_000), "{page_leg:?}");
}
