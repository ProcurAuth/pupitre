// SPDX-License-Identifier: MIT OR Apache-2.0
//! The seed of 2.29 and the read-only store of 2.32 in PostgreSQL: the counts, the held paths, the race of two
//! instances, the prefix that a fault leaves, the limits, and the refusals that take no lock.
//! `tests/ci/store-pg.sh` runs these tests.
#![cfg(feature = "conformance")]

use std::time::Duration;

use pupitre_core::etag::Etag;
use pupitre_core::folder::model::RelPath;
use pupitre_store::conformance::harness::{EXCLUDED_DIR, FILE_LIMITS, SECRET, pg_files_settings};
use pupitre_store::conformance::{FileHarness, Profile};
use pupitre_store::postgres::PgRunStore;
use pupitre_store::postgres::files::{PgFileStore, PgFilesSettings};
use pupitre_store::store::{AnyFileStore, FileStore};
use pupitre_store::types::{
    Marks, NewFileBytes, Precondition, SEED_KEPT_PATHS_MAX, SeedOutcome, SeedReport, StoreError, VersionKind,
};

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

/// A second instance: its own pool on the database of the harness.
async fn second_instance(harness: &FileHarness) -> PgFileStore {
    let db = harness.database().expect("the database");
    let runs = PgRunStore::open(&db.settings(&SECRET)).await.expect("the second store opens");
    PgFileStore::open(runs.shared(), &pg_files_settings()).await.expect("the second files open")
}

async fn kinds(store: &impl FileStore, at: &str) -> Vec<(u64, VersionKind)> {
    store.history(&path(at)).await.expect("the history reads").iter().map(|v| (v.version, v.kind)).collect()
}

fn file(at: &str, text: &str) -> NewFileBytes {
    NewFileBytes { path: path(at), bytes: text.as_bytes().to_vec() }
}

/// `n` files `playbooks/pNNN.yml` with distinct bytes.
fn folder(n: usize) -> Vec<NewFileBytes> {
    (0..n)
        .map(|i| file(&format!("playbooks/p{i:03}.yml"), &format!("---\n- name: p{i}\n  hosts: all\n  tasks: []\n")))
        .collect()
}

fn marks_of(marks: &Marks) -> i64 {
    match marks {
        Marks::Postgres { change_seq } => *change_seq,
        Marks::Volume(_) => panic!("marks of the profile volume"),
    }
}

fn counts(report: &SeedReport) -> (u64, u64, u64, u64, u64) {
    (report.files, report.created, report.unchanged, report.kept, report.deleted)
}

/// 2.29, 2.31 (first start): an empty store and a folder of N files. Each path has one version: the version 1, the
/// kind `create`, the etag of the bytes. Each file takes a change number, so a poll sees them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_the_first_seed_creates_each_file_with_the_version_1_of_kind_create() {
    let harness = open().await;
    let store = pg(&harness);
    let before = store.load().await.expect("the load works");
    let files = folder(12);
    let report = store.seed_files(&files).await.expect("the seed works");
    assert_eq!(counts(&report), (12, 12, 0, 0, 0));
    assert!(report.kept_paths.is_empty());
    for f in &files {
        let history = store.history(&f.path).await.expect("the history reads");
        assert_eq!(history.len(), 1);
        assert_eq!(
            (history[0].version, history[0].kind, history[0].etag),
            (1, VersionKind::Create, Some(Etag::of(&f.bytes)))
        );
        assert_eq!(store.get(&f.path).await.expect("the file reads").bytes, f.bytes);
    }
    let changes = store.poll(&before.marks).await.expect("the poll works");
    assert_eq!(changes.changed.len(), 12, "the seed is a writer: a poll sees each file");
    assert!(marks_of(&changes.marks) > marks_of(&before.marks));
}

/// 2.29, 2.31 (second start): the same folder. Nothing is new: no version, no change number, no revision.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_a_second_seed_of_the_same_folder_writes_nothing() {
    let harness = open().await;
    let store = pg(&harness);
    let files = folder(8);
    store.seed_files(&files).await.expect("the first seed works");
    let loaded = store.load().await.expect("the load works");
    let report = store.seed_files(&files).await.expect("the second seed works");
    assert_eq!(counts(&report), (8, 0, 8, 0, 0));
    let after = store.load().await.expect("the load works");
    assert_eq!((after.revision, marks_of(&after.marks)), (loaded.revision, marks_of(&loaded.marks)));
    for f in &files {
        assert_eq!(kinds(&store, f.path.as_str()).await, vec![(1, VersionKind::Create)]);
    }
}

