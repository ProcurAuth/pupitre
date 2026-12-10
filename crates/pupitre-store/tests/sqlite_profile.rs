// SPDX-License-Identifier: MIT OR Apache-2.0
//! The profile rules of the SQLite store (2.18, 2.22, 2.23, 2.26, 2.27, 2.28, 4.5, 4.6): the file, the open, the
//! limits, the vacuum, the rows that are not their record, the lists and the caches.
#![cfg(feature = "conformance")]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use pupitre_core::folder::model::HostName;
use pupitre_core::run::RunStatus;
use pupitre_store::conformance::harness::{holds, local_host, run_id, run_record, run_record_in, ssh_host};
use pupitre_store::mac::SecretKey;
use pupitre_store::sqlite::{APPLICATION_ID, STORE_SCHEMA, SqliteRunStore, SqliteSettings};
use pupitre_store::store::RunStore;
use pupitre_store::types::{Holds, RunFilter, StoreError};
use rusqlite::Connection;

const KEY: [u8; 32] = [0x11; 32];
const BIG: u64 = 1 << 40;

fn settings(path: &Path, max_bytes: u64, key: [u8; 32]) -> SqliteSettings {
    SqliteSettings { path: path.to_path_buf(), max_bytes, secret_key: SecretKey::from_bytes(key) }
}

fn open(path: &Path) -> SqliteRunStore {
    SqliteRunStore::open(&settings(path, BIG, KEY)).expect("the store opens")
}

fn new_dir() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().join("state.sqlite");
    (dir, path)
}

fn plain(hosts: &[&str]) -> Holds {
    holds(false, hosts.iter().map(|h| local_host(h)).collect(), 100)
}

fn outside(path: &Path) -> Connection {
    Connection::open(path).expect("an outside connection")
}

fn pragma_i64(conn: &Connection, name: &str) -> i64 {
    conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get(0)).expect("a pragma")
}

#[test]
fn p2_18_a_new_file_has_the_mode_0600_and_the_pragmas_of_the_profile() {
    let (_dir, path) = new_dir();
    let _store = open(&path);
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let conn = outside(&path);
    let journal: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
    assert_eq!(journal, "wal");
    assert_eq!(pragma_i64(&conn, "auto_vacuum"), 2, "incremental");
    assert_eq!(pragma_i64(&conn, "application_id"), i64::from(APPLICATION_ID));
    assert_eq!(APPLICATION_ID.to_be_bytes(), *b"PUPI");
    assert_eq!(pragma_i64(&conn, "user_version"), i64::from(STORE_SCHEMA));
    assert_eq!(STORE_SCHEMA, 3);
    // The log and the shared memory file of WAL take the mode of the file.
    for suffix in ["-wal", "-shm"] {
        let mut name = path.clone().into_os_string();
        name.push(suffix);
        if let Ok(meta) = std::fs::metadata(&name) {
            assert_eq!(meta.permissions().mode() & 0o777, 0o600, "{suffix}");
        }
    }
}

