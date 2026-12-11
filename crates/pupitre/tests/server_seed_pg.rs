// SPDX-License-Identifier: MIT OR Apache-2.0
//! The seed of `serve` and the read-only store against a PostgreSQL server (2.29, 2.31, 2.32, 6.15, 6.30). The tests
//! start the server in the process and read the log events and the store. They need the server that
//! `tests/ci/store-pg.sh` starts: the variables `PUPITRE_TEST_PG_*` name it. They are `ignored` in a normal run.

mod volume_support;

use std::path::{Path, PathBuf};

use pupitre::config::{CapturedEnvironment, LoadedConfig, LogLevel, load};
use pupitre::server::Running;
use pupitre::server::log::{Logger, MemoryLog};
use pupitre::server::startup::start_server;
use pupitre_core::folder::model::RelPath;
use pupitre_core::json::Json;
use pupitre_store::FileStore;
use pupitre_store::postgres::testing::{PgTestEnv, TestDb};
use pupitre_store::types::{Precondition, VersionKind};
use volume_support::{
    HOSTS, KEY, Server, postgres_config, put, read_only, run, stderr, transfer, with_limits, with_seed_path, write,
};

fn var(name: &str) -> String {
    std::env::var(format!("PUPITRE_TEST_PG_{name}")).unwrap_or_else(|_| {
        panic!("the variable PUPITRE_TEST_PG_{name} is not set: run these tests with tests/ci/store-pg.sh")
    })
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// One database and the files of the configuration.
struct Setup {
    dir: tempfile::TempDir,
    text: String,
    _db: TestDb,
}

impl Setup {
    async fn new() -> Setup {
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
        );
        Setup { dir, text, _db: db }
    }

    fn folder(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    /// The file `pupitre-<name>.hcl` for the text, with free ports.
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let text = text
            .replace("127.0.0.1:18080", &format!("127.0.0.1:{}", free_port()))
            .replace("127.0.0.1:19090", &format!("127.0.0.1:{}", free_port()));
        let path = self.dir.path().join(format!("pupitre-{name}.hcl"));
        write(&path, &text);
        path
    }

    fn load(&self, text: &str) -> LoadedConfig {
        let path = self.file("load", text);
        load(&path, &CapturedEnvironment::from_pairs(std::iter::empty::<(String, String)>()))
            .unwrap_or_else(|e| panic!("{e:?}"))
    }

    fn seeded(&self, seed: &Path) -> LoadedConfig {
        self.load(&with_seed_path(&self.text, seed))
    }

    async fn start(&self, loaded: &LoadedConfig) -> Result<(Running, MemoryLog), String> {
        let (log, mem) = Logger::memory(LogLevel::Debug);
        start_server(loaded, log).await.map(|r| (r, mem)).map_err(|e| e.to_string())
    }
}

fn rel(text: &str) -> RelPath {
    RelPath::parse(text, 12).unwrap()
}

fn number(event: &Json, key: &str) -> u64 {
    event.as_object().unwrap()[key].as_u64().unwrap_or_else(|| panic!("{key}"))
}

fn seed_event(mem: &MemoryLog) -> Json {
    let events = mem.events("store.seed.done");
    assert_eq!(events.len(), 1, "{}", mem.text());
    events.into_iter().next().unwrap()
}

/// A seed folder of three files, with the names that the seed ignores.
fn seed_folder(root: &Path) {
    put(root, "inventories/lab/hosts.yml", HOSTS);
    put(root, "inventories/lab/group_vars/all.yml", "x: 1\n");
    put(root, "playbooks/site.yml", "- hosts: all\n  tasks: []\n");
    put(root, ".git/config", "x");
    put(root, ".history/playbooks/site.yml/0000000001.bin", "x");
    put(root, "excluded/ignored.yml", "x: 1\n");
}

const PATHS: [&str; 3] = ["inventories/lab/group_vars/all.yml", "inventories/lab/hosts.yml", "playbooks/site.yml"];

