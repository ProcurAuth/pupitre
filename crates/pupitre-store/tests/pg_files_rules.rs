// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rules of 2.19 for the files in PostgreSQL, and the rules of 2.15, 2.17, 2.29 and 2.30 that need a
//! database: the etag from the bytes, the delete row, the change barrier, the statement timeout, the limits, the
//! refused rows, two instances, and the import in one transaction. `tests/ci/store-pg.sh` runs these tests.
#![cfg(feature = "conformance")]

use std::collections::BTreeSet;
use std::time::Duration;

use pupitre_core::etag::Etag;
use pupitre_core::folder::model::RelPath;
use pupitre_core::time::UtcMillis;
use pupitre_store::conformance::harness::{FILE_LIMITS, FILE_VOLUME, SECRET, pg_files_settings};
use pupitre_store::conformance::{FileHarness, Profile};
use pupitre_store::postgres::PgRunStore;
use pupitre_store::postgres::files::{BARRIER_LOCK, PgFileStore, RawFile};
use pupitre_store::store::{AnyFileStore, FileStore};
use pupitre_store::types::{Marks, NewFileBytes, Precondition, RejectReason, StoreError, VersionKind};

fn path(text: &str) -> RelPath {
    RelPath::parse(text, 12).expect("a valid path")
}

fn pg(harness: &FileHarness) -> PgFileStore {
    match &harness.store {
        AnyFileStore::Postgres(store) => store.clone(),
        AnyFileStore::Volume(_) => panic!("these tests run on the profile postgres"),
    }
}

async fn open() -> FileHarness {
    FileHarness::open(Profile::Postgres).await
}

async fn create(store: &impl FileStore, at: &str, text: &str) {
    store.put(&path(at), text.as_bytes(), &Precondition::Create).await.expect("the create works");
}

async fn kinds(store: &impl FileStore, at: &str) -> Vec<(u64, VersionKind)> {
    store.history(&path(at)).await.expect("the history reads").iter().map(|v| (v.version, v.kind)).collect()
}

fn raw(at: &str, text: &str) -> RawFile {
    RawFile { path: at.to_string(), bytes: text.as_bytes().to_vec() }
}

/// A second instance: its own pool on the database of the harness.
async fn second_instance(harness: &FileHarness) -> PgFileStore {
    let db = harness.database().expect("the database");
    let runs = PgRunStore::open(&db.settings(&SECRET)).await.expect("the second store opens");
    PgFileStore::open(runs.shared(), &pg_files_settings()).await.expect("the second files open")
}

fn marks_of(marks: &Marks) -> i64 {
    match marks {
        Marks::Postgres { change_seq } => *change_seq,
        Marks::Volume(_) => panic!("marks of the profile volume"),
    }
}

/// 2.19: one row of `volumes` has the volume id, and a second open of the same volume keeps one row.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_19_the_open_makes_one_row_of_volumes() {
    let harness = open().await;
    let _second = second_instance(&harness).await;
    let admin = harness.database().expect("the database").admin_session().await;
    let rows = admin.query("SELECT id FROM volumes", &[]).await.expect("the rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get::<_, String>(0), FILE_VOLUME);
}

/// 2.19: one database holds one volume. A row of `volumes` with another id stops the open, and the message names
/// the id. This holds in both directions: the open of a second volume on a database that holds the first, and the
/// open of the first on a database that holds another row.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_19_a_database_holds_one_volume() {
    let harness = open().await;
    let db = harness.database().expect("the database");
    let runs = PgRunStore::open(&db.settings(&SECRET)).await.expect("a second store opens");
    let mut other = pg_files_settings();
    other.volume = pupitre_core::folder::model::VolumeId::parse("other").expect("a volume id");
    let error = PgFileStore::open(runs.shared(), &other).await.expect_err("a second volume");
    assert_eq!(error, StoreError::Unavailable(format!("storage.volume: the database holds the volume {FILE_VOLUME}")));
    // The row of the first volume is the only row.
    let admin = db.admin_session().await;
    assert_eq!(admin.query("SELECT id FROM volumes", &[]).await.unwrap().len(), 1);
    // A row that a person wrote stops the open of the volume of the settings.
    admin.batch_execute("INSERT INTO volumes (id, created_at) VALUES ('stray', now())").await.unwrap();
    let error = PgFileStore::open(runs.shared(), &pg_files_settings()).await.expect_err("a row of another volume");
    assert_eq!(error, StoreError::Unavailable("storage.volume: the database holds the volume stray".to_string()));
}

