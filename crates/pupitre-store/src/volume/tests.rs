// SPDX-License-Identifier: MIT OR Apache-2.0
//! Unit tests of the volume store that need the fault hook of the crate.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use pupitre_core::edit::EditError;
use pupitre_core::etag::Etag;
use pupitre_core::folder::model::{FolderLimits, Layout, RelPath};

use super::mounts::file_mounts;
use super::{VolumeFileStore, VolumeSettings};
use crate::faults::{FaultPoint, Faults};
use crate::store::FileStore;
use crate::types::{NewFileBytes, Precondition, StoreError};

fn rp(text: &str) -> RelPath {
    RelPath::parse(text, 12).expect("a valid path")
}

fn open(faults: Faults) -> (tempfile::TempDir, PathBuf, VolumeFileStore) {
    let (dir, root, settings) = prepare();
    let store = VolumeFileStore::open_with(&settings, faults).expect("the volume opens");
    (dir, root, store)
}

/// A folder of a volume and its settings, with no store open on it.
fn prepare() -> (tempfile::TempDir, PathBuf, VolumeSettings) {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path().join("volume");
    for folder in [root.clone(), root.join("inventories"), root.join("playbooks")] {
        std::fs::create_dir(&folder).expect("a folder can be made");
    }
    let settings = VolumeSettings {
        path: root.clone(),
        sqlite_path: dir.path().join("state.sqlite"),
        layout: Layout { inventories_dir: rp("inventories"), playbooks_dir: rp("playbooks"), excluded_dirs: vec![] },
        limits: FolderLimits {
            max_volume_files: 100,
            max_volume_bytes: 1_048_576,
            max_file_bytes: 65_536,
            max_file_depth: 6,
            max_inventories: 10,
            max_hosts_per_inventory: 100,
            max_playbooks: 50,
            max_yaml_depth: 32,
        },
        history_keep: 5,
        read_only: false,
    };
    (dir, root, settings)
}

fn entries(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .expect("the folder reads")
        .map(|e| e.expect("an entry").file_name().to_string_lossy().into_owned())
        .collect()
}

/// 2.15: a crash between the bytes of a version and its metadata leaves a `.bin` that is not a version.
#[tokio::test(flavor = "multi_thread")]
async fn p2_15_a_crash_between_the_bytes_and_the_metadata_leaves_no_version() {
    let faults = Faults::new();
    let (_dir, root, store) = open(faults.clone());
    faults.fail_once(FaultPoint::AfterHistoryBytes, 5);
    let put = store.put(&rp("playbooks/a.yml"), b"a: 1\n", &Precondition::Create).await;
    assert!(put.is_err());
    assert!(!root.join("playbooks/a.yml").exists(), "the file is not written");
    assert_eq!(entries(&root.join(".history/playbooks/a.yml")), BTreeSet::from(["0000000001.bin".to_string()]));
    assert!(store.history(&rp("playbooks/a.yml")).await.unwrap().is_empty());
    // The next create takes the number 1 again and replaces the orphan: the numbers have no gap.
    let written = store.put(&rp("playbooks/a.yml"), b"a: 2\n", &Precondition::Create).await.unwrap();
    assert_eq!(written.version, 1);
    assert_eq!(std::fs::read(root.join(".history/playbooks/a.yml/0000000001.bin")).unwrap(), b"a: 2\n");
}

/// 2.15: a crash between the version and the file leaves a head version that is not the file. A create that
/// follows it for a path with no file stores no external version.
#[tokio::test(flavor = "multi_thread")]
async fn p2_15_a_crash_before_the_first_file_leaves_a_version_with_no_file() {
    let faults = Faults::new();
    let (_dir, root, store) = open(faults.clone());
    faults.fail_once(FaultPoint::AfterHistory, 5);
    assert!(store.put(&rp("playbooks/a.yml"), b"a: 1\n", &Precondition::Create).await.is_err());
    assert!(!root.join("playbooks/a.yml").exists());
    assert_eq!(store.history(&rp("playbooks/a.yml")).await.unwrap().len(), 1);
    let written = store.put(&rp("playbooks/a.yml"), b"a: 2\n", &Precondition::Create).await.unwrap();
    assert_eq!(written.version, 2, "no gap, and no external version: there was no file");
    assert_eq!(store.history(&rp("playbooks/a.yml")).await.unwrap().len(), 2);
}

