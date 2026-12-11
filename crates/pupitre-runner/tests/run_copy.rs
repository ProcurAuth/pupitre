// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the run copy and of its manifest (4.10, 4.11, 4.17). A golden file holds the bytes of a
//! manifest and the run hash, so a change of the format shows in the diff.

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use pupitre_core::folder::model::{FolderLimits, Layout, RelPath};
use pupitre_runner::run_copy::{self, CopyFile, MANIFEST_FILE};
use pupitre_store::store::AnyFileStore;
use pupitre_store::volume::{VolumeFileStore, VolumeSettings};

use support::{record, rel};

const GOLDEN_MANIFEST: &str = include_str!("golden/run_copy_manifest.json");
const GOLDEN_HASH: &str = include_str!("golden/run_copy_hash.txt");
const GOLDEN_MANIFEST_WITH_CFG: &str = include_str!("golden/run_copy_manifest_with_cfg.json");
const GOLDEN_HASH_WITH_CFG: &str = include_str!("golden/run_copy_hash_with_cfg.txt");

const SITE: &[u8] = b"- hosts: all\n  tasks: []\n";
const HOSTS: &[u8] = b"all:\n  hosts:\n    web-01:\n    db-01:\n";
const ROLE: &[u8] = b"- name: Show\n  ansible.builtin.debug:\n    msg: ok\n";
const CONFIG: &[u8] = b"[defaults]\nforks = 5\n";

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn files() -> Vec<(RelPath, &'static [u8])> {
    vec![
        (rel("playbooks/site.yml"), SITE),
        (rel("inventories/production/hosts.yml"), HOSTS),
        (rel("roles/app/tasks/main.yml"), ROLE),
    ]
}

fn write(dir: &Path, config: Option<&[u8]>) -> run_copy::RunCopy {
    let list = files();
    let copies: Vec<CopyFile<'_>> = list.iter().map(|(path, bytes)| CopyFile { path, bytes }).collect();
    run_copy::write_copy(dir, &copies, config).unwrap()
}

/// 4.10: each file keeps its path, its bytes and the mode 0400. Each folder has the mode 0500.
#[test]
fn p4_10_the_copy_keeps_the_paths_and_the_bytes_and_is_read_only() {
    let work = tempfile::tempdir().unwrap();
    let run = work.path().join("run");
    write(&run, None);
    let copy = run.join("copy");
    assert_eq!(fs::read(copy.join("playbooks/site.yml")).unwrap(), SITE);
    assert_eq!(fs::read(copy.join("roles/app/tasks/main.yml")).unwrap(), ROLE);
    assert_eq!(mode(&copy), 0o500);
    assert_eq!(mode(&copy.join("roles/app/tasks")), 0o500);
    assert_eq!(mode(&copy.join("roles/app/tasks/main.yml")), 0o400);
    assert_eq!(mode(&run.join(MANIFEST_FILE)), 0o600);
    // A process of the same user cannot write a file of the copy.
    assert!(fs::write(copy.join("playbooks/site.yml"), b"x").is_err());
    assert!(fs::write(copy.join("new.yml"), b"x").is_err());
    run_copy::remove_run_folder(&run).unwrap();
    assert!(!run.exists(), "a read only copy is removed");
}

/// 4.12: the `ansible.cfg` of the folder is an input of the effective file, not a file of the copy.
#[test]
fn p4_12_the_ansible_cfg_of_the_folder_is_not_copied() {
    let work = tempfile::tempdir().unwrap();
    let run = work.path().join("run");
    let path = rel("ansible.cfg");
    let list = [CopyFile { path: &path, bytes: b"[defaults]\nforks = 99\n" }];
    let copy = run_copy::write_copy(&run, &list, None).unwrap();
    assert!(!run.join("copy/ansible.cfg").exists());
    assert!(!String::from_utf8(copy.manifest).unwrap().contains("ansible.cfg"));
}

/// 4.10: a copy is never written over another copy, and a path is not written two times.
#[test]
fn p4_10_a_second_write_and_a_double_path_are_errors() {
    let work = tempfile::tempdir().unwrap();
    let run = work.path().join("run");
    write(&run, None);
    let list = files();
    let copies: Vec<CopyFile<'_>> = list.iter().map(|(path, bytes)| CopyFile { path, bytes }).collect();
    assert!(run_copy::write_copy(&run, &copies, None).is_err());

    let other = work.path().join("other");
    let path = rel("playbooks/site.yml");
    let twice = [CopyFile { path: &path, bytes: SITE }, CopyFile { path: &path, bytes: SITE }];
    let error = run_copy::write_copy(&other, &twice, None).unwrap_err();
    assert!(error.0.contains("two times"), "{}", error.0);
}

