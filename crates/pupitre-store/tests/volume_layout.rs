// SPDX-License-Identifier: MIT OR Apache-2.0
//! The profile `volume` (8.12, row Store profiles): the layout on disk, the locks, the modes, the rescan, the
//! external changes, the versions, the limits and the path safety (2.15, 2.16, 2.17, 2.30, 7.7).

use std::collections::BTreeSet;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use pupitre_core::etag::Etag;
use pupitre_core::folder::model::{FileEntry, FileMap, FolderLimits, Layout, RelPath};
use pupitre_core::json::{self, ReadLimits};
use pupitre_store::types::{Marks, NewFileBytes, Precondition, StoreError, VersionKind};
use pupitre_store::volume::{VolumeSettings, merge_rejected, refused_files};
use pupitre_store::{FileStore, VolumeFileStore};

fn rp(text: &str) -> RelPath {
    RelPath::parse(text, 12).expect("a valid path")
}

fn limits() -> FolderLimits {
    FolderLimits {
        max_volume_files: 200,
        max_volume_bytes: 1_048_576,
        max_file_bytes: 65_536,
        max_file_depth: 6,
        max_inventories: 10,
        max_hosts_per_inventory: 100,
        max_playbooks: 50,
        max_yaml_depth: 32,
    }
}

struct Fixture {
    dir: tempfile::TempDir,
    root: PathBuf,
    settings: VolumeSettings,
    store: VolumeFileStore,
}

fn settings_in(dir: &Path, limits: FolderLimits, keep: u32) -> VolumeSettings {
    VolumeSettings {
        path: dir.join("volume"),
        sqlite_path: dir.join("state.sqlite"),
        layout: Layout {
            inventories_dir: rp("inventories"),
            playbooks_dir: rp("playbooks"),
            excluded_dirs: vec![rp("excluded")],
        },
        limits,
        history_keep: keep,
        read_only: false,
    }
}

/// Make the folders of an empty volume, without a store.
fn make_folders(dir: &Path) -> PathBuf {
    let root = dir.join("volume");
    for folder in [root.clone(), root.join("inventories"), root.join("playbooks")] {
        std::fs::create_dir(&folder).expect("a folder can be made");
    }
    root
}

fn fixture_with(limits: FolderLimits, keep: u32) -> Fixture {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = make_folders(dir.path());
    let settings = settings_in(dir.path(), limits, keep);
    let store = VolumeFileStore::open(&settings).expect("the volume opens");
    Fixture { dir, root, settings, store }
}

fn fixture() -> Fixture {
    fixture_with(limits(), 5)
}

/// A child process that a test starts holds a copy of every open file of the test binary until its `exec`, and `flock` stays
/// while any copy is open. A test that closes a store and opens it again (2.16) then sees `Locked` by chance, when another
/// test starts a child at that time. So the test that starts a child takes this lock for writing, and the tests that open again
/// take it for reading.
static CHILD_GUARD: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

async fn create(store: &VolumeFileStore, at: &str, text: &str) -> pupitre_store::types::Written {
    store.put(&rp(at), text.as_bytes(), &Precondition::Create).await.expect("the create works")
}

