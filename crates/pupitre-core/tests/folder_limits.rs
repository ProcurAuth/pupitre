// SPDX-License-Identifier: MIT OR Apache-2.0
//! The limits of the folder (2.30). Large folders come from a seeded generator and not from files
//! (8.12).

mod folder_support;

use folder_support::{Rng, add, layout, limits, map, texts};
use pupitre_core::folder::model::{FileMap, FolderError, FolderLimits};
use pupitre_core::folder::{self};

fn over(result: Result<folder::FolderModel, FolderError>) -> (&'static str, u64, u64) {
    match result {
        Err(FolderError::OverLimit { limit, max, found }) => (limit, max, found),
        Ok(_) => panic!("the folder is inside the limits"),
    }
}

/// A map of `count` small files in a seeded order of names.
fn many_files(count: usize, seed: u64) -> FileMap {
    let mut rng = Rng::new(seed);
    let mut files = FileMap::new(layout());
    let mut n = 0usize;
    while files.len() < count {
        let path = format!("data/d{}/f{}.txt", rng.below(50), rng.below(1_000_000));
        add(&mut files, &path, format!("{n}\n").as_bytes());
        n += 1;
    }
    files
}

#[test]
fn p2_30_the_files_of_a_volume_have_a_limit_and_the_model_keeps_no_file_above_it() {
    let files = many_files(1000, 7);
    let mut small = limits();
    small.max_volume_files = 1000;
    assert!(folder::read(&files, &small).is_ok());
    small.max_volume_files = 999;
    assert_eq!(over(folder::read(&files, &small)), ("limits.max_volume_files", 999, 1000));
}

#[test]
fn p2_30_a_folder_of_the_default_size_is_read_in_one_call() {
    // 20,000 files is the default limit of 6.14.
    let files = many_files(20_000, 11);
    let model = folder::read(&files, &limits()).unwrap();
    assert!(model.refused.is_empty());
    let mut more = many_files(20_001, 11);
    add(&mut more, "extra/a.txt", b"x\n");
    assert_eq!(over(folder::read(&more, &limits())).0, "limits.max_volume_files");
}

#[test]
fn p2_30_a_file_of_an_excluded_folder_is_not_counted() {
    let mut files = many_files(10, 3);
    for n in 0..5 {
        add(&mut files, &format!("secrets/s{n}.txt"), b"x\n");
    }
    let mut small = limits();
    small.max_volume_files = 10;
    assert!(folder::read(&files, &small).is_ok());
}

#[test]
fn p2_30_the_bytes_of_all_current_files_have_a_limit() {
    let files = map(&[("a.txt", &[b'a'; 600]), ("b.txt", &[b'b'; 600])]);
    let mut small = limits();
    small.max_volume_bytes = 1200;
    assert!(folder::read(&files, &small).is_ok());
    small.max_volume_bytes = 1199;
    assert_eq!(over(folder::read(&files, &small)), ("limits.max_volume_bytes", 1199, 1200));
}

#[test]
fn p2_30_the_bytes_of_one_file_have_a_limit_and_the_file_is_refused() {
    let mut small = limits();
    small.max_file_bytes = 100;
    let files = map(&[("a.txt", &[b'a'; 100]), ("b.txt", &[b'b'; 101])]);
    let model = folder::read(&files, &small).unwrap();
    assert_eq!(model.refused.len(), 1);
    assert_eq!(model.refused[0].path, "b.txt");
    assert_eq!(model.refused[0].problems[0].rule, "F3");
}

#[test]
fn p2_30_the_depth_of_a_path_has_a_limit_and_the_file_is_refused() {
    let mut small = limits();
    small.max_file_depth = 2;
    let files = map(&[("a/b.txt", b"x\n"), ("a/b/c.txt", b"x\n")]);
    let model = folder::read(&files, &small).unwrap();
    assert_eq!(model.refused.len(), 1);
    assert_eq!(model.refused[0].path, "a/b/c.txt");
    assert_eq!(model.refused[0].problems[0].rule, "F4");
}

#[test]
fn p2_30_the_depth_of_a_yaml_file_has_a_limit() {
    let text = "a: [[1]]\n";
    let files = texts(&[("inventories/p/group_vars/web.yml", text)]);
    let mut small = limits();
    small.max_yaml_depth = 3;
    assert!(folder::read(&files, &small).unwrap().refused.is_empty());
    small.max_yaml_depth = 2;
    let model = folder::read(&files, &small).unwrap();
    assert_eq!(model.refused.len(), 1);
    assert!(model.refused[0].problems[0].title.contains("depth"));
    assert!(model.refused[0].problems[0].title.contains("(2)"), "{}", model.refused[0].problems[0].title);
}

