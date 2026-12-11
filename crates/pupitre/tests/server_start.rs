// SPDX-License-Identifier: MIT OR Apache-2.0
//! The start of the server with the runner (6.15, 6.18, 6.26, 6.30): the version of ansible-core, the start
//! checks of an instance, the runner loop, the events `runner.sandbox` and `key.store_ignored`, and the
//! command `serve`. The programs of ansible are small scripts, so no ansible-core runs.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod server_common;
mod server_run_support;

use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use pupitre::config::{CapturedEnvironment, LoadedConfig, LogLevel, load};
use pupitre::server::Running;
use pupitre::server::log::{Logger, MemoryLog};
use pupitre::server::startup::{build_access, start_server};
use pupitre::server::state::PlanHelper;
use pupitre_core::folder::model::StoredKeyName;
use pupitre_core::plan::testkit::outline;
use pupitre_store::mac::SecretKey;
use pupitre_store::sqlite::SqliteSettings;
use pupitre_store::types::{KeyPolicy, NewStoredKey};
use pupitre_store::{RunStore, SqliteRunStore};
use server_common::*;
use server_run_support::*;

const STORE_KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

/// A port that no process uses now.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn script(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A folder on `tmpfs` outside `/dev/shm`, for `runner.secrets_dir` (6.13). The first writable `tmpfs` mount
/// of the machine gives it.
fn tmpfs_folder() -> tempfile::TempDir {
    let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap();
    for line in mounts.lines() {
        let mut parts = line.split(' ');
        let (_, Some(at), Some("tmpfs")) = (parts.next(), parts.next(), parts.next()) else { continue };
        if at.starts_with("/dev/shm") || at.starts_with("/run/credentials") {
            continue;
        }
        if let Ok(dir) = tempfile::Builder::new().prefix("p").tempdir_in(at) {
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
            return dir;
        }
    }
    panic!("no tmpfs mount that the user can write, outside /dev/shm");
}

/// The files and the folders of one start.
struct Site {
    dir: tempfile::TempDir,
    secrets: tempfile::TempDir,
    main: u16,
    ops: u16,
}

impl Site {
    fn new() -> Site {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in SEED {
            write_in(&dir.path().join("volume"), path, text);
        }
        std::fs::write(dir.path().join("store-key"), STORE_KEY).unwrap();
        std::fs::set_permissions(dir.path().join("work"), std::fs::Permissions::from_mode(0o700)).ok();
        // The fake interpreter answers the version probe, and the probe of `str.isprintable()` of the start (4.26).
        script(
            &dir.path().join("python"),
            "#!/bin/sh\ncase \"$*\" in *isprintable*) printf '0 31\\n127 160\\n173 173\\n' ;; *) echo 2.19.4 ;; esac\n",
        );
        script(
            &dir.path().join("ansible-playbook"),
            &format!(
                "#!/bin/sh\necho 'ansible-playbook [core 2.19.4]'\necho '  python version = 3.11.2 (main) [GCC 12.2.0] ({})'\n",
                dir.path().join("python").display()
            ),
        );
        std::fs::write(
            dir.path().join("known_hosts"),
            "web-01 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl\n",
        )
        .unwrap();
        Site { dir, secrets: tmpfs_folder(), main: free_port(), ops: free_port() }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The configuration of a start. `runner` holds the lines of the block `runner`, and `access` the block
    /// `access`.
    fn text(&self, runner: &str, access: &str) -> String {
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
{access}
runner {{
{runner}
}}
playbooks {{
  modules = ["ansible.builtin.debug"]
  lookups = []
}}
"#,
            main = self.main,
            ops = self.ops,
            key = self.path("store-key").display(),
            volume = self.path("volume").display(),
            state = self.path("state.db").display(),
        )
    }

    /// The lines of an instance that runs no run.
    fn runner_lines(&self, extra: &str) -> String {
        format!(
            r#"  enabled                  = true
  execute                  = false
  allow_apply_in_open_mode = true
  max_hosts                = 100
  work_dir                 = "{work}"
  ansible_python           = "{python}"
  path                     = "/usr/bin:/bin"
  run_timeout              = "2h"
  sandbox                  = "none"
  cgroup                   = "none"
  collections_paths        = []
  key_types                = ["ed25519", "ecdsa-p256"]
  key_require_passphrase   = true
  key_min_kdf_rounds       = 100
  server_key_store         = false
  browser_key_store        = true
  stored_key_max_age       = "720h"
{extra}"#,
            work = self.path("work").display(),
            python = self.path("python").display(),
        )
    }