/// Each entry below a folder, as paths relative to it, with a `/` after a folder.
fn listing(root: &Path) -> BTreeSet<String> {
    fn walk(dir: &Path, prefix: &str, out: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(dir).expect("the folder reads") {
            let entry = entry.expect("an entry");
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = entry.file_type().expect("a type");
            if kind.is_dir() {
                out.insert(format!("{prefix}{name}/"));
                walk(&entry.path(), &format!("{prefix}{name}/"), out);
            } else {
                out.insert(format!("{prefix}{name}"));
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(root, "", &mut out);
    out
}

fn mode_of(path: &Path) -> u32 {
    std::fs::metadata(path).expect("the entry exists").permissions().mode() & 0o7777
}

fn is_root() -> bool {
    rustix::process::geteuid().is_root()
}

// ---------------------------------------------------------------------------------------------
// 2.16: the folder on disk.

/// 2.16: the store writes an edited file, a created file and `.history/`. Nothing else.
#[tokio::test(flavor = "multi_thread")]
async fn p2_16_nothing_is_written_into_the_volume_except_files_and_history() {
    let f = fixture();
    std::fs::write(f.root.join("playbooks/old.yml"), "old: 1\n").unwrap();
    let before = listing(&f.root);
    let loaded = f.store.load().await.unwrap();
    f.store.poll(&loaded.marks).await.unwrap();
    f.store.get(&rp("playbooks/old.yml")).await.unwrap();
    assert_eq!(listing(&f.root), before, "a read and a rescan write nothing");

    let new = create(&f.store, "playbooks/new.yml", "new: 1\n").await;
    f.store.put(&rp("playbooks/new.yml"), b"new: 2\n", &Precondition::Etag(new.etag)).await.unwrap();
    f.store.put(&rp("playbooks/old.yml"), b"old: 2\n", &Precondition::Etag(Etag::of(b"old: 1\n"))).await.unwrap();
    f.store
        .create_files(&[NewFileBytes { path: rp("inventories/prod/hosts.yml"), bytes: b"all: {}\n".to_vec() }])
        .await
        .unwrap();

    let after = listing(&f.root);
    let outside_history: BTreeSet<&str> =
        after.iter().map(String::as_str).filter(|p| !p.starts_with(".history")).collect();
    let expected: BTreeSet<&str> = [
        "inventories/",
        "inventories/prod/",
        "inventories/prod/hosts.yml",
        "playbooks/",
        "playbooks/new.yml",
        "playbooks/old.yml",
    ]
    .into_iter()
    .collect();
    assert_eq!(outside_history, expected);
    // The versions have the form of 2.16 and nothing else is in `.history/`: no temporary file stays.
    let history: Vec<&str> =
        after.iter().map(String::as_str).filter(|p| p.starts_with(".history") && !p.ends_with('/')).collect();
    for path in &history {
        let name = path.rsplit('/').next().unwrap();
        assert!(name.ends_with(".bin") || name.ends_with(".meta.json"), "unexpected file {path}");
        assert_eq!(name.split('.').next().unwrap().len(), 10, "{path}");
    }
    assert!(history.contains(&".history/playbooks/old.yml/0000000001.bin"), "the external version of old.yml");
    assert!(history.contains(&".history/playbooks/new.yml/0000000002.meta.json"));
    // No lock file and no `.pupitre/` folder in the volume.
    assert!(!after.iter().any(|p| p.contains("lock") || p.starts_with(".pupitre")));
}

/// 2.16: the modes. A new file gets 0640 and a new folder 0750. A replaced file keeps its mode.
#[tokio::test(flavor = "multi_thread")]
async fn p2_16_modes_of_new_and_replaced_files() {
    let f = fixture();
    let first = create(&f.store, "playbooks/sub/new.yml", "a: 1\n").await;
    assert_eq!(mode_of(&f.root.join("playbooks/sub/new.yml")), 0o640);
    assert_eq!(mode_of(&f.root.join("playbooks/sub")), 0o750);
    assert_eq!(mode_of(&f.root.join(".history")), 0o750);
    assert_eq!(mode_of(&f.root.join(".history/playbooks/sub/new.yml")), 0o750);
    assert_eq!(mode_of(&f.root.join(".history/playbooks/sub/new.yml/0000000001.bin")), 0o640);
    assert_eq!(mode_of(&f.root.join(".history/playbooks/sub/new.yml/0000000001.meta.json")), 0o640);
    // A file that a person made with another mode keeps it (2.12 step 6).
    std::fs::set_permissions(f.root.join("playbooks/sub/new.yml"), std::fs::Permissions::from_mode(0o664)).unwrap();
    f.store.put(&rp("playbooks/sub/new.yml"), b"a: 2\n", &Precondition::Etag(first.etag)).await.unwrap();
    assert_eq!(mode_of(&f.root.join("playbooks/sub/new.yml")), 0o664);
}

/// 2.16: a second open of the volume cannot take the `flock` of the folder.
#[tokio::test(flavor = "multi_thread")]
async fn p2_16_a_second_open_of_the_folder_cannot_take_the_flock() {
    let f = fixture();
    let other_sqlite = f.dir.path().join("other.sqlite");
    let mut second = f.settings.clone();
    second.sqlite_path = other_sqlite;
    match VolumeFileStore::open(&second) {
        Err(StoreError::Locked { path }) => assert!(path.ends_with("volume"), "{path}"),
        other => panic!("expected Locked, got {other:?}"),
    }
}

/// 2.16: the store also holds the lock of `<storage.sqlite.path>.lock`.
#[tokio::test(flavor = "multi_thread")]
async fn p2_16_the_lock_of_the_sqlite_file_is_taken() {
    let f = fixture();
    assert!(f.dir.path().join("state.sqlite.lock").exists());
    assert_eq!(mode_of(&f.dir.path().join("state.sqlite.lock")), 0o600);
    // Another volume with the same SQLite path cannot start.
    let other_dir = f.dir.path().join("other");
    std::fs::create_dir(&other_dir).unwrap();
    let other_root = make_folders(&other_dir);
    let mut second = settings_in(&other_dir, limits(), 5);
    second.path = other_root;
    second.sqlite_path = f.dir.path().join("state.sqlite");
    match VolumeFileStore::open(&second) {
        Err(StoreError::Locked { path }) => assert!(path.ends_with("state.sqlite.lock"), "{path}"),
        other => panic!("expected Locked, got {other:?}"),
    }
}

/// 2.16: the lock ends with the store. A new open then works.
#[tokio::test(flavor = "multi_thread")]
async fn p2_16_the_lock_goes_away_with_the_store() {
    let _no_child = CHILD_GUARD.read().await;
    let f = fixture();
    let settings = f.settings.clone();
    drop(f.store);
    VolumeFileStore::open(&settings).expect("the volume opens again");
}

/// 2.16: a second process cannot take the `flock`. This test starts the test binary again, with the helper
/// test below, while this process holds the store.
#[tokio::test(flavor = "multi_thread")]
async fn p2_16_a_second_process_cannot_take_the_flock() {
    let _one_child = CHILD_GUARD.write().await;
    let f = fixture();
    let exe = std::env::current_exe().expect("the path of the test binary");
    let output = Command::new(exe)
        .args(["--exact", "p2_16_helper_open_in_another_process", "--nocapture", "--test-threads=1"])
        .env("PUPITRE_TEST_VOLUME_DIR", f.dir.path())
        .output()
        .expect("the second process starts");
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("second process: locked"), "output: {text}");
    // After the first process ends its store, the second process takes the lock.
    drop(f.store);
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "p2_16_helper_open_in_another_process", "--nocapture", "--test-threads=1"])
        .env("PUPITRE_TEST_VOLUME_DIR", f.dir.path())
        .output()
        .expect("the second process starts");
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("second process: opened"), "output: {text}");
}

/// The helper of the test above. It does nothing when the variable is absent.
#[test]
fn p2_16_helper_open_in_another_process() {
    let Some(dir) = std::env::var_os("PUPITRE_TEST_VOLUME_DIR") else { return };
    let settings = settings_in(Path::new(&dir), limits(), 5);
    match VolumeFileStore::open(&settings) {
        Err(StoreError::Locked { .. }) => println!("second process: locked"),
        Ok(_) => println!("second process: opened"),
        Err(other) => println!("second process: error {other}"),
    }
}

