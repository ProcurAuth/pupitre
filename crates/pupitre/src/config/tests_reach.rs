// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of C6 with the fixed paths of the sandbox (6.16) and of its start check after `realpath` (6.15, 4.20).

use std::path::{Path, PathBuf};

use super::reach::{C6, FileItem, ListItem, PathItem, c6_errors, check, named_hosts, resolve};
use super::tests::*;
use super::*;

fn first(key: &'static str, value: &str) -> PathItem {
    PathItem { key, display: key.to_string(), shown: value.to_string(), value: value.to_string(), line: None }
}

fn file(what: &str, value: &str, secret: bool) -> FileItem {
    FileItem { what: what.to_string(), shown: value.to_string(), value: value.to_string(), secret }
}

fn fixed() -> Vec<String> {
    pupitre_runner::child::sandbox::fixed_paths().into_iter().map(str::to_string).collect()
}

fn text(errors: &[ConfigError]) -> String {
    messages(errors)
}

/// 6.16, C6: the four paths, the configuration file and the `_file` path of a secret MUST NOT overlap a fixed
/// path of the sandbox. A public file, for example a CA file, stays allowed in `/etc/ssl`.
#[test]
fn p6_16_c6_a_path_must_not_overlap_a_fixed_path_of_the_sandbox() {
    let input = C6 {
        first: vec![
            first("storage.sqlite.path", "/usr/local/var/pupitre/state.db"),
            first("runner.work_dir", "/dev/shm/work"),
            first("storage.volume.path", "/srv/ansible"),
        ],
        lists: Vec::new(),
        files: vec![
            file("the configuration file", "/usr/local/etc/pupitre/pupitre.hcl", false),
            file("`storage.secret_key`", "/etc/ssl/private/key", true),
            file("`telemetry.ca_file`", "/etc/ssl/certs/ca.pem", false),
            file("`storage.postgres.password`", "/run/secrets/pg", true),
        ],
        named: Vec::new(),
        fixed: fixed(),
    };
    let all = text(&c6_errors(&input));
    assert!(
        all.contains("storage.sqlite.path: expected a path that does not overlap the fixed path \"/usr\" of the sandbox (4.20), found \"/usr/local/var/pupitre/state.db\" (inside \"/usr\")"),
        "{all}"
    );
    assert!(
        all.contains("runner.work_dir: expected a path that does not overlap the fixed path \"/dev/shm\""),
        "{all}"
    );
    assert!(all.contains("the configuration file") && all.contains("fixed path \"/usr\""), "{all}");
    assert!(
        all.contains(
            "storage.secret_key: expected the path of `storage.secret_key` not to overlap the fixed path \"/etc/ssl\""
        ),
        "{all}"
    );
    // The public CA file and the secret that is outside every fixed path are allowed.
    assert!(!all.contains("telemetry.ca_file"), "{all}");
    assert!(!all.contains("storage.postgres.password"), "{all}");
    assert!(!all.contains("/srv/ansible"), "{all}");
    // A path that holds a fixed path overlaps it too.
    let holder = C6 {
        first: vec![first("runner.work_dir", "/")],
        lists: Vec::new(),
        files: Vec::new(),
        named: Vec::new(),
        fixed: fixed(),
    };
    assert!(text(&c6_errors(&holder)).contains("which holds"));
    // An instance with no runner has no fixed path: the same paths pass.
    let no_runner = C6 { fixed: Vec::new(), ..input };
    assert_eq!(text(&c6_errors(&no_runner)), "");
}

/// The stage 3 reads the same rule from a file: a work folder in `/dev/shm`.
#[test]
fn p6_16_c6_stage_3_refuses_a_work_folder_below_a_fixed_path() {
    let f = Fixture::new();
    let base = f.reference(StorageProfile::Volume);
    let t = set(&base, "storage.sqlite", "path", "\"/usr/local/var/pupitre/state.db\"");
    let all = match f.load_text(&t) {
        Ok(_) => panic!("loads"),
        Err(e) => messages(&e),
    };
    assert!(
        all.contains("storage.sqlite.path: expected a path that does not overlap the fixed path \"/usr\""),
        "{all}"
    );
    let t = set(&base, "runner", "work_dir", "\"/dev/shm/pupitre\"");
    let all = match f.load_text(&t) {
        Ok(_) => panic!("loads"),
        Err(e) => messages(&e),
    };
    assert!(
        all.contains("runner.work_dir: expected a path that does not overlap the fixed path \"/dev/shm\""),
        "{all}"
    );
}

