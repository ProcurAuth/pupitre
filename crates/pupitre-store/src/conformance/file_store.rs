// SPDX-License-Identifier: MIT OR Apache-2.0
//! The suite `FileStore` of 2.31: one function for each property. Each function takes the harness of one
//! profile. The bodies run on the profile `volume` and on the profile `postgres`.
//!
//! A property that has no meaning for the profile `postgres` says so in its body: the rows keep bytes only
//! (2.7), and the transfer commands work on the profile `postgres` only (2.29). The branch of the profile
//! `postgres` of a property that has one has its own body.
#![allow(clippy::unimplemented)]

use pupitre_core::edit::{EditError, EditRequest, EditTarget, PathStep};
use pupitre_core::etag::Etag;
use pupitre_core::folder;
use pupitre_core::folder::model::{FileEntry, FileMap, FolderModel, RelPath};
use pupitre_core::json::Json;

use super::harness::{EXCLUDED_DIR, FILE_LIMITS, FileHarness, HISTORY_KEEP, Profile, file_layout};
use crate::store::FileStore;
use crate::types::{
    EditResult, Loaded, NewFileBytes, Precondition, RejectReason, SeedOutcome, StoreError, StoredFile, VersionKind,
    Written,
};
use crate::volume::merge_rejected;

fn path(text: &str) -> RelPath {
    RelPath::parse(text, 12).expect("a valid path")
}

/// Create a file with the precondition `Create`.
async fn create(harness: &FileHarness, at: &str, text: &str) -> Written {
    harness.store.put(&path(at), text.as_bytes(), &Precondition::Create).await.expect("the create works")
}

/// Write a file with the precondition `Etag`.
async fn save(harness: &FileHarness, at: &str, etag: Etag, text: &str) -> Result<Written, StoreError> {
    harness.store.put(&path(at), text.as_bytes(), &Precondition::Etag(etag)).await
}

async fn read(harness: &FileHarness, at: &str) -> StoredFile {
    harness.store.get(&path(at)).await.expect("the file exists")
}

async fn kinds(harness: &FileHarness, at: &str) -> Vec<(u64, VersionKind)> {
    let versions = harness.store.history(&path(at)).await.expect("the history reads");
    versions.iter().map(|v| (v.version, v.kind)).collect()
}

/// A create and a read give the same bytes and etag, and version 1.
pub async fn create_then_read_gives_version_1(harness: &FileHarness) {
    let written = create(harness, "playbooks/site.yml", "---\n- hosts: all\n  tasks: []\n").await;
    assert_eq!(written.version, 1);
    assert_eq!(written.path, path("playbooks/site.yml"));
    let file = read(harness, "playbooks/site.yml").await;
    assert_eq!(file.bytes, b"---\n- hosts: all\n  tasks: []\n");
    assert_eq!(file.etag, Etag::of(&file.bytes));
    assert_eq!(file.etag, written.etag);
    assert_eq!(file.version, 1);
    assert_eq!(kinds(harness, "playbooks/site.yml").await, vec![(1, VersionKind::Create)]);
    let stored = harness.store.version(&path("playbooks/site.yml"), 1).await.expect("version 1 reads");
    assert_eq!(stored.bytes.as_deref(), Some(&file.bytes[..]));
    assert_eq!(stored.info.etag, Some(file.etag));
    let missing = harness.store.get(&path("playbooks/none.yml")).await;
    assert_eq!(missing.unwrap_err(), StoreError::NotFound);
}

/// A write with the current etag makes the next version.
pub async fn write_with_current_etag_makes_next_version(harness: &FileHarness) {
    let first = create(harness, "playbooks/site.yml", "a: 1\n").await;
    let second = save(harness, "playbooks/site.yml", first.etag, "a: 2\n").await.expect("the write works");
    assert_eq!(second.version, 2);
    assert_eq!(second.etag, Etag::of(b"a: 2\n"));
    let file = read(harness, "playbooks/site.yml").await;
    assert_eq!((file.bytes.as_slice(), file.version), (&b"a: 2\n"[..], 2));
    assert_eq!(kinds(harness, "playbooks/site.yml").await, vec![(1, VersionKind::Create), (2, VersionKind::Save)]);
    let old = harness.store.version(&path("playbooks/site.yml"), 1).await.expect("version 1 reads");
    assert_eq!(old.bytes.as_deref(), Some(&b"a: 1\n"[..]));
}

/// A write with an etag that is not current gives `conflict` with the current etag and changes nothing.
pub async fn write_with_stale_etag_conflicts_and_changes_nothing(harness: &FileHarness) {
    let first = create(harness, "playbooks/site.yml", "a: 1\n").await;
    let second = save(harness, "playbooks/site.yml", first.etag, "a: 2\n").await.expect("the write works");
    let stale = save(harness, "playbooks/site.yml", first.etag, "a: 3\n").await;
    assert_eq!(stale.unwrap_err(), StoreError::Conflict { current: Some(second.etag) });
    let file = read(harness, "playbooks/site.yml").await;
    assert_eq!((file.bytes.as_slice(), file.version), (&b"a: 2\n"[..], 2));
    assert_eq!(kinds(harness, "playbooks/site.yml").await.len(), 2);
    // A write with an etag to a path with no file has no current etag.
    let none = save(harness, "playbooks/none.yml", first.etag, "a: 1\n").await;
    assert_eq!(none.unwrap_err(), StoreError::Conflict { current: None });
    assert_eq!(harness.store.get(&path("playbooks/none.yml")).await.unwrap_err(), StoreError::NotFound);
}