/// 2.16, 6.15: the start checks of the volume. Each one names the key.
#[test]
fn p2_16_the_open_checks_the_folders() {
    let _no_child = CHILD_GUARD.blocking_read();
    let dir = tempfile::tempdir().unwrap();
    let settings = settings_in(dir.path(), limits(), 5);
    // No folder.
    let error = VolumeFileStore::open(&settings).unwrap_err();
    assert!(matches!(error, StoreError::Unavailable(_)), "{error:?}");
    // A folder with no inventories folder.
    std::fs::create_dir(dir.path().join("volume")).unwrap();
    let StoreError::Unavailable(message) = VolumeFileStore::open(&settings).unwrap_err() else { panic!("Unavailable") };
    assert!(message.contains("storage.volume.inventories_dir"), "{message}");
    std::fs::create_dir(dir.path().join("volume/inventories")).unwrap();
    let StoreError::Unavailable(message) = VolumeFileStore::open(&settings).unwrap_err() else { panic!("Unavailable") };
    assert!(message.contains("storage.volume.playbooks_dir"), "{message}");
    std::fs::create_dir(dir.path().join("volume/playbooks")).unwrap();
    // A file in place of the folder of the SQLite file.
    let mut bad = settings.clone();
    bad.sqlite_path = dir.path().join("none/state.sqlite");
    assert!(VolumeFileStore::open(&bad).is_err());
    // A history_keep outside 1 to 10000 is not coerced.
    for keep in [0, 10_001] {
        let mut bad = settings.clone();
        bad.history_keep = keep;
        let StoreError::Unavailable(message) = VolumeFileStore::open(&bad).unwrap_err() else { panic!("Unavailable") };
        assert!(message.contains("storage.volume.history_keep"), "{message}");
    }
    VolumeFileStore::open(&settings).expect("the volume opens");
}

/// 2.16: a symbolic link in a path is an error. The store never follows it.
#[tokio::test(flavor = "multi_thread")]
async fn p2_16_a_symbolic_link_in_a_path_is_an_error() {
    let f = fixture();
    let outside = f.dir.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("secret.yml"), "secret: 1\n").unwrap();
    symlink(&outside, f.root.join("playbooks/out")).unwrap();
    // A read through the link.
    assert!(f.store.get(&rp("playbooks/out/secret.yml")).await.is_err());
    // A write through the link makes no file in the target.
    let put = f.store.put(&rp("playbooks/out/new.yml"), b"a: 1\n", &Precondition::Create).await;
    assert!(put.is_err(), "{put:?}");
    let create =
        f.store.create_files(&[NewFileBytes { path: rp("playbooks/out/two.yml"), bytes: b"a: 1\n".to_vec() }]).await;
    assert!(create.is_err(), "{create:?}");
    assert_eq!(listing(&outside), BTreeSet::from(["secret.yml".to_string()]));
    // A link as the file.
    symlink(outside.join("secret.yml"), f.root.join("playbooks/link.yml")).unwrap();
    assert!(f.store.get(&rp("playbooks/link.yml")).await.is_err());
    let put = f.store.put(&rp("playbooks/link.yml"), b"a: 1\n", &Precondition::Create).await;
    assert!(put.is_err(), "{put:?}");
    assert_eq!(std::fs::read_to_string(outside.join("secret.yml")).unwrap(), "secret: 1\n");
    // The link to a file in the history folder is not followed either.
    std::fs::create_dir_all(f.root.join(".history/playbooks")).unwrap();
    symlink(&outside, f.root.join(".history/playbooks/trap.yml")).unwrap();
    let put = f.store.put(&rp("playbooks/trap.yml"), b"a: 1\n", &Precondition::Create).await;
    assert!(put.is_err(), "{put:?}");
    assert_eq!(listing(&outside), BTreeSet::from(["secret.yml".to_string()]));
    // The walk lists the links as rejected entries and reads nothing through them.
    let loaded = f.store.load().await.unwrap();
    assert!(loaded.files.is_empty());
    let mut rejected: Vec<&str> = loaded.rejected.iter().map(|r| r.path.as_str()).collect();
    rejected.sort_unstable();
    assert_eq!(rejected, vec!["playbooks/link.yml", "playbooks/out"]);
}

/// 2.7, 7.7: a file with a link count above 1 is refused: a write would leave the other name with old bytes.
#[tokio::test(flavor = "multi_thread")]
async fn p2_7_a_hard_linked_file_is_not_written() {
    let f = fixture();
    let first = create(&f.store, "playbooks/a.yml", "a: 1\n").await;
    std::fs::hard_link(f.root.join("playbooks/a.yml"), f.dir.path().join("elsewhere.yml")).unwrap();
    assert_eq!(std::fs::metadata(f.root.join("playbooks/a.yml")).unwrap().nlink(), 2);
    let put = f.store.put(&rp("playbooks/a.yml"), b"a: 2\n", &Precondition::Etag(first.etag)).await;
    assert!(matches!(put, Err(StoreError::Corrupt(_))), "{put:?}");
    assert!(matches!(f.store.get(&rp("playbooks/a.yml")).await, Err(StoreError::Corrupt(_))));
    assert_eq!(std::fs::read_to_string(f.dir.path().join("elsewhere.yml")).unwrap(), "a: 1\n");
    let loaded = f.store.load().await.unwrap();
    assert!(loaded.files.is_empty());
    assert_eq!(loaded.rejected.len(), 1);
    assert_eq!(loaded.rejected[0].path, "playbooks/a.yml");
}

/// 2.12: a write that fails keeps the bytes of the file and leaves no temporary file.
#[tokio::test(flavor = "multi_thread")]
async fn p2_12_a_failed_write_keeps_the_file_and_leaves_no_temporary_file() {
    if is_root() {
        return; // The root user ignores the mode of a folder, so the test cannot make the failure.
    }
    let f = fixture();
    let first = create(&f.store, "playbooks/a.yml", "a: 1\n").await;
    std::fs::set_permissions(f.root.join("playbooks"), std::fs::Permissions::from_mode(0o500)).unwrap();
    let put = f.store.put(&rp("playbooks/a.yml"), b"a: 2\n", &Precondition::Etag(first.etag)).await;
    std::fs::set_permissions(f.root.join("playbooks"), std::fs::Permissions::from_mode(0o750)).unwrap();
    assert!(matches!(put, Err(StoreError::Unavailable(_))), "{put:?}");
    assert_eq!(std::fs::read_to_string(f.root.join("playbooks/a.yml")).unwrap(), "a: 1\n");
    assert_eq!(listing(&f.root.join("playbooks")), BTreeSet::from(["a.yml".to_string()]));
}

// ---------------------------------------------------------------------------------------------
// 2.15: the versions.