fn list(key: &'static str, items: &[&str]) -> ListItem {
    ListItem { key, items: items.iter().map(|i| (i.to_string(), i.to_string())).collect(), line: None }
}

#[test]
fn p6_16_c6_lists_and_files_keep_the_rules_of_stage_3() {
    let input = C6 {
        first: vec![first("runner.work_dir", "/srv/work")],
        lists: vec![
            list("runner.collections_paths", &["/srv/work/collections"]),
            list("runner.sandbox_read_paths", &["/etc"]),
        ],
        files: vec![file("the configuration file", "/opt/venv/pupitre.hcl", false)],
        named: Vec::new(),
        fixed: Vec::new(),
    };
    let all = text(&c6_errors(&input));
    assert!(all.contains("runner.collections_paths: expected a path that does not overlap runner.work_dir"), "{all}");
    assert!(all.contains("runner.sandbox_read_paths: expected a path other than"), "{all}");
    let c = C6 { lists: vec![list("runner.sandbox_read_paths", &["/opt/venv"])], ..input };
    assert!(text(&c6_errors(&c)).contains("does not overlap the configuration file"));
}

fn loaded_in(f: &Fixture, text: &str) -> LoadedConfig {
    f.load_text(text).unwrap_or_else(|e| panic!("{}", messages(&e)))
}

/// 6.15: a symbolic link in a path of C6 leads to another path of C6. Stage 3 reads the text and passes. The
/// start check resolves the link, finds the overlap and names the key, the path and the other path.
#[test]
fn p6_15_a4_a_symbolic_link_cannot_hide_an_overlap() {
    let f = Fixture::new();
    let root = f.dir.path().canonicalize().unwrap();
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let link = root.join("collections");
    std::os::unix::fs::symlink(&work, &link).unwrap();
    let base = set(&f.reference(StorageProfile::Volume), "runner", "work_dir", &format!("\"{}\"", work.display()));
    // The file of the test has no overlap in the text of the file.
    let t = set(&base, "runner", "collections_paths", &format!("[\"{}\"]", link.display()));
    let loaded = loaded_in(&f, &t);
    let errors = check(&loaded, &[]).unwrap_err();
    let all = messages(&errors);
    assert!(
        all.contains(&format!(
            "runner.collections_paths: expected a path that does not overlap runner.work_dir, found \"{}\" (resolved to \"{}\") (equal to \"{}\")",
            link.display(),
            work.display(),
            work.display()
        )),
        "{all}"
    );
    // A link in `runner.sandbox_read_paths` that leads to `/etc` is a protected path.
    let etc = root.join("etc-link");
    std::os::unix::fs::symlink("/etc", &etc).unwrap();
    let t = set(&base, "runner", "sandbox_read_paths", &format!("[\"{}\"]", etc.display()));
    let all = messages(&check(&loaded_in(&f, &t), &[]).unwrap_err());
    assert!(
        all.contains("runner.sandbox_read_paths: expected a path other than") && all.contains("resolved to \"/etc\""),
        "{all}"
    );
    // With no link the same file passes.
    check(&loaded_in(&f, &base), &[]).unwrap();
}