/// 4.17: the manifest is canonical, and the run hash is the hash of its bytes. The order of the
/// files that the caller gives does not change them.
#[test]
fn p4_17_the_manifest_and_the_hash_match_the_golden_files() {
    let work = tempfile::tempdir().unwrap();
    let copy = write(&work.path().join("run"), None);
    assert_eq!(String::from_utf8(copy.manifest.clone()).unwrap(), GOLDEN_MANIFEST);
    assert_eq!(copy.hash.as_str(), GOLDEN_HASH.trim());
    assert_eq!(fs::read(work.path().join("run").join(MANIFEST_FILE)).unwrap(), copy.manifest);

    let reversed = work.path().join("reversed");
    let list = files();
    let copies: Vec<CopyFile<'_>> = list.iter().rev().map(|(path, bytes)| CopyFile { path, bytes }).collect();
    let again = run_copy::write_copy(&reversed, &copies, None).unwrap();
    assert_eq!(again, copy);
}

/// 4.8 step 4, 4.17: the effective `ansible.cfg` is written with the copy, so the manifest is written
/// one time and the run hash is final after this call. The manifest holds the SHA-256 of the file.
#[test]
fn p4_17_the_manifest_is_written_one_time_with_the_effective_file() {
    let work = tempfile::tempdir().unwrap();
    let without = write(&work.path().join("a"), None);
    let with = write(&work.path().join("b"), Some(CONFIG));
    assert_ne!(with.hash, without.hash, "the file changes the hash");
    assert_eq!(String::from_utf8(with.manifest.clone()).unwrap(), GOLDEN_MANIFEST_WITH_CFG);
    assert_eq!(with.hash.as_str(), GOLDEN_HASH_WITH_CFG.trim());
    let cfg = work.path().join("b/copy/ansible.cfg");
    assert_eq!(fs::read(&cfg).unwrap(), CONFIG);
    assert_eq!(mode(&cfg), 0o400);
    assert_eq!(mode(&work.path().join("b/copy")), 0o500);
    // The manifest on disk is the manifest of the call, and its hash is the run hash.
    let on_disk = fs::read(work.path().join("b").join(MANIFEST_FILE)).unwrap();
    assert_eq!(on_disk, with.manifest);
    assert_eq!(with.hash.as_str(), format!("sha256:{}", pupitre_core::etag::sha256_hex(&on_disk)));
    // The copy is never written again: a second write fails, and the manifest stays.
    let list = files();
    let copies: Vec<CopyFile<'_>> = list.iter().map(|(path, bytes)| CopyFile { path, bytes }).collect();
    assert!(run_copy::write_copy(&work.path().join("b"), &copies, Some(b"[defaults]\nforks = 9\n")).is_err());
    assert_eq!(fs::read(work.path().join("b").join(MANIFEST_FILE)).unwrap(), with.manifest);
    assert_eq!(fs::read(&cfg).unwrap(), CONFIG);
}

/// 4.17: two writes with the same files and the same effective file give the same hash. The order of
/// the files does not matter.
#[test]
fn p4_17_the_hash_is_final_and_does_not_depend_on_the_order() {
    let work = tempfile::tempdir().unwrap();
    let one = write(&work.path().join("a"), Some(CONFIG));
    let list = files();
    let copies: Vec<CopyFile<'_>> = list.iter().rev().map(|(path, bytes)| CopyFile { path, bytes }).collect();
    let two = run_copy::write_copy(&work.path().join("b"), &copies, Some(CONFIG)).unwrap();
    assert_eq!(one, two);
}