/// 2.29, 2.31: a file edited in the page is kept. The seed counts it `kept` and names the path. A file that an
/// outside writer changed in the store counts `kept` too. Bytes and head version do not change.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_an_edited_file_and_a_file_changed_in_the_store_are_kept() {
    let harness = open().await;
    let store = pg(&harness);
    let files = folder(5);
    store.seed_files(&files).await.expect("the first seed works");
    let edited = store.get(&files[1].path).await.expect("the file reads");
    let saved = store
        .put(&files[1].path, b"edited: true\n", &Precondition::Etag(edited.etag))
        .await
        .expect("the page saves the file");
    harness.change_outside(files[3].path.as_str(), b"outside: true\n").await;
    let report = store.seed_files(&files).await.expect("the second seed works");
    assert_eq!(counts(&report), (5, 0, 3, 2, 0));
    assert_eq!(report.kept_paths, vec![files[1].path.clone(), files[3].path.clone()]);
    let now = store.get(&files[1].path).await.expect("the file reads");
    assert_eq!((now.bytes.as_slice(), now.version, now.etag), (&b"edited: true\n"[..], 2, saved.etag));
    assert_eq!(kinds(&store, files[1].path.as_str()).await, vec![(1, VersionKind::Create), (2, VersionKind::Save)]);
    assert_eq!(store.get(&files[3].path).await.expect("the file reads").bytes, b"outside: true\n");
    assert_eq!(
        kinds(&store, files[3].path.as_str()).await,
        vec![(1, VersionKind::Create)],
        "the seed wrote no version"
    );
}

/// 2.29, 2.31: a path that `import-volume` deleted is not created again. `deleted` counts it, `kept` does not, and the
/// head version stays `delete`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_a_path_with_a_delete_head_is_not_created_again() {
    let harness = open().await;
    let store = pg(&harness);
    let files = folder(4);
    store.seed_files(&files).await.expect("the first seed works");
    // The import keeps the first two files and deletes the other two.
    store.import_volume(&files[..2]).await.expect("the import works");
    let loaded = store.load().await.expect("the load works");
    let report = store.seed_files(&files).await.expect("the second seed works");
    assert_eq!(counts(&report), (4, 0, 2, 0, 2));
    assert!(report.kept_paths.is_empty());
    for f in &files[2..] {
        assert_eq!(kinds(&store, f.path.as_str()).await.last().map(|v| v.1), Some(VersionKind::Delete));
        assert_eq!(store.get(&f.path).await.unwrap_err(), StoreError::NotFound);
    }
    assert_eq!(store.load().await.expect("the load works").revision, loaded.revision);
}

/// 2.29, 2.31 (kept paths): more `kept` files than the bound. `kept` holds the full count and `kept_paths` holds the
/// first paths of the bound, in the byte order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_the_kept_paths_stop_at_the_bound_in_the_byte_order() {
    let harness = open().await;
    let store = pg(&harness);
    let held: Vec<NewFileBytes> =
        (0..60).map(|i| file(&format!("files/k{i:03}.txt"), &format!("held: {i}\n"))).collect();
    store.create_files(&held).await.expect("the files exist");
    // The seed folder has the same paths with other bytes, given in the reverse order.
    let mut folder: Vec<NewFileBytes> =
        (0..60).map(|i| file(&format!("files/k{i:03}.txt"), &format!("folder: {i}\n"))).collect();
    folder.reverse();
    let report = store.seed_files(&folder).await.expect("the seed works");
    assert_eq!(counts(&report), (60, 0, 0, 60, 0));
    assert_eq!(report.kept_paths.len(), SEED_KEPT_PATHS_MAX);
    let expected: Vec<RelPath> = (0..SEED_KEPT_PATHS_MAX).map(|i| path(&format!("files/k{i:03}.txt"))).collect();
    assert_eq!(report.kept_paths, expected);
}