/// Two writes with one etag at the same time: exactly one succeeds.
pub async fn two_writes_with_one_etag_one_succeeds(harness: &FileHarness) {
    let first = create(harness, "playbooks/site.yml", "a: 1\n").await;
    let target = path("playbooks/site.yml");
    let precondition = Precondition::Etag(first.etag);
    let one = harness.store.put(&target, b"a: 2\n", &precondition);
    let two = harness.store.put(&target, b"a: 3\n", &precondition);
    let (one, two) = tokio::join!(one, two);
    let (winner, loser) = match (one, two) {
        (Ok(w), Err(e)) => (w, e),
        (Err(e), Ok(w)) => (w, e),
        (one, two) => panic!("expected exactly one write to succeed, got {one:?} and {two:?}"),
    };
    assert_eq!(loser, StoreError::Conflict { current: Some(winner.etag) });
    let file = read(harness, "playbooks/site.yml").await;
    assert_eq!(file.etag, winner.etag);
    assert_eq!(file.version, 2);
    assert_eq!(kinds(harness, "playbooks/site.yml").await.len(), 2);
}

/// A create on a path that exists gives `already_exists`.
pub async fn create_on_existing_path_is_already_exists(harness: &FileHarness) {
    let first = create(harness, "playbooks/site.yml", "a: 1\n").await;
    let again = harness.store.put(&path("playbooks/site.yml"), b"a: 2\n", &Precondition::Create).await;
    assert_eq!(again.unwrap_err(), StoreError::AlreadyExists);
    // A request of 2.14 is all or none: one path that exists stops the whole request.
    let request = [
        NewFileBytes { path: path("playbooks/new.yml"), bytes: b"b: 1\n".to_vec() },
        NewFileBytes { path: path("playbooks/site.yml"), bytes: b"b: 2\n".to_vec() },
    ];
    assert_eq!(harness.store.create_files(&request).await.unwrap_err(), StoreError::AlreadyExists);
    assert_eq!(harness.store.get(&path("playbooks/new.yml")).await.unwrap_err(), StoreError::NotFound);
    let file = read(harness, "playbooks/site.yml").await;
    assert_eq!(file.etag, first.etag);
    assert_eq!(file.version, 1);
    // A request that is valid makes each file with the kind `create`.
    let ok = [
        NewFileBytes { path: path("playbooks/one.yml"), bytes: b"c: 1\n".to_vec() },
        NewFileBytes { path: path("playbooks/sub/two.yml"), bytes: b"c: 2\n".to_vec() },
    ];
    let written = harness.store.create_files(&ok).await.expect("the request works");
    assert_eq!(written.iter().map(|w| w.version).collect::<Vec<_>>(), vec![1, 1]);
    assert_eq!(kinds(harness, "playbooks/sub/two.yml").await, vec![(1, VersionKind::Create)]);
}

/// A value edit of 2.13 gives `unchanged` for a retry, `conflict` for a value that another writer changed, and no change outside the span.
pub async fn value_edit_unchanged_conflict_and_no_change_outside_span(harness: &FileHarness) {
    let at = "inventories/production/host_vars/web-01.yml";
    let first = create(harness, at, "---\nhttp_port: 80\n# keep this comment\nname: web\n").await;
    let request = |new: i64, expected: i64, etag: Option<Etag>| EditRequest {
        target: EditTarget::YamlPath(vec![PathStep::Key("http_port".to_string())]),
        new: Json::Int(new),
        expected: Some(Json::Int(expected)),
        etag,
    };
    let done = harness.store.edit(&path(at), &request(8080, 80, Some(first.etag))).await.expect("the edit works");
    let EditResult::Written { written, value } = done else { panic!("expected a written edit, got {done:?}") };
    assert_eq!(value, Json::Int(8080));
    assert_eq!(written.version, 2);
    let file = read(harness, at).await;
    assert_eq!(file.bytes, b"---\nhttp_port: 8080\n# keep this comment\nname: web\n", "no change outside the span");
    assert_eq!(file.etag, written.etag);
    assert_eq!(kinds(harness, at).await, vec![(1, VersionKind::Create), (2, VersionKind::Edit)]);
    // A retry of the same edit writes nothing.
    let retry = harness.store.edit(&path(at), &request(8080, 80, Some(first.etag))).await.expect("the retry works");
    assert_eq!(retry, EditResult::Unchanged { etag: written.etag });
    assert_eq!(kinds(harness, at).await.len(), 2);
    // Another writer changes the value: the edit that expects the old value gives a conflict.
    let other = save(harness, at, written.etag, "---\nhttp_port: 9090\n# keep this comment\nname: web\n").await;
    let other = other.expect("the other write works");
    let conflict = harness.store.edit(&path(at), &request(8081, 8080, Some(written.etag))).await.unwrap_err();
    assert_eq!(
        conflict,
        StoreError::Edit(EditError::Conflict { current_value: Some(Json::Int(9090)), current_etag: Some(other.etag) })
    );
    assert_eq!(read(harness, at).await.etag, other.etag);
}