/// 6.15, 6.16: in the profile `postgres`, the seed folder takes the place of the volume folder. A link from the seed
/// folder to a folder below the work folder is an overlap after `realpath`.
#[test]
fn p6_15_a_symbolic_link_cannot_hide_an_overlap_with_the_seed_path() {
    let f = Fixture::new();
    let root = f.dir.path().canonicalize().unwrap();
    let work = root.join("work");
    std::fs::create_dir_all(work.join("seed")).unwrap();
    let link = root.join("seed-link");
    std::os::unix::fs::symlink(work.join("seed"), &link).unwrap();
    let base = set(&f.reference(StorageProfile::Postgres), "runner", "work_dir", &format!("\"{}\"", work.display()));
    let t = set(&base, "storage.postgres", "seed_path", &format!("\"{}\"", link.display()));
    let all = messages(&check(&loaded_in(&f, &t), &[]).unwrap_err());
    assert!(
        all.contains(&format!(
            "runner.work_dir: expected a path that does not overlap storage.postgres.seed_path, found \"{}\" (which holds \"{}\" of storage.postgres.seed_path)",
            work.display(),
            work.join("seed").display()
        )),
        "{all}"
    );
    // A seed folder apart from the work folder passes.
    let apart = root.join("apart");
    check(&loaded_in(&f, &set(&base, "storage.postgres", "seed_path", &format!("\"{}\"", apart.display()))), &[])
        .unwrap();
}

/// 6.15, 6.16: a symbolic link cannot hide a secret file inside the seed folder. The seed folder is a link to the
/// folder that holds the secret. The start check resolves both paths, also with `runner.enabled = false`.
#[test]
fn p6_15_a_symbolic_link_cannot_hide_a_file_value_inside_the_seed_folder() {
    let f = Fixture::new();
    let root = f.dir.path().canonicalize().unwrap();
    let base = f.reference(StorageProfile::Postgres);
    let real = root.join("real");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::rename(root.join("store-key"), real.join("store-key")).unwrap();
    let base =
        base.replace(&root.join("store-key").display().to_string(), &real.join("store-key").display().to_string());
    let link = root.join("seed-link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let t = set(&base, "storage.postgres", "seed_path", &format!("\"{}\"", link.display()));
    // Stage 3 reads the text and passes: the secret is outside the link.
    let loaded = loaded_in(&f, &t);
    for runner in [true, false] {
        let mut loaded = loaded.clone();
        if !runner {
            loaded.config.runner = RunnerConfig::Disabled;
        }
        let all = messages(&check(&loaded, &[]).unwrap_err());
        assert!(
            all.contains(&format!(
                "storage.secret_key: expected the path of `storage.secret_key` not to be equal to or inside storage.postgres.seed_path, found \"{}\" (inside \"{}\")",
                real.join("store-key").display(),
                real.display()
            )),
            "{all}"
        );
    }
}

/// 6.15, 6.16: in the profile `volume`, a symbolic link in a parent of `storage.volume.path` cannot hide the SQLite
/// file inside the volume. The start check resolves both paths, also with `runner.enabled = false`.
#[test]
fn p6_15_a5_a_symbolic_link_cannot_hide_the_sqlite_file_inside_the_volume() {
    let f = Fixture::new();
    let root = f.dir.path().canonicalize().unwrap();
    let base = f.reference(StorageProfile::Volume);
    std::fs::create_dir_all(root.join("vol/db")).unwrap();
    std::os::unix::fs::symlink(&root, root.join("pl")).unwrap();
    let t = set(&base, "storage.volume", "path", &format!("\"{}/pl/vol\"", root.display()));
    let t = set(&t, "storage.sqlite", "path", &format!("\"{}/vol/db/state.db\"", root.display()));
    // Stage 3 reads the text and passes: the two texts differ.
    let loaded = loaded_in(&f, &t);
    for runner in [true, false] {
        let mut loaded = loaded.clone();
        if !runner {
            loaded.config.runner = RunnerConfig::Disabled;
        }
        let all = messages(&check(&loaded, &[]).unwrap_err());
        assert!(
            all.contains(&format!(
                "storage.sqlite.path: expected a path that does not overlap storage.volume.path, found \"{0}/vol/db/state.db\" (inside \"{0}/vol\" of storage.volume.path)",
                root.display()
            )),
            "{all}"
        );
    }
}