    /// The lines of the runner node: the lines of an instance and the keys of the node.
    fn node_lines(&self, extra: &str) -> String {
        let more = format!(
            r#"  secrets_dir              = "{secrets}"
  ansible_playbook         = "{playbook}"
  known_hosts_file         = "{known}"
  ssh_kex_policy           = "prefer"
{extra}"#,
            secrets = self.secrets.path().display(),
            playbook = self.path("ansible-playbook").display(),
            known = self.path("known_hosts").display(),
        );
        self.runner_lines(&more).replace("execute                  = false", "execute                  = true")
    }

    fn load(&self, text: &str) -> LoadedConfig {
        let file = self.path("pupitre.hcl");
        std::fs::write(&file, text).unwrap();
        load(&file, &CapturedEnvironment::from_pairs(std::iter::empty::<(String, String)>()))
            .unwrap_or_else(|e| panic!("{e:?}"))
    }

    async fn start(&self, text: &str) -> (Result<Running, String>, MemoryLog) {
        let (log, mem) = Logger::memory(LogLevel::Debug);
        let loaded = self.load(text);
        (start_server(&loaded, log).await.map_err(|e| e.to_string()), mem)
    }
}

const OPEN: &str = "access {\n  mode = \"open\"\n}";

fn event_names(mem: &MemoryLog) -> Vec<String> {
    mem.lines().iter().filter_map(|l| l.as_object().and_then(|m| m["event"].as_str().map(str::to_string))).collect()
}

#[tokio::test]
async fn p6_15_the_runner_node_writes_the_sandbox_event_once_after_the_start_checks() {
    let site = Site::new();
    let (running, mem) = site.start(&site.text(&site.node_lines(""), OPEN)).await;
    let running = running.unwrap_or_else(|e| panic!("{e}"));
    let sandbox = mem.events("runner.sandbox");
    assert_eq!(sandbox.len(), 1, "{:?}", event_names(&mem));
    let m = sandbox[0].as_object().unwrap();
    assert_eq!(m["mode"].as_str(), Some("none"));
    assert_eq!(m["abi"].as_str(), Some("0"));
    // The event comes after the start checks and before the start.
    let names = event_names(&mem);
    let at = |name: &str| names.iter().position(|n| n == name).unwrap();
    assert!(at("runner.sandbox") < at("server.start"), "{names:?}");
    assert!(running.state.run_env().is_some(), "the keys of the runner are set");
    // The runner node takes the version from the check of the node (6.15), and has the helper of the plan.
    assert_eq!(running.state.ansible_version.as_deref(), Some("2.19.4"));
    assert!(matches!(running.state.plan_helper, Some(PlanHelper::Runner(_))));
    assert_eq!(send(running.ops_addr, Req::get("/readyz")).await.status, 200);
    running.stop("test").await;
}