/// 2.19: a write locks the row of its volume in `volumes`, so two writes of one volume run in turn. A write waits
/// while another transaction holds the row.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_19_a_write_waits_for_the_lock_of_the_row_of_the_volume() {
    let harness = open().await;
    let store = pg(&harness);
    let mut admin = harness.database().expect("the database").admin_session().await;
    let tx = admin.transaction().await.expect("a transaction");
    tx.execute("SELECT 1 FROM volumes FOR UPDATE", &[]).await.expect("the lock of the row");
    let writer = {
        let store = store.clone();
        tokio::spawn(async move { store.put(&path("playbooks/a.yml"), b"a: 1\n", &Precondition::Create).await })
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!writer.is_finished(), "the write waits for the row of the volume");
    tx.commit().await.expect("the commit");
    writer.await.expect("the task ends").expect("the write works after the lock");
}

/// 2.19: a write that waits for the row of the volume holds no barrier. So a poll, which takes the barrier in
/// exclusive mode, does not wait for the queue of the writers: it waits for one write at most.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_19_a_write_that_waits_for_the_row_of_the_volume_does_not_block_a_poll() {
    let harness = open().await;
    let store = pg(&harness);
    let first = store.load().await.expect("the load works");
    let mut admin = harness.database().expect("the database").admin_session().await;
    let tx = admin.transaction().await.expect("a transaction");
    tx.execute("SELECT 1 FROM volumes FOR UPDATE", &[]).await.expect("the lock of the row");
    let writer = {
        let store = store.clone();
        tokio::spawn(async move { store.put(&path("playbooks/a.yml"), b"a: 1\n", &Precondition::Create).await })
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!writer.is_finished(), "the write waits for the row of the volume");
    let polled = tokio::time::timeout(Duration::from_secs(3), store.poll(&first.marks))
        .await
        .expect("the poll does not wait for the write that waits for the row");
    assert!(polled.expect("the poll works").changed.is_empty());
    tx.commit().await.expect("the commit");
    writer.await.expect("the task ends").expect("the write works after the lock");
}

/// 2.19, 2.28: the write takes the next value of the sequence with `pg_catalog.nextval` and the type `regclass`.
/// A function `nextval(text)` that a person planted in the schema `pupitre` after the start does not run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_28_a_planted_function_does_not_take_the_place_of_nextval() {
    let harness = open().await;
    let store = pg(&harness);
    let admin = harness.database().expect("the database").admin_session().await;
    admin
        .batch_execute(
            "CREATE FUNCTION pupitre.nextval(text) RETURNS bigint LANGUAGE plpgsql \
             AS $$ BEGIN RAISE EXCEPTION 'planted function'; END $$",
        )
        .await
        .expect("the planted function");
    create(&store, "playbooks/a.yml", "a: 1\n").await;
    let loaded = store.load().await.expect("the load works");
    assert_eq!(loaded.files.len(), 1);
}

/// 2.19, 2.30: two writes of one volume cannot go above a limit together. The folder holds one file less than
/// the limit, and eight creates run at the same time on two instances: one is accepted, and the others get
/// `limit_exceeded`. The folder then holds the limit and not more.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_19_eight_creates_at_the_limit_give_one_file_and_no_more() {
    let harness = open().await;
    let first = pg(&harness);
    let second = second_instance(&harness).await;
    let room = u64::from(FILE_LIMITS.max_volume_files) - 1;
    let fill: Vec<NewFileBytes> =
        (0..room).map(|n| NewFileBytes { path: path(&format!("files/f{n:03}.txt")), bytes: b"x\n".to_vec() }).collect();
    first.create_files(&fill).await.expect("the files fit");
    let mut tasks = Vec::new();
    for n in 0..8 {
        let store = if n % 2 == 0 { first.clone() } else { second.clone() };
        tasks.push(tokio::spawn(async move {
            store.put(&path(&format!("files/race{n}.txt")), b"y\n", &Precondition::Create).await.map(|_| ())
        }));
    }
    let mut accepted = 0;
    for task in tasks {
        match task.await.expect("the task ends") {
            Ok(()) => accepted += 1,
            Err(error) => assert_eq!(
                error,
                StoreError::LimitExceeded {
                    limit: "limits.max_volume_files",
                    max: u64::from(FILE_LIMITS.max_volume_files)
                }
            ),
        }
    }
    assert_eq!(accepted, 1);
    assert_eq!(first.load().await.expect("the load works").files.len() as u64, u64::from(FILE_LIMITS.max_volume_files));
}