#[test]
fn p2_18_all_tables_are_strict_and_the_tables_of_the_specification_exist() {
    let (_dir, path) = new_dir();
    let _store = open(&path);
    let conn = outside(&path);
    let lax: i64 = conn
        .query_row(
            "SELECT count(*) FROM pragma_table_list WHERE schema = 'main' AND strict = 0 AND name NOT LIKE 'sqlite_%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(lax, 0);
    for table in [
        "pupitre_meta",
        "runs",
        "run_hosts",
        "run_manifests",
        "run_output",
        "run_events",
        "outlines",
        "run_plans",
        "stored_keys",
    ] {
        let n: i64 = conn
            .query_row("SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name = ?1", [table], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1, "{table}");
    }
    let trigger: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type = 'trigger' AND name = 'runs_status_guard'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(trigger, 1);
    // No table for a lock, a sealed input or a sign request.
    let tables: i64 = conn.query_row("SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND (name LIKE '%lock%' OR name LIKE '%input%' OR name LIKE '%sign%' OR name LIKE '%lease%')", [], |r| r.get(0)).unwrap();
    assert_eq!(tables, 0);
}

#[test]
fn p2_18_a_file_with_another_mode_stops_the_open() {
    let (_dir, path) = new_dir();
    drop(open(&path));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let error = SqliteRunStore::open(&settings(&path, BIG, KEY)).expect_err("mode 0644");
    let text = error.to_string();
    assert!(text.contains("storage.sqlite.path") && text.contains("0600") && text.contains("0644"), "{text}");
}

#[test]
fn p2_18_a_missing_folder_stops_the_open() {
    let (dir, _) = new_dir();
    let path = dir.path().join("absent").join("state.sqlite");
    let text = SqliteRunStore::open(&settings(&path, BIG, KEY)).expect_err("no folder").to_string();
    assert!(text.contains("storage.sqlite.path") && text.contains("folder"), "{text}");
}

#[test]
fn p2_28_an_empty_file_gets_the_base_schema_and_the_key_check() {
    let (_dir, path) = new_dir();
    std::fs::File::create(&path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let _store = open(&path);
    let conn = outside(&path);
    let (schema, check): (i64, String) = conn
        .query_row("SELECT store_schema, key_check FROM pupitre_meta WHERE singleton = 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(schema, 3);
    assert_eq!(check.len(), 64);
    assert!(check.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
}

#[test]
fn p2_28_an_earlier_and_a_later_schema_stop_the_open_with_their_messages() {
    let (_dir, path) = new_dir();
    drop(open(&path));
    outside(&path).execute_batch("PRAGMA user_version = 2").unwrap();
    let error = SqliteRunStore::open(&settings(&path, BIG, KEY)).expect_err("earlier");
    assert_eq!(error, StoreError::SchemaOlder { found: 2, expected: 3 });
    assert!(error.to_string().contains("make a new store"), "{error}");
    outside(&path).execute_batch("PRAGMA user_version = 9").unwrap();
    let error = SqliteRunStore::open(&settings(&path, BIG, KEY)).expect_err("later");
    assert_eq!(error, StoreError::SchemaNewer { found: 9, expected: 3 });
    assert!(error.to_string().contains("the store is newer than this binary"), "{error}");
}

#[test]
fn p2_28_a_wrong_application_id_stops_the_open() {
    let (_dir, path) = new_dir();
    drop(open(&path));
    outside(&path).execute_batch("PRAGMA application_id = 305419896").unwrap();
    let error = SqliteRunStore::open(&settings(&path, BIG, KEY)).expect_err("another application");
    assert!(matches!(&error, StoreError::Corrupt(text) if text.contains("application_id")), "{error}");
    // A file of another program with a table and no application id is refused too.
    let (_dir2, other) = new_dir();
    let conn = outside(&other);
    conn.execute_batch("CREATE TABLE notes (id INTEGER)").unwrap();
    drop(conn);
    std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o600)).unwrap();
    let error = SqliteRunStore::open(&settings(&other, BIG, KEY)).expect_err("a foreign file");
    assert!(matches!(&error, StoreError::Corrupt(text) if text.contains("application_id")), "{error}");
}

#[test]
fn p2_28_a_file_that_is_not_a_database_stops_the_open() {
    let (_dir, path) = new_dir();
    std::fs::write(&path, b"this is not a SQLite file, but it is long enough to have a header of its own....").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(SqliteRunStore::open(&settings(&path, BIG, KEY)).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_27_a_wrong_secret_key_stops_the_open_and_the_right_key_opens_again() {
    let (_dir, path) = new_dir();
    let first = open(&path);
    first.create_run(&run_record(1, &["web-01"]), &plain(&["web-01"]), None).await.unwrap();
    drop(first);
    let error = SqliteRunStore::open(&settings(&path, BIG, [0x12; 32])).expect_err("a wrong key");
    assert_eq!(error, StoreError::KeyMismatch);
    assert_eq!(error.to_string(), "storage.secret_key does not match the key of the store");
    let again = open(&path);
    let check: String = outside(&path).query_row("SELECT key_check FROM pupitre_meta", [], |r| r.get(0)).unwrap();
    assert!(again.keys().key_check_matches(&check));
    assert!(again.get_run(&run_id(1)).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_18_create_run_gives_store_over_limit_at_the_size_limit_and_removes_no_run() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let a = run_record(1, &["web-01"]);
    store.create_run(&a, &plain(&["web-01"]), None).await.unwrap();
    drop(store);
    // The file is at the limit: a new run is refused, and the old run stays.
    let store = SqliteRunStore::open(&settings(&path, 1, KEY)).unwrap();
    let b = run_record(2, &["web-02"]);
    assert_eq!(store.create_run(&b, &plain(&["web-02"]), None).await, Err(StoreError::StoreOverLimit));
    assert_eq!(store.get_run(&b.id).await, Err(StoreError::NotFound));
    assert!(store.get_run(&a.id).await.is_ok(), "Pupitre never removes a run to make room");
    // The reads and the other writes go on.
    assert_eq!(store.append_output(&a.id, 0, b"x", None).await, Ok(1));
    // The limit is the size of the file: a limit above the size gives room.
    let size = std::fs::metadata(&path).unwrap().len();
    let store = SqliteRunStore::open(&settings(&path, size + (1 << 20), KEY)).unwrap();
    store.create_run(&b, &plain(&["web-02"]), None).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_18_the_file_shrinks_after_a_prune_of_runs() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let chunk = vec![0xAB_u8; 256 * 1024];
    for n in 1..=12u64 {
        let record = run_record(n, &["web-01"]);
        store.create_run(&record, &plain(&["web-01"]), None).await.unwrap();
        store.append_output(&record.id, 0, &chunk, None).await.unwrap();
        let mut done = record.clone();
        done.status = RunStatus::Failed;
        store.update_run(RunStatus::Starting, &done, None).await.unwrap();
    }
    let mut wal = path.clone().into_os_string();
    wal.push("-wal");
    let size = |p: &std::ffi::OsStr| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let before = size(path.as_os_str()) + size(&wal);
    assert!(before > 2 * 1024 * 1024, "the output of 12 runs is in the file or in its log: {before}");
    assert_eq!(store.prune_runs(0).await, Ok(12));
    let after = size(path.as_os_str());
    assert!(after < before / 4, "the vacuum gives the pages back: {before} -> {after}");
    assert_eq!(size(&wal), 0, "the checkpoint truncates the log");
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_22_a_row_whose_columns_are_not_its_record_gives_corrupt_and_leaves_the_list() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let good = run_record(1, &["web-01"]);
    let bad = run_record(2, &["web-02"]);
    store.create_run(&good, &plain(&["web-01"]), None).await.unwrap();
    store.create_run(&bad, &plain(&["web-02"]), None).await.unwrap();
    outside(&path).execute(&format!("UPDATE runs SET playbook = 'other.yml' WHERE id = '{}'", bad.id), []).unwrap();
    assert!(matches!(store.get_run(&bad.id).await, Err(StoreError::Corrupt(_))));
    let mut next = bad.clone();
    next.status = RunStatus::Running;
    assert!(matches!(store.update_run(RunStatus::Starting, &next, None).await, Err(StoreError::Corrupt(_))));
    let listed = store.list_runs(&RunFilter { limit: 10, ..RunFilter::default() }).await.unwrap();
    assert_eq!(listed.iter().map(|r| r.id).collect::<Vec<_>>(), vec![good.id]);
    assert_eq!(store.take_skipped_runs(), vec![bad.id]);
    assert!(store.take_skipped_runs().is_empty(), "the ids are given one time");
    // Bytes that are not a record give `Corrupt` too.
    outside(&path).execute(&format!("UPDATE runs SET record = x'7b7d0a' WHERE id = '{}'", good.id), []).unwrap();
    assert!(matches!(store.get_run(&good.id).await, Err(StoreError::Corrupt(_))));
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_22_list_runs_filters_and_orders_newest_first() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let r1 = run_record_in(1, "production", &["web-01", "db-01"]);
    let r2 = run_record_in(2, "staging", &["web-01"]);
    let r3 = run_record_in(3, "production", &["db-01"]);
    for r in [&r1, &r2, &r3] {
        let hosts = r.hosts.iter().map(|h| local_host(h.as_str())).collect();
        store.create_run(r, &holds(false, hosts, 100), None).await.unwrap();
    }
    let mut failed = r3.clone();
    failed.status = RunStatus::Failed;
    store.update_run(RunStatus::Starting, &failed, None).await.unwrap();
    let ids = |list: Vec<pupitre_core::run::RunRecord>| list.into_iter().map(|r| r.id).collect::<Vec<_>>();
    let all = RunFilter { limit: 10, ..RunFilter::default() };
    assert_eq!(ids(store.list_runs(&all).await.unwrap()), vec![r3.id, r2.id, r1.id]);
    let by_scope = RunFilter { scope: Some("ops/production".into()), ..all.clone() };
    assert_eq!(ids(store.list_runs(&by_scope).await.unwrap()), vec![r3.id, r1.id]);
    let by_host = RunFilter { host: Some(HostName::parse("web-01").unwrap()), ..all.clone() };
    assert_eq!(ids(store.list_runs(&by_host).await.unwrap()), vec![r2.id, r1.id]);
    let by_status = RunFilter { status: Some(RunStatus::Failed), ..all.clone() };
    assert_eq!(ids(store.list_runs(&by_status).await.unwrap()), vec![r3.id]);
    let by_playbook = RunFilter { playbook: Some(r1.playbook.clone()), ..all.clone() };
    assert_eq!(store.list_runs(&by_playbook).await.unwrap().len(), 3);
    let none = RunFilter {
        playbook: Some(pupitre_core::folder::model::RelPath::parse("other.yml", 12).unwrap()),
        ..all.clone()
    };
    assert!(store.list_runs(&none).await.unwrap().is_empty());
    let page = RunFilter { before: Some(r3.id), limit: 1, ..RunFilter::default() };
    assert_eq!(ids(store.list_runs(&page).await.unwrap()), vec![r2.id]);
}

#[tokio::test(flavor = "multi_thread")]
async fn p4_5_list_run_hosts_gives_the_hosts_in_the_order_of_the_record_with_their_keys() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let record = run_record(1, &["web-01", "app-01", "db-01"]);
    let hosts = vec![ssh_host("web-01", "192.0.2.10"), local_host("app-01"), ssh_host("db-01", "192.0.2.11")];
    store.create_run(&record, &holds(true, hosts.clone(), 100), None).await.unwrap();
    assert_eq!(store.list_run_hosts(&record.id).await.unwrap(), hosts);
    assert_eq!(store.list_run_hosts(&run_id(9)).await, Err(StoreError::NotFound));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p4_5_many_applies_on_one_host_at_the_same_time_give_exactly_one_success() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let mut tasks = tokio::task::JoinSet::new();
    for n in 1..=12u64 {
        let store = store.clone();
        tasks.spawn(async move {
            let record = run_record(n, &["web-01"]);
            store.create_run(&record, &holds(true, vec![ssh_host("web-01", "192.0.2.10")], 100), None).await
        });
    }
    let mut results = Vec::new();
    while let Some(done) = tasks.join_next().await {
        results.push(done.unwrap());
    }
    let wins = results.iter().filter(|r| r.is_ok()).count();
    assert_eq!(wins, 1, "{results:?}");
    assert!(
        results
            .iter()
            .filter(|r| r.is_err())
            .all(|r| matches!(r, Err(StoreError::HostBusy { hosts }) if hosts.len() == 1))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn p4_5_the_host_busy_answer_names_each_host_and_the_run_that_holds_it() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let a = run_record(1, &["web-01"]);
    let b = run_record(2, &["db-01"]);
    store.create_run(&a, &holds(true, vec![ssh_host("web-01", "192.0.2.10")], 100), None).await.unwrap();
    store.create_run(&b, &holds(true, vec![ssh_host("db-01", "192.0.2.11")], 100), None).await.unwrap();
    let c = run_record(3, &["web-01", "db-01", "cache-01"]);
    let hosts =
        vec![ssh_host("web-01", "192.0.2.10"), ssh_host("db-01", "192.0.2.11"), ssh_host("cache-01", "192.0.2.12")];
    match store.create_run(&c, &holds(true, hosts, 100), None).await {
        Err(StoreError::HostBusy { hosts }) => {
            let pairs: Vec<(String, _)> = hosts.into_iter().map(|h| (h.host, h.run)).collect();
            assert_eq!(pairs, vec![("web-01".to_string(), a.id), ("db-01".to_string(), b.id)]);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(store.get_run(&c.id).await, Err(StoreError::NotFound), "no row of the refused run stays");
}

#[tokio::test(flavor = "multi_thread")]
async fn p4_5_a_local_host_has_no_lock_key_and_never_conflicts() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let a = run_record(1, &["control"]);
    let b = run_record(2, &["control"]);
    store.create_run(&a, &holds(true, vec![local_host("control")], 100), None).await.unwrap();
    store.create_run(&b, &holds(true, vec![local_host("control")], 100), None).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_22_create_run_refuses_a_second_id_and_a_status_other_than_starting() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let a = run_record(1, &["web-01"]);
    store.create_run(&a, &plain(&["web-01"]), None).await.unwrap();
    assert_eq!(store.create_run(&a, &plain(&["web-01"]), None).await, Err(StoreError::AlreadyExists));
    let mut running = run_record(2, &["web-01"]);
    running.status = RunStatus::Running;
    assert!(matches!(store.create_run(&running, &plain(&["web-01"]), None).await, Err(StoreError::Corrupt(_))));
    let twice = holds(false, vec![local_host("web-01"), local_host("web-01")], 100);
    assert!(matches!(store.create_run(&run_record(3, &["web-01"]), &twice, None).await, Err(StoreError::Corrupt(_))));
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_22_the_runs_survive_a_restart_with_their_mac_and_their_hosts() {
    let (_dir, path) = new_dir();
    let record = run_record(1, &["web-01"]);
    {
        let store = open(&path);
        store.create_run(&record, &holds(true, vec![ssh_host("web-01", "192.0.2.10")], 100), None).await.unwrap();
        store.append_output(&record.id, 0, b"hello", None).await.unwrap();
        store.append_events(&record.id, 1, &[b"e1".to_vec()], None).await.unwrap();
    }
    let store = open(&path);
    let read = store.get_run(&record.id).await.unwrap();
    assert!(store.keys().is_authentic(&read));
    assert_eq!(store.read_output(&record.id, 0, 10).await.unwrap().bytes, b"hello");
    assert_eq!(store.read_events(&record.id, 0, 10).await.unwrap().len(), 1);
    // The hold of a run that lives across the restart still blocks the host.
    let other = run_record(2, &["web-01"]);
    let refused = store.create_run(&other, &holds(true, vec![ssh_host("web-01", "192.0.2.10")], 100), None).await;
    assert!(matches!(refused, Err(StoreError::HostBusy { .. })));
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_23_the_output_reads_across_chunks_and_the_events_keep_their_numbers() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let record = run_record(1, &["web-01"]);
    store.create_run(&record, &plain(&["web-01"]), None).await.unwrap();
    let id = &record.id;
    let mut expected = Vec::new();
    for i in 0..50u8 {
        let part = vec![i; usize::from(i % 7) + 1];
        let length = store.append_output(id, expected.len() as u64, &part, None).await.unwrap();
        expected.extend_from_slice(&part);
        assert_eq!(length, expected.len() as u64);
    }
    assert_eq!(
        store.append_output(id, expected.len() as u64, b"", None).await,
        Ok(expected.len() as u64),
        "an empty append"
    );
    for (offset, max) in [(0u64, 1000u32), (3, 10), (17, 1), (100, 25), (expected.len() as u64 - 2, 10)] {
        let chunk = store.read_output(id, offset, max).await.unwrap();
        let from = offset as usize;
        let to = (from + max as usize).min(expected.len());
        assert_eq!(chunk.bytes, expected[from..to], "offset {offset} max {max}");
        assert_eq!(chunk.length, expected.len() as u64);
    }
    assert!(store.read_output(id, 0, 0).await.unwrap().bytes.is_empty());
    let lines: Vec<Vec<u8>> = (0..10u8).map(|i| vec![b'a' + i]).collect();
    store.append_events(id, 1, &lines, None).await.unwrap();
    let after = store.read_events(id, 7, 100).await.unwrap();
    assert_eq!(after.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![8, 9, 10]);
    assert_eq!(after[0].line, b"h");
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_26_a_plan_and_a_manifest_are_stored_once_and_the_run_must_exist() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let record = run_record(1, &["web-01"]);
    store.create_run(&record, &plain(&["web-01"]), None).await.unwrap();
    let id = &record.id;
    assert_eq!(store.get_plan(id).await, Err(StoreError::NotFound));
    store.put_plan(id, b"{}\n", None).await.unwrap();
    assert_eq!(store.put_plan(id, b"{ }\n", None).await, Err(StoreError::Conflict { current: None }));
    assert_eq!(store.get_plan(id).await.unwrap(), b"{}\n");
    store.put_manifest(id, b"[]\n", None).await.unwrap();
    assert_eq!(store.get_manifest(id).await.unwrap(), b"[]\n");
    let missing = run_id(9);
    assert_eq!(store.put_plan(&missing, b"{}\n", None).await, Err(StoreError::NotFound));
    assert_eq!(store.put_manifest(&missing, b"{}\n", None).await, Err(StoreError::NotFound));
    assert_eq!(store.get_plan(&missing).await, Err(StoreError::NotFound));
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_26_the_outline_cache_holds_1024_outlines_and_drops_the_oldest() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let hash = |n: u32| {
        let mut h = [0u8; 32];
        h[..4].copy_from_slice(&n.to_be_bytes());
        h
    };
    assert_eq!(store.get_outline(&hash(0)).await, Ok(None));
    store.put_outline(&hash(0), b"first").await.unwrap();
    store.put_outline(&hash(0), b"second").await.unwrap();
    assert_eq!(
        store.get_outline(&hash(0)).await.unwrap().as_deref(),
        Some(b"second".as_slice()),
        "a second put with the same input replaces the outline"
    );
    for n in 1..1030u32 {
        store.put_outline(&hash(n), &n.to_be_bytes()).await.unwrap();
        // The clock moves, so the order of the ages is the order of the calls.
        store.advance_clock(std::time::Duration::from_millis(1));
    }
    let count: i64 = outside(&path).query_row("SELECT count(*) FROM outlines", [], |r| r.get(0)).unwrap();
    assert_eq!(count, 1024);
    for n in 0..6u32 {
        assert_eq!(store.get_outline(&hash(n)).await, Ok(None), "outline {n} is among the 6 oldest");
    }
    for n in [6u32, 500, 1029] {
        assert_eq!(store.get_outline(&hash(n)).await.unwrap().as_deref(), Some(n.to_be_bytes().as_slice()));
    }
    // A time is an integer of microseconds since the epoch.
    let created: i64 = outside(&path).query_row("SELECT max(created_at) FROM outlines", [], |r| r.get(0)).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_micros() as i64;
    assert!((created - now).abs() < 120_000_000, "{created} vs {now}");
}

#[tokio::test(flavor = "multi_thread")]
async fn p2_22_the_stop_marks_stay_in_the_memory_of_the_process() {
    let (_dir, path) = new_dir();
    let record = run_record(1, &["web-01"]);
    {
        let store = open(&path);
        store.create_run(&record, &plain(&["web-01"]), None).await.unwrap();
        assert_eq!(store.request_stop(&record.id).await, Ok(true));
    }
    let store = open(&path);
    assert_eq!(store.read_stop_requests().await, Ok(Vec::new()), "a restart loses the marks");
    let columns: i64 = outside(&path)
        .query_row("SELECT count(*) FROM pragma_table_info('runs') WHERE name LIKE '%stop%'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(columns, 0, "no column for a Stop request (2.18)");
}

#[tokio::test(flavor = "multi_thread")]
async fn p4_6_the_cap_counts_live_runs_of_each_mode_and_the_busy_error_names_the_limit() {
    let (_dir, path) = new_dir();
    let store = open(&path);
    let a = run_record(1, &["web-01"]);
    store.create_run(&a, &holds(false, vec![local_host("web-01")], 1), None).await.unwrap();
    let b = run_record(2, &["web-02"]);
    let busy = store.create_run(&b, &holds(false, vec![local_host("web-02")], 1), None).await;
    assert_eq!(busy, Err(StoreError::RunnerBusy { limit: 1 }));
    assert_eq!(busy.unwrap_err().to_string(), "runner_busy: runner.max_parallel is 1");
}