/// 2.29, 2.31 (two instances): two instances seed one empty store at the same time. Each path has one version, no
/// call gives an error, and the sum of the `created` counts is N.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_two_instances_that_seed_together_write_each_path_one_time() {
    let harness = open().await;
    let (first, second) = (pg(&harness), second_instance(&harness).await);
    let files = folder(40);
    let (one, two) = tokio::join!(first.seed_files(&files), second.seed_files(&files));
    let (one, two) = (one.expect("the first seed works"), two.expect("the second seed works"));
    assert_eq!(one.created + two.created, 40);
    assert_eq!(one.created + one.unchanged, 40);
    assert_eq!(two.created + two.unchanged, 40);
    assert_eq!((one.kept, one.deleted, two.kept, two.deleted), (0, 0, 0, 0));
    for f in &files {
        assert_eq!(kinds(&first, f.path.as_str()).await, vec![(1, VersionKind::Create)]);
    }
    assert_eq!(first.load().await.expect("the load works").files.len(), 40);
}

/// 2.29, 2.31 (a crash): a fault stops the seed after K files. The next call gives `created = N - K` and
/// `unchanged = K`. Each path has one version.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_a_fault_leaves_a_prefix_and_the_next_seed_completes_it() {
    let harness = open().await;
    let store = pg(&harness);
    let files = folder(10);
    store.fail_next_seed_after(4);
    let error = store.seed_files(&files).await.expect_err("the fault stops the seed");
    assert!(matches!(error, StoreError::Unavailable(_)), "{error:?}");
    let held = store.load().await.expect("the load works").files;
    assert_eq!(held.len(), 4, "the files that the seed wrote stay");
    let names: Vec<&str> = held.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(names, ["playbooks/p000.yml", "playbooks/p001.yml", "playbooks/p002.yml", "playbooks/p003.yml"]);
    let report = store.seed_files(&files).await.expect("the next seed works");
    assert_eq!(counts(&report), (10, 6, 4, 0, 0));
    for f in &files {
        assert_eq!(kinds(&store, f.path.as_str()).await, vec![(1, VersionKind::Create)]);
    }
}

/// 2.29, 2.30: the new files must fit. When `E + m` is above `limits.max_volume_files`, the call gives
/// `limit_exceeded` with the key, before it writes a file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_30_the_seed_stops_before_it_writes_when_the_new_files_go_above_the_limit_of_files() {
    let harness = open().await;
    let store = pg(&harness);
    let room = usize::try_from(FILE_LIMITS.max_volume_files).expect("a small limit") - 3;
    let fill: Vec<NewFileBytes> = (0..room).map(|n| file(&format!("files/f{n:03}.txt"), "x\n")).collect();
    store.create_files(&fill).await.expect("the files fit");
    let loaded = store.load().await.expect("the load works");
    // Three new files fit. Four new files do not, and the call writes none of them.
    let new = |n: usize| (0..n).map(|i| file(&format!("playbooks/n{i}.yml"), "n: 1\n")).collect::<Vec<_>>();
    let error = store.seed_files(&new(4)).await.expect_err("four files do not fit");
    let max = u64::from(FILE_LIMITS.max_volume_files);
    assert_eq!(error, StoreError::LimitExceeded { limit: "limits.max_volume_files", max });
    assert_eq!(store.load().await.expect("the load works").revision, loaded.revision, "nothing was written");
    // The held files come with the new ones: only the new files count.
    let mut mixed = new(3);
    mixed.extend(fill.iter().take(10).cloned());
    let report = store.seed_files(&mixed).await.expect("three new files fit");
    assert_eq!(counts(&report), (13, 3, 10, 0, 0));
}

/// 2.29, 2.30: the same with the bytes and `limits.max_volume_bytes`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_30_the_seed_stops_before_it_writes_when_the_new_files_go_above_the_limit_of_bytes() {
    let harness = open().await;
    let store = pg(&harness);
    let size = usize::try_from(FILE_LIMITS.max_file_bytes).expect("a small limit");
    let count = usize::try_from(FILE_LIMITS.max_volume_bytes / FILE_LIMITS.max_file_bytes).expect("a small count");
    let mut text = "x".repeat(size - 1);
    text.push('\n');
    let fill: Vec<NewFileBytes> = (0..count - 1).map(|n| file(&format!("files/b{n:02}.txt"), &text)).collect();
    store.create_files(&fill).await.expect("the big files fit");
    let loaded = store.load().await.expect("the load works");
    // One big file fits. A small file with it does not.
    let error = store
        .seed_files(&[file("files/last.txt", &text), file("files/small.txt", "x\n")])
        .await
        .expect_err("the two files do not fit");
    let max = FILE_LIMITS.max_volume_bytes;
    assert_eq!(error, StoreError::LimitExceeded { limit: "limits.max_volume_bytes", max });
    assert_eq!(store.load().await.expect("the load works").revision, loaded.revision, "nothing was written");
    let report = store.seed_files(&[file("files/last.txt", &text)]).await.expect("one big file fits");
    assert_eq!(counts(&report), (1, 1, 0, 0, 0));
}