/// 2.12: a failure while the bytes are written leaves the file as it was and no temporary file.
#[tokio::test(flavor = "multi_thread")]
async fn p2_12_a_write_error_keeps_the_old_bytes_and_removes_the_temporary_file() {
    let faults = Faults::new();
    let (_dir, root, store) = open(faults.clone());
    let first = store.put(&rp("playbooks/a.yml"), b"a: 1\n", &Precondition::Create).await.unwrap();
    // The writes of one put, in order: the bytes of the version, its metadata, then the file.
    faults.fail_once(FaultPoint::AfterHistory, 5);
    assert!(store.put(&rp("playbooks/a.yml"), b"a: 2\n", &Precondition::Etag(first.etag)).await.is_err());
    assert_eq!(std::fs::read(root.join("playbooks/a.yml")).unwrap(), b"a: 1\n");
    assert_eq!(entries(&root.join("playbooks")), BTreeSet::from(["a.yml".to_string()]));
    // An error of a write or of `fsync` stops the put at the first pass of the fault point. No temporary file stays.
    for point in [FaultPoint::Write, FaultPoint::Fsync] {
        let before = std::fs::read(root.join("playbooks/a.yml")).unwrap();
        faults.fail_once(point, 28);
        let put = store
            .put(&rp("playbooks/a.yml"), b"a: 3\n", &Precondition::Etag(pupitre_core::etag::Etag::of(&before)))
            .await;
        assert!(matches!(put, Err(StoreError::Unavailable(_))), "{point:?}: {put:?}");
        assert!(entries(&root.join("playbooks")).iter().all(|n| !n.ends_with(".tmp")), "{point:?}");
        for entry in entries(&root.join(".history/playbooks/a.yml")) {
            assert!(!entry.ends_with(".tmp"), "{entry}");
        }
    }
}

/// 2.16: a single-file bind mount in the volume is refused. A folder mount is not.
#[test]
fn p2_16_a_single_file_bind_mount_is_refused() {
    let table = "\
22 1 8:1 / / rw,relatime shared:1 - ext4 /dev/sda1 rw
40 22 8:2 / /srv/ansible rw,relatime shared:2 - ext4 /dev/sdb1 rw
41 22 8:2 /hosts.yml /srv/ansible/inventories/prod/hosts.yml rw,relatime shared:2 - ext4 /dev/sdb1 rw
42 22 8:3 / /srv/ansible/roles/with\\040space rw,relatime shared:3 - ext4 /dev/sdc1 rw
43 22 8:3 /other /srv/other/file.txt rw,relatime shared:3 - ext4 /dev/sdc1 rw
44 22 8:3 /x /srv/ansible2/file.txt rw,relatime shared:3 - ext4 /dev/sdc1 rw
";
    let is_dir = |p: &Path| Some(!p.ends_with("hosts.yml") && !p.ends_with("file.txt"));
    let found = file_mounts(table, Path::new("/srv/ansible"), is_dir);
    assert_eq!(found, vec![PathBuf::from("/srv/ansible/inventories/prod/hosts.yml")]);
    // A folder mount, also with an escaped name, is accepted.
    let folders = file_mounts(table, Path::new("/srv/ansible/roles"), |_| Some(true));
    assert!(folders.is_empty());
    // A mount point that the check cannot stat is refused: the check fails closed.
    let unknown = file_mounts(table, Path::new("/srv/ansible"), |_| None);
    assert_eq!(unknown.len(), 3, "{unknown:?}");
    assert!(unknown.contains(&PathBuf::from("/srv/ansible/roles/with space")));
    // The volume itself as a file mount.
    let itself = file_mounts("1 0 8:1 /f /srv/vol rw - ext4 /dev/sda rw\n", Path::new("/srv/vol"), |_| Some(false));
    assert_eq!(itself, vec![PathBuf::from("/srv/vol")]);
}

/// 2.16: the real mount table of this process passes for a folder that is not a bind mount of a file.
#[test]
fn p2_16_a_plain_folder_passes_the_mount_check() {
    let dir = tempfile::tempdir().unwrap();
    super::mounts::check_folder_mount(dir.path()).expect("a temporary folder is a folder mount");
}