/// 2.15, 2.16: the metadata is in the canonical form, and the bytes are the bytes of the write.
#[tokio::test(flavor = "multi_thread")]
async fn p2_15_the_metadata_of_a_version_is_canonical() {
    let f = fixture();
    let first = create(&f.store, "playbooks/a.yml", "a: 1\n").await;
    let meta_path = f.root.join(".history/playbooks/a.yml/0000000001.meta.json");
    let meta = std::fs::read(&meta_path).unwrap();
    let value = json::parse(&meta, ReadLimits::bytes(1024)).unwrap();
    assert_eq!(json::canonical_difference(&meta, &value), None, "the file is in the canonical form");
    let object = value.as_object().unwrap();
    assert_eq!(object.keys().map(String::as_str).collect::<Vec<_>>(), vec!["etag", "kind", "saved_at"]);
    assert_eq!(object["etag"].as_str(), Some(first.etag.to_hex().as_str()));
    assert_eq!(object["kind"].as_str(), Some("create"));
    let saved = pupitre_core::time::UtcMillis::parse(object["saved_at"].as_str().unwrap()).expect("a time");
    assert!(saved.since(pupitre_core::time::UtcMillis(0)) > 0);
    assert_eq!(std::fs::read(f.root.join(".history/playbooks/a.yml/0000000001.bin")).unwrap(), b"a: 1\n");
}

/// 2.15: the numbers of a path have no gap, and each path has its own numbers.
#[tokio::test(flavor = "multi_thread")]
async fn p2_15_the_numbers_have_no_gap_and_each_path_has_its_own() {
    let f = fixture();
    let mut a = create(&f.store, "playbooks/a.yml", "n: 0\n").await;
    let b = create(&f.store, "playbooks/b.yml", "n: 0\n").await;
    for n in 1..4 {
        a = f
            .store
            .put(&rp("playbooks/a.yml"), format!("n: {n}\n").as_bytes(), &Precondition::Etag(a.etag))
            .await
            .unwrap();
    }
    let numbers: Vec<u64> = f.store.history(&rp("playbooks/a.yml")).await.unwrap().iter().map(|v| v.version).collect();
    assert_eq!(numbers, vec![1, 2, 3, 4]);
    assert_eq!(b.version, 1);
    assert_eq!(f.store.history(&rp("playbooks/b.yml")).await.unwrap().len(), 1);
    assert_eq!(f.store.history(&rp("playbooks/none.yml")).await.unwrap().len(), 0);
}

/// 2.15: `history_keep` of 1 keeps only the head version, and the number still grows.
#[tokio::test(flavor = "multi_thread")]
async fn p2_15_history_keep_of_one_keeps_the_head() {
    let f = fixture_with(limits(), 1);
    let mut a = create(&f.store, "playbooks/a.yml", "n: 0\n").await;
    for n in 1..4 {
        a = f
            .store
            .put(&rp("playbooks/a.yml"), format!("n: {n}\n").as_bytes(), &Precondition::Etag(a.etag))
            .await
            .unwrap();
    }
    let history = f.store.history(&rp("playbooks/a.yml")).await.unwrap();
    assert_eq!(history.iter().map(|v| v.version).collect::<Vec<_>>(), vec![4]);
    let names = listing(&f.root.join(".history/playbooks/a.yml"));
    assert_eq!(names, BTreeSet::from(["0000000004.bin".to_string(), "0000000004.meta.json".to_string()]));
}

/// 2.16: a name of another form in `.history/` is ignored. A `.bin` with no metadata is not a version.
#[tokio::test(flavor = "multi_thread")]
async fn p2_16_other_names_in_the_history_are_ignored() {
    let f = fixture();
    let first = create(&f.store, "playbooks/a.yml", "a: 1\n").await;
    let dir = f.root.join(".history/playbooks/a.yml");
    std::fs::write(dir.join("notes.txt"), "x").unwrap();
    std::fs::write(dir.join("12.meta.json"), "{}").unwrap();
    std::fs::write(dir.join("0000000002.bin"), "orphan").unwrap();
    assert_eq!(f.store.history(&rp("playbooks/a.yml")).await.unwrap().len(), 1);
    assert_eq!(f.store.version(&rp("playbooks/a.yml"), 2).await.unwrap_err(), StoreError::NotFound);
    // The next version takes the number 2 and replaces the orphan.
    let next = f.store.put(&rp("playbooks/a.yml"), b"a: 2\n", &Precondition::Etag(first.etag)).await.unwrap();
    assert_eq!(next.version, 2);
    assert_eq!(std::fs::read(dir.join("0000000002.bin")).unwrap(), b"a: 2\n");
}

/// 2.15: a version that a person broke is an error, not a silent read.
#[tokio::test(flavor = "multi_thread")]
async fn p2_15_a_broken_version_is_corrupt() {
    let f = fixture();
    create(&f.store, "playbooks/a.yml", "a: 1\n").await;
    let dir = f.root.join(".history/playbooks/a.yml");
    std::fs::write(dir.join("0000000001.bin"), "other bytes\n").unwrap();
    let error = f.store.version(&rp("playbooks/a.yml"), 1).await.unwrap_err();
    assert!(matches!(error, StoreError::Corrupt(_)), "{error:?}");
    let meta = std::fs::read_to_string(dir.join("0000000001.meta.json"))
        .unwrap()
        .replace("\"kind\"", "\"extra\": \"x\",\n  \"kind\"");
    std::fs::write(dir.join("0000000001.meta.json"), meta).unwrap();
    let error = f.store.history(&rp("playbooks/a.yml")).await.unwrap_err();
    assert!(matches!(error, StoreError::Corrupt(_)), "{error:?}");
    std::fs::write(dir.join("0000000001.meta.json"), "not json").unwrap();
    assert!(matches!(f.store.history(&rp("playbooks/a.yml")).await, Err(StoreError::Corrupt(_))));
}

