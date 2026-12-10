// SPDX-License-Identifier: MIT OR Apache-2.0
//! The start of an instance that is not a runner node (6.15): the profile `postgres` with
//! `runner.execute = false`. The instance runs the start checks and the version probe, writes the event
//! `runner.sandbox`, and starts no runner loop. The tests need the server that `tests/ci/store-pg.sh` starts. They
//! are `ignored` in a normal run.

mod volume_support;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use pupitre::config::{CapturedEnvironment, LogLevel, load};
use pupitre::server::log::Logger;
use pupitre::server::startup::start_server;
use pupitre_store::postgres::testing::{PgTestEnv, TestDb};
use volume_support::{KEY, Server, postgres_config, write};

fn var(name: &str) -> String {
    std::env::var(format!("PUPITRE_TEST_PG_{name}")).unwrap_or_else(|_| {
        panic!("the variable PUPITRE_TEST_PG_{name} is not set: run these tests with tests/ci/store-pg.sh")
    })
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn script(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

struct Setup {
    dir: tempfile::TempDir,
    config: PathBuf,
    db: TestDb,
}

impl Setup {
    async fn new(python_output: &str, work_mode: u32) -> Setup {
        let env = PgTestEnv::require();
        let db = env.new_database().await;
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("key");
        write(&key, KEY);
        let (user, password) = (dir.path().join("user"), dir.path().join("password"));
        write(&user, &var("OWNER_USER"));
        write(&password, &var("OWNER_PASSWORD"));
        let ca = dir.path().join("ca.pem");
        std::fs::copy(var("CA_FILE"), &ca).unwrap();
        script(&dir.path().join("python"), &format!("#!/bin/sh\necho '{python_output}'\n"));
        let work = dir.path().join("work");
        std::fs::create_dir(&work).unwrap();
        std::fs::set_permissions(&work, std::fs::Permissions::from_mode(work_mode)).unwrap();
        let text = postgres_config(
            &key,
            &Server {
                host: &db.env.host,
                port: db.env.port,
                database: &db.name,
                user_file: &user,
                password_file: &password,
                tls: Some((&ca, &db.env.server_name)),
            },
        )
        .replace("127.0.0.1:18080", &format!("127.0.0.1:{}", free_port()))
        .replace("127.0.0.1:19090", &format!("127.0.0.1:{}", free_port()))
        .replace(
            "runner {\n  enabled = false\n}",
            &format!(
                "runner {{\n  enabled                  = true\n  execute                  = false\n  allow_apply_in_open_mode = true\n  max_hosts                = 100\n  work_dir                 = \"{work}\"\n  ansible_python           = \"{python}\"\n  path                     = \"/usr/bin:/bin\"\n  run_timeout              = \"2h\"\n  sandbox                  = \"none\"\n  cgroup                   = \"none\"\n  collections_paths        = []\n  key_types                = [\"ed25519\"]\n  key_require_passphrase   = true\n  key_min_kdf_rounds       = 100\n  server_key_store         = false\n  browser_key_store        = true\n  stored_key_max_age       = \"720h\"\n}}\nplaybooks {{\n  modules = [\"ansible.builtin.debug\"]\n  lookups = []\n}}\n",
                work = work.display(),
                python = dir.path().join("python").display(),
            ),
        );
        let config = dir.path().join("pupitre.hcl");
        write(&config, &text);
        Setup { dir, config, db }
    }

    fn load(&self) -> pupitre::config::LoadedConfig {
        load(&self.config, &CapturedEnvironment::from_pairs(std::iter::empty::<(String, String)>()))
            .unwrap_or_else(|e| panic!("{e:?}"))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p6_15_an_instance_with_execute_false_checks_itself_and_starts_no_runner_loop() {
    let setup = Setup::new("2.19.4", 0o700).await;
    let (log, mem) = Logger::memory(LogLevel::Debug);
    let running = start_server(&setup.load(), log).await.unwrap_or_else(|e| panic!("{e}"));
    let sandbox = mem.events("runner.sandbox");
    assert_eq!(sandbox.len(), 1);
    let m = sandbox[0].as_object().unwrap();
    assert_eq!(m["mode"].as_str(), Some("none"));
    assert_eq!(m["abi"].as_str(), Some("0"));
    assert!(running.state.run_env().is_some(), "the keys of the runner are set");
    assert_eq!(running.state.ansible_version.as_deref(), Some("2.19.4"));
    assert!(running.state.take_runner().is_none(), "no runner loop on an instance with execute = false");
    assert!(setup.dir.path().join("work/runs").is_dir(), "the start checks made the folder of the runs");
    // No runner node holds the lease: the seal key is not available (5.24).
    let key = volume_support_get(&running, "/api/seal-key").await;
    assert_eq!(key.0, 503, "{}", key.1);
    // The readiness has no check of the lease, as the instance is no runner node (5.27).
    assert_eq!(volume_support_ops(&running, "/readyz").await, 200);
    running.stop("test").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p6_15_an_instance_with_execute_false_stops_the_start_for_an_old_ansible_core() {
    let setup = Setup::new("2.18.1", 0o700).await;
    let (log, mem) = Logger::memory(LogLevel::Debug);
    let error = start_server(&setup.load(), log).await.expect_err("the start must fail").to_string();
    assert!(error.contains("runner.ansible_python") && error.contains("2.18.1"), "{error}");
    assert!(mem.events("runner.sandbox").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p6_15_an_instance_with_execute_false_stops_the_start_for_a_work_folder_that_others_write() {
    let setup = Setup::new("2.19.4", 0o777).await;
    let (log, mem) = Logger::memory(LogLevel::Debug);
    let error = start_server(&setup.load(), log).await.expect_err("the start must fail").to_string();
    assert!(error.contains("runner.work_dir"), "{error}");
    assert!(mem.events("runner.sandbox").is_empty());
}

async fn http_get(addr: std::net::SocketAddr, path: &str) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let request = format!("GET {path} HTTP/1.1\r\nHost: pupitre.example.test\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    stream.read_to_end(&mut out).await.unwrap();
    let text = String::from_utf8_lossy(&out).into_owned();
    let status = text.split(' ').nth(1).unwrap().parse().unwrap();
    (status, text)
}

async fn volume_support_get(running: &pupitre::server::Running, path: &str) -> (u16, String) {
    http_get(running.listen_addr, path).await
}

async fn volume_support_ops(running: &pupitre::server::Running, path: &str) -> u16 {
    http_get(running.ops_addr, path).await.0
}

/// 2.24, "at start": with `runner.server_key_store = true`, the start lists the stored keys with the real policy.
/// The list deletes a key that is older than `runner.stored_key_max_age`, before any route is called.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_24_a_stored_key_older_than_the_maximum_age_is_deleted_at_the_start_of_the_server() {
    use std::time::Duration;

    use pupitre_core::folder::model::StoredKeyName;
    use pupitre_core::run::KeyType;
    use pupitre_store::postgres::PgRunStore;
    use pupitre_store::store::RunStore;
    use pupitre_store::types::{KeyPolicy, NewStoredKey};

    let setup = Setup::new("2.19.4", 0o700).await;
    {
        let mut secret = [0u8; 32];
        for (byte, pair) in secret.iter_mut().zip(KEY.as_bytes().chunks(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
        }
        let runs = PgRunStore::open(&setup.db.settings(&secret)).await.unwrap();
        let policy = KeyPolicy { max_stored: 10, max_age: Duration::from_secs(3600) };
        for name in ["old", "young"] {
            let key = NewStoredKey {
                name: StoredKeyName::parse(name).unwrap(),
                key_type: KeyType::Ed25519,
                fingerprint: format!("SHA256:{name}"),
                public_key: format!("ssh-ed25519 AAAA{name}"),
                blob: vec![1, 2, 3],
            };
            runs.put_key(&key, &policy).await.unwrap();
        }
    }
    let admin = setup.db.admin_session().await;
    admin
        .batch_execute("UPDATE stored_keys SET created_at = now() - interval '2 hours' WHERE name = 'old'")
        .await
        .unwrap();
    let text = std::fs::read_to_string(&setup.config)
        .unwrap()
        .replace("server_key_store         = false", "server_key_store         = true")
        .replace("stored_key_max_age       = \"720h\"", "stored_key_max_age       = \"1h\"")
        .replace("storage {", "limits {\n  max_stored_keys = 10\n}\nstorage {");
    write(&setup.config, &text);
    let names = || async {
        let rows = admin.query("SELECT name FROM stored_keys ORDER BY name", &[]).await.unwrap();
        rows.iter().map(|r| r.get::<_, String>(0)).collect::<Vec<_>>()
    };
    assert_eq!(names().await, ["old", "young"]);
    let (log, _mem) = Logger::memory(LogLevel::Debug);
    let running = start_server(&setup.load(), log).await.unwrap_or_else(|e| panic!("{e}"));
    // No route was called: the start made the delete.
    assert_eq!(names().await, ["young"]);
    running.stop("test").await;
}
