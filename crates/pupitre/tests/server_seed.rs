// SPDX-License-Identifier: MIT OR Apache-2.0
//! The start order of `serve` for the seed and the read-only store (2.29, 2.32, 6.15): the cases that need no
//! PostgreSQL server. The port of the database is closed, so a start that reaches the database fails there, and a
//! start that stops on the folder first never opens a connection.

mod volume_support;

use std::path::{Path, PathBuf};

use pupitre::config::{CapturedEnvironment, LoadedConfig, LogLevel, load};
use pupitre::server::log::Logger;
use pupitre::server::startup::start_server;
use volume_support::{HOSTS, KEY, Server, postgres_config, put, read_only, sqlite_config, with_seed_path, write};

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// Make the file at `config` load, with free ports in place of the fixed ports of the helper.
fn loaded(config: &Path, text: &str) -> LoadedConfig {
    let text = text
        .replace("127.0.0.1:18080", &format!("127.0.0.1:{}", free_port()))
        .replace("127.0.0.1:19090", &format!("127.0.0.1:{}", free_port()));
    write(config, &text);
    load(config, &CapturedEnvironment::from_pairs(std::iter::empty::<(String, String)>()))
        .unwrap_or_else(|e| panic!("{e:?}"))
}

/// A configuration of the profile `postgres` with a closed port and the given seed folder.
fn postgres_loaded(dir: &Path, seed: &Path) -> LoadedConfig {
    let key = dir.join("key");
    write(&key, KEY);
    let (user, password) = (dir.join("user"), dir.join("password"));
    write(&user, "pupitre");
    write(&password, "secret");
    let text = with_seed_path(
        &postgres_config(
            &key,
            &Server {
                host: "127.0.0.1",
                port: 1,
                database: "pupitre",
                user_file: &user,
                password_file: &password,
                tls: None,
            },
        ),
        seed,
    );
    loaded(&dir.join("pupitre.hcl"), &text)
}

fn volume_loaded(dir: &Path, files: &Path, read_only_store: bool) -> LoadedConfig {
    let key = dir.join("key");
    write(&key, KEY);
    let text = sqlite_config(&key, files, &dir.join("state.db"));
    loaded(&dir.join("pupitre.hcl"), &if read_only_store { read_only(&text) } else { text })
}

/// A case of the stop table: the name, the change of the folder and the text that the message holds.
type Case = (&'static str, Box<dyn Fn(&Path)>, &'static str);

async fn start(loaded: &LoadedConfig) -> Result<pupitre::server::Running, String> {
    let (log, _) = Logger::memory(LogLevel::Debug);
    start_server(loaded, log).await.map_err(|e| e.to_string())
}

fn good_seed(root: &Path) {
    put(root, "inventories/lab/hosts.yml", HOSTS);
}

/// 2.29, 6.15: the seed folder is read and checked before any store opens. A bad folder with a closed database port
/// stops the start with the message of the folder, and the message has no word of the database.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p2_29_a_bad_seed_folder_stops_the_start_before_any_connection() {
    let dir = tempfile::tempdir().unwrap();
    let absent = dir.path().join("absent");
    let error = start(&postgres_loaded(dir.path(), &absent)).await.expect_err("the start fails");
    assert_eq!(
        error,
        format!("storage.postgres.seed_path: expected a folder, found nothing (path \"{}\")", absent.display())
    );
    // A folder that breaks a rule: the same, with the path of the file.
    let bad = dir.path().join("bad");
    good_seed(&bad);
    put(&bad, "a b.yml", "a: 1\n");
    let error = start(&postgres_loaded(dir.path(), &bad)).await.expect_err("the start fails");
    assert!(error.starts_with("storage.postgres.seed_path: the name breaks the rule of 2.1 (F4) (path \"a b.yml\")"));
    assert!(!error.contains("storage.postgres:"), "{error}");
}

/// 2.29, 6.15: a good folder lets the start go on to the stores. The closed port then stops the start with a message of
/// the database: it proves that the folder came first and passed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p2_29_a_good_seed_folder_goes_on_to_the_database() {
    let dir = tempfile::tempdir().unwrap();
    let seed = dir.path().join("seed");
    good_seed(&seed);
    let error = start(&postgres_loaded(dir.path(), &seed)).await.expect_err("the start fails");
    assert!(error.starts_with("storage.postgres: "), "{error}");
}