/// 2.15: the kinds of a version are the closed list of the specification.
#[tokio::test(flavor = "multi_thread")]
async fn p2_15_the_kinds_of_the_versions() {
    let f = fixture();
    let first = create(&f.store, "playbooks/a.yml", "a: 1\n").await;
    std::fs::write(f.root.join("playbooks/a.yml"), "a: 2\n").unwrap();
    f.store.put(&rp("playbooks/a.yml"), b"a: 3\n", &Precondition::Etag(Etag::of(b"a: 2\n"))).await.unwrap();
    let kinds: Vec<VersionKind> =
        f.store.history(&rp("playbooks/a.yml")).await.unwrap().iter().map(|v| v.kind).collect();
    assert_eq!(kinds, vec![VersionKind::Create, VersionKind::External, VersionKind::Save]);
    assert_eq!(first.version, 1);
    let version = f.store.version(&rp("playbooks/a.yml"), 3).await.unwrap();
    assert_eq!(version.info.etag, Some(Etag::of(b"a: 3\n")));
    assert_eq!(f.store.version(&rp("playbooks/a.yml"), 0).await.unwrap_err(), StoreError::NotFound);
    assert_eq!(f.store.version(&rp("playbooks/a.yml"), 4).await.unwrap_err(), StoreError::NotFound);
}

// ---------------------------------------------------------------------------------------------
// 2.17: the rescan and the limits.

/// 2.17: the files that start with `.` and the excluded folders are never listed.
#[tokio::test(flavor = "multi_thread")]
async fn p2_17_hidden_names_and_excluded_folders_are_not_listed() {
    let f = fixture();
    std::fs::create_dir_all(f.root.join(".git/objects")).unwrap();
    std::fs::write(f.root.join(".git/objects/x"), "x").unwrap();
    std::fs::write(f.root.join("playbooks/.hidden.yml"), "x: 1\n").unwrap();
    std::fs::create_dir_all(f.root.join("excluded/deep")).unwrap();
    symlink("/", f.root.join("excluded/link")).unwrap();
    std::fs::write(f.root.join("excluded/deep/a.yml"), "x: 1\n").unwrap();
    std::fs::write(f.root.join("playbooks/ok.yml"), "x: 1\n").unwrap();
    let loaded = f.store.load().await.unwrap();
    assert_eq!(loaded.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec!["playbooks/ok.yml"]);
    assert!(loaded.rejected.is_empty());
}

/// 2.17: the signature of the poll is a hint only. A change with the same size, made at once, is read.
#[tokio::test(flavor = "multi_thread")]
async fn p2_17_a_change_with_the_same_size_and_time_is_not_missed() {
    let f = fixture();
    std::fs::write(f.root.join("playbooks/a.yml"), "a: 1\n").unwrap();
    let loaded = f.store.load().await.unwrap();
    for n in 2..8 {
        std::fs::write(f.root.join("playbooks/a.yml"), format!("a: {n}\n")).unwrap();
        let changes = f.store.poll(&loaded.marks).await.unwrap();
        assert_eq!(changes.changed.len(), 1, "round {n}");
        assert_eq!(changes.changed[0].bytes, format!("a: {n}\n").as_bytes());
    }
}

/// 2.17: a poll with the marks of another profile is an error.
#[tokio::test(flavor = "multi_thread")]
async fn p2_17_the_marks_of_another_profile_are_refused() {
    let f = fixture();
    let error = f.store.poll(&Marks::Postgres { change_seq: 1 }).await.unwrap_err();
    assert!(matches!(error, StoreError::Unsupported(_)), "{error:?}");
}

/// 2.17: a file that became a link is rejected, and not reported as removed.
#[tokio::test(flavor = "multi_thread")]
async fn p2_17_a_file_that_became_a_link_is_rejected_not_removed() {
    let f = fixture();
    create(&f.store, "playbooks/a.yml", "a: 1\n").await;
    let loaded = f.store.load().await.unwrap();
    std::fs::remove_file(f.root.join("playbooks/a.yml")).unwrap();
    symlink("/etc/hostname", f.root.join("playbooks/a.yml")).unwrap();
    let changes = f.store.poll(&loaded.marks).await.unwrap();
    assert!(changes.removed.is_empty());
    assert!(changes.changed.is_empty());
    assert_eq!(changes.rejected.len(), 1);
    assert_eq!(changes.rejected[0].path, "playbooks/a.yml");
    // The link goes away and the file comes back: the poll reports it as changed.
    std::fs::remove_file(f.root.join("playbooks/a.yml")).unwrap();
    std::fs::write(f.root.join("playbooks/a.yml"), "a: 9\n").unwrap();
    let back = f.store.poll(&changes.marks).await.unwrap();
    assert_eq!(back.changed.len(), 1);
    assert!(back.rejected.is_empty());
}

/// 2.17, 2.30: a folder above a limit at start gives an error that names the key. A poll above a limit keeps
/// the last good model, and a write gives `store_over_limit` until the extra files are gone.
#[tokio::test(flavor = "multi_thread")]
async fn p2_30_a_folder_above_a_limit_stops_the_load_and_the_writes() {
    let mut small = limits();
    small.max_volume_files = 3;
    let f = fixture_with(small, 5);
    for n in 1..=3 {
        create(&f.store, &format!("playbooks/p{n}.yml"), "a: 1\n").await;
    }
    let loaded = f.store.load().await.unwrap();
    assert_eq!(loaded.files.len(), 3);
    // A person adds a fourth file.
    std::fs::write(f.root.join("playbooks/p4.yml"), "a: 1\n").unwrap();
    let error = f.store.poll(&loaded.marks).await.unwrap_err();
    assert_eq!(error, StoreError::LimitExceeded { limit: "limits.max_volume_files", max: 3 });
    assert_eq!(f.store.load().await.unwrap_err(), error);
    let put = f.store.put(&rp("playbooks/p1.yml"), b"a: 2\n", &Precondition::Etag(Etag::of(b"a: 1\n"))).await;
    assert_eq!(put.unwrap_err(), StoreError::StoreOverLimit);
    let new = f.store.create_files(&[NewFileBytes { path: rp("playbooks/p5.yml"), bytes: b"a: 1\n".to_vec() }]).await;
    assert_eq!(new.unwrap_err(), StoreError::StoreOverLimit);
    // The operator removes the file: the next poll recovers the model, and a write works.
    std::fs::remove_file(f.root.join("playbooks/p4.yml")).unwrap();
    let back = f.store.poll(&loaded.marks).await.unwrap();
    assert!(back.changed.is_empty() && back.removed.is_empty());
    f.store.put(&rp("playbooks/p1.yml"), b"a: 2\n", &Precondition::Etag(Etag::of(b"a: 1\n"))).await.unwrap();
}