/// 2.29, 2.31: a store above a limit and a folder with no new file. The seed does not stop for the limit. It
/// counts `unchanged` and `kept`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_a_store_above_a_limit_and_a_folder_with_no_new_file_is_not_a_stop() {
    let harness = open().await;
    let store = pg(&harness);
    let total = usize::try_from(FILE_LIMITS.max_volume_files).expect("a small limit") + 5;
    // An outside writer fills the store above the limit.
    for n in 0..total {
        harness.change_outside(&format!("files/o{n:03}.txt"), b"x\n").await;
    }
    let held: Vec<NewFileBytes> = (0..6).map(|n| file(&format!("files/o{n:03}.txt"), "x\n")).collect();
    let mut folder = held.clone();
    folder[5] = file("files/o005.txt", "other\n");
    let report = store.seed_files(&folder).await.expect("a store above a limit is no stop with no new file");
    assert_eq!(counts(&report), (6, 0, 5, 1, 0));
    // One new file makes the call stop, and it names the limit.
    folder.push(file("playbooks/new.yml", "n: 1\n"));
    let error = store.seed_files(&folder).await.expect_err("a new file above the limit");
    let max = u64::from(FILE_LIMITS.max_volume_files);
    assert_eq!(error, StoreError::LimitExceeded { limit: "limits.max_volume_files", max });
}

/// 2.29, 2.30, step 3: the limits are checked again inside the transaction of each file, so a write of another
/// instance between the read and the write cannot take the store above a limit. `seed_file` has no pre-read, so
/// it shows the check of the transaction. A stop leaves nothing for the file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_30_the_transaction_of_a_seeded_file_checks_the_limits_again() {
    let harness = open().await;
    let store = pg(&harness);
    let room = usize::try_from(FILE_LIMITS.max_volume_files).expect("a small limit");
    let fill: Vec<NewFileBytes> = (0..room).map(|n| file(&format!("files/f{n:03}.txt"), "x\n")).collect();
    store.create_files(&fill).await.expect("the files fit");
    let error = store.seed_file(&path("playbooks/late.yml"), b"late: 1\n").await.expect_err("no room");
    let max = u64::from(FILE_LIMITS.max_volume_files);
    assert_eq!(error, StoreError::LimitExceeded { limit: "limits.max_volume_files", max });
    assert!(store.history(&path("playbooks/late.yml")).await.expect("the history reads").is_empty());
    // A held path is counted even when the store is full.
    assert_eq!(store.seed_file(&path("files/f000.txt"), b"x\n").await.unwrap(), SeedOutcome::Unchanged);
}

/// 2.29: the seed refuses a list that breaks a rule before it writes. A path two times, an excluded path and bytes
/// that break 2.4 stop the call. An empty list writes nothing and counts nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_the_seed_refuses_a_bad_list_before_it_writes() {
    let harness = open().await;
    let store = pg(&harness);
    let loaded = store.load().await.expect("the load works");
    let twice = [file("playbooks/a.yml", "a: 1\n"), file("playbooks/a.yml", "a: 1\n")];
    assert!(matches!(store.seed_files(&twice).await, Err(StoreError::InvalidFile(_))));
    let excluded = [file("playbooks/a.yml", "a: 1\n"), file(&format!("{EXCLUDED_DIR}/x.yml"), "a: 1\n")];
    assert_eq!(store.seed_files(&excluded).await.unwrap_err(), StoreError::NotFound);
    let bad = [file("playbooks/a.yml", "a: 1\n"), NewFileBytes { path: path("playbooks/b.yml"), bytes: vec![0xff] }];
    assert!(matches!(store.seed_files(&bad).await, Err(StoreError::InvalidFile(_))));
    assert_eq!(store.load().await.expect("the load works").revision, loaded.revision, "nothing was written");
    assert_eq!(counts(&store.seed_files(&[]).await.expect("an empty list works")), (0, 0, 0, 0, 0));
}