#[test]
fn p2_30_the_inventories_have_a_limit() {
    let mut files = FileMap::new(layout());
    for n in 0..5 {
        add(&mut files, &format!("inventories/i{n}/hosts.yml"), b"all:\n  hosts: {}\n");
    }
    let mut small = limits();
    small.max_inventories = 5;
    assert_eq!(folder::read(&files, &small).unwrap().inventories.len(), 5);
    small.max_inventories = 4;
    assert_eq!(over(folder::read(&files, &small)), ("limits.max_inventories", 4, 5));
}

#[test]
fn p2_30_an_inventory_folder_with_files_and_no_hosts_file_counts_as_an_inventory() {
    let mut files = FileMap::new(layout());
    add(&mut files, "inventories/a/group_vars/all.yml", b"x: 1\n");
    add(&mut files, "inventories/b/hosts.yml", b"all:\n  hosts: {}\n");
    let mut small = limits();
    small.max_inventories = 1;
    assert_eq!(over(folder::read(&files, &small)).2, 2);
}

fn hosts_yaml(count: usize, seed: u64) -> String {
    let mut rng = Rng::new(seed);
    let mut text = String::from("all:\n  hosts:\n");
    for n in 0..count {
        text.push_str(&format!("    h{n}-{}:\n", rng.below(1000)));
    }
    text
}

fn hosts_ini(count: usize, seed: u64) -> String {
    let mut rng = Rng::new(seed);
    let mut text = String::from("[web]\n");
    for n in 0..count {
        text.push_str(&format!("h{n}-{}\n", rng.below(1000)));
    }
    text
}

#[test]
fn p2_30_the_hosts_of_one_inventory_have_a_limit_in_each_format() {
    for text in [hosts_yaml(1000, 5), hosts_ini(1000, 5)] {
        let name = if text.starts_with("all:") { "hosts.yml" } else { "hosts.ini" };
        let files = texts(&[(&format!("inventories/p/{name}"), &text)]);
        let model = folder::read(&files, &limits()).unwrap();
        assert_eq!(model.inventories[0].hosts.len(), 1000);
    }
    for text in [hosts_yaml(1001, 5), hosts_ini(1001, 5)] {
        let name = if text.starts_with("all:") { "hosts.yml" } else { "hosts.ini" };
        let files = texts(&[(&format!("inventories/p/{name}"), &text)]);
        assert_eq!(over(folder::read(&files, &limits())), ("limits.max_hosts_per_inventory", 1000, 1001));
    }
}

#[test]
fn p2_30_the_playbooks_have_a_limit() {
    let mut files = FileMap::new(layout());
    for n in 0..256 {
        add(&mut files, &format!("playbooks/p{n}.yml"), b"- hosts: all\n");
    }
    assert_eq!(folder::read(&files, &limits()).unwrap().playbooks.len(), 256);
    add(&mut files, "playbooks/extra.yml", b"- hosts: all\n");
    assert_eq!(over(folder::read(&files, &limits())), ("limits.max_playbooks", 256, 257));
}

#[test]
fn p2_30_the_error_names_the_key_the_limit_and_the_count() {
    let error = FolderError::OverLimit { limit: "limits.max_volume_files", max: 5, found: 6 };
    assert_eq!(error.to_string(), "limits.max_volume_files: expected at most 5, found 6");
}

#[test]
fn p2_30_a_limit_is_used_as_it_is_and_never_changed() {
    // The reader takes the limits from the caller. It has no default and no clamp: a limit of 1 works.
    let tiny = FolderLimits {
        max_volume_files: 1,
        max_volume_bytes: 1,
        max_file_bytes: 1,
        max_file_depth: 1,
        max_inventories: 1,
        max_hosts_per_inventory: 1,
        max_playbooks: 1,
        max_yaml_depth: 1,
    };
    let files = map(&[("a", b"x")]);
    let model = folder::read(&files, &tiny).unwrap();
    assert!(model.refused.is_empty());
    let files = map(&[("a", b"xy")]);
    assert_eq!(over(folder::read(&files, &tiny)).0, "limits.max_volume_bytes");
}