/// 2.30: the limit of the bytes of the volume stops the load too.
#[tokio::test(flavor = "multi_thread")]
async fn p2_30_the_bytes_of_the_volume_have_a_limit() {
    let mut small = limits();
    small.max_volume_bytes = 20;
    let dir = tempfile::tempdir().unwrap();
    let root = make_folders(dir.path());
    std::fs::write(root.join("playbooks/a.yml"), "0123456789\n").unwrap();
    std::fs::write(root.join("playbooks/b.yml"), "0123456789\n").unwrap();
    let store = VolumeFileStore::open(&settings_in(dir.path(), small, 5)).unwrap();
    assert_eq!(
        store.load().await.unwrap_err(),
        StoreError::LimitExceeded { limit: "limits.max_volume_bytes", max: 20 }
    );
}

/// 2.30: a write that comes before the first load counts the files that the folder holds.
#[tokio::test(flavor = "multi_thread")]
async fn p2_30_a_write_before_the_first_load_counts_the_files_of_the_folder() {
    let _no_child = CHILD_GUARD.read().await;
    let mut small = limits();
    small.max_volume_files = 2;
    let dir = tempfile::tempdir().unwrap();
    let root = make_folders(dir.path());
    std::fs::write(root.join("playbooks/a.yml"), "a: 1\n").unwrap();
    std::fs::write(root.join("playbooks/b.yml"), "a: 1\n").unwrap();
    let store = VolumeFileStore::open(&settings_in(dir.path(), small, 5)).unwrap();
    let put = store.put(&rp("playbooks/c.yml"), b"a: 1\n", &Precondition::Create).await;
    assert_eq!(put.unwrap_err(), StoreError::LimitExceeded { limit: "limits.max_volume_files", max: 2 });
    // A replace of a file that exists is inside the limit.
    store.put(&rp("playbooks/a.yml"), b"a: 2\n", &Precondition::Etag(Etag::of(b"a: 1\n"))).await.unwrap();
    // A folder above the limit: the first write gives `store_over_limit`, with no load before it.
    drop(store);
    std::fs::write(root.join("playbooks/c.yml"), "a: 1\n").unwrap();
    let store = VolumeFileStore::open(&settings_in(dir.path(), small, 5)).unwrap();
    let put = store.put(&rp("playbooks/a.yml"), b"a: 3\n", &Precondition::Etag(Etag::of(b"a: 2\n"))).await;
    assert_eq!(put.unwrap_err(), StoreError::StoreOverLimit);
    std::fs::remove_file(root.join("playbooks/c.yml")).unwrap();
    store.put(&rp("playbooks/a.yml"), b"a: 3\n", &Precondition::Etag(Etag::of(b"a: 2\n"))).await.unwrap();
}

/// 2.7: the rejected entries of the store become refused files of the model, with the rule of 9.3.
#[tokio::test(flavor = "multi_thread")]
async fn p2_7_rejected_entries_become_refused_files_of_the_model() {
    let f = fixture();
    std::fs::write(f.root.join("playbooks/good.yml"), "---\n- hosts: all\n  tasks: []\n").unwrap();
    symlink("good.yml", f.root.join("playbooks/link.yml")).unwrap();
    std::fs::write(f.root.join("playbooks/Bad Name.yml"), "x: 1\n").unwrap();
    std::fs::write(f.root.join("playbooks/big.yml"), vec![b'x'; 65_537]).unwrap();
    std::fs::write(f.root.join("playbooks/bad-text.yml"), "a: 1\r\n").unwrap();
    let loaded = f.store.load().await.unwrap();
    let rules: Vec<(String, String)> =
        refused_files(&loaded.rejected).iter().map(|r| (r.path.clone(), r.problems[0].rule.clone())).collect();
    assert_eq!(
        rules,
        vec![
            ("playbooks/Bad Name.yml".to_string(), "F4".to_string()),
            ("playbooks/big.yml".to_string(), "F3".to_string()),
            ("playbooks/link.yml".to_string(), "F1".to_string()),
        ]
    );
    let layout = f.settings.layout.clone();
    let mut map = FileMap::new(layout);
    for file in &loaded.files {
        let class = pupitre_core::folder::classify(&file.path, &file.bytes, map.layout());
        map.insert(FileEntry { path: file.path.clone(), bytes: file.bytes.clone(), etag: file.etag, class });
    }
    let mut model = pupitre_core::folder::read(&map, &f.settings.limits).unwrap();
    merge_rejected(&mut model, &loaded.rejected);
    let paths: Vec<&str> = model.refused.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(
        paths,
        vec!["playbooks/Bad Name.yml", "playbooks/bad-text.yml", "playbooks/big.yml", "playbooks/link.yml"]
    );
    assert_eq!(model.playbooks.len(), 1, "the good playbook is in the model");
    // The same path in the model and in the store gets both problems.
    let again = vec![pupitre_store::types::Rejected {
        path: "playbooks/bad-text.yml".to_string(),
        reason: pupitre_store::types::RejectReason::TooLarge,
    }];
    merge_rejected(&mut model, &again);
    let entry = model.refused.iter().find(|r| r.path == "playbooks/bad-text.yml").unwrap();
    assert_eq!(entry.problems.len(), 2);
}