/// 2.19, 2.8: the etag of a row is the hash of its bytes. The column `etag` can be stale after an outside
/// `UPDATE`, and the store never trusts it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_19_the_etag_is_the_hash_of_the_bytes_and_never_the_column() {
    let harness = open().await;
    let store = pg(&harness);
    create(&store, "playbooks/site.yml", "a: 1\n").await;
    let first = Etag::of(b"a: 1\n");
    let admin = harness.database().expect("the database").admin_session().await;
    // An outside UPDATE that writes other bytes and leaves the column `etag` and the change number as they are.
    admin
        .execute("UPDATE files SET bytes = $1 WHERE path = 'playbooks/site.yml'", &[&b"a: 2\n".as_slice()])
        .await
        .expect("the outside update");
    let column: Vec<u8> =
        admin.query_one("SELECT etag FROM files WHERE path = 'playbooks/site.yml'", &[]).await.expect("the row").get(0);
    assert_eq!(column, first.as_bytes().to_vec(), "the column is stale");
    let file = store.get(&path("playbooks/site.yml")).await.expect("the file reads");
    assert_eq!(file.etag, Etag::of(b"a: 2\n"));
    let stale = store.put(&path("playbooks/site.yml"), b"a: 3\n", &Precondition::Etag(first)).await;
    assert_eq!(stale.unwrap_err(), StoreError::Conflict { current: Some(file.etag) });
    store.put(&path("playbooks/site.yml"), b"a: 3\n", &Precondition::Etag(file.etag)).await.expect("the write works");
    assert_eq!(
        kinds(&store, "playbooks/site.yml").await,
        vec![(1, VersionKind::Create), (2, VersionKind::External), (3, VersionKind::Save)]
    );
    // The write stores the hash of the new bytes in the column.
    let column: Vec<u8> =
        admin.query_one("SELECT etag FROM files WHERE path = 'playbooks/site.yml'", &[]).await.expect("the row").get(0);
    assert_eq!(column, Etag::of(b"a: 3\n").as_bytes().to_vec());
}

/// 2.19, 2.15: a delete keeps the row with `NULL` bytes and etag, a poll sees it, and a later create of the path
/// gets the next version number with the kind `create`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_19_a_delete_keeps_the_row_and_a_poll_sees_it() {
    let harness = open().await;
    let store = pg(&harness);
    create(&store, "playbooks/a.yml", "a: 1\n").await;
    create(&store, "playbooks/b.yml", "b: 1\n").await;
    let loaded = store.load().await.expect("the load works");
    let report = store.import_raw(&[raw("playbooks/b.yml", "b: 1\n")]).await.expect("the import works");
    assert_eq!((report.imported, report.deleted), (1, 1));
    let admin = harness.database().expect("the database").admin_session().await;
    let row = admin
        .query_one("SELECT bytes IS NULL, etag IS NULL, version FROM files WHERE path = 'playbooks/a.yml'", &[])
        .await
        .expect("the row stays");
    assert_eq!((row.get::<_, bool>(0), row.get::<_, bool>(1), row.get::<_, i64>(2)), (true, true, 2));
    let changes = store.poll(&loaded.marks).await.expect("the poll works");
    assert_eq!(changes.removed, vec![path("playbooks/a.yml")]);
    assert_eq!(store.get(&path("playbooks/a.yml")).await.unwrap_err(), StoreError::NotFound);
    let loaded = store.load().await.expect("the load works");
    assert!(loaded.files.iter().all(|f| f.path != path("playbooks/a.yml")), "a deleted file is not loaded");
    // The create after the delete.
    let written = store.put(&path("playbooks/a.yml"), b"a: 2\n", &Precondition::Create).await.expect("the create");
    assert_eq!(written.version, 3);
    assert_eq!(kinds(&store, "playbooks/a.yml").await.last(), Some(&(3, VersionKind::Create)));
    let moved = store.poll(&changes.marks).await.expect("the poll works");
    assert!(moved.changed.iter().any(|f| f.path == path("playbooks/a.yml")));
}

/// 2.19: a poll waits for each writer that began before it. A row with a low change number that commits late
/// is not skipped for good.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_19_a_poll_waits_for_a_slow_writer_and_skips_no_row() {
    let harness = open().await;
    let store = pg(&harness);
    let loaded = store.load().await.expect("the load works");
    let mut slow = harness.database().expect("the database").admin_session().await;
    let tx = slow.transaction().await.expect("a transaction");
    // The slow writer is an outside writer that follows the rule of the barrier only: it takes the barrier in
    // shared mode, then a value of the sequence, and then it waits. It does not take the row of its volume, and
    // it skips the check of the foreign key, which would lock that row in the mode that a Pupitre write waits for.
    tx.execute("SET LOCAL session_replication_role = 'replica'", &[]).await.expect("no foreign key check");
    tx.execute("SELECT pg_advisory_xact_lock_shared($1)", &[&BARRIER_LOCK]).await.expect("the barrier");
    tx.execute(
        "INSERT INTO files (volume, path, bytes, etag, version, change_seq, updated_at) \
         VALUES ($1, 'playbooks/slow.yml', 's: 1\n'::bytea, sha256('s: 1\n'::bytea), 1, nextval('pupitre_change_seq'), now())",
        &[&FILE_VOLUME],
    )
    .await
    .expect("the slow row");
    // A faster writer takes a higher value and commits first.
    create(&store, "playbooks/fast.yml", "f: 1\n").await;
    let poller = {
        let store = store.clone();
        let marks = loaded.marks.clone();
        tokio::spawn(async move { store.poll(&marks).await })
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!poller.is_finished(), "the poll waits for the slow writer");
    tx.commit().await.expect("the slow writer commits");
    let changes = poller.await.expect("the task").expect("the poll works");
    let mut names: Vec<&str> = changes.changed.iter().map(|f| f.path.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, vec!["playbooks/fast.yml", "playbooks/slow.yml"], "the poll misses no row");
}