/// 2.29, 2.31: the first start seeds each file with the version 1 of the kind `create`. The event holds the path, the
/// counts and the time. The second start counts the files `unchanged` and writes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_the_first_start_creates_the_files_and_the_second_start_changes_nothing() {
    let setup = Setup::new().await;
    let seed = setup.folder("seed");
    seed_folder(&seed);
    let loaded = setup.seeded(&seed);
    let (running, mem) = setup.start(&loaded).await.unwrap_or_else(|e| panic!("{e}"));
    let event = seed_event(&mem);
    let m = event.as_object().unwrap();
    assert_eq!(m["path"].as_str(), Some(seed.to_str().unwrap()));
    assert_eq!(["files", "created", "unchanged", "kept", "deleted"].map(|k| number(&event, k)), [3, 3, 0, 0, 0]);
    assert_eq!(m["kept_paths"].as_array().unwrap().len(), 0);
    assert!(m.contains_key("duration_ms"));
    let mut revisions = Vec::new();
    for path in PATHS {
        let history = running.state.files.history(&rel(path)).await.unwrap();
        assert_eq!(history.len(), 1, "{path}");
        assert_eq!((history[0].version, history[0].kind), (1, VersionKind::Create), "{path}");
        revisions.push(history[0].saved_at);
    }
    assert!(running.state.files.get(&rel("excluded/ignored.yml")).await.is_err());
    running.stop("test").await;
    // The second start.
    let (running, mem) = setup.start(&loaded).await.unwrap_or_else(|e| panic!("{e}"));
    let event = seed_event(&mem);
    assert_eq!(["files", "created", "unchanged", "kept", "deleted"].map(|k| number(&event, k)), [3, 0, 3, 0, 0]);
    for (path, saved) in PATHS.iter().zip(&revisions) {
        let history = running.state.files.history(&rel(path)).await.unwrap();
        assert_eq!(history.len(), 1, "{path}");
        assert_eq!(history[0].saved_at, *saved, "{path}");
    }
    running.stop("test").await;
}

/// 2.29: a file that a person edited is `kept`. The event lists its path, and the bytes and the head version stay.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_an_edited_file_is_kept() {
    let setup = Setup::new().await;
    let seed = setup.folder("seed");
    seed_folder(&seed);
    let loaded = setup.seeded(&seed);
    let (running, _) = setup.start(&loaded).await.unwrap_or_else(|e| panic!("{e}"));
    let path = rel("playbooks/site.yml");
    let stored = running.state.files.get(&path).await.unwrap();
    running.state.files.put(&path, b"- hosts: web\n  tasks: []\n", &Precondition::Etag(stored.etag)).await.unwrap();
    running.stop("test").await;
    let (running, mem) = setup.start(&loaded).await.unwrap_or_else(|e| panic!("{e}"));
    let event = seed_event(&mem);
    assert_eq!(["files", "created", "unchanged", "kept", "deleted"].map(|k| number(&event, k)), [3, 0, 2, 1, 0]);
    let kept: Vec<&str> =
        event.as_object().unwrap()["kept_paths"].as_array().unwrap().iter().filter_map(Json::as_str).collect();
    assert_eq!(kept, ["playbooks/site.yml"]);
    assert_eq!(running.state.files.get(&path).await.unwrap().bytes, b"- hosts: web\n  tasks: []\n");
    assert_eq!(running.state.files.history(&path).await.unwrap().len(), 2);
    running.stop("test").await;
}

/// 2.29, 6.27: a path that `import-volume` deleted is not created again. `deleted` counts it, and the head version
/// stays `delete`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_a_deleted_path_is_not_created_again() {
    let setup = Setup::new().await;
    let seed = setup.folder("seed");
    seed_folder(&seed);
    let loaded = setup.seeded(&seed);
    let (running, _) = setup.start(&loaded).await.unwrap_or_else(|e| panic!("{e}"));
    running.stop("test").await;
    // An import of a folder with one file deletes the two others.
    let only = setup.folder("only");
    put(&only, "playbooks/site.yml", "- hosts: all\n  tasks: []\n");
    let config = setup.file("import", &setup.text);
    let output = transfer("import-volume", &config, &only);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let (running, mem) = setup.start(&loaded).await.unwrap_or_else(|e| panic!("{e}"));
    let event = seed_event(&mem);
    assert_eq!(["files", "created", "unchanged", "kept", "deleted"].map(|k| number(&event, k)), [3, 0, 1, 0, 2]);
    for path in ["inventories/lab/hosts.yml", "inventories/lab/group_vars/all.yml"] {
        let history = running.state.files.history(&rel(path)).await.unwrap();
        assert_eq!(history.last().unwrap().kind, VersionKind::Delete, "{path}");
        assert!(running.state.files.get(&rel(path)).await.is_err(), "{path}");
    }
    running.stop("test").await;
}