/// 2.30: the limits at a write.
#[tokio::test(flavor = "multi_thread")]
async fn p2_30_the_limits_at_a_write() {
    let mut small = limits();
    small.max_volume_files = 6;
    small.max_volume_bytes = 200;
    small.max_file_bytes = 64;
    small.max_file_depth = 4;
    small.max_inventories = 1;
    small.max_hosts_per_inventory = 2;
    small.max_playbooks = 2;
    let f = fixture_with(small, 5);
    let over = |limit: &'static str, max: u64| StoreError::LimitExceeded { limit, max };
    // One file.
    let big = vec![b'x'; 65];
    let put = f.store.put(&rp("playbooks/a.yml"), &big, &Precondition::Create).await;
    assert_eq!(put.unwrap_err(), over("limits.max_file_bytes", 64));
    // The depth.
    let put = f.store.put(&rp("playbooks/a/b/c/d.yml"), b"a: 1\n", &Precondition::Create).await;
    assert_eq!(put.unwrap_err(), over("limits.max_file_depth", 4));
    // The hosts of an inventory.
    let hosts = "all:\n  hosts:\n    web-01:\n    web-02:\n    web-03:\n";
    let put = f.store.put(&rp("inventories/prod/hosts.yml"), hosts.as_bytes(), &Precondition::Create).await;
    assert_eq!(put.unwrap_err(), over("limits.max_hosts_per_inventory", 2));
    let two = "all:\n  hosts:\n    web-01:\n    web-02:\n";
    create(&f.store, "inventories/prod/hosts.yml", two).await;
    // The inventories: a second folder gives the error, a file in the first inventory does not.
    let put = f.store.put(&rp("inventories/test/hosts.yml"), two.as_bytes(), &Precondition::Create).await;
    assert_eq!(put.unwrap_err(), over("limits.max_inventories", 1));
    create(&f.store, "inventories/prod/group_vars/all.yml", "a: 1\n").await;
    // The playbooks.
    create(&f.store, "playbooks/a.yml", "a: 1\n").await;
    create(&f.store, "playbooks/b.yml", "a: 1\n").await;
    let put = f.store.put(&rp("playbooks/c.yml"), b"a: 1\n", &Precondition::Create).await;
    assert_eq!(put.unwrap_err(), over("limits.max_playbooks", 2));
    // The files of the volume: 4 files so far, with 2 more the count is 6, with a third it is 7.
    create(&f.store, "other/a.txt", "a\n").await;
    create(&f.store, "other/b.txt", "a\n").await;
    let put = f.store.put(&rp("other/c.txt"), b"a\n", &Precondition::Create).await;
    assert_eq!(put.unwrap_err(), over("limits.max_volume_files", 6));
    // The bytes of the volume: a replace that grows the volume above 200 bytes.
    let a = f.store.get(&rp("playbooks/a.yml")).await.unwrap();
    let grown = vec![b'y'; 64];
    let mut etag = a.etag;
    let mut failed = None;
    for name in ["playbooks/a.yml", "playbooks/b.yml", "other/a.txt", "other/b.txt"] {
        let current = f.store.get(&rp(name)).await.unwrap();
        etag = current.etag;
        match f.store.put(&rp(name), &grown, &Precondition::Etag(etag)).await {
            Ok(_) => {}
            Err(error) => {
                failed = Some(error);
                break;
            }
        }
    }
    let _ = etag;
    assert_eq!(failed, Some(over("limits.max_volume_bytes", 200)));
}

/// 2.4, 2.12: a text that breaks 2.4 gives `invalid_file`, and nothing is written.
#[tokio::test(flavor = "multi_thread")]
async fn p2_4_a_text_that_breaks_the_rules_is_invalid() {
    let f = fixture();
    for bytes in [
        &b"a: \xff\n"[..],
        b"a: 1\r\n",
        b"\xef\xbb\xbfa: 1\n",
        b"a: \x01\n",
        "a: \u{202e}\n".as_bytes(),
        b"a: \xc2\x85\n",
    ] {
        let put = f.store.put(&rp("playbooks/a.yml"), bytes, &Precondition::Create).await;
        assert!(matches!(put, Err(StoreError::InvalidFile(_))), "{bytes:?}: {put:?}");
    }
    let new = f.store.create_files(&[NewFileBytes { path: rp("playbooks/a.yml"), bytes: b"a\r\n".to_vec() }]).await;
    assert!(matches!(new, Err(StoreError::InvalidFile(_))));
    assert_eq!(f.store.get(&rp("playbooks/a.yml")).await.unwrap_err(), StoreError::NotFound);
    assert!(!listing(&f.root).iter().any(|p| p.starts_with(".history/playbooks/a.yml")));
    // A text with no final line end, and an empty text, are valid texts. The YAML reader judges them (2.5).
    create(&f.store, "playbooks/b.yml", "a: 1").await;
    create(&f.store, "playbooks/c.yml", "").await;
}

/// 2.14: a request with a path two times is refused before it writes.
#[tokio::test(flavor = "multi_thread")]
async fn p2_14_a_request_with_one_path_two_times_is_refused() {
    let f = fixture();
    let file = |text: &str| NewFileBytes { path: rp("playbooks/a.yml"), bytes: text.as_bytes().to_vec() };
    let error = f.store.create_files(&[file("a: 1\n"), file("a: 2\n")]).await.unwrap_err();
    assert!(matches!(error, StoreError::InvalidFile(_)), "{error:?}");
    assert_eq!(f.store.get(&rp("playbooks/a.yml")).await.unwrap_err(), StoreError::NotFound);
    assert!(f.store.create_files(&[]).await.unwrap().is_empty());
}

/// 2.14: a create that fails after it wrote a file removes the files that it made.
#[tokio::test(flavor = "multi_thread")]
async fn p2_14_a_failed_create_removes_the_files_that_it_made() {
    if is_root() {
        return; // The root user ignores the mode of a folder, so the test cannot make the failure.
    }
    let f = fixture();
    std::fs::create_dir(f.root.join("locked")).unwrap();
    std::fs::set_permissions(f.root.join("locked"), std::fs::Permissions::from_mode(0o500)).unwrap();
    let request = [
        NewFileBytes { path: rp("playbooks/one.yml"), bytes: b"a: 1\n".to_vec() },
        NewFileBytes { path: rp("locked/two.yml"), bytes: b"a: 2\n".to_vec() },
    ];
    let error = f.store.create_files(&request).await;
    std::fs::set_permissions(f.root.join("locked"), std::fs::Permissions::from_mode(0o750)).unwrap();
    assert!(matches!(error, Err(StoreError::Unavailable(_))), "{error:?}");
    assert_eq!(f.store.get(&rp("playbooks/one.yml")).await.unwrap_err(), StoreError::NotFound);
    assert!(!f.root.join("playbooks/one.yml").exists());
    // The next create of the same path works.
    let written = f.store.create_files(&request[..1]).await.unwrap();
    assert_eq!(written[0].path, rp("playbooks/one.yml"));
}