/// 2.19: a poll that waits longer than `storage.postgres.statement_timeout` fails with `store_unavailable`, and
/// the next poll works. A writer holds the barrier in shared mode, so it does not wait for a transaction that holds
/// the barrier in shared mode.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_19_a_poll_that_waits_too_long_gives_store_unavailable() {
    let harness = open().await;
    let db = harness.database().expect("the database");
    let mut settings = db.settings(&SECRET);
    settings.statement_timeout = Duration::from_secs(1);
    let runs = PgRunStore::open(&settings).await.expect("the store opens");
    let quick = PgFileStore::open(runs.shared(), &pg_files_settings()).await.expect("the files open");
    let loaded = quick.load().await.expect("the load works");
    let mut slow = db.admin_session().await;
    let tx = slow.transaction().await.expect("a transaction");
    tx.execute("SELECT pg_advisory_xact_lock_shared($1)", &[&BARRIER_LOCK]).await.expect("the barrier");
    // The two transactions hold the barrier in shared mode: they do not wait for each other.
    create(&quick, "playbooks/a.yml", "a: 1\n").await;
    let started = std::time::Instant::now();
    let failed = quick.poll(&loaded.marks).await;
    assert!(matches!(failed, Err(StoreError::Unavailable(_))), "{failed:?}");
    assert!(started.elapsed() < Duration::from_secs(5));
    tx.commit().await.expect("the slow writer commits");
    let changes = quick.poll(&loaded.marks).await.expect("the next poll works");
    assert_eq!(changes.changed.len(), 1);
}

/// 2.17, 2.19: many writers and one poller. A poll never misses a write that ended before it started, so the
/// paths that the polls report are the paths that the writers made.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_19_the_polls_miss_no_write_of_many_writers() {
    const WRITERS: usize = 6;
    const FILES: usize = 20;
    let harness = open().await;
    let store = pg(&harness);
    let loaded = store.load().await.expect("the load works");
    let mut tasks = Vec::new();
    for w in 0..WRITERS {
        let store = store.clone();
        tasks.push(tokio::spawn(async move {
            for n in 0..FILES {
                let at = format!("files/w{w}-{n:02}.txt");
                store.put(&path(&at), format!("{w} {n}\n").as_bytes(), &Precondition::Create).await.expect("a write");
            }
        }));
    }
    let poller = {
        let store = store.clone();
        let mut marks = loaded.marks.clone();
        tokio::spawn(async move {
            let mut seen = BTreeSet::new();
            let mut idle_rounds = 0;
            while idle_rounds < 3 {
                let changes = store.poll(&marks).await.expect("a poll");
                if changes.changed.is_empty() {
                    idle_rounds += 1;
                    tokio::time::sleep(Duration::from_millis(50)).await;
                } else {
                    idle_rounds = 0;
                }
                seen.extend(changes.changed.iter().map(|f| f.path.as_str().to_string()));
                marks = changes.marks;
            }
            seen
        })
    };
    for task in tasks {
        task.await.expect("a writer");
    }
    let seen = poller.await.expect("the poller");
    let want: BTreeSet<String> =
        (0..WRITERS).flat_map(|w| (0..FILES).map(move |n| format!("files/w{w}-{n:02}.txt"))).collect();
    assert_eq!(seen, want);
}