/// 2.32: a read-only store takes no connection and no lock for a write. A transaction that holds the row of the
/// volume and the barrier in exclusive mode does not delay the answer `ReadOnly`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_32_a_refused_write_takes_no_lock() {
    let harness = FileHarness::open_read_only(Profile::Postgres, &[("playbooks/a.yml", "a: 1\n")]).await;
    let store = pg(&harness);
    let mut admin = harness.database().expect("the database").admin_session().await;
    let tx = admin.transaction().await.expect("a transaction");
    tx.execute("SELECT 1 FROM volumes FOR UPDATE", &[]).await.expect("the lock of the row");
    tx.execute("SELECT pg_advisory_xact_lock($1)", &[&pupitre_store::postgres::files::BARRIER_LOCK])
        .await
        .expect("the barrier");
    let answer = tokio::time::timeout(Duration::from_secs(2), async {
        let put = store.put(&path("playbooks/a.yml"), b"a: 2\n", &Precondition::Create).await;
        let seed = store.seed_files(&folder(2)).await;
        let import = store.import_raw(&[]).await;
        (put.unwrap_err(), seed.unwrap_err(), import.unwrap_err())
    })
    .await
    .expect("a refused write does not wait for a lock");
    assert_eq!(answer, (StoreError::ReadOnly, StoreError::ReadOnly, StoreError::ReadOnly));
    tx.rollback().await.expect("the rollback");
}

/// 2.32: a read-only store never writes the tables `files` and `file_versions`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_32_a_read_only_store_leaves_the_file_tables_as_they_are() {
    let harness = FileHarness::open_read_only(Profile::Postgres, &[("playbooks/a.yml", "a: 1\n")]).await;
    let store = pg(&harness);
    let admin = harness.database().expect("the database").admin_session().await;
    let state = || async {
        let files = admin.query("SELECT path, version, change_seq FROM files ORDER BY path", &[]).await.expect("rows");
        let versions =
            admin.query("SELECT path, version FROM file_versions ORDER BY path, version", &[]).await.expect("rows");
        let key = |rows: &[tokio_postgres::Row]| {
            rows.iter().map(|r| format!("{:?}", (r.get::<_, String>(0), r.get::<_, i64>(1)))).collect::<Vec<_>>()
        };
        (key(&files), key(&versions), files.iter().map(|r| r.get::<_, i64>(2)).collect::<Vec<_>>())
    };
    let before = state().await;
    assert_eq!(before.0.len(), 1);
    let _ = store.put(&path("playbooks/a.yml"), b"a: 2\n", &Precondition::Create).await;
    let _ = store.create_files(&[file("playbooks/b.yml", "b: 1\n")]).await;
    let _ = store.seed_file(&path("playbooks/c.yml"), b"c: 1\n").await;
    let _ = store.import_raw(&[]).await;
    assert_eq!(state().await, before);
    // The run tables stay writable: the store of the runs is a separate object on the same database.
    let runs = PgRunStore::open(&harness.database().expect("the database").settings(&SECRET)).await;
    assert!(runs.is_ok(), "the run store opens on the database of a read-only file store");
}

/// 2.32: a read-only store opens with any `history_keep`: the value is not read. A store that is not read-only
/// refuses a value outside 1 to 10000.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_32_a_read_only_store_does_not_read_history_keep() {
    let harness = open().await;
    let db = harness.database().expect("the database");
    let runs = PgRunStore::open(&db.settings(&SECRET)).await.expect("the run store opens");
    let settings =
        |read_only: bool, history_keep: u32| PgFilesSettings { read_only, history_keep, ..pg_files_settings() };
    for keep in [0, 10_001] {
        let error = PgFileStore::open(runs.shared(), &settings(false, keep)).await.expect_err("a bad value");
        assert!(error.to_string().contains("storage.volume.history_keep"), "{error}");
        PgFileStore::open(runs.shared(), &settings(true, keep)).await.expect("a read-only store reads no history_keep");
    }
}

/// 2.32: the store holds no file when the table `files` has no live file. A row of a deleted file is no file. A store
/// above a limit is not empty.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_32_the_store_holds_no_file_when_the_table_has_no_live_file() {
    let harness = open().await;
    let store = pg(&harness);
    assert!(store.holds_no_file().await.expect("the check works"));
    store.seed_files(&folder(2)).await.expect("the seed works");
    assert!(!store.holds_no_file().await.expect("the check works"));
    store.import_volume(&[]).await.expect("the import deletes both files");
    assert!(store.load().await.expect("the load works").files.is_empty());
    assert!(store.holds_no_file().await.expect("the check works"), "a deleted file is no file: the rows stay");
}