/// 2.29: each stop of the folder gives the message of the key, with the path as a JSON string.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p2_29_each_stop_of_the_folder_names_the_key_and_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside");
    write(&outside, "x");
    let cases: Vec<Case> = vec![
        (
            "no regular file",
            Box::new(|r| std::fs::create_dir_all(r.join("inventories")).unwrap()),
            "at least one regular file",
        ),
        (
            "a link",
            Box::new({
                let outside = outside.clone();
                move |r| {
                    good_seed(r);
                    std::os::unix::fs::symlink(&outside, r.join("l.yml")).unwrap();
                }
            }),
            "(path \"l.yml\")",
        ),
        (
            "a link count",
            Box::new(|r| {
                good_seed(r);
                std::fs::hard_link(r.join("inventories/lab/hosts.yml"), r.join("copy.yml")).unwrap();
            }),
            "2 links",
        ),
        (
            "a mode",
            Box::new(|r| {
                good_seed(r);
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(r.join("inventories"), std::fs::Permissions::from_mode(0o775)).unwrap();
            }),
            "the mode 0775",
        ),
        (
            "a name with a line end",
            Box::new(|r| {
                good_seed(r);
                write(&r.join("a\nb.yml"), "a: 1\n");
            }),
            "(path \"a\\nb.yml\")",
        ),
    ];
    for (what, make, expect) in cases {
        let seed = tempfile::tempdir_in(dir.path()).unwrap();
        make(seed.path());
        let error = start(&postgres_loaded(dir.path(), seed.path())).await.expect_err(what);
        assert!(error.starts_with("storage.postgres.seed_path: "), "{what}: {error}");
        assert!(error.contains(expect), "{what}: {error}");
        assert_eq!(error.lines().count(), 1, "{what}: {error}");
    }
}

/// 2.32, 6.15: a read-only volume with no file of the model stops the start. A folder only, and a name with a dot,
/// are no file.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p2_32_an_empty_read_only_volume_stops_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let files = dir.path().join("files");
    std::fs::create_dir_all(files.join("inventories")).unwrap();
    std::fs::create_dir_all(files.join("playbooks")).unwrap();
    put(&files, ".git/config", "x");
    let error = start(&volume_loaded(dir.path(), &files, true)).await.expect_err("the start fails");
    assert_eq!(error, "storage.volume \"web\" is a read-only store and holds no file");
}

/// 2.32, 2.16: a read-only volume that holds a file starts. The start writes nothing into the folder: no probe file, no
/// `.history/`, and no removal of a leftover temporary file.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p2_32_a_read_only_volume_starts_and_writes_nothing_into_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let files: PathBuf = dir.path().join("files");
    put(&files, "inventories/lab/hosts.yml", HOSTS);
    std::fs::create_dir_all(files.join("playbooks")).unwrap();
    put(&files, ".0123456789abcdef.tmp", "leftover");
    let before = listing(&files);
    let running = start(&volume_loaded(dir.path(), &files, true)).await.unwrap_or_else(|e| panic!("{e}"));
    running.stop("test").await;
    assert_eq!(listing(&files), before);
    assert!(!files.join(".history").exists());
    assert!(files.join(".0123456789abcdef.tmp").exists(), "a read-only store removes no leftover file");
}

/// 2.16: a writable volume removes the leftover temporary file and leaves no probe file.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p2_16_a_writable_volume_removes_the_leftover_file_and_leaves_no_probe() {
    let dir = tempfile::tempdir().unwrap();
    let files: PathBuf = dir.path().join("files");
    put(&files, "inventories/lab/hosts.yml", HOSTS);
    std::fs::create_dir_all(files.join("playbooks")).unwrap();
    put(&files, ".0123456789abcdef.tmp", "leftover");
    let running = start(&volume_loaded(dir.path(), &files, false)).await.unwrap_or_else(|e| panic!("{e}"));
    running.stop("test").await;
    assert!(!files.join(".0123456789abcdef.tmp").exists());
    let hidden: Vec<String> = std::fs::read_dir(&files)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with('.') && n.ends_with(".tmp"))
        .collect();
    assert!(hidden.is_empty(), "{hidden:?}");
}

fn listing(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            out.push(entry.path().display().to_string());
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out.sort();
    out
}