/// 4.10: the files of the other inventories are the files below `<inventories_dir>/` that are not
/// below `<inventories_dir>/<inventory>/`. A file in a subfolder of the inventory stays. A file
/// directly in `<inventories_dir>` is a file of no inventory.
#[test]
fn p4_10_the_files_of_the_other_inventories_come_from_the_layout() {
    let dir = rel("inventories");
    let production = pupitre_core::folder::model::InventoryName::parse("production").unwrap();
    let other = |path: &str| run_copy::is_other_inventory(&dir, &production, path);
    assert!(!other("inventories/production/hosts.yml"));
    assert!(!other("inventories/production/sub/deep/hosts.yml"));
    assert!(!other("inventories/production/group_vars/all.yml"));
    assert!(other("inventories/staging/hosts.yml"));
    assert!(other("inventories/production-2/hosts.yml"), "a name that starts with the same text is another inventory");
    assert!(other("inventories/notes.txt"));
    assert!(!other("playbooks/site.yml"));
    assert!(!other("roles/inventories/tasks/main.yml"));
    assert!(!other("ansible.cfg"));
}

/// 4.10: a run copy holds the files of its inventory and no file of another inventory.
#[test]
fn p4_10_select_drops_the_files_of_the_other_inventories() {
    use pupitre_store::types::StoredFile;
    let mk = |path: &str| {
        let bytes = path.as_bytes().to_vec();
        StoredFile { path: rel(path), etag: pupitre_core::etag::Etag::of(&bytes), bytes, version: 1 }
    };
    let all = vec![
        mk("inventories/production/group_vars/all.yml"),
        mk("inventories/production/hosts.yml"),
        mk("inventories/staging/hosts.yml"),
        mk("playbooks/site.yml"),
        mk("roles/app/tasks/main.yml"),
    ];
    let chosen: Vec<String> =
        run_copy::select(&record(), &all).into_iter().map(|f| f.path.as_str().to_string()).collect();
    assert_eq!(
        chosen,
        [
            "inventories/production/group_vars/all.yml",
            "inventories/production/hosts.yml",
            "playbooks/site.yml",
            "roles/app/tasks/main.yml",
        ]
    );
}

fn volume(root: &Path) -> AnyFileStore {
    let rp = |text: &str| RelPath::parse(text, 12).unwrap();
    let volume = root.join("volume");
    for folder in [volume.clone(), volume.join("inventories"), volume.join("playbooks")] {
        fs::create_dir_all(folder).unwrap();
    }
    let settings = VolumeSettings {
        path: volume,
        sqlite_path: root.join("state.sqlite"),
        layout: Layout {
            inventories_dir: rp("inventories"),
            playbooks_dir: rp("playbooks"),
            excluded_dirs: vec![rp("scratch")],
        },
        limits: FolderLimits {
            max_volume_files: 100,
            max_volume_bytes: 1 << 20,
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
    AnyFileStore::Volume(VolumeFileStore::open(&settings).unwrap())
}

/// 4.10: `write_run_copy` reads the store and gives the run hash of the copy. A file of an
/// excluded folder, a file of another inventory and the `ansible.cfg` of the folder are not in it.
#[tokio::test(flavor = "multi_thread")]
async fn p4_10_write_run_copy_reads_the_store() {
    let work = tempfile::tempdir().unwrap();
    let store = volume(work.path());
    for (path, bytes) in [
        ("playbooks/site.yml", SITE),
        ("inventories/production/hosts.yml", HOSTS),
        ("inventories/staging/hosts.yml", HOSTS),
        ("roles/app/tasks/main.yml", ROLE),
        ("scratch/notes.txt", b"private notes\n".as_slice()),
        ("ansible.cfg", b"[defaults]\nforks = 3\n".as_slice()),
    ] {
        // The volume is a folder: the test writes the files as an editor would.
        let target = work.path().join("volume").join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, bytes).unwrap();
    }
    let run = work.path().join("run");
    let hash = pupitre_runner::write_run_copy(&store, &record(), &run).await.unwrap();
    let copy = run.join("copy");
    assert!(copy.join("playbooks/site.yml").is_file());
    assert!(copy.join("inventories/production/hosts.yml").is_file());
    assert!(copy.join("roles/app/tasks/main.yml").is_file());
    assert!(!copy.join("inventories/staging").exists());
    assert!(!copy.join("scratch").exists());
    assert!(!copy.join("ansible.cfg").exists());
    // The hash is the hash of the manifest on disk.
    let manifest = fs::read(run.join(MANIFEST_FILE)).unwrap();
    let digest = pupitre_core::etag::sha256_hex(&manifest);
    assert_eq!(hash.as_str(), format!("sha256:{digest}"));
    run_copy::remove_run_folder(&run).unwrap();
}