/// A store on the database of the harness with `max_volume_files = files`. It is an instance of its own.
async fn store_with_limit(harness: &FileHarness, files: u32) -> PgFileStore {
    let db = harness.database().expect("the database");
    let runs = PgRunStore::open(&db.settings(&SECRET)).await.expect("the store opens");
    let mut settings = pg_files_settings();
    settings.limits.max_volume_files = files;
    settings.limits.max_volume_bytes = 1 << 30;
    PgFileStore::open(runs.shared(), &settings).await.expect("the files open")
}

/// `n` files of one inventory, from the number `first`.
fn many(first: usize, n: usize) -> Vec<NewFileBytes> {
    (first..first + n).map(|i| file(&format!("inventories/lab/group_vars/g{i:05}.yml"), &format!("x: {i}\n"))).collect()
}

/// 2.29, 2.30: the seed reads the counts of the store one time for a folder. A file of the folder costs the same
/// at the start and at the end, so the time of the seed grows with the count of files and not with its square.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_the_seed_reads_the_counts_one_time_for_a_folder() {
    let harness = open().await;
    let store = store_with_limit(&harness, 1000).await;
    let report = store.seed_files(&many(0, 300)).await.expect("the seed works");
    assert_eq!(counts(&report), (300, 300, 0, 0, 0));
    assert_eq!(store.counts_reads(), 1, "one read for the folder, none for each file");
    assert_eq!(store.load().await.expect("the load works").files.len(), 300);
    // The same folder again: each path is held, and no file writes.
    let report = store.seed_files(&many(0, 300)).await.expect("the seed works");
    assert_eq!(counts(&report), (300, 0, 300, 0, 0));
}

/// 2.30: a write of another instance between two files of the seed makes the seed read the counts again, so the
/// limit holds for the sum of both writers. The seed holds its counts only while no other write changed the table.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_30_a_write_of_another_instance_makes_the_seed_read_the_counts_again() {
    let harness = open().await;
    let seeding = store_with_limit(&harness, 20).await;
    let other = store_with_limit(&harness, 20).await;
    let reached = std::sync::Arc::new(tokio::sync::Notify::new());
    let resume = std::sync::Arc::new(tokio::sync::Notify::new());
    seeding.gate_next_seed_after(5, reached.clone(), resume.clone());
    let task = {
        let seeding = seeding.clone();
        tokio::spawn(async move { seeding.seed_files(&many(0, 10)).await })
    };
    reached.notified().await;
    assert_eq!(seeding.counts_reads(), 1);
    // Five files of the seed are in the store. The other instance adds twelve: 17 files.
    other.create_files(&many(100, 12)).await.expect("the files fit");
    resume.notify_one();
    let error = task.await.expect("the task ends").expect_err("the seed goes above the limit");
    assert_eq!(error, StoreError::LimitExceeded { limit: "limits.max_volume_files", max: 20 });
    assert_eq!(seeding.counts_reads(), 2, "one read after the write of the other instance, then none");
    assert_eq!(other.load().await.expect("the load works").files.len(), 20, "the files stop at the limit");
}

/// 2.29: the seed hashes a held row only when its length is the length of the file of the folder. A stored row of
/// another length is `kept`, and one with the same length and the same bytes is `unchanged`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_a_held_row_is_compared_by_length_first() {
    let harness = open().await;
    let store = pg(&harness);
    store
        .create_files(&[file("a.yml", "a: 1\n"), file("b.yml", "b: 2\n"), file("c.yml", "c: 3\n")])
        .await
        .expect("the files are made");
    let folder = [file("a.yml", "a: 1\n"), file("b.yml", "b: 22\n"), file("c.yml", "c: 4\n"), file("d.yml", "d: 1\n")];
    let report = store.seed_files(&folder).await.expect("the seed works");
    assert_eq!(counts(&report), (4, 1, 1, 2, 0));
    let kept: Vec<&str> = report.kept_paths.iter().map(RelPath::as_str).collect();
    assert_eq!(kept, ["b.yml", "c.yml"]);
    // `a.yml` and `c.yml` have the length of the file of the folder, so the read hashed them. `b.yml` has another
    // length, so the read did not hash it. `d.yml` is not stored.
    assert_eq!(store.hashed_rows(), 2, "a row of another length is not hashed");
}