/// 2.13: the name of a hosts file gives its format. A YAML key path on `hosts`, a file with comments only, gives
/// `edit_unsupported` and writes nothing. The edit never reads the text to find the format of an inventory file
/// that has the name of a hosts file.
pub async fn a_yaml_key_path_on_an_ini_hosts_file_is_unsupported(harness: &FileHarness) {
    let at = "inventories/production/hosts";
    let text = "# hosts of production\n";
    let first = create(harness, at, text).await;
    let request = EditRequest {
        target: EditTarget::YamlPath(vec![PathStep::Key("all".to_string())]),
        new: Json::Int(1),
        expected: None,
        etag: Some(first.etag),
    };
    let error = harness.store.edit(&path(at), &request).await.unwrap_err();
    assert!(matches!(error, StoreError::Edit(EditError::Unsupported { .. })), "{error:?}");
    let file = read(harness, at).await;
    assert_eq!((file.bytes.as_slice(), file.version), (text.as_bytes(), 1), "the file did not change");
}

/// An outside change gives a version of kind `external` at the next write (2.15).
pub async fn outside_change_makes_external_version(harness: &FileHarness) {
    let first = create(harness, "playbooks/site.yml", "a: 1\n").await;
    harness.change_outside("playbooks/site.yml", b"a: 2\n").await;
    let file = read(harness, "playbooks/site.yml").await;
    assert_eq!(file.bytes, b"a: 2\n");
    assert_ne!(file.etag, first.etag);
    assert_eq!(file.version, 1, "a rescan writes no version");
    assert_eq!(kinds(harness, "playbooks/site.yml").await, vec![(1, VersionKind::Create)]);
    // The write checks the etag of the file that is there.
    let stale = save(harness, "playbooks/site.yml", first.etag, "a: 3\n").await;
    assert_eq!(stale.unwrap_err(), StoreError::Conflict { current: Some(file.etag) });
    let written = save(harness, "playbooks/site.yml", file.etag, "a: 3\n").await.expect("the write works");
    assert_eq!(written.version, 3);
    let history = kinds(harness, "playbooks/site.yml").await;
    assert_eq!(history, vec![(1, VersionKind::Create), (2, VersionKind::External), (3, VersionKind::Save)]);
    let external = harness.store.version(&path("playbooks/site.yml"), 2).await.expect("version 2 reads");
    assert_eq!(external.bytes.as_deref(), Some(&b"a: 2\n"[..]));
    assert_eq!(external.info.etag, Some(file.etag));
    // A write that follows a write of the store needs no external version.
    let next = save(harness, "playbooks/site.yml", written.etag, "a: 4\n").await.expect("the write works");
    assert_eq!(next.version, 4);
}

/// A rescan or a poll reports a changed, a new and a removed file (2.17).
pub async fn rescan_and_poll_report_changed_new_removed(harness: &FileHarness) {
    create(harness, "playbooks/a.yml", "a: 1\n").await;
    create(harness, "playbooks/b.yml", "b: 1\n").await;
    create(harness, "playbooks/c.yml", "c: 1\n").await;
    let loaded = harness.store.load().await.expect("the load works");
    let names: Vec<&str> = loaded.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(names, vec!["playbooks/a.yml", "playbooks/b.yml", "playbooks/c.yml"]);
    assert!(loaded.files.iter().all(|f| f.version == 1 && f.etag == Etag::of(&f.bytes)));
    let quiet = harness.store.poll(&loaded.marks).await.expect("the poll works");
    assert!(quiet.changed.is_empty() && quiet.removed.is_empty(), "no change gives an empty answer");
    assert_eq!(quiet.revision, loaded.revision);

    harness.change_outside("playbooks/a.yml", b"a: changed\n").await;
    harness.change_outside("playbooks/d.yml", b"d: new\n").await;
    harness.remove_outside("playbooks/c.yml").await;
    let changes = harness.store.poll(&quiet.marks).await.expect("the poll works");
    let mut changed: Vec<(&str, &[u8])> =
        changes.changed.iter().map(|f| (f.path.as_str(), f.bytes.as_slice())).collect();
    changed.sort_unstable();
    assert_eq!(changed, vec![("playbooks/a.yml", &b"a: changed\n"[..]), ("playbooks/d.yml", &b"d: new\n"[..])]);
    assert_eq!(changes.removed, vec![path("playbooks/c.yml")]);
    assert!(changes.revision > quiet.revision, "the revision grows at each change");
    let again = harness.store.poll(&changes.marks).await.expect("the poll works");
    assert!(again.changed.is_empty() && again.removed.is_empty());
    assert_eq!(again.revision, changes.revision);

    // A change with the same size, made right after the poll, is not missed.
    harness.change_outside("playbooks/d.yml", b"d: NEW\n").await;
    let last = harness.store.poll(&again.marks).await.expect("the poll works");
    assert_eq!(last.changed.len(), 1);
    assert_eq!(last.changed[0].bytes, b"d: NEW\n");
    // The rescan writes no version, and a write of the store is not a new change for the next poll.
    assert_eq!(kinds(harness, "playbooks/d.yml").await.len(), 0);
    let written = create(harness, "playbooks/e.yml", "e: 1\n").await;
    let after = harness.store.poll(&last.marks).await.expect("the poll works");
    assert_eq!(after.removed, Vec::<RelPath>::new());
    assert!(after.changed.iter().all(|f| f.path == path("playbooks/e.yml") && f.etag == written.etag));
    let settled = harness.store.poll(&after.marks).await.expect("the poll works");
    assert!(settled.changed.is_empty());
    assert_eq!(settled.revision, after.revision);
}