/// 2.29: two instances that start together on an empty store both start. Each path has one version, and the sum of
/// `created` is the count of files.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_two_instances_at_the_same_time_create_each_path_one_time() {
    let setup = Setup::new().await;
    let seed = setup.folder("seed");
    seed_folder(&seed);
    let (one, two) = (setup.seeded(&seed), setup.seeded(&seed));
    let (a, b) = tokio::join!(setup.start(&one), setup.start(&two));
    let ((ra, ma), (rb, mb)) = (a.unwrap_or_else(|e| panic!("{e}")), b.unwrap_or_else(|e| panic!("{e}")));
    let (ea, eb) = (seed_event(&ma), seed_event(&mb));
    assert_eq!(number(&ea, "created") + number(&eb, "created"), 3);
    assert_eq!(number(&ea, "files"), 3);
    assert_eq!(number(&eb, "files"), 3);
    assert_eq!(number(&ea, "unchanged") + number(&eb, "unchanged"), 3);
    for path in PATHS {
        assert_eq!(ra.state.files.history(&rel(path)).await.unwrap().len(), 1, "{path}");
    }
    ra.stop("test").await;
    rb.stop("test").await;
}

/// 2.29, 2.30: the files to create must fit in the limits of the store. The seed stops before it writes a file, and the
/// message names the key, the limit and the folder. A folder above a limit stops the start before the store opens.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_the_files_to_create_must_fit_in_the_limits_of_the_store() {
    let setup = Setup::new().await;
    // The store holds two files.
    let first = setup.folder("first");
    put(&first, "inventories/lab/hosts.yml", HOSTS);
    put(&first, "playbooks/a.yml", "- hosts: all\n  tasks: []\n");
    let (running, _) = setup.start(&setup.seeded(&first)).await.unwrap_or_else(|e| panic!("{e}"));
    running.stop("test").await;
    // A folder of two new files: 2 + 2 is above the limit 3.
    let second = setup.folder("second");
    put(&second, "playbooks/b.yml", "- hosts: all\n  tasks: []\n");
    put(&second, "playbooks/c.yml", "- hosts: all\n  tasks: []\n");
    let text = with_limits(&with_seed_path(&setup.text, &second), &[("max_volume_files", 3)]);
    let error = setup.start(&setup.load(&text)).await.expect_err("the start stops");
    assert!(error.starts_with("storage.postgres.seed_path: "), "{error}");
    assert!(error.contains("limits.max_volume_files"), "{error}");
    assert!(error.contains(&format!("(path \"{}\")", second.display())), "{error}");
    // The seed wrote no file.
    let (running, _) = setup.start(&setup.load(&setup.text)).await.unwrap_or_else(|e| panic!("{e}"));
    assert!(running.state.files.get(&rel("playbooks/b.yml")).await.is_err());
    assert!(running.state.files.get(&rel("playbooks/c.yml")).await.is_err());
    running.stop("test").await;
    // A store above a limit and a folder with no new file: the seed counts `unchanged`.
    let one = setup.folder("one");
    put(&one, "inventories/lab/hosts.yml", HOSTS);
    let text = with_limits(&with_seed_path(&setup.text, &one), &[("max_volume_files", 1)]);
    let (running, mem) = setup.start(&setup.load(&text)).await.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(number(&seed_event(&mem), "unchanged"), 1);
    running.stop("test").await;
}