/// 6.15: a `_file` path of a secret in a fake `/etc/ssl`, an SQLite path below a fake `/usr`, also through
/// a link. A public `_file` stays allowed. The fixed paths are a parameter, so the test makes its own.
#[test]
fn p6_15_a3_the_start_check_keeps_the_secrets_and_the_stores_out_of_the_fixed_paths() {
    let f = Fixture::new();
    let root = f.dir.path().canonicalize().unwrap();
    let fake_usr = root.join("fake-usr");
    let fake_ssl = root.join("fake-etc/ssl");
    std::fs::create_dir_all(fake_usr.join("local/var")).unwrap();
    std::fs::create_dir_all(fake_ssl.join("private")).unwrap();
    // The key of the store in the fake `/etc/ssl`, the SQLite file below the fake `/usr`.
    let key_file = fake_ssl.join("private/store-key");
    std::fs::write(&key_file, STORE_KEY).unwrap();
    let base = f
        .reference(StorageProfile::Volume)
        .replace(&f.dir.path().join("store-key").display().to_string(), &key_file.display().to_string());
    let t = set(&base, "storage.sqlite", "path", &format!("\"{}/local/var/state.db\"", fake_usr.display()));
    let loaded = loaded_in(&f, &t);
    let fixed = [fake_usr.clone(), fake_ssl.clone()];
    let all = messages(&check(&loaded, &fixed).unwrap_err());
    assert!(
        all.contains(&format!(
            "storage.sqlite.path: expected a path that does not overlap the fixed path \"{}\" of the sandbox (4.20), found \"{}/local/var/state.db\" (inside \"{}\")",
            fake_usr.display(),
            fake_usr.display(),
            fake_usr.display()
        )),
        "{all}"
    );
    assert!(
        all.contains("storage.secret_key: expected the path of `storage.secret_key` not to overlap the fixed path"),
        "{all}"
    );
    // A link to the fake `/usr` gives the same error, with the resolved path.
    let link = root.join("link-usr");
    std::os::unix::fs::symlink(&fake_usr, &link).unwrap();
    let t = set(&base, "storage.sqlite", "path", &format!("\"{}/local/var/state.db\"", link.display()));
    let all = messages(&check(&loaded_in(&f, &t), &fixed).unwrap_err());
    assert!(
        all.contains("storage.sqlite.path")
            && all.contains(&format!("resolved to \"{}/local/var/state.db\"", fake_usr.display())),
        "{all}"
    );
    // With the real fixed paths the same files pass: the fake folders are not `/usr`.
    let real: Vec<PathBuf> = pupitre_runner::child::sandbox::fixed_paths().into_iter().map(PathBuf::from).collect();
    check(&loaded_in(&f, &t), &real).unwrap();
}

/// A path that does not exist resolves to the longest part that exists, and the rest follows (6.15).
#[test]
fn p6_15_a4_a_missing_path_resolves_as_far_as_it_exists() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("real")).unwrap();
    std::os::unix::fs::symlink(root.join("real"), root.join("link")).unwrap();
    assert_eq!(resolve(&root.join("link/a/b")), root.join("real/a/b"));
    assert_eq!(resolve(&root.join("link")), root.join("real"));
    assert_eq!(resolve(&root.join("nothing/a")), root.join("nothing/a"));
    assert_eq!(resolve(Path::new("/")), Path::new("/"));
}

/// 6.15: the host of `storage.postgres.host` is a name or an IP address. Only a name needs the name lookup.
#[test]
fn p6_15_only_a_host_by_name_is_a_host_to_resolve() {
    let f = Fixture::new();
    let pg = f.reference(StorageProfile::Postgres);
    let loaded =
        f.load_text(&set(&pg, "storage.postgres", "host", "\"db-01\"")).unwrap_or_else(|e| panic!("{}", messages(&e)));
    assert!(named_hosts(&loaded.config).contains(&("storage.postgres.host", "db-01".to_string())));
    let loaded = f
        .load_text(&set(&pg, "storage.postgres", "host", "\"192.0.2.7\""))
        .unwrap_or_else(|e| panic!("{}", messages(&e)));
    assert!(named_hosts(&loaded.config).iter().all(|(key, _)| *key != "storage.postgres.host"));
}