/// 2.17: two instances on one database. The poll of the second instance sees the write of the first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_17_a_second_instance_sees_the_write_of_the_first_at_its_next_poll() {
    let harness = open().await;
    let (one, two) = (pg(&harness), second_instance(&harness).await);
    let loaded = two.load().await.expect("the load works");
    let written = one.put(&path("playbooks/a.yml"), b"a: 1\n", &Precondition::Create).await.expect("the create");
    let changes = two.poll(&loaded.marks).await.expect("the poll works");
    assert_eq!(changes.changed.len(), 1);
    assert_eq!((changes.changed[0].etag, changes.changed[0].version), (written.etag, 1));
    assert!(marks_of(&changes.marks) > marks_of(&loaded.marks));
    assert_eq!(changes.revision, u64::try_from(marks_of(&changes.marks)).expect("a positive number"));
    // The second instance writes too: a stale etag of the first instance conflicts.
    let again = two.put(&path("playbooks/a.yml"), b"a: 2\n", &Precondition::Etag(written.etag)).await;
    assert!(again.is_ok());
    let stale = one.put(&path("playbooks/a.yml"), b"a: 3\n", &Precondition::Etag(written.etag)).await;
    assert!(matches!(stale, Err(StoreError::Conflict { current: Some(_) })));
}

/// 2.15: the time of a version is the time of the instance, to the millisecond.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_15_a_version_has_the_time_of_the_instance() {
    let harness = open().await;
    let store = pg(&harness);
    let before = UtcMillis::now();
    create(&store, "playbooks/a.yml", "a: 1\n").await;
    let after = UtcMillis::now();
    let versions = store.history(&path("playbooks/a.yml")).await.expect("the history reads");
    assert_eq!(versions.len(), 1);
    assert!(versions[0].saved_at >= UtcMillis(before.0 - 1) && versions[0].saved_at <= UtcMillis(after.0 + 1));
    assert_eq!(versions[0].etag, Some(Etag::of(b"a: 1\n")));
}

/// 2.30: a write that goes above `limits.max_volume_files`, `limits.max_volume_bytes`, `limits.max_inventories`,
/// `limits.max_playbooks`, `limits.max_file_bytes`, `limits.max_file_depth` or `limits.max_hosts_per_inventory`
/// gives `limit_exceeded`. A text that breaks 2.4 gives `invalid_file`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_30_a_write_above_a_limit_gives_limit_exceeded() {
    let over = |limit: &'static str, max: u64| Err::<(), _>(StoreError::LimitExceeded { limit, max });
    let harness = open().await;
    let store = pg(&harness);
    let put = |store: &PgFileStore, at: &str, bytes: Vec<u8>| {
        let (store, at) = (store.clone(), path(at));
        async move { store.put(&at, &bytes, &Precondition::Create).await.map(|_| ()) }
    };
    // The size of one file, the depth, the text rules.
    let size = usize::try_from(FILE_LIMITS.max_file_bytes).expect("a small limit") + 1;
    assert_eq!(
        put(&store, "files/big.txt", vec![b'x'; size]).await,
        over("limits.max_file_bytes", FILE_LIMITS.max_file_bytes)
    );
    assert_eq!(put(&store, "a/b/c/d/e/f/g.txt", b"x\n".to_vec()).await, over("limits.max_file_depth", 6));
    assert!(matches!(put(&store, "files/bad.txt", vec![0xff, 0xfe]).await, Err(StoreError::InvalidFile(_))));
    // The hosts of one inventory.
    let mut hosts = String::from("---\nall:\n  hosts:\n");
    for n in 0..=FILE_LIMITS.max_hosts_per_inventory {
        hosts.push_str(&format!("    web-{n:03}:\n"));
    }
    assert_eq!(
        put(&store, "inventories/production/hosts.yml", hosts.into_bytes()).await,
        over("limits.max_hosts_per_inventory", u64::from(FILE_LIMITS.max_hosts_per_inventory))
    );
    // The inventories and the playbooks.
    for n in 0..FILE_LIMITS.max_inventories {
        let at = format!("inventories/inv{n:02}/hosts.yml");
        put(&store, &at, b"---\nall:\n  hosts: {}\n".to_vec()).await.expect("an inventory");
    }
    assert_eq!(
        put(&store, "inventories/extra/hosts.yml", b"---\nall:\n  hosts: {}\n".to_vec()).await,
        over("limits.max_inventories", u64::from(FILE_LIMITS.max_inventories))
    );
    for n in 0..FILE_LIMITS.max_playbooks {
        put(&store, &format!("playbooks/p{n:02}.yml"), b"---\n- hosts: all\n  tasks: []\n".to_vec())
            .await
            .expect("a playbook");
    }
    assert_eq!(
        put(&store, "playbooks/extra.yml", b"---\n- hosts: all\n  tasks: []\n".to_vec()).await,
        over("limits.max_playbooks", u64::from(FILE_LIMITS.max_playbooks))
    );
    // The files: fill up to the limit, then one more.
    let loaded = store.load().await.expect("the load works");
    let have = loaded.files.len() as u64;
    let room: Vec<NewFileBytes> = (0..u64::from(FILE_LIMITS.max_volume_files) - have)
        .map(|n| NewFileBytes { path: path(&format!("files/f{n:03}.txt")), bytes: b"x\n".to_vec() })
        .collect();
    store.create_files(&room).await.expect("the files fit");
    assert_eq!(
        put(&store, "files/one-more.txt", b"x\n".to_vec()).await,
        over("limits.max_volume_files", u64::from(FILE_LIMITS.max_volume_files))
    );
    // A replace of a file keeps the count: it is not refused for the count.
    let again = store.get(&path("files/f000.txt")).await.expect("the file reads");
    store.put(&path("files/f000.txt"), b"y\n", &Precondition::Etag(again.etag)).await.expect("the replace works");
}