/// 2.29: more `kept` files than the bound of `kept_paths`: `kept` holds the full count.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_kept_paths_has_at_most_50_paths() {
    let setup = Setup::new().await;
    let seed = setup.folder("seed");
    put(&seed, "inventories/lab/hosts.yml", HOSTS);
    for n in 0..55 {
        put(&seed, &format!("files/f{n:02}.txt"), &format!("seed {n}\n"));
    }
    let loaded = setup.seeded(&seed);
    let (running, _) = setup.start(&loaded).await.unwrap_or_else(|e| panic!("{e}"));
    for n in 0..55 {
        let path = rel(&format!("files/f{n:02}.txt"));
        let stored = running.state.files.get(&path).await.unwrap();
        running.state.files.put(&path, b"edited\n", &Precondition::Etag(stored.etag)).await.unwrap();
    }
    running.stop("test").await;
    let (running, mem) = setup.start(&loaded).await.unwrap_or_else(|e| panic!("{e}"));
    let event = seed_event(&mem);
    assert_eq!(number(&event, "kept"), 55);
    let kept = event.as_object().unwrap()["kept_paths"].as_array().unwrap();
    assert_eq!(kept.len(), 50);
    assert_eq!(kept[0].as_str(), Some("files/f00.txt"));
    running.stop("test").await;
}

/// 2.32, 6.15: a read-only store with no file stops the start. A read-only store with files starts, and the table
/// `files` and the table `file_versions` do not change.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_32_a_read_only_store_needs_a_file_and_writes_none() {
    let setup = Setup::new().await;
    let read_only_text = read_only(&setup.text);
    let error = setup.start(&setup.load(&read_only_text)).await.expect_err("the start stops");
    assert_eq!(error, "storage.postgres is a read-only store and holds no file");
    // Fill the store with the seed, then start read-only.
    let seed = setup.folder("seed");
    seed_folder(&seed);
    let (running, _) = setup.start(&setup.seeded(&seed)).await.unwrap_or_else(|e| panic!("{e}"));
    let before: Vec<_> = {
        let mut v = Vec::new();
        for path in PATHS {
            v.push(running.state.files.history(&rel(path)).await.unwrap());
        }
        v
    };
    running.stop("test").await;
    let (running, mem) = setup.start(&setup.load(&read_only_text)).await.unwrap_or_else(|e| panic!("{e}"));
    assert!(mem.events("store.seed.done").is_empty());
    for (path, history) in PATHS.iter().zip(&before) {
        assert_eq!(&running.state.files.history(&rel(path)).await.unwrap(), history, "{path}");
    }
    running.stop("test").await;
    // The import refuses the read-only store, and the export accepts it.
    let config = setup.file("read-only", &read_only_text);
    let only = setup.folder("only");
    put(&only, "playbooks/site.yml", "- hosts: all\n  tasks: []\n");
    let output = transfer("import-volume", &config, &only);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr(&output),
        "storage.read_only: expected false for a command that writes to the store, found true\n"
    );
    let target = setup.dir.path().join("target");
    let output = transfer("export-volume", &config, &target);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(target.join("playbooks/site.yml").is_file());
    let output = run(&["check-config", "--config", &config.display().to_string()]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

/// 2.32: a read-only store whose files were all deleted holds no live file. The start stops as for an empty store.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_32_a_read_only_store_whose_files_were_all_deleted_stops_the_start() {
    let setup = Setup::new().await;
    let seed = setup.folder("seed");
    seed_folder(&seed);
    let (running, _) = setup.start(&setup.seeded(&seed)).await.unwrap_or_else(|e| panic!("{e}"));
    running.stop("test").await;
    let read_only_text = read_only(&setup.text);
    // The store holds files: the read-only start works.
    let (running, _) = setup.start(&setup.load(&read_only_text)).await.unwrap_or_else(|e| panic!("{e}"));
    running.stop("test").await;
    // The import of an empty folder deletes each file and keeps each row.
    let config = setup.file("writable", &setup.text);
    let empty = setup.folder("empty");
    let output = transfer("import-volume", &config, &empty);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let error = setup.start(&setup.load(&read_only_text)).await.expect_err("the start stops");
    assert_eq!(error, "storage.postgres is a read-only store and holds no file");
}