#[tokio::test]
async fn p4_7_a_run_that_the_route_makes_goes_to_the_runner_loop_of_the_server() {
    let site = Site::new();
    let (running, mem) = site.start(&site.text(&site.node_lines(""), OPEN)).await;
    let running = running.unwrap_or_else(|e| panic!("{e}"));
    let state = running.state.clone();
    // Local hosts, and the outline in the cache of the outlines for the key that the server computes.
    write_in(&site.path("volume"), "inventories/production/group_vars/web.yml", "---\nansible_connection: local\n");
    state.volume.refresh(&state.files, &state.log).await.unwrap();
    let snapshot = state.volume.current();
    let env = state.run_env().unwrap();
    let key = pupitre::server::handlers::plan::outline_cache_key(
        &env.runner.plan,
        &snapshot,
        &pupitre_core::folder::model::InventoryName::parse("production").unwrap(),
        &pupitre_core::folder::model::RelPath::parse("playbooks/site.yml", 8).unwrap(),
    )
    .unwrap();
    let outline = outline(site_outline().plays, Vec::new());
    state
        .runs
        .put_outline(
            &pupitre_core::etag::parse_hex32(&key).unwrap(),
            &pupitre_core::plan::outline::outline_bytes(&outline),
        )
        .await
        .unwrap();
    let r = send(running.listen_addr, Req::post("/api/runs").json(&run_body("check", &["web-01"], "[]", ""))).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let id = r.member("id").as_str().unwrap().to_string();
    let created = mem.events("run.created");
    assert_eq!(created.len(), 1);
    assert!(!obj(&created[0]).contains_key("node"), "the line run.created has no node (6.30)");
    // The loop takes the run. The plan helper of the site is a script that gives no plan, so the run ends with a
    // failure of the start, and the record names the node and the versions.
    let mut status = String::new();
    for _ in 0..200 {
        let got = send(running.listen_addr, Req::get(&format!("/api/runs/{id}"))).await;
        status = got.member("status").as_str().unwrap().to_string();
        if status != "starting" && status != "running" {
            assert_eq!(obj(&got.member("versions"))["ansible"].as_str(), Some("2.19.4"));
            assert_eq!(obj(&got.member("versions"))["sandbox"].as_str(), Some("none"));
            assert!(got.member("node").as_str().is_some());
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(status == "failed" || status == "passed", "the run ended: {status}");
    running.stop("test").await;
}

/// 6.15, 7.8: the runner node reads the version from the line `ansible-playbook [core X.Y.Z]`. A version below 2.19
/// and an output that cannot be read stop the start with the key `runner.ansible_playbook`. The instance with
/// `runner.execute = false` runs the import of `ansible.release` instead: the test `server_start_pg` covers it.
#[tokio::test]
async fn p6_15_a_version_of_ansible_core_that_is_not_enough_stops_the_runner_node() {
    for (output, expected) in [
        ("ansible-playbook [core 2.18.9]", "ansible-core 2.19 or later"),
        ("ansible-playbook [core 2.9.27]", "ansible-core 2.19 or later"),
        ("not a version", "ansible-playbook [core X.Y.Z]"),
        ("", "no output"),
    ] {
        let site = Site::new();
        script(&site.path("ansible-playbook"), &format!("#!/bin/sh\necho '{output}'\n"));
        let (running, mem) = site.start(&site.text(&site.node_lines(""), OPEN)).await;
        let Err(error) = running else { panic!("the start must fail for {output:?}") };
        assert!(error.contains("runner.ansible_playbook") && error.contains(expected), "{output:?}: {error}");
        assert!(mem.events("runner.sandbox").is_empty() && mem.events("server.start").is_empty());
    }
    // A program that does not exist.
    let site = Site::new();
    std::fs::remove_file(site.path("ansible-playbook")).unwrap();
    let (running, _) = site.start(&site.text(&site.node_lines(""), OPEN)).await;
    assert!(running.expect_err("the start must fail").contains("runner.ansible_playbook"));
}

/// 6.15: `runner.ansible_python` MUST be the interpreter that `ansible-playbook --version` gives as `python
/// version`. Another interpreter stops the start of the runner node with the key and the two paths.
#[tokio::test]
async fn p6_15_the_interpreter_of_the_key_must_be_the_interpreter_of_ansible() {
    let site = Site::new();
    script(
        &site.path("ansible-playbook"),
        "#!/bin/sh\necho 'ansible-playbook [core 2.19.4]'\necho '  python version = 3.11.2 (main) [GCC 12.2.0] (/opt/other/bin/python3)'\n",
    );
    let (running, mem) = site.start(&site.text(&site.node_lines(""), OPEN)).await;
    let Err(error) = running else { panic!("the start must fail") };
    let python = site.path("python").display().to_string();
    assert!(
        error.contains("runner.ansible_python") && error.contains(&python) && error.contains("/opt/other/bin/python3"),
        "{error}"
    );
    assert!(mem.events("server.start").is_empty());
}

#[tokio::test]
async fn p6_15_a_work_folder_that_others_can_write_stops_the_start_with_the_key() {
    let site = Site::new();
    std::fs::create_dir(site.path("work")).unwrap();
    std::fs::set_permissions(site.path("work"), std::fs::Permissions::from_mode(0o777)).unwrap();
    let (running, mem) = site.start(&site.text(&site.node_lines(""), OPEN)).await;
    let Err(error) = running else { panic!("the start must fail") };
    assert!(error.contains("runner.work_dir") && error.contains("0777"), "{error}");
    assert!(mem.events("runner.sandbox").is_empty());
}

#[tokio::test]
async fn p6_15_the_runner_node_starts_the_loop_and_the_stop_ends_it() {
    let site = Site::new();
    let (running, mem) = site.start(&site.text(&site.node_lines(""), OPEN)).await;
    let running = running.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(mem.events("runner.sandbox").len(), 1);
    assert_eq!(send(running.ops_addr, Req::get("/readyz")).await.status, 200);
    // The loop took the seal key: the route gives it.
    let key = send(running.listen_addr, Req::get("/api/seal-key")).await;
    let mut tries = 0;
    let mut key = key;
    while key.status != 200 && tries < 100 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        key = send(running.listen_addr, Req::get("/api/seal-key")).await;
        tries += 1;
    }
    assert_eq!(key.status, 200, "{}", key.text());
    let state = running.state.clone();
    running.stop("SIGTERM").await;
    assert!(state.take_runner().is_none(), "the stop took the handle of the runner");
    let stop = mem.events("server.stop");
    assert_eq!(stop.len(), 1);
    assert!(site.path("work/node-id").is_file());
}

#[tokio::test]
async fn p6_15_a_runner_node_with_no_pinned_host_key_stops_the_start_with_the_key() {
    let site = Site::new();
    std::fs::write(site.path("known_hosts"), "").unwrap();
    let (running, mem) = site.start(&site.text(&site.node_lines(""), OPEN)).await;
    let Err(error) = running else { panic!("the start must fail") };
    assert!(error.contains("runner.known_hosts_file"), "{error}");
    assert!(mem.events("runner.sandbox").is_empty() && mem.events("server.start").is_empty());
}

#[tokio::test]
async fn p6_18_a_listener_that_cannot_bind_stops_the_start_and_the_runner() {
    let mut site = Site::new();
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    site.main = taken.local_addr().unwrap().port();
    let (running, mem) = site.start(&site.text(&site.node_lines(""), OPEN)).await;
    let Err(error) = running else { panic!("the start must fail") };
    assert!(error.contains("server.listen"), "{error}");
    assert!(mem.events("server.start").is_empty());
    drop(taken);
    // The runner stopped with the failed start: a new start takes the work folder again.
    let (running, _) = site.start(&site.text(&site.node_lines(""), OPEN)).await;
    running.unwrap_or_else(|e| panic!("{e}")).stop("test").await;
}

async fn put_stored_key(site: &Site) {
    {
        let store = SqliteRunStore::open(&SqliteSettings {
            path: site.path("state.db"),
            max_bytes: 1 << 26,
            secret_key: SecretKey::from_bytes([
                0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x00,
                0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
            ]),
        })
        .unwrap();
        let new = NewStoredKey {
            name: StoredKeyName::parse("deploy").unwrap(),
            key_type: pupitre_core::run::KeyType::Ed25519,
            fingerprint: "SHA256:abc".to_string(),
            public_key: ed25519_key(1),
            blob: vec![1, 2, 3],
        };
        store.put_key(&new, &KeyPolicy { max_stored: 10, max_age: Duration::from_secs(3600) }).await.unwrap();
    }
}

#[tokio::test]
async fn p2_24_the_rows_of_stored_keys_that_the_server_ignores_give_the_warning_with_the_count() {
    let site = Site::new();
    // No row: no event.
    let (running, mem) = site.start(&site.text(&site.node_lines(""), OPEN)).await;
    running.unwrap().stop("test").await;
    assert!(mem.events("key.store_ignored").is_empty());
    put_stored_key(&site).await;
    let (running, mem) = site.start(&site.text(&site.node_lines(""), OPEN)).await;
    let running = running.unwrap();
    let lines = mem.events("key.store_ignored");
    assert_eq!(lines.len(), 1, "{:?}", event_names(&mem));
    assert_eq!(obj(&lines[0])["count"], pupitre_core::json::Json::Int(1));
    // The routes of the key store do not exist with `runner.server_key_store = false`.
    let r = send(running.listen_addr, Req::get("/api/keys")).await;
    assert_eq!((r.status, r.error().as_str()), (404, "not_found"));
    running.stop("test").await;
    // With the store on, the rows are used and no event comes.
    let text = site
        .text(&site.node_lines(""), OPEN)
        .replace("server_key_store         = false", "server_key_store         = true")
        .replace("storage {", "limits {\n  max_stored_keys = 10\n}\nstorage {");
    let (running, mem) = site.start(&text).await;
    let running = running.unwrap_or_else(|e| panic!("{e}"));
    assert!(mem.events("key.store_ignored").is_empty());
    let r = send(running.listen_addr, Req::get("/api/keys")).await;
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.member("items").as_array().unwrap().len(), 1);
    running.stop("test").await;
}