/// 2.12: the open removes the temporary files `.<16 hex>.tmp` that a crash left, in each folder below the root,
/// `.history/` included. A file with another name stays.
#[test]
fn p2_12_the_open_removes_the_temporary_files_that_a_crash_left() {
    let (_dir, root, settings) = prepare();
    std::fs::create_dir_all(root.join(".history/playbooks/a.yml")).unwrap();
    std::fs::create_dir_all(root.join("inventories/production/group_vars")).unwrap();
    let leftovers = [
        ".0123456789abcdef.tmp",
        "playbooks/.fedcba9876543210.tmp",
        "inventories/production/group_vars/.00000000000000aa.tmp",
        ".history/playbooks/a.yml/.0a0b0c0d0e0f0a0b.tmp",
    ];
    let keep = [
        ".keep.tmp",
        ".0123456789ABCDEF.tmp",
        ".0123456789abcdef0.tmp",
        ".0123456789abcdeg.tmp",
        "playbooks/0123456789abcdef.tmp",
        "playbooks/a.tmp",
        ".history/playbooks/a.yml/0000000001.bin",
    ];
    for name in leftovers.iter().chain(keep.iter()) {
        std::fs::write(root.join(name), b"x").unwrap();
    }
    // A folder that has the name of a temporary file is no leftover: the open never removes a folder.
    std::fs::create_dir(root.join("playbooks/.1111111111111111.tmp")).unwrap();
    let store = VolumeFileStore::open_with(&settings, Faults::new()).expect("the volume opens");
    for name in leftovers {
        assert!(!root.join(name).exists(), "{name} is removed");
    }
    for name in keep {
        assert!(root.join(name).exists(), "{name} stays");
    }
    assert!(root.join("playbooks/.1111111111111111.tmp").is_dir());
    drop(store);
}