// ---------------------------------------------------------------------------------------------
// 2.29, 7.7.

/// 2.29: the commands work on the profile postgres only.
#[tokio::test(flavor = "multi_thread")]
async fn p2_29_import_and_export_are_not_supported_on_the_volume() {
    let f = fixture();
    assert!(matches!(f.store.import_volume(&[]).await, Err(StoreError::Unsupported(_))));
    assert!(matches!(f.store.export_volume().await, Err(StoreError::Unsupported(_))));
}

/// 7.7: a path that the store builds comes from names of 2.1. Each hostile path is refused before the store
/// sees it.
#[test]
fn p7_7_each_path_rule_refuses_a_hostile_path() {
    let long_segment = "x".repeat(129);
    let long_path = format!("{}/a", "d/".repeat(600));
    for hostile in [
        "../etc/passwd",
        "/etc/passwd",
        "a//b",
        "a/./b",
        "a/../b",
        "..",
        ".",
        ".hidden",
        "a/.hidden",
        ".history/playbooks/a.yml/0000000001.bin",
        "a/",
        "",
        "a b",
        "a\\b",
        "a\0b",
        "a\nb",
        "a:b",
        "é",
        long_segment.as_str(),
        long_path.as_str(),
    ] {
        assert!(RelPath::parse(hostile, 12).is_err(), "{hostile:?} must be refused");
    }
    assert!(RelPath::parse("a/b/c", 2).is_err(), "the depth limit");
    assert!(RelPath::parse("a/b", 2).is_ok());
}

/// 7.7: the store never reads or writes in an excluded folder, and never follows a link out of the volume.
#[tokio::test(flavor = "multi_thread")]
async fn p7_7_the_store_stays_inside_the_volume() {
    let f = fixture();
    std::fs::create_dir(f.root.join("excluded")).unwrap();
    std::fs::write(f.root.join("excluded/a.yml"), "a: 1\n").unwrap();
    assert_eq!(f.store.get(&rp("excluded/a.yml")).await.unwrap_err(), StoreError::NotFound);
    let put = f.store.put(&rp("excluded/b.yml"), b"a: 1\n", &Precondition::Create).await;
    assert_eq!(put.unwrap_err(), StoreError::NotFound);
    assert_eq!(f.store.history(&rp("excluded/a.yml")).await.unwrap_err(), StoreError::NotFound);
    assert_eq!(f.store.version(&rp("excluded/a.yml"), 1).await.unwrap_err(), StoreError::NotFound);
    assert!(!f.root.join("excluded/b.yml").exists());
    assert!(!f.root.join(".history/excluded").exists());
}

// ---------------------------------------------------------------------------------------------
// 2.16, 2.32: the open on a folder that the process cannot write.

/// 2.16: with `read_only = false`, a folder that the process cannot write stops the open, and the message names
/// `storage.volume.path`. With `read_only = true`, the same folder opens, and the store reads the files.
#[tokio::test(flavor = "multi_thread")]
async fn p2_16_a_folder_that_cannot_be_written_stops_the_open_unless_the_store_is_read_only() {
    if is_root() {
        return; // The root user ignores the mode of a folder, so the test cannot make the failure.
    }
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = make_folders(dir.path());
    std::fs::write(root.join("playbooks/site.yml"), "a: 1\n").unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();
    let mut settings = settings_in(dir.path(), limits(), 5);
    let error = VolumeFileStore::open(&settings);
    let StoreError::Unavailable(message) = error.unwrap_err() else { panic!("Unavailable") };
    assert!(message.contains("storage.volume.path"), "{message}");
    assert!(message.contains(&root.display().to_string()), "the message names the folder: {message}");
    settings.read_only = true;
    let store = VolumeFileStore::open(&settings);
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o750)).unwrap();
    let store = store.expect("a read-only store opens on a folder that it cannot write");
    let loaded = store.load().await.expect("the load works");
    assert_eq!(loaded.files.len(), 1);
    assert_eq!(listing(&root), BTreeSet::from(["inventories/", "playbooks/", "playbooks/site.yml"].map(String::from)));
}

/// 2.16: a leftover temporary file on a folder that cannot be written stops the open at the probe, with
/// `read_only = false`. With `read_only = true` the file stays and the open works.
#[tokio::test(flavor = "multi_thread")]
async fn p2_16_a_leftover_temporary_file_and_a_folder_that_cannot_be_written() {
    if is_root() {
        return; // The root user ignores the mode of a folder, so the test cannot make the failure.
    }
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = make_folders(dir.path());
    std::fs::write(root.join(".0123456789abcdef.tmp"), "x").unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();
    let mut settings = settings_in(dir.path(), limits(), 5);
    let error = VolumeFileStore::open(&settings);
    let StoreError::Unavailable(message) = error.unwrap_err() else { panic!("Unavailable") };
    assert!(message.contains("storage.volume.path"), "{message}");
    settings.read_only = true;
    let store = VolumeFileStore::open(&settings);
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o750)).unwrap();
    drop(store.expect("a read-only store opens"));
    assert!(root.join(".0123456789abcdef.tmp").exists(), "a read-only store never removes the file");
    assert!(!root.join(".history").exists());
}

/// 2.16: with `read_only = false`, the open removes a leftover temporary file and leaves no probe file.
#[tokio::test(flavor = "multi_thread")]
async fn p2_16_the_open_leaves_no_temporary_file_at_the_root() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = make_folders(dir.path());
    std::fs::write(root.join(".0123456789abcdef.tmp"), "x").unwrap();
    let store = VolumeFileStore::open(&settings_in(dir.path(), limits(), 5)).expect("the volume opens");
    let names: BTreeSet<String> = listing(&root);
    assert_eq!(names, BTreeSet::from(["inventories/", "playbooks/"].map(String::from)));
    drop(store);
}