/// 6.15, 6.16: a symbolic link cannot hide a path that a key names inside the data folder. Stage 3 reads the text and
/// passes. The start check resolves the link and names the key, the path and the data folder. This holds for each
/// key of the table that names a file or a program, in both profiles.
#[test]
fn p6_15_a_symbolic_link_cannot_hide_a_named_file_inside_the_data_folder() {
    let named = [("runner", "known_hosts_file"), ("runner", "ansible_playbook"), ("runner", "ansible_python")];
    for (profile, block, key) in [
        (StorageProfile::Volume, "storage.volume", "path"),
        (StorageProfile::Postgres, "storage.postgres", "seed_path"),
    ] {
        for (named_block, named_key) in named {
            let f = Fixture::new();
            let root = f.dir.path().canonicalize().unwrap();
            let real = root.join("real");
            std::fs::create_dir_all(&real).unwrap();
            let link = root.join("data-link");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            let inside = real.join(named_key);
            let t = set(&f.reference(profile), block, key, &format!("\"{}\"", link.display()));
            let t = set(&t, named_block, named_key, &format!("\"{}\"", inside.display()));
            let loaded = loaded_in(&f, &t);
            let all = messages(&check(&loaded, &[]).unwrap_err());
            assert!(
                all.contains(&format!(
                    "{named_block}.{named_key}: expected the path of `{named_block}.{named_key}` not to be equal to or inside {block}.{key}, found \"{}\" (inside \"{}\")",
                    inside.display(),
                    real.display()
                )),
                "{all}"
            );
        }
    }
}

/// 6.15: the CA files are named files too. The configuration keeps their bytes, and the start check reads their paths
/// from the effective configuration.
#[test]
fn p6_15_a_symbolic_link_cannot_hide_a_ca_file_inside_the_seed_folder() {
    let f = Fixture::new();
    let root = f.dir.path().canonicalize().unwrap();
    let real = root.join("real");
    std::fs::create_dir_all(&real).unwrap();
    let mut t = f.with_telemetry(&f.reference(StorageProfile::Postgres));
    for name in ["pg-ca.crt", "pdp-ca.pem", "otel-ca.pem"] {
        std::fs::rename(root.join(name), real.join(name)).unwrap();
        t = t.replace(&root.join(name).display().to_string(), &real.join(name).display().to_string());
    }
    let link = root.join("seed-link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let t = set(&t, "storage.postgres", "seed_path", &format!("\"{}\"", link.display()));
    let all = messages(&check(&loaded_in(&f, &t), &[]).unwrap_err());
    for key in ["storage.postgres.ca_file", "access.pdp.ca_file", "telemetry.ca_file"] {
        assert!(
            all.contains(&format!(
                "{key}: expected the path of `{key}` not to be equal to or inside storage.postgres.seed_path"
            )),
            "{key}: {all}"
        );
    }
}

/// 6.16: the errors of C6 write a path with the escapes of 6.22, and the configuration file has the key `config file`.
#[test]
fn p6_16_c6_the_messages_escape_a_path_and_name_the_key_of_the_configuration_file() {
    let input = C6 {
        first: vec![first("storage.volume.path", "/srv/data")],
        lists: Vec::new(),
        files: vec![file("the configuration file", "/srv/data/a\u{1b}[31m\u{202e}pupitre.hcl", false)],
        named: vec![file("`runner.known_hosts_file`", "/srv/data/k\u{2028}h", false)],
        fixed: Vec::new(),
    };
    let all = text(&c6_errors(&input));
    assert!(all.contains("config file: expected the path of the configuration file not to be equal to or inside storage.volume.path, found \"/srv/data/a\\u001b[31m\\u202epupitre.hcl\""), "{all}");
    assert!(all.contains("runner.known_hosts_file: expected the path of `runner.known_hosts_file`"), "{all}");
    assert!(all.contains("found \"/srv/data/k\\u2028h\""), "{all}");
    assert!(!all.chars().any(|c| c == '\u{1b}' || c == '\u{202e}' || c == '\u{2028}'), "{all:?}");
    // The fixed path rule names the key of the configuration file too.
    let input = C6 {
        first: Vec::new(),
        lists: Vec::new(),
        files: vec![file("the configuration file", "/usr/local/etc/pupitre.hcl", false)],
        named: Vec::new(),
        fixed: fixed(),
    };
    assert!(
        text(&c6_errors(&input))
            .contains("config file: expected the path of the configuration file not to overlap the fixed path")
    );
}