/// 2.12: the removal of leftover temporary files enters `.history/` and the folders of the volume. It never enters
/// a folder that starts with a dot, such as `.git`, and it never enters a folder of `excluded_dirs`.
#[tokio::test(flavor = "multi_thread")]
async fn p2_12_the_open_removes_no_file_in_a_dot_folder_or_an_excluded_folder() {
    let (_dir, root, mut settings) = prepare();
    settings.layout.excluded_dirs = vec![rp("playbooks/vendor")];
    for folder in [".git/objects", ".cache", "playbooks/vendor/deep", "playbooks/roles", ".history/playbooks/a.yml"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    let stays = [
        ".git/.0123456789abcdef.tmp",
        ".git/objects/.0123456789abcdef.tmp",
        ".cache/.0123456789abcdef.tmp",
        "playbooks/vendor/.0123456789abcdef.tmp",
        "playbooks/vendor/deep/.0123456789abcdef.tmp",
    ];
    let goes = ["playbooks/roles/.0123456789abcdef.tmp", ".history/playbooks/a.yml/.0123456789abcdef.tmp"];
    for name in stays.iter().chain(goes.iter()) {
        std::fs::write(root.join(name), b"x").unwrap();
    }
    let store = VolumeFileStore::open_with(&settings, Faults::new()).expect("the volume opens");
    for name in stays {
        assert!(root.join(name).exists(), "{name} stays: Pupitre never writes there");
    }
    for name in goes {
        assert!(!root.join(name).exists(), "{name} is removed");
    }
    drop(store);
}

/// 2.12, 6.30: the removal of leftover temporary files reads a bounded count of entries. A folder that holds more
/// entries than the walk can still read stops the walk, and the open goes on. The store keeps the folder for the log
/// event `volume.cleanup_cut`, and it gives it one time. The temporary file of that folder stays, and it only uses
/// disk.
#[tokio::test(flavor = "multi_thread")]
async fn p2_12_the_walk_stops_at_its_bound_and_the_open_goes_on_with_the_folder_noted() {
    let (_dir, root, mut settings) = prepare();
    settings.limits.max_volume_files = 2;
    settings.history_keep = 1;
    // The bound is 2 x (2 x 1 + 2) = 8 entries in all. The root holds 2 entries: `inventories` and `playbooks`, so
    // 6 entries are left for `playbooks`.
    let temp = root.join("playbooks/.0123456789abcdef.tmp");
    std::fs::write(&temp, b"x").unwrap();
    for n in 0..5 {
        std::fs::write(root.join(format!("playbooks/f{n}.yml")), b"a: 1\n").unwrap();
    }
    let store = VolumeFileStore::open_with(&settings, Faults::new()).expect("6 entries are at the bound");
    assert_eq!(store.take_cleanup_cut(), None, "the walk did not reach its bound");
    assert!(!temp.exists(), "the walk removed the temporary file");
    drop(store);
    std::fs::write(&temp, b"x").unwrap();
    std::fs::write(root.join("playbooks/f5.yml"), b"a: 1\n").unwrap();
    let store = VolumeFileStore::open_with(&settings, Faults::new()).expect("the open goes on at the bound");
    assert_eq!(store.take_cleanup_cut().as_deref(), Some("playbooks"), "the folder where the walk stopped");
    assert_eq!(store.take_cleanup_cut(), None, "the folder is given one time");
    assert!(temp.exists(), "the walk stopped before it removed the temporary file");
    assert!(root.join("playbooks/f5.yml").exists());
    drop(store);
    // A cut at the root names the root as `.`. The bound is 1 x 4 = 4 entries, and the root holds 5.
    std::fs::remove_file(&temp).unwrap();
    settings.limits.max_volume_files = 1;
    for name in ["a.yml", "b.yml", "c.yml"] {
        std::fs::write(root.join(name), b"a: 1\n").unwrap();
    }
    let store = VolumeFileStore::open_with(&settings, Faults::new()).expect("the open goes on");
    assert_eq!(store.take_cleanup_cut().as_deref(), Some("."));
}

/// 2.14: a create of a file and of a file below it in one request is refused before any version is stored. The
/// request makes nothing, and `.history/` has no new folder.
#[tokio::test(flavor = "multi_thread")]
async fn p2_14_a_file_and_a_file_below_it_in_one_request_give_invalid_file_and_make_nothing() {
    let (_dir, root, store) = open(Faults::new());
    let files = [
        NewFileBytes { path: rp("playbooks/x.yml"), bytes: b"a: 1\n".to_vec() },
        NewFileBytes { path: rp("playbooks/x.yml/y.yml"), bytes: b"a: 1\n".to_vec() },
    ];
    let error = store.create_files(&files).await.unwrap_err();
    assert!(matches!(error, StoreError::Edit(EditError::Invalid(_))), "{error:?}");
    assert!(!root.join("playbooks/x.yml").exists());
    assert!(!root.join(".history").exists(), "no version was stored: {:?}", entries(&root));
}

/// 2.14, 2.11: a path below a file is a path that is taken. A create gives `already_exists`, a read gives
/// `not_found`, and the write stores no version. A path that is a folder is no file for a read.
#[tokio::test(flavor = "multi_thread")]
async fn p2_14_a_path_below_a_file_gives_already_exists_for_a_write_and_not_found_for_a_read() {
    let (_dir, root, store) = open(Faults::new());
    store.put(&rp("playbooks/a.yml"), b"a: 1\n", &Precondition::Create).await.unwrap();
    let before = entries(&root.join(".history/playbooks"));
    let below = rp("playbooks/a.yml/b.yml");
    assert_eq!(store.put(&below, b"b: 1\n", &Precondition::Create).await, Err(StoreError::AlreadyExists));
    let created = store.create_files(&[NewFileBytes { path: below.clone(), bytes: b"b: 1\n".to_vec() }]).await;
    assert_eq!(created, Err(StoreError::AlreadyExists));
    assert_eq!(store.get(&below).await, Err(StoreError::NotFound));
    // A write with a precondition on a path below a file: the path has no file, so the precondition fails.
    let etag = Etag::of(b"b: 1\n");
    assert_eq!(
        store.put(&below, b"b: 2\n", &Precondition::Etag(etag)).await,
        Err(StoreError::Conflict { current: None })
    );
    assert_eq!(entries(&root.join(".history/playbooks")), before, "no version was stored");
    // A folder is no file for a read, and a create on its path is a clash.
    std::fs::create_dir(root.join("playbooks/dir")).unwrap();
    assert_eq!(store.get(&rp("playbooks/dir")).await, Err(StoreError::NotFound));
    assert_eq!(store.put(&rp("playbooks/dir"), b"a: 1\n", &Precondition::Create).await, Err(StoreError::AlreadyExists));
}

/// 2.12: an error of the `fsync` of the folder after the rename leaves the file with the new bytes. The store
/// follows the disk before the error goes back: its model has the new etag and the revision grows. The error names
/// the new etag.
#[tokio::test(flavor = "multi_thread")]
async fn p2_12_an_fsync_error_after_the_rename_updates_the_model_before_the_error_goes_back() {
    let faults = Faults::new();
    let (_dir, root, store) = open(faults.clone());
    let at = rp("playbooks/a.yml");
    let first = store.put(&at, b"a: 1\n", &Precondition::Create).await.unwrap();
    // The number of `fsync` calls of a replace: the last one is the `fsync` of the target folder.
    let start = faults.fsync_calls();
    let second = store.put(&at, b"a: 2\n", &Precondition::Etag(first.etag)).await.unwrap();
    let calls = faults.fsync_calls() - start;
    let revision = store.inner.lock().revision;
    faults.fail_after(FaultPoint::Fsync, calls - 1, 5);
    let new = Etag::of(b"a: 3\n");
    let error = store.put(&at, b"a: 3\n", &Precondition::Etag(second.etag)).await.unwrap_err();
    let StoreError::Unavailable(text) = &error else { panic!("{error:?}") };
    assert!(text.contains(&new.to_string()) && text.contains("fsync"), "{text}");
    assert_eq!(std::fs::read(root.join("playbooks/a.yml")).unwrap(), b"a: 3\n", "the rename is done");
    let state = store.inner.lock();
    assert_eq!(state.known.get(&at).map(|k| k.etag), Some(new));
    assert!(state.revision > revision, "the revision follows the disk");
}

/// 2.16: with `read_only = false`, the open makes a write probe after it takes the locks. A fault of the probe stops
/// the open with a message that names `storage.volume.path`, and no probe file stays.
#[tokio::test(flavor = "multi_thread")]
async fn p2_16_a_fault_of_the_write_probe_stops_the_open_and_leaves_no_file() {
    for point in [FaultPoint::Write, FaultPoint::Fsync] {
        let (_dir, root, settings) = prepare();
        let faults = Faults::new();
        faults.fail_once(point, 30);
        let StoreError::Unavailable(message) = VolumeFileStore::open_with(&settings, faults).unwrap_err() else {
            panic!("{point:?}: Unavailable");
        };
        assert!(message.contains("storage.volume.path"), "{point:?}: {message}");
        assert!(message.contains("Read-only file system"), "{point:?}: the cause is in the message: {message}");
        assert!(entries(&root).iter().all(|n| !n.ends_with(".tmp")), "{point:?}: {:?}", entries(&root));
    }
}

/// 2.16: the probe comes after the locks. A second open on a locked folder gives `Locked` and never reaches the
/// probe, so it writes nothing.
#[tokio::test(flavor = "multi_thread")]
async fn p2_16_the_locks_come_before_the_write_probe() {
    let (_dir, root, settings) = prepare();
    let first = VolumeFileStore::open_with(&settings, Faults::new()).expect("the volume opens");
    let faults = Faults::new();
    faults.fail_once(FaultPoint::Write, 30);
    let error = VolumeFileStore::open_with(&settings, faults.clone()).unwrap_err();
    assert!(matches!(error, StoreError::Locked { .. }), "{error:?}");
    // The fault is still armed: the first call never reached the probe. The next open meets it.
    drop(first);
    let StoreError::Unavailable(message) = VolumeFileStore::open_with(&settings, faults).unwrap_err() else {
        panic!("Unavailable");
    };
    assert!(message.contains("storage.volume.path"), "{message}");
    assert!(entries(&root).iter().all(|n| !n.ends_with(".tmp")));
}

/// 2.16, 2.32: a store that is not read-only passes the probe on a folder that it can write, and the probe leaves
/// no file. A read-only store makes no probe: a fault of the probe never fires.
#[tokio::test(flavor = "multi_thread")]
async fn p2_32_a_read_only_open_makes_no_probe_and_no_clean_up() {
    let (_dir, root, mut settings) = prepare();
    settings.read_only = true;
    let leftover = root.join("playbooks/.0123456789abcdef.tmp");
    std::fs::write(&leftover, b"x").unwrap();
    std::fs::write(root.join(".fedcba9876543210.tmp"), b"x").unwrap();
    let before = entries(&root);
    let faults = Faults::new();
    // A fault on the write or on `fsync` fires at the probe of a store that is not read-only.
    faults.fail_once(FaultPoint::Write, 30);
    faults.fail_once(FaultPoint::Fsync, 30);
    let store = VolumeFileStore::open_with(&settings, faults).expect("a read-only store opens with these faults");
    assert_eq!(entries(&root), before, "no probe file, no clean-up, no `.history/`");
    assert!(leftover.exists() && root.join(".fedcba9876543210.tmp").exists());
    assert!(!root.join(".history").exists());
    assert_eq!(store.take_cleanup_cut(), None);
    drop(store);
    // The same folder with `read_only = false`: the clean-up removes both files.
    settings.read_only = false;
    let store = VolumeFileStore::open_with(&settings, Faults::new()).expect("the volume opens");
    assert!(!leftover.exists() && !root.join(".fedcba9876543210.tmp").exists());
    drop(store);
}

/// 2.32: a read-only store takes the `flock` of the root, as a store that is not read-only does. A second open gives
/// `Locked`, with `true` and with `false`.
#[tokio::test(flavor = "multi_thread")]
async fn p2_32_a_read_only_store_takes_the_flock_of_the_root() {
    let (_dir, _root, mut settings) = prepare();
    settings.read_only = true;
    let first = VolumeFileStore::open_with(&settings, Faults::new()).expect("the volume opens");
    for read_only in [true, false] {
        settings.read_only = read_only;
        let error = VolumeFileStore::open_with(&settings, Faults::new()).unwrap_err();
        assert!(matches!(error, StoreError::Locked { .. }), "read_only {read_only}: {error:?}");
    }
    drop(first);
}

/// 2.32: a read-only store reads no `history_keep`, so any value opens. A store that is not read-only refuses 0.
#[tokio::test(flavor = "multi_thread")]
async fn p2_32_a_read_only_store_reads_no_history_keep() {
    let (_dir, _root, mut settings) = prepare();
    settings.history_keep = 0;
    assert!(VolumeFileStore::open_with(&settings, Faults::new()).is_err());
    settings.read_only = true;
    VolumeFileStore::open_with(&settings, Faults::new()).expect("a read-only store reads no history_keep");
}

/// 2.32: the store of the profile `volume` holds no file when the folder has no regular file of the model. A refused
/// entry counts as a file. A folder above a limit is not empty.
#[tokio::test(flavor = "multi_thread")]
async fn p2_32_the_volume_holds_no_file_when_it_has_no_file_of_the_model() {
    let (_dir, root, mut settings) = prepare();
    settings.read_only = true;
    let store = VolumeFileStore::open_with(&settings, Faults::new()).expect("the volume opens");
    assert!(store.holds_no_file().await.unwrap(), "folders only");
    std::fs::write(root.join(".hidden"), b"x").unwrap();
    std::fs::create_dir_all(root.join(".git/objects")).unwrap();
    std::fs::write(root.join(".git/objects/o"), b"x").unwrap();
    assert!(store.holds_no_file().await.unwrap(), "a name that starts with a dot is no file");
    std::os::unix::fs::symlink("/nonexistent", root.join("playbooks/link.yml")).unwrap();
    assert!(!store.holds_no_file().await.unwrap(), "a refused entry counts as a file");
    std::fs::remove_file(root.join("playbooks/link.yml")).unwrap();
    assert!(store.holds_no_file().await.unwrap());
    std::fs::write(root.join("playbooks/a.yml"), b"a: 1\n").unwrap();
    assert!(!store.holds_no_file().await.unwrap());
    drop(store);
    // A folder above a limit is not empty.
    std::fs::write(root.join("playbooks/b.yml"), b"b: 1\n").unwrap();
    settings.limits.max_volume_files = 1;
    let store = VolumeFileStore::open_with(&settings, Faults::new()).expect("the volume opens");
    assert!(!store.holds_no_file().await.unwrap());
}