/// The model of a folder from a load: the files, then the rejected entries (2.7).
fn model_of(loaded: &Loaded) -> FolderModel {
    let mut map = FileMap::new(file_layout());
    for file in &loaded.files {
        let class = folder::classify(&file.path, &file.bytes, map.layout());
        map.insert(FileEntry { path: file.path.clone(), bytes: file.bytes.clone(), etag: file.etag, class });
    }
    let mut model = folder::read(&map, &FILE_LIMITS).expect("the folder is inside the limits");
    merge_rejected(&mut model, &loaded.rejected);
    model
}

fn refused_paths(model: &FolderModel) -> Vec<&str> {
    model.refused.iter().map(|r| r.path.as_str()).collect()
}

/// Each rule of 2.7 refuses a file. A refused file blocks only the pairs that use it.
pub async fn each_rule_of_2_7_refuses_a_file(harness: &FileHarness) {
    let hosts = "---\nall:\n  children:\n    web:\n      hosts:\n        web-01:\n";
    create(harness, "inventories/production/hosts.yml", hosts).await;
    create(harness, "playbooks/site.yml", "---\n- hosts: all\n  tasks: []\n").await;
    // Rules that a row can break too: the text rules of 2.4 and 2.5, and the second hosts file.
    harness.change_outside("playbooks/not-utf8.yml", b"- name: \xff\xfe\n").await;
    harness.change_outside("playbooks/crlf.yml", b"- hosts: all\r\n  tasks: []\r\n").await;
    harness.change_outside("inventories/staging/hosts.yml", hosts.as_bytes()).await;
    harness.change_outside("inventories/staging/hosts.ini", b"[web]\nweb-02\n").await;
    // The rule of the size.
    let big = vec![b'x'; usize::try_from(FILE_LIMITS.max_file_bytes).expect("a small limit") + 1];
    harness.change_outside("files/big.txt", &big).await;
    if harness.profile == Profile::Volume {
        // Rules that only a file system can break: a link, a device, a name outside 2.1 and a deep path.
        let root = harness.folder().expect("the profile volume has a folder").to_path_buf();
        std::os::unix::fs::symlink("site.yml", root.join("playbooks/link.yml")).expect("a link can be made");
        std::os::unix::fs::symlink("/", root.join("playbooks/escape")).expect("a link can be made");
        std::fs::hard_link(root.join("playbooks/site.yml"), root.join("playbooks/twin.yml")).expect("a hard link");
        harness.change_outside("playbooks/Bad Name.yml", b"- hosts: all\n").await;
        harness.change_outside("a/b/c/d/e/f/g.txt", b"deep\n").await;
    }
    let loaded = harness.store.load().await.expect("the load works");
    let model = model_of(&loaded);
    let mut expected = vec![
        "files/big.txt",
        "inventories/staging/hosts.ini",
        "inventories/staging/hosts.yml",
        "playbooks/crlf.yml",
        "playbooks/not-utf8.yml",
    ];
    if harness.profile == Profile::Volume {
        // `twin.yml` and `site.yml` are one file with two names, so the file system refuses both (2.7).
        expected.extend([
            "a/b/c/d/e/f",
            "playbooks/Bad Name.yml",
            "playbooks/escape",
            "playbooks/link.yml",
            "playbooks/site.yml",
            "playbooks/twin.yml",
        ]);
        let reason = |at: &str| loaded.rejected.iter().find(|r| r.path == at).map(|r| r.reason);
        assert_eq!(reason("files/big.txt"), Some(RejectReason::TooLarge));
        assert_eq!(reason("a/b/c/d/e/f"), Some(RejectReason::TooDeep));
        assert_eq!(reason("playbooks/Bad Name.yml"), Some(RejectReason::BadName));
        assert_eq!(reason("playbooks/link.yml"), Some(RejectReason::NotRegular));
        assert_eq!(reason("playbooks/escape"), Some(RejectReason::NotRegular));
        assert_eq!(reason("playbooks/twin.yml"), Some(RejectReason::LinkCount));
        assert_eq!(reason("playbooks/site.yml"), Some(RejectReason::LinkCount));
        // A link is never followed: no file of the target is in the files of the load.
        assert!(loaded.files.iter().all(|f| !f.path.as_str().starts_with("playbooks/escape")));
    }
    expected.sort_unstable();
    let mut found = refused_paths(&model);
    found.sort_unstable();
    assert_eq!(found, expected);
    // A refused file blocks only the pairs that use it (2.7): the inventory `production` is whole.
    let production = model.inventories.iter().find(|i| i.name.as_str() == "production").expect("the inventory");
    assert!(production.hosts.iter().any(|h| h.name.as_str() == "web-01"));
    assert!(model.refused.iter().all(|r| !r.path.starts_with("inventories/production")));
    let staging = model.inventories.iter().find(|i| i.name.as_str() == "staging").expect("the inventory");
    assert!(staging.hosts_file.is_none(), "an inventory with two hosts files has none (2.7)");
}