/// The rounds of a test of the order of the statements. A new pool starts with an empty cache of prepared
/// statements, and the old order of the statements depended on the answers of the server to the first prepare. So
/// many rounds make the fault show with a high probability. The rounds of a test share one database: each round
/// empties the two tables of the files and makes new pools.
const COLD_ROUNDS: usize = 100;

/// Empty the tables of the files, so the next round starts with an empty store.
async fn empty_the_files(admin: &tokio_postgres::Client) {
    admin.batch_execute("TRUNCATE files, file_versions").await.expect("the tables are emptied");
}

/// Wait until a session of the database waits for a lock. The answer is the process id of that session.
async fn wait_for_a_lock_wait(admin: &tokio_postgres::Client) -> i32 {
    for _ in 0..200 {
        let row = admin
            .query_opt(
                "SELECT pid FROM pg_stat_activity \
                 WHERE datname = current_database() AND wait_event_type = 'Lock' AND pid <> pg_backend_pid()",
                &[],
            )
            .await
            .expect("the activity reads");
        if let Some(row) = row {
            return row.get(0);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no session waits for a lock");
}

/// A person who writes the table `files` outside Pupitre, in the order of 2.19: the barrier in shared mode, then
/// the rows with a new change number, then the end of the transaction. The session holds the row of the volume
/// before this call, so the writer does not need it again.
async fn outside_write(admin: &tokio_postgres::Client, paths: &str, bytes: &str) {
    admin
        .batch_execute(&format!(
            "SELECT pg_advisory_xact_lock_shared({barrier}); \
             INSERT INTO file_versions (volume, path, version, kind, bytes, etag, saved_at) \
                 SELECT 'ops', p, 1, 'create', {bytes}, sha256({bytes}), now() FROM ({paths}) AS t(p); \
             INSERT INTO files (volume, path, bytes, etag, version, change_seq, updated_at) \
                 SELECT 'ops', p, {bytes}, sha256({bytes}), 1, nextval('pupitre_change_seq'), now() FROM ({paths}) AS t(p); \
             COMMIT",
            barrier = pupitre_store::postgres::files::BARRIER_LOCK,
        ))
        .await
        .expect("the outside write");
}

/// 2.19, 2.29: the volume row is the first lock of the seed, and each read of a file comes after it, also on the
/// first file of a new connection. An outside writer holds the row, adds files, and commits while the seed waits.
/// The seed reads the counts again and stops on the limit: it never goes above `max_volume_files`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_a_seed_behind_an_outside_writer_on_a_new_pool_stops_on_the_limit() {
    let harness = open().await;
    let other = pg(&harness);
    let admin = harness.database().expect("the database").admin_session().await;
    for round in 0..COLD_ROUNDS {
        empty_the_files(&admin).await;
        other.create_files(&many(500, 1)).await.expect("one file is in the store");
        let seeding = store_with_limit(&harness, 10).await;
        admin
            .batch_execute("BEGIN; SELECT 1 FROM volumes WHERE id = 'ops' FOR UPDATE")
            .await
            .expect("the outside session holds the volume");
        let task = tokio::spawn(async move { seeding.seed_files(&many(0, 5)).await });
        let _ = wait_for_a_lock_wait(&admin).await;
        outside_write(
            &admin,
            "SELECT 'inventories/lab/group_vars/h' || lpad(i::text, 5, '0') || '.yml' FROM generate_series(1, 8) AS i",
            "convert_to('y: 1' || chr(10), 'UTF8')",
        )
        .await;
        let result = task.await.expect("the task ends");
        assert_eq!(
            result.as_ref().err(),
            Some(&StoreError::LimitExceeded { limit: "limits.max_volume_files", max: 10 }),
            "round {round}: the seed stops on the limit, it gave {result:?}"
        );
        let live = other.load().await.expect("the load works").files.len();
        assert_eq!(live, 10, "round {round}: the store holds the limit and no more files");
    }
}

/// 2.19: the volume row is the first lock of the first file of a seed, on a new pool. While an outside session holds
/// the row, the session of the seed waits for it and holds no advisory lock: the barrier comes after the row.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_19_a_seed_waits_for_the_volume_row_before_it_takes_the_barrier_on_a_new_pool() {
    let harness = open().await;
    let admin = harness.database().expect("the database").admin_session().await;
    for round in 0..COLD_ROUNDS {
        empty_the_files(&admin).await;
        let seeding = store_with_limit(&harness, 1000).await;
        admin
            .batch_execute("BEGIN; SELECT 1 FROM volumes WHERE id = 'ops' FOR UPDATE")
            .await
            .expect("the outside session holds the volume");
        let task = tokio::spawn(async move { seeding.seed_files(&many(0, 1)).await });
        let waiting = wait_for_a_lock_wait(&admin).await;
        let barrier = admin
            .query_one(
                "SELECT count(*)::bigint FROM pg_locks WHERE pid = $1 AND locktype = 'advisory' AND granted",
                &[&waiting],
            )
            .await
            .expect("the locks read")
            .get::<_, i64>(0);
        admin.batch_execute("COMMIT").await.expect("the outside session ends");
        let report = task.await.expect("the task ends").expect("the seed works");
        assert_eq!(counts(&report), (1, 1, 0, 0, 0), "round {round}");
        assert_eq!(barrier, 0, "round {round}: the seed held the barrier while it waited for the row of the volume");
    }
}