/// 2.30: the bytes of all files are bounded by `limits.max_volume_bytes`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_30_a_write_above_the_bytes_of_the_volume_gives_limit_exceeded() {
    let harness = open().await;
    let store = pg(&harness);
    let size = usize::try_from(FILE_LIMITS.max_file_bytes).expect("a small limit");
    let files = usize::try_from(FILE_LIMITS.max_volume_bytes / FILE_LIMITS.max_file_bytes).expect("a small count");
    let mut text = vec![b'x'; size - 1];
    text.push(b'\n');
    for n in 0..files {
        store.put(&path(&format!("files/b{n:02}.txt")), &text, &Precondition::Create).await.expect("a big file fits");
    }
    let more = store.put(&path("files/more.txt"), b"x\n", &Precondition::Create).await;
    assert_eq!(
        more.unwrap_err(),
        StoreError::LimitExceeded { limit: "limits.max_volume_bytes", max: FILE_LIMITS.max_volume_bytes }
    );
}

/// 2.30: a folder that is above a limit when the store reads it. The load gives no file and reads no row, so the
/// model keeps no file. The poll gives `limit_exceeded`. A write gives `store_over_limit`. When the operator
/// fixes the folder, the next poll of the marks of the load gives each file again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_30_a_folder_above_a_limit_gives_store_over_limit_until_an_operator_fixes_it() {
    let harness = open().await;
    let store = pg(&harness);
    create(&store, "playbooks/a.yml", "a: 1\n").await;
    let first = store.load().await.expect("the load works");
    assert_eq!(first.files.len(), 1);
    for n in 0..=FILE_LIMITS.max_volume_files {
        harness.change_outside(&format!("files/o{n:03}.txt"), b"x\n").await;
    }
    let loaded = store.load().await.expect("the load of a folder above a limit works");
    assert!(loaded.files.is_empty() && loaded.rejected.is_empty(), "the load of a folder above a limit has no row");
    assert_eq!(marks_of(&loaded.marks), 0, "the marks make the next poll give each file");
    let polled = store.poll(&loaded.marks).await;
    assert_eq!(
        polled.unwrap_err(),
        StoreError::LimitExceeded { limit: "limits.max_volume_files", max: u64::from(FILE_LIMITS.max_volume_files) }
    );
    let refused = store.put(&path("playbooks/b.yml"), b"b: 1\n", &Precondition::Create).await;
    assert_eq!(refused.unwrap_err(), StoreError::StoreOverLimit);
    assert_eq!(
        store
            .create_files(&[NewFileBytes { path: path("playbooks/c.yml"), bytes: b"c: 1\n".to_vec() }])
            .await
            .unwrap_err(),
        StoreError::StoreOverLimit
    );
    // The operator removes the extra rows, outside the API.
    for n in 0..=FILE_LIMITS.max_volume_files {
        harness.remove_outside(&format!("files/o{n:03}.txt")).await;
    }
    let changes = store.poll(&loaded.marks).await.expect("the poll recovers");
    assert!(changes.changed.iter().any(|f| f.path.as_str() == "playbooks/a.yml"), "the model gets its file again");
    store.put(&path("playbooks/b.yml"), b"b: 1\n", &Precondition::Create).await.expect("a write works again");
}

/// 2.30: the load of a folder above the limit of the bytes gives no file either.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_30_the_load_of_a_folder_above_the_limit_of_the_bytes_gives_no_file() {
    let harness = open().await;
    let store = pg(&harness);
    create(&store, "playbooks/a.yml", "a: 1\n").await;
    let big = vec![b'x'; usize::try_from(FILE_LIMITS.max_file_bytes).expect("a size")];
    let files = FILE_LIMITS.max_volume_bytes / FILE_LIMITS.max_file_bytes + 1;
    for n in 0..files {
        harness.change_outside(&format!("files/big{n:03}.txt"), &big).await;
    }
    let loaded = store.load().await.expect("the load works");
    assert!(loaded.files.is_empty(), "the load of a folder above the limit of the bytes has no file");
    assert_eq!(
        store.poll(&loaded.marks).await.unwrap_err(),
        StoreError::LimitExceeded { limit: "limits.max_volume_bytes", max: FILE_LIMITS.max_volume_bytes }
    );
}