fn authzen_block(site: &Site) -> String {
    std::fs::write(site.path("jwks.pem"), server_common::access_support::P256_PUBLIC_PEM).unwrap();
    std::fs::write(site.path("pdp-token"), "token-0123456789").unwrap();
    format!(
        r#"access {{
  mode = "authzen"
  identity {{
    header      = "X-Identity-Token"
    issuer      = "https://edge.example.invalid"
    audience    = "pupitre"
    public_keys_file = "{pem}"
    max_age     = "5m"
    clock_skew  = "1m"
  }}
  pdp {{
    url             = "http://127.0.0.1:{pdp}"
    token_file      = "{token}"
    plain_http      = true
    timeout         = "500ms"
    cache_ttl       = "30s"
    max_connections = 4
  }}
}}"#,
        pem = site.path("jwks.pem").display(),
        token = site.path("pdp-token").display(),
        pdp = free_port(),
    )
}

#[tokio::test]
async fn p8_12_the_action_document_has_the_key_actions_only_with_the_server_key_store() {
    let site = Site::new();
    let access = authzen_block(&site);
    let without = site.text(&site.node_lines("").replace("allow_apply_in_open_mode = true\n", ""), &access);
    let loaded = site.load(&without);
    let document = |loaded: &LoadedConfig| {
        let access = build_access(&loaded.config).unwrap();
        let bytes =
            pupitre::access::Access::action_document(&access).expect("the mode authzen has a document").to_vec();
        String::from_utf8(bytes).unwrap()
    };
    let text = document(&loaded);
    assert!(text.contains("run.check") && text.contains("run.apply"), "{text}");
    assert!(!text.contains("key.read") && !text.contains("key.write"), "{text}");
    let with = without
        .replace("server_key_store         = false", "server_key_store         = true")
        .replace("storage {", "limits {\n  max_stored_keys = 10\n}\nstorage {");
    let text = document(&site.load(&with));
    assert!(text.contains("key.read") && text.contains("key.write"), "{text}");
    // The runner off: only the file actions.
    let off = site.text("  enabled = false", &access);
    let off = off.replace("playbooks {\n  modules = [\"ansible.builtin.debug\"]\n  lookups = []\n}\n", "");
    let text = document(&site.load(&off));
    assert!(text.contains("file.read") && !text.contains("run.check") && !text.contains("key.read"), "{text}");
}