/// `history_keep` removes the oldest versions and keeps the numbers.
pub async fn history_keep_removes_oldest_keeps_numbers(harness: &FileHarness) {
    let at = "playbooks/site.yml";
    let mut last = create(harness, at, "n: 1\n").await;
    for n in 2..=8 {
        last = save(harness, at, last.etag, &format!("n: {n}\n")).await.expect("the write works");
        assert_eq!(last.version, n);
    }
    let keep = u64::from(HISTORY_KEEP);
    let history = kinds(harness, at).await;
    let expected: Vec<(u64, VersionKind)> = (9 - keep..=8).map(|n| (n, VersionKind::Save)).collect();
    assert_eq!(history, expected, "the newest {HISTORY_KEEP} versions stay, with their numbers");
    assert_eq!(harness.store.version(&path(at), 8 - keep).await.unwrap_err(), StoreError::NotFound);
    let oldest = harness.store.version(&path(at), 9 - keep).await.expect("the oldest kept version reads");
    assert_eq!(oldest.bytes.as_deref(), Some(format!("n: {}\n", 9 - keep).as_bytes()));
    // The numbers keep growing: the next write is version 9.
    let next = save(harness, at, last.etag, "n: 9\n").await.expect("the write works");
    assert_eq!(next.version, 9);
    assert_eq!(read(harness, at).await.version, 9);
}

/// A crash between the version and the file leaves a head version that the next write handles as `external`.
pub async fn crash_between_version_and_file_is_external(harness: &FileHarness) {
    let at = "playbooks/site.yml";
    let first = create(harness, at, "a: 1\n").await;
    harness.fail_next_write_after_version().await;
    let crashed = save(harness, at, first.etag, "a: 2\n").await;
    assert!(crashed.is_err(), "the write stops before the file");
    let file = read(harness, at).await;
    assert_eq!(file.bytes, b"a: 1\n", "the file keeps its bytes");
    assert_eq!(file.etag, first.etag);
    // The head version holds the bytes that the crash did not write.
    assert_eq!(kinds(harness, at).await, vec![(1, VersionKind::Create), (2, VersionKind::Save)]);
    let written = save(harness, at, first.etag, "a: 3\n").await.expect("the next write works");
    assert_eq!(written.version, 4);
    assert_eq!(
        kinds(harness, at).await,
        vec![(1, VersionKind::Create), (2, VersionKind::Save), (3, VersionKind::External), (4, VersionKind::Save)]
    );
    let external = harness.store.version(&path(at), 3).await.expect("version 3 reads");
    assert_eq!(external.bytes.as_deref(), Some(&b"a: 1\n"[..]), "the external version holds the file of the crash");
}

/// `import-volume` and `export-volume` give the same etags (2.29).
pub async fn import_and_export_give_the_same_etags(harness: &FileHarness) {
    match harness.profile {
        Profile::Volume => {
            // The commands of 2.29 work on the profile postgres only.
            let files = [NewFileBytes { path: path("playbooks/site.yml"), bytes: b"a: 1\n".to_vec() }];
            assert!(matches!(harness.store.import_volume(&files).await, Err(StoreError::Unsupported(_))));
            assert!(matches!(harness.store.export_volume().await, Err(StoreError::Unsupported(_))));
        }
        Profile::Postgres => {
            let file = |at: &str, text: &str| NewFileBytes { path: path(at), bytes: text.as_bytes().to_vec() };
            // A file that the store holds and the folder does not: the import deletes it (2.29).
            create(harness, "playbooks/old.yml", "old: 1\n").await;
            let first = [
                file("playbooks/site.yml", "a: 1\n"),
                file("inventories/production/hosts.yml", "---\nall:\n  hosts: {}\n"),
                file("files/readme.txt", "text\n"),
            ];
            let report = harness.store.import_volume(&first).await.expect("the import works");
            assert_eq!((report.imported, report.deleted), (3, 1));
            let exported = harness.store.export_volume().await.expect("the export works");
            let pairs = |files: &[StoredFile]| -> Vec<(String, Etag)> {
                files.iter().map(|f| (f.path.as_str().to_string(), f.etag)).collect()
            };
            let wanted: Vec<(String, Etag)> = {
                let mut v: Vec<_> = first.iter().map(|f| (f.path.as_str().to_string(), Etag::of(&f.bytes))).collect();
                v.sort();
                v
            };
            assert_eq!(pairs(&exported), wanted, "the export gives the etags of the import");
            // The kinds of the versions: `import` for a file of the folder, `delete` for a file that it lacks.
            assert_eq!(kinds(harness, "playbooks/site.yml").await, vec![(1, VersionKind::Import)]);
            assert_eq!(
                kinds(harness, "playbooks/old.yml").await,
                vec![(1, VersionKind::Create), (2, VersionKind::Delete)]
            );
            let deleted = harness.store.version(&path("playbooks/old.yml"), 2).await.expect("the delete reads");
            assert_eq!((deleted.info.etag, deleted.bytes), (None, None));
            assert_eq!(harness.store.get(&path("playbooks/old.yml")).await.unwrap_err(), StoreError::NotFound);
            // A second import: one changed file, one file that the folder lost, one new file.
            let second = [
                file("playbooks/site.yml", "a: 2\n"),
                file("files/readme.txt", "text\n"),
                file("playbooks/new.yml", "n: 1\n"),
            ];
            let report = harness.store.import_volume(&second).await.expect("the second import works");
            assert_eq!((report.imported, report.deleted), (3, 1));
            assert_eq!(
                kinds(harness, "playbooks/site.yml").await,
                vec![(1, VersionKind::Import), (2, VersionKind::Import)]
            );
            assert_eq!(
                kinds(harness, "inventories/production/hosts.yml").await,
                vec![(1, VersionKind::Import), (2, VersionKind::Delete)]
            );
            // A path that was deleted gets the next number when it comes back (2.15).
            let again = harness.store.import_volume(&first).await.expect("the third import works");
            assert_eq!((again.imported, again.deleted), (3, 1));
            assert_eq!(
                kinds(harness, "playbooks/old.yml").await,
                vec![(1, VersionKind::Create), (2, VersionKind::Delete)],
                "a file that stays deleted gets no second delete"
            );
            assert_eq!(
                kinds(harness, "inventories/production/hosts.yml").await,
                vec![(1, VersionKind::Import), (2, VersionKind::Delete), (3, VersionKind::Import)]
            );
            let exported = harness.store.export_volume().await.expect("the export works");
            assert_eq!(pairs(&exported), wanted, "the last export gives the etags of the last import");
            assert!(exported.iter().all(|f| f.version >= 1));
        }
    }
}