/// 2.7, 2.19: a row that an outside writer made can break the name rules. The store lists it as rejected, and it
/// ignores a name that starts with `.` (2.1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_7_a_row_with_a_bad_name_or_a_deep_path_is_rejected() {
    let harness = open().await;
    let store = pg(&harness);
    create(&store, "playbooks/a.yml", "a: 1\n").await;
    let first = store.load().await.expect("the load works");
    harness.change_outside("files/Bad Name.txt", b"x\n").await;
    harness.change_outside("a/b/c/d/e/f/g.txt", b"x\n").await;
    harness.change_outside(".git/config", b"x\n").await;
    harness
        .change_outside("files/big.txt", &vec![b'x'; usize::try_from(FILE_LIMITS.max_file_bytes).expect("small") + 1])
        .await;
    let reason = |rejected: &[pupitre_store::types::Rejected], at: &str| {
        rejected.iter().find(|r| r.path == at).map(|r| r.reason)
    };
    let loaded = store.load().await.expect("the load works");
    assert_eq!(reason(&loaded.rejected, "files/Bad Name.txt"), Some(RejectReason::BadName));
    assert_eq!(reason(&loaded.rejected, "a/b/c/d/e/f/g.txt"), Some(RejectReason::TooDeep));
    assert_eq!(reason(&loaded.rejected, "files/big.txt"), Some(RejectReason::TooLarge));
    assert_eq!(loaded.rejected.len(), 3, "a name that starts with a dot is ignored: {:?}", loaded.rejected);
    assert_eq!(loaded.files.len(), 1);
    // The poll gives the same list, whole, at each call.
    let changes = store.poll(&first.marks).await.expect("the poll works");
    assert_eq!(changes.rejected, loaded.rejected);
    assert!(changes.changed.is_empty(), "a rejected row is not a changed file");
    let quiet = store.poll(&changes.marks).await.expect("the poll works");
    assert_eq!(quiet.rejected, loaded.rejected);
}

/// 2.15: the import writes the bytes that it replaces as a version `external` first, when the head version is
/// not the file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_the_import_keeps_an_outside_change_as_an_external_version() {
    let harness = open().await;
    let store = pg(&harness);
    create(&store, "playbooks/a.yml", "a: 1\n").await;
    harness.change_outside("playbooks/a.yml", b"a: outside\n").await;
    store.import_raw(&[raw("playbooks/a.yml", "a: 2\n")]).await.expect("the import works");
    assert_eq!(
        kinds(&store, "playbooks/a.yml").await,
        vec![(1, VersionKind::Create), (2, VersionKind::External), (3, VersionKind::Import)]
    );
    let external = store.version(&path("playbooks/a.yml"), 2).await.expect("the version reads");
    assert_eq!(external.bytes.as_deref(), Some(&b"a: outside\n"[..]));
}

/// 2.29: the import keeps a file that the model refuses (a name outside 2.1), and the export gives it back. A
/// path of an excluded folder is never moved: the import does not delete a row there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_a_refused_file_is_imported_and_an_excluded_row_stays() {
    let harness = open().await;
    let store = pg(&harness);
    harness.change_outside("excluded/secret.yml", b"s: 1\n").await;
    let report = store
        .import_raw(&[raw("files/Bad Name.txt", "x\n"), raw("playbooks/a.yml", "a: 1\n")])
        .await
        .expect("the import works");
    assert_eq!((report.imported, report.deleted), (2, 0));
    let loaded = store.load().await.expect("the load works");
    assert_eq!(loaded.rejected.len(), 1);
    assert_eq!(loaded.rejected[0].reason, RejectReason::BadName);
    let exported = store.export_raw().await.expect("the export works");
    let names: Vec<&str> = exported.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(names, vec!["files/Bad Name.txt", "playbooks/a.yml"]);
    let admin = harness.database().expect("the database").admin_session().await;
    let live: i64 = admin
        .query_one("SELECT count(*) FROM files WHERE path = 'excluded/secret.yml' AND bytes IS NOT NULL", &[])
        .await
        .expect("the row")
        .get(0);
    assert_eq!(live, 1);
    // The trait export refuses a path that a folder model cannot hold.
    assert!(matches!(store.export_volume().await, Err(StoreError::Corrupt(_))));
}