#[test]
fn p6_26_the_command_serve_starts_the_server_and_a_sigterm_stops_it_with_the_exit_code_0() {
    let site = Site::new();
    let text = site.text(&site.node_lines(""), OPEN);
    std::fs::write(site.path("pupitre.hcl"), &text).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_pupitre"))
        .args(["serve", "--config"])
        .arg(site.path("pupitre.hcl"))
        .env_clear()
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = child.stderr.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut lines = Vec::new();
    let mut started = false;
    while !started {
        let line =
            rx.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|e| panic!("no start line ({e}): {lines:?}"));
        started = line.contains("\"server.start\"");
        lines.push(line);
    }
    // The server answers on the ops listener, then the signal handler is installed: wait a short time.
    let mut ready = false;
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", site.ops)).is_ok() {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(ready, "the ops listener answers");
    std::thread::sleep(Duration::from_millis(500));
    let kill = Command::new("kill").args(["-TERM", &child.id().to_string()]).status().unwrap();
    assert!(kill.success());
    let status = child.wait().unwrap();
    while let Ok(line) = rx.recv_timeout(Duration::from_secs(2)) {
        lines.push(line);
    }
    reader.join().unwrap();
    assert!(status.success(), "{status:?}: {lines:?}");
    let all = lines.join("\n");
    assert!(all.contains("\"runner.sandbox\""), "{all}");
    let stop = lines.iter().find(|l| l.contains("\"server.stop\"")).unwrap_or_else(|| panic!("no stop line: {all}"));
    assert!(stop.contains("SIGTERM"), "{stop}");
}
