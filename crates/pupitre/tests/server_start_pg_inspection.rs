// SPDX-License-Identifier: MIT OR Apache-2.0
//! 7.13 (6.15): an instance with `runner.enabled = true` and `runner.execute = false` forbids the inspection of its memory
//! by a process of the same user before its first check. The profile `postgres` is the only one with such an instance.
//! The test is alone in its binary, because the flag stays on the whole test process. It needs the server that
//! `tests/ci/store-pg.sh` starts, and it is `ignored` in a normal run.

mod volume_support;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use pupitre::config::{CapturedEnvironment, LogLevel, load};
use pupitre::server::log::Logger;
use pupitre::server::startup::start_server;
use pupitre_store::postgres::testing::{PgTestEnv, TestDb};
use volume_support::{KEY, Server, postgres_config, write};

fn child_reads_my_environment() -> bool {
    let path = format!("/proc/{}/environ", std::process::id());
    let out = std::process::Command::new("/bin/cat").arg(path).output().expect("start /bin/cat");
    out.status.success() && !out.stdout.is_empty()
}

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
    /// The folder and the database stay until the test ends.
    _dir: tempfile::TempDir,
    config: PathBuf,
    _db: TestDb,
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
        Setup { _dir: dir, config, _db: db }
    }

    fn load(&self) -> pupitre::config::LoadedConfig {
        load(&self.config, &CapturedEnvironment::from_pairs(std::iter::empty::<(String, String)>()))
            .unwrap_or_else(|e| panic!("{e:?}"))
    }
}

/// Before the fix of the start (the call came after the checks), a start that failed a check kept a process that a
/// child of the same user could read. The test of `server_start_inspection` covers the instance with `execute = true`.
/// Here the work folder is writable by others, so the first check of the instance fails.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p7_13_an_instance_with_execute_false_forbids_the_inspection_before_its_checks() {
    assert!(child_reads_my_environment(), "before the start, a child of the same user reads the environment");
    let setup = Setup::new("2.19.4", 0o777).await;
    let (log, mem) = Logger::memory(LogLevel::Debug);
    let error = start_server(&setup.load(), log).await.expect_err("the start must fail").to_string();
    assert!(error.contains("runner.work_dir"), "a check of the instance failed: {error}");
    assert!(mem.events("runner.sandbox").is_empty());
    assert!(!child_reads_my_environment(), "after the failed start, a child cannot read the environment");
}