/// 2.29: the import stops before it writes anything when a path, a size or a count breaks a rule.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_the_import_refuses_a_list_that_breaks_a_rule_and_writes_nothing() {
    let harness = open().await;
    let store = pg(&harness);
    create(&store, "playbooks/keep.yml", "k: 1\n").await;
    let big = RawFile {
        path: "files/big.txt".to_string(),
        bytes: vec![b'x'; usize::try_from(FILE_LIMITS.max_file_bytes).expect("small") + 1],
    };
    let too_many: Vec<RawFile> =
        (0..=FILE_LIMITS.max_volume_files).map(|n| raw(&format!("files/f{n:03}.txt"), "x\n")).collect();
    let too_long = raw(&format!("files/{}", "a".repeat(1100)), "x\n");
    let cases: Vec<(&str, Vec<RawFile>)> = vec![
        ("a size", vec![big]),
        ("a count", too_many),
        ("a long path", vec![too_long]),
        ("a dot segment", vec![raw("files/../x.txt", "x\n")]),
        ("a hidden name", vec![raw(".git/config", "x\n")]),
        ("an empty segment", vec![raw("files//x.txt", "x\n")]),
        ("an excluded folder", vec![raw("excluded/x.yml", "x\n")]),
        ("a path twice", vec![raw("files/x.txt", "x\n"), raw("files/x.txt", "y\n")]),
        ("a NUL", vec![raw("files/x\0.txt", "x\n")]),
    ];
    for (what, files) in cases {
        let failed = store.import_raw(&files).await;
        assert!(failed.is_err(), "{what}: {failed:?}");
    }
    let loaded = store.load().await.expect("the load works");
    assert_eq!(loaded.files.len(), 1, "no case wrote or deleted a file");
    assert_eq!(kinds(&store, "playbooks/keep.yml").await, vec![(1, VersionKind::Create)]);
}

/// 2.29, 6.27: a failed import changes nothing, because it is one transaction. The second chunk of the write
/// fails on a version that another writer made. The first chunk does not stay.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_a_failed_import_changes_nothing() {
    let harness = open().await;
    let db = harness.database().expect("the database");
    // The limits of the harness are below the size of a chunk. A store with higher limits makes two chunks.
    let runs = PgRunStore::open(&db.settings(&SECRET)).await.expect("the store opens");
    let mut settings = pg_files_settings();
    settings.limits.max_volume_files = 1000;
    let store = PgFileStore::open(runs.shared(), &settings).await.expect("the files open");
    let count = 300;
    let files: Vec<RawFile> = (0..count).map(|n| raw(&format!("files/f{n:03}.txt"), "x\n")).collect();
    let last = format!("files/f{:03}.txt", count - 1);
    let mut other = db.admin_session().await;
    let tx = other.transaction().await.expect("a transaction");
    // A writer that made version 1 of the last path and has not committed. The write of the last chunk waits.
    tx.execute(
        "INSERT INTO file_versions (volume, path, version, kind, bytes, etag, saved_at) \
         VALUES ($1, $2, 1, 'save', 'z\n'::bytea, sha256('z\n'::bytea), now())",
        &[&FILE_VOLUME, &last],
    )
    .await
    .expect("the other version");
    let importer = {
        let store = store.clone();
        tokio::spawn(async move { store.import_raw(&files).await })
    };
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(!importer.is_finished(), "the import waits for the other writer");
    tx.commit().await.expect("the other writer commits");
    let failed = importer.await.expect("the task");
    assert!(matches!(failed, Err(StoreError::Unavailable(_))), "{failed:?}");
    let loaded = store.load().await.expect("the load works");
    assert!(loaded.files.is_empty(), "the first chunk did not stay: {} files", loaded.files.len());
    let admin = db.admin_session().await;
    let versions: i64 = admin.query_one("SELECT count(*) FROM file_versions", &[]).await.expect("the count").get(0);
    assert_eq!(versions, 1, "only the version of the other writer exists");
}

/// 2.29: the import and the export read the same bytes through two instances: the second instance polls the import.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_an_instance_sees_the_files_of_an_import_at_its_next_poll() {
    let harness = open().await;
    let (importer, watcher) = (pg(&harness), second_instance(&harness).await);
    let loaded = watcher.load().await.expect("the load works");
    importer
        .import_raw(&[raw("playbooks/a.yml", "a: 1\n"), raw("playbooks/b.yml", "b: 1\n")])
        .await
        .expect("the import");
    let changes = watcher.poll(&loaded.marks).await.expect("the poll works");
    let mut names: Vec<&str> = changes.changed.iter().map(|f| f.path.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, vec!["playbooks/a.yml", "playbooks/b.yml"]);
    importer.import_raw(&[raw("playbooks/a.yml", "a: 1\n")]).await.expect("the second import");
    let changes = watcher.poll(&changes.marks).await.expect("the poll works");
    assert_eq!(changes.removed, vec![path("playbooks/b.yml")]);
}