/// A path in an excluded folder is as if it did not exist: a read and a write give `not_found` (2.2).
pub async fn excluded_folder_is_never_read_or_written(harness: &FileHarness) {
    let at = format!("{EXCLUDED_DIR}/secret.yml");
    harness.change_outside(&at, b"a: 1\n").await;
    let loaded = harness.store.load().await.expect("the load works");
    assert!(loaded.files.iter().all(|f| !f.path.as_str().starts_with(EXCLUDED_DIR)));
    assert!(loaded.rejected.iter().all(|r| !r.path.starts_with(EXCLUDED_DIR)));
    assert_eq!(harness.store.get(&path(&at)).await.unwrap_err(), StoreError::NotFound);
    let put = harness.store.put(&path(&at), b"a: 2\n", &Precondition::Create).await;
    assert_eq!(put.unwrap_err(), StoreError::NotFound);
    let new = [NewFileBytes { path: path(&at), bytes: b"a: 2\n".to_vec() }];
    assert_eq!(harness.store.create_files(&new).await.unwrap_err(), StoreError::NotFound);
}

/// The text of the seed tests: a path and a file that the harness accepts.
const SEED_TEXT: &[u8] = b"---\n- hosts: all\n  tasks: []\n";

/// `seed_file` on the profile `postgres` creates a path that has no version, with the version 1, the kind `create`
/// and the etag of the bytes. A second call with the same bytes gives `unchanged` and writes nothing. A call with
/// other bytes gives `kept` and writes nothing. On the profile `volume` it gives `Unsupported` (2.29, 2.31).
pub async fn seed_file_creates_a_new_path_and_writes_nothing_for_a_held_one(harness: &FileHarness) {
    let at = path("playbooks/site.yml");
    match harness.profile {
        Profile::Volume => {
            assert!(matches!(harness.store.seed_file(&at, SEED_TEXT).await, Err(StoreError::Unsupported(_))));
            let files = [NewFileBytes { path: at.clone(), bytes: SEED_TEXT.to_vec() }];
            assert!(matches!(harness.store.seed_files(&files).await, Err(StoreError::Unsupported(_))));
            assert_eq!(harness.store.get(&at).await.unwrap_err(), StoreError::NotFound);
        }
        Profile::Postgres => {
            let outcome = harness.store.seed_file(&at, SEED_TEXT).await.expect("the seed works");
            assert_eq!(outcome, SeedOutcome::Created);
            let file = read(harness, "playbooks/site.yml").await;
            assert_eq!((file.bytes.as_slice(), file.version, file.etag), (SEED_TEXT, 1, Etag::of(SEED_TEXT)));
            assert_eq!(kinds(harness, "playbooks/site.yml").await, vec![(1, VersionKind::Create)]);
            let version = harness.store.version(&at, 1).await.expect("version 1 reads");
            assert_eq!(version.info.etag, Some(Etag::of(SEED_TEXT)));
            let revision = harness.store.load().await.expect("the load works").revision;
            assert!(revision > 0, "the seed took a change number");
            // The same bytes: nothing is written.
            assert_eq!(harness.store.seed_file(&at, SEED_TEXT).await.unwrap(), SeedOutcome::Unchanged);
            // Other bytes: the store keeps its file.
            let other = b"---\n- hosts: web\n  tasks: []\n";
            assert_eq!(harness.store.seed_file(&at, other).await.unwrap(), SeedOutcome::Kept);
            let file = read(harness, "playbooks/site.yml").await;
            assert_eq!((file.bytes.as_slice(), file.version), (SEED_TEXT, 1));
            assert_eq!(kinds(harness, "playbooks/site.yml").await, vec![(1, VersionKind::Create)]);
            assert_eq!(harness.store.load().await.expect("the load works").revision, revision);
            // A file that was edited in the page is held too.
            let saved = save(harness, "playbooks/site.yml", file.etag, "edited: true\n").await.expect("the save works");
            assert_eq!(harness.store.seed_file(&at, SEED_TEXT).await.unwrap(), SeedOutcome::Kept);
            assert_eq!(read(harness, "playbooks/site.yml").await.etag, saved.etag);
            assert_eq!(kinds(harness, "playbooks/site.yml").await.len(), 2);
        }
    }
}