/// 2.19, 2.29: a path that an outside writer made while the seed waited for the volume is held. The seed counts it
/// `kept`: it never writes a second version of the path.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_a_seed_behind_an_outside_writer_on_a_new_pool_keeps_the_path_that_the_writer_made() {
    let harness = open().await;
    let store = pg(&harness);
    let admin = harness.database().expect("the database").admin_session().await;
    for round in 0..COLD_ROUNDS {
        empty_the_files(&admin).await;
        let seeding = store_with_limit(&harness, 1000).await;
        admin
            .batch_execute("BEGIN; SELECT 1 FROM volumes WHERE id = 'ops' FOR UPDATE")
            .await
            .expect("the outside session holds the volume");
        let task = tokio::spawn(async move { seeding.seed_files(&many(0, 5)).await });
        wait_for_a_lock_wait(&admin).await;
        outside_write(
            &admin,
            "SELECT 'inventories/lab/group_vars/g00000.yml'",
            "convert_to('other: 1' || chr(10), 'UTF8')",
        )
        .await;
        let report = task.await.expect("the task ends").expect("the seed works");
        assert_eq!(counts(&report), (5, 4, 0, 1, 0), "round {round}: one path is kept, four are new");
        let held = path("inventories/lab/group_vars/g00000.yml");
        assert_eq!(kinds(&store, held.as_str()).await, vec![(1, VersionKind::Create)], "round {round}");
        assert_eq!(store.get(&held).await.expect("the file reads").bytes, b"other: 1\n", "round {round}");
    }
}

/// 2.19, 2.29: two seeds of one folder start together on an empty store, each on a new pool. Each path has the
/// version 1 only.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_two_seeds_of_one_folder_on_new_pools_write_one_version_for_each_path() {
    let harness = open().await;
    let store = pg(&harness);
    let admin = harness.database().expect("the database").admin_session().await;
    for round in 0..COLD_ROUNDS {
        empty_the_files(&admin).await;
        let first = store_with_limit(&harness, 1000).await;
        let second = store_with_limit(&harness, 1000).await;
        let (a, b) = tokio::join!(
            tokio::spawn(async move { first.seed_files(&many(0, 6)).await }),
            tokio::spawn(async move { second.seed_files(&many(0, 6)).await })
        );
        let (a, b) =
            (a.expect("the task ends").expect("the seed works"), b.expect("the task ends").expect("the seed works"));
        assert_eq!(a.created + b.created, 6, "round {round}: each file is created one time: {a:?} {b:?}");
        for f in many(0, 6) {
            assert_eq!(kinds(&store, f.path.as_str()).await, vec![(1, VersionKind::Create)], "round {round}");
        }
    }
}

/// 2.29: the seed of a large folder on an empty store stays fast. The statements of one file go to the server
/// together, so a file costs a few round trips. The bound is a loose limit for a slow runner. The real guard against
/// the quadratic case is the test `p2_29_the_seed_reads_the_counts_one_time_for_a_folder`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_the_seed_of_5001_files_on_an_empty_store_takes_seconds() {
    let harness = open().await;
    let store = store_with_limit(&harness, 6000).await;
    let started = std::time::Instant::now();
    let report = store.seed_files(&many(0, 5001)).await.expect("the seed works");
    let took = started.elapsed();
    eprintln!("seed of 5001 files: {took:?}");
    assert_eq!(counts(&report), (5001, 5001, 0, 0, 0));
    assert!(took < Duration::from_secs(120), "the seed took {took:?}");
}