/// `seed_file` gives `deleted` for a path whose head version has the kind `delete`, and it writes no version (2.29).
pub async fn seed_file_gives_deleted_for_a_delete_head_and_writes_no_version(harness: &FileHarness) {
    if harness.profile == Profile::Volume {
        return; // The seed works on the profile postgres only.
    }
    let at = path("playbooks/old.yml");
    create(harness, "playbooks/old.yml", "old: 1\n").await;
    harness.store.import_volume(&[]).await.expect("the import deletes the file");
    let expected = vec![(1, VersionKind::Create), (2, VersionKind::Delete)];
    assert_eq!(kinds(harness, "playbooks/old.yml").await, expected);
    let revision = harness.store.load().await.expect("the load works").revision;
    assert_eq!(harness.store.seed_file(&at, b"old: 1\n").await.unwrap(), SeedOutcome::Deleted);
    assert_eq!(harness.store.seed_file(&at, b"old: 2\n").await.unwrap(), SeedOutcome::Deleted);
    assert_eq!(kinds(harness, "playbooks/old.yml").await, expected, "no version, and the head stays `delete`");
    assert_eq!(harness.store.get(&at).await.unwrap_err(), StoreError::NotFound);
    assert_eq!(harness.store.load().await.expect("the load works").revision, revision);
}

/// Two `seed_file` calls for one path at the same time give exactly one `created`, one version and no error (2.29).
pub async fn two_seed_file_calls_for_one_path_give_one_created(harness: &FileHarness) {
    if harness.profile == Profile::Volume {
        return; // The seed works on the profile postgres only.
    }
    for (name, second) in [("same.yml", SEED_TEXT), ("other.yml", &b"---\n- hosts: web\n  tasks: []\n"[..])] {
        let at = path(&format!("playbooks/{name}"));
        let (one, two) = tokio::join!(harness.store.seed_file(&at, SEED_TEXT), harness.store.seed_file(&at, second));
        let (one, two) = (one.expect("the first call gives no error"), two.expect("the second call gives no error"));
        let held = if second == SEED_TEXT { SeedOutcome::Unchanged } else { SeedOutcome::Kept };
        let created = [one, two].iter().filter(|o| **o == SeedOutcome::Created).count();
        assert_eq!(created, 1, "{name}: exactly one call creates the path ({one:?}, {two:?})");
        assert!([one, two].contains(&held), "{name}: the other call counts the held path ({one:?}, {two:?})");
        let versions = kinds(harness, &format!("playbooks/{name}")).await;
        assert_eq!(versions, vec![(1, VersionKind::Create)], "{name}: one version");
    }
}

/// With `storage.read_only = true`, each method that writes gives `ReadOnly`, writes nothing and takes no lock. The
/// check comes first. The methods that read give the same answers as with `false` (2.31, 2.32). The harness is the
/// one of `FileHarness::open_read_only` with `READ_ONLY_FILES`.
pub async fn a_read_only_store_refuses_each_write_and_reads_as_usual(harness: &FileHarness) {
    let site = path("playbooks/site.yml");
    let before = harness.store.load().await.expect("the load works");
    assert_eq!(before.files.len(), READ_ONLY_FILES.len(), "the store holds the files of the harness");
    let history_before = kinds(harness, "playbooks/site.yml").await;
    let etag = Etag::of(READ_ONLY_FILES[1].1.as_bytes());
    let request = EditRequest {
        target: EditTarget::YamlPath(vec![PathStep::Key("a".to_string())]),
        new: Json::Int(2),
        expected: Some(Json::Int(1)),
        etag: Some(etag),
    };
    // A write that would give another error with `false` gives `ReadOnly`: the check comes first.
    let bad_bytes: &[u8] = &[0xff, 0xfe];
    let excluded = path(&format!("{EXCLUDED_DIR}/x.yml"));
    let deep = path("playbooks/a/b/c/d/e/f/g.yml");
    let put = |at: &RelPath, bytes: &[u8], precondition: Precondition| {
        let at = at.clone();
        let bytes = bytes.to_vec();
        async move { harness.store.put(&at, &bytes, &precondition).await }
    };
    assert_eq!(put(&site, b"a: 2\n", Precondition::Etag(etag)).await.unwrap_err(), StoreError::ReadOnly);
    assert_eq!(put(&site, b"a: 2\n", Precondition::Create).await.unwrap_err(), StoreError::ReadOnly);
    assert_eq!(put(&site, bad_bytes, Precondition::Create).await.unwrap_err(), StoreError::ReadOnly);
    assert_eq!(put(&excluded, b"a: 1\n", Precondition::Create).await.unwrap_err(), StoreError::ReadOnly);
    assert_eq!(put(&deep, b"a: 1\n", Precondition::Create).await.unwrap_err(), StoreError::ReadOnly);
    assert_eq!(harness.store.edit(&site, &request).await.unwrap_err(), StoreError::ReadOnly);
    let new = [NewFileBytes { path: path("playbooks/new.yml"), bytes: b"b: 1\n".to_vec() }];
    assert_eq!(harness.store.create_files(&new).await.unwrap_err(), StoreError::ReadOnly);
    assert_eq!(harness.store.create_files(&[]).await.unwrap_err(), StoreError::ReadOnly);
    assert_eq!(harness.store.import_volume(&new).await.unwrap_err(), StoreError::ReadOnly);
    assert_eq!(harness.store.seed_file(&path("playbooks/new.yml"), b"b: 1\n").await.unwrap_err(), StoreError::ReadOnly);
    assert_eq!(harness.store.seed_files(&new).await.unwrap_err(), StoreError::ReadOnly);
    // The state did not change, and the read methods give the same answers.
    let after = harness.store.load().await.expect("the load works");
    assert_eq!(after, before, "the files, the marks and the revision are the same");
    assert_eq!(kinds(harness, "playbooks/site.yml").await, history_before);
    assert_eq!(harness.store.get(&path("playbooks/new.yml")).await.unwrap_err(), StoreError::NotFound);
    let file = read(harness, "playbooks/site.yml").await;
    assert_eq!(file.bytes, READ_ONLY_FILES[1].1.as_bytes());
    let changes = harness.store.poll(&after.marks).await.expect("the poll works");
    assert!(changes.changed.is_empty() && changes.removed.is_empty());
    assert!(!harness.store.holds_no_file().await.expect("the check works"));
    match harness.profile {
        Profile::Volume => {
            assert!(matches!(harness.store.export_volume().await, Err(StoreError::Unsupported(_))));
            let folder = harness.folder().expect("the folder");
            assert!(!folder.join(".history").exists(), "a read-only store never makes `.history/`");
            // A person writes a file outside: the rescan shows it, and no version is written.
            harness.change_outside("playbooks/outside.yml", b"o: 1\n").await;
            let changes = harness.store.poll(&after.marks).await.expect("the poll works");
            assert_eq!(changes.changed.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["playbooks/outside.yml"]);
            assert!(!folder.join(".history").exists());
        }
        Profile::Postgres => {
            let exported = harness.store.export_volume().await.expect("the export works");
            assert_eq!(exported.len(), READ_ONLY_FILES.len(), "a read-only store exports");
        }
    }
}

/// The files that `FileHarness::open_read_only` puts in the store for `a_read_only_store_refuses_each_write_and_reads_as_usual`.
/// The second one is the file that the property edits.
pub const READ_ONLY_FILES: &[(&str, &str)] =
    &[("inventories/production/hosts.yml", "---\nall:\n  hosts: {}\n"), ("playbooks/site.yml", "a: 1\n")];

/// The names of the properties of the suite, in the order of 2.31.
pub const PROPERTIES: &[&str] = &[
    "create_then_read_gives_version_1",
    "write_with_current_etag_makes_next_version",
    "write_with_stale_etag_conflicts_and_changes_nothing",
    "two_writes_with_one_etag_one_succeeds",
    "create_on_existing_path_is_already_exists",
    "value_edit_unchanged_conflict_and_no_change_outside_span",
    "outside_change_makes_external_version",
    "rescan_and_poll_report_changed_new_removed",
    "each_rule_of_2_7_refuses_a_file",
    "history_keep_removes_oldest_keeps_numbers",
    "crash_between_version_and_file_is_external",
    "import_and_export_give_the_same_etags",
    "seed_file_creates_a_new_path_and_writes_nothing_for_a_held_one",
    "seed_file_gives_deleted_for_a_delete_head_and_writes_no_version",
    "two_seed_file_calls_for_one_path_give_one_created",
    "a_read_only_store_refuses_each_write_and_reads_as_usual",
];

/// Run each property of the suite. Each property runs on a store of its own, opened for the profile of the
/// harness: the properties share no files and no versions.
pub async fn run_all(harness: &FileHarness) {
    let profile = harness.profile;
    create_then_read_gives_version_1(&FileHarness::open(profile).await).await;
    write_with_current_etag_makes_next_version(&FileHarness::open(profile).await).await;
    write_with_stale_etag_conflicts_and_changes_nothing(&FileHarness::open(profile).await).await;
    two_writes_with_one_etag_one_succeeds(&FileHarness::open(profile).await).await;
    create_on_existing_path_is_already_exists(&FileHarness::open(profile).await).await;
    value_edit_unchanged_conflict_and_no_change_outside_span(&FileHarness::open(profile).await).await;
    outside_change_makes_external_version(&FileHarness::open(profile).await).await;
    rescan_and_poll_report_changed_new_removed(&FileHarness::open(profile).await).await;
    each_rule_of_2_7_refuses_a_file(&FileHarness::open(profile).await).await;
    history_keep_removes_oldest_keeps_numbers(&FileHarness::open(profile).await).await;
    crash_between_version_and_file_is_external(&FileHarness::open(profile).await).await;
    import_and_export_give_the_same_etags(&FileHarness::open(profile).await).await;
    excluded_folder_is_never_read_or_written(&FileHarness::open(profile).await).await;
    a_yaml_key_path_on_an_ini_hosts_file_is_unsupported(&FileHarness::open(profile).await).await;
    seed_file_creates_a_new_path_and_writes_nothing_for_a_held_one(&FileHarness::open(profile).await).await;
    seed_file_gives_deleted_for_a_delete_head_and_writes_no_version(&FileHarness::open(profile).await).await;
    two_seed_file_calls_for_one_path_give_one_created(&FileHarness::open(profile).await).await;
    a_read_only_store_refuses_each_write_and_reads_as_usual(
        &FileHarness::open_read_only(profile, READ_ONLY_FILES).await,
    )
    .await;
}
