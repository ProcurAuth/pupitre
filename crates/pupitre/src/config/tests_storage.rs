// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the keys of the block `storage` (6.10), of the contradictions C17 to C20 (6.16), of the lines of
//! `print-config` (6.22), of the read mode None (6.20) and of the rewrite of a 0.1.1 file (6.34).

use super::contradictions::c9_numbers;
use super::keys::DEFAULT_KEYS;
use super::tests::*;
use super::*;

const VOLUME: StorageProfile = StorageProfile::Volume;
const POSTGRES: StorageProfile = StorageProfile::Postgres;

fn errors_of(f: &Fixture, text: &str) -> String {
    match f.load_text(text) {
        Ok(_) => panic!("the text loads, an error was expected:\n{text}"),
        Err(e) => messages(&e),
    }
}

/// The text must give an error list that holds the line `needle` exactly: a line is `<key>: <message>`, with the
/// optional ` (line <n>)` at its end.
fn expect_line(f: &Fixture, text: &str, needle: &str) {
    let all = errors_of(f, text);
    let found = all.lines().any(|l| l == needle || l.strip_prefix(needle).is_some_and(|r| r.starts_with(" (line ")));
    assert!(found, "expected the line {needle:?} in\n{all}");
}

fn loaded(f: &Fixture, text: &str) -> LoadedConfig {
    f.load_text(text).unwrap_or_else(|e| panic!("{}", messages(&e)))
}

fn print(f: &Fixture, text: &str) -> String {
    render_print_config(&loaded(f, text))
}

/// The reference file of the profile `postgres` with `storage.read_only = true` and no `history_keep`.
fn read_only(text: &str) -> String {
    unset(&set(text, "storage", "read_only", "true"), "storage.volume", "history_keep")
}

// 6.10: the keys of the block `storage`.

#[test]
fn p6_10_no_key_of_the_block_storage_has_a_default() {
    for key in super::SCHEMA.keys.iter().filter(|k| k.path.starts_with("storage.")) {
        assert!(!DEFAULT_KEYS.contains(&key.path), "{} has a default", key.path);
        assert!(!key.description.contains("The default is"), "{}", key.path);
    }
}

#[test]
fn p6_10_a_key_of_the_block_storage_that_applies_is_necessary() {
    let f = Fixture::new();
    let vol = f.reference(VOLUME);
    expect_line(&f, &unset(&vol, "storage", "read_only"), "storage.read_only: missing attribute; expected a boolean");
    for (path, key, found) in [
        (
            "storage.sqlite",
            "max_bytes",
            "storage.sqlite.max_bytes: missing attribute; expected a size in bytes from 67108864 to 1099511627776",
        ),
        (
            "storage.volume",
            "rescan_interval",
            "storage.volume \"web\".rescan_interval: missing attribute; expected a duration from 1s to 1h",
        ),
    ] {
        expect_line(&f, &unset(&vol, path, key), found);
    }
    let pg = f.reference(POSTGRES);
    for (key, found) in [
        ("max_connections", "storage.postgres.max_connections: missing attribute; expected an integer from 2 to 64"),
        ("connect_timeout", "storage.postgres.connect_timeout: missing attribute; expected a duration from 1s to 1m"),
        (
            "statement_timeout",
            "storage.postgres.statement_timeout: missing attribute; expected a duration from 100ms to 1m",
        ),
        ("poll_interval", "storage.postgres.poll_interval: missing attribute; expected a duration from 1s to 5m"),
        ("tls_mode", "storage.postgres.tls_mode: missing attribute; expected \"verify-full\" or \"disable\""),
    ] {
        expect_line(&f, &unset(&pg, "storage.postgres", key), found);
    }
}

#[test]
fn p6_10_the_value_of_read_only_is_a_boolean() {
    let f = Fixture::new();
    let vol = f.reference(VOLUME);
    for bad in ["\"false\"", "0", "yes"] {
        let all = errors_of(&f, &set(&vol, "storage", "read_only", bad));
        assert!(all.contains("storage.read_only: expected"), "{bad}: {all}");
    }
    // No `_env` and no `_file`: the key has the form V only.
    for (block, key) in [("storage", "read_only"), ("storage.postgres", "seed_path")] {
        for form in ["_env", "_file"] {
            let reference = f.reference(if block == "storage" { VOLUME } else { POSTGRES });
            let all = errors_of(&f, &set(&reference, block, &format!("{key}{form}"), "\"X\""));
            assert!(all.contains(&format!("{block}.{key}: `{key}` accepts only a value in the file")), "{all}");
        }
    }
    let loaded_true = loaded(&f, &read_only(&vol));
    assert!(loaded_true.config.storage.read_only);
    assert!(!loaded(&f, &vol).config.storage.read_only);
}

#[test]
fn p6_10_the_range_of_history_keep_applies_with_read_only_false() {
    let f = Fixture::new();
    let vol = f.reference(VOLUME);
    for bad in ["0", "10001"] {
        let all = errors_of(&f, &set(&vol, "storage.volume", "history_keep", bad));
        assert!(all.contains("storage.volume \"web\".history_keep: expected an integer from 1 to 10000"), "{all}");
    }
    let l = loaded(&f, &set(&vol, "storage.volume", "history_keep", "10000"));
    assert_eq!(l.config.storage.volume.history_keep, Some(10_000));
}

// 6.16: C17, C18.

#[test]
fn p6_16_c17_a_read_only_store_takes_no_seed() {
    let f = Fixture::new();
    let pg = f.reference(POSTGRES);
    let with_seed = set(&pg, "storage.postgres", "seed_path", "\"/var/lib/pupitre/seed\"");
    let l = loaded(&f, &with_seed);
    let StorageBackend::Postgres(p) = &l.config.storage.backend else { panic!("not postgres") };
    assert_eq!(p.seed_path.as_deref(), Some(std::path::Path::new("/var/lib/pupitre/seed")));
    assert!(render_print_config(&l).contains("storage.postgres.seed_path = \"/var/lib/pupitre/seed\"  # file\n"));
    expect_line(
        &f,
        &read_only(&with_seed),
        "storage.postgres.seed_path: not permitted with storage.read_only = true (a read-only store takes no seed)",
    );
    // A read-only file without the key loads.
    assert!(f.load_text(&read_only(&pg)).is_ok());
}

#[test]
fn p6_16_c18_history_keep_follows_read_only() {
    let f = Fixture::new();
    for profile in [VOLUME, POSTGRES] {
        let base = f.reference(profile);
        expect_line(
            &f,
            &unset(&base, "storage.volume", "history_keep"),
            "storage.volume \"web\".history_keep: missing attribute; expected an integer from 1 to 10000, necessary with storage.read_only = false",
        );
        expect_line(
            &f,
            &set(&base, "storage", "read_only", "true"),
            "storage.volume \"web\".history_keep: not permitted with storage.read_only = true (a read-only store keeps no version)",
        );
        let ro = loaded(&f, &read_only(&base));
        assert_eq!(ro.config.storage.volume.history_keep, None);
        assert!(!render_print_config(&ro).contains("history_keep"));
        assert!(render_print_config(&ro).contains("storage.read_only = true  # file\n"));
        assert_eq!(loaded(&f, &base).config.storage.volume.history_keep, Some(100));
    }
}

// 6.16: C19, C20, and 6.10 (the rules of `server_name`).

#[test]
fn p6_16_c19_ca_file_and_server_name_follow_tls_mode() {
    let f = Fixture::new();
    let pg = f.reference(POSTGRES);
    expect_line(
        &f,
        &unset(&pg, "storage.postgres", "ca_file"),
        "storage.postgres.ca_file: missing attribute; expected an absolute path of 1 to 4096 bytes, necessary with storage.postgres.tls_mode = \"verify-full\"",
    );
    let disable = set(&pg, "storage.postgres", "tls_mode", "\"disable\"");
    expect_line(&f, &disable, "storage.postgres.ca_file: not permitted with storage.postgres.tls_mode = \"disable\"");
    expect_line(
        &f,
        &disable,
        "storage.postgres.server_name: not permitted with storage.postgres.tls_mode = \"disable\"",
    );
    // With `disable` and neither key, the file loads and the typed value is `Disable`.
    let plain = unset(&unset(&disable, "storage.postgres", "ca_file"), "storage.postgres", "server_name");
    let l = loaded(&f, &plain);
    let StorageBackend::Postgres(p) = &l.config.storage.backend else { panic!("not postgres") };
    assert_eq!(p.tls, PostgresTls::Disable);
    let shown = render_print_config(&l);
    assert!(shown.contains("storage.postgres.tls_mode = \"disable\"  # file\n"), "{shown}");
    assert!(!shown.contains("storage.postgres.server_name") && !shown.contains("storage.postgres.ca_file"), "{shown}");
    // The value of the mode is one of the two names.
    let all = errors_of(&f, &set(&pg, "storage.postgres", "tls_mode", "\"require\""));
    assert!(all.contains("storage.postgres.tls_mode: expected \"verify-full\" or \"disable\", found \"require\""));
}

#[test]
fn p6_16_c20_an_ip_address_needs_a_server_name() {
    let f = Fixture::new();
    let pg = f.reference(POSTGRES);
    let ip = set(&pg, "storage.postgres", "host", "\"192.0.2.10\"");
    // With the key, the file loads and the name is the key.
    let l = loaded(&f, &ip);
    let StorageBackend::Postgres(p) = &l.config.storage.backend else { panic!("not postgres") };
    assert!(matches!(&p.tls, PostgresTls::VerifyFull { server_name, .. } if server_name == "db-01.example.test"));
    expect_line(
        &f,
        &unset(&ip, "storage.postgres", "server_name"),
        "storage.postgres.server_name: missing attribute; expected a DNS name that the certificate holds, because the host of storage.postgres (\"192.0.2.10\") is an IP address",
    );
    // An IPv6 address is an IP address too.
    let v6 = unset(&set(&pg, "storage.postgres", "host", "\"2001:db8::10\""), "storage.postgres", "server_name");
    assert!(errors_of(&f, &v6).contains("because the host of storage.postgres (\"2001:db8::10\") is an IP address"));
    // With `disable`, an IP address needs no name.
    let plain = unset(
        &unset(&set(&ip, "storage.postgres", "tls_mode", "\"disable\""), "storage.postgres", "ca_file"),
        "storage.postgres",
        "server_name",
    );
    assert!(f.load_text(&plain).is_ok());
}

#[test]
fn p6_10_without_server_name_the_name_is_the_host_and_print_config_shows_it() {
    let f = Fixture::new();
    let pg = unset(&f.reference(POSTGRES), "storage.postgres", "server_name");
    let l = loaded(&f, &pg);
    let StorageBackend::Postgres(p) = &l.config.storage.backend else { panic!("not postgres") };
    assert!(matches!(&p.tls, PostgresTls::VerifyFull { server_name, .. } if server_name == "db-01.example.test"));
    let shown = render_print_config(&l);
    assert!(shown.contains("storage.postgres.server_name = \"db-01.example.test\" (derived)\n"), "{shown}");
    // The line stands where the key stands in the table: after `ca_file`, before `max_connections`.
    let at = |needle: &str| shown.find(needle).unwrap_or_else(|| panic!("no {needle} in\n{shown}"));
    assert!(at("storage.postgres.ca_file") < at("storage.postgres.server_name"));
    assert!(at("storage.postgres.server_name") < at("storage.postgres.max_connections"));
    // With the key, the line shows the file as source.
    let with = print(&f, &f.reference(POSTGRES));
    assert!(with.contains("storage.postgres.server_name = \"db-01.example.test\"  # file\n"), "{with}");
}

// 6.15 and 6.16: the path of the seed.

#[test]
fn p6_16_the_seed_path_is_a_canonical_absolute_path() {
    let f = Fixture::new();
    let pg = f.reference(POSTGRES);
    expect_line(
        &f,
        &set(&pg, "storage.postgres", "seed_path", "\"/opt/seed/\""),
        "storage.postgres.seed_path: expected a canonical absolute path with no `.` or `..` segment, no repeated `/` and no `/` at the end, found \"/opt/seed/\"",
    );
    for bad in ["\"seed\"", "\"/opt/../seed\"", "\"/opt//seed\"", "\"/opt/./seed\""] {
        let all = errors_of(&f, &set(&pg, "storage.postgres", "seed_path", bad));
        assert!(all.contains("storage.postgres.seed_path: expected"), "{bad}: {all}");
    }
    // The block `storage.postgres` with the block `storage.sqlite` is C3: the seed has no place in the profile `volume`.
    let vol = set(&f.reference(VOLUME), "storage.postgres", "seed_path", "\"/opt/seed\"");
    assert!(
        errors_of(&f, &vol).contains("storage: expected the block \"sqlite\" or the block \"postgres\", found both")
    );
}

#[test]
fn p6_16_c6_the_seed_path_takes_the_place_of_the_volume_path() {
    let f = Fixture::new();
    let pg = f.reference(POSTGRES);
    // Inside the work folder, and equal to it.
    expect_line(
        &f,
        &set(&pg, "storage.postgres", "seed_path", "\"/var/lib/pupitre/runner/seed\""),
        "runner.work_dir: expected a path that does not overlap storage.postgres.seed_path, found \"/var/lib/pupitre/runner\" (which holds \"/var/lib/pupitre/runner/seed\" of storage.postgres.seed_path)",
    );
    let all = errors_of(&f, &set(&pg, "storage.postgres", "seed_path", "\"/var/lib/pupitre/runner\""));
    assert!(all.contains("runner.work_dir: expected a path that does not overlap storage.postgres.seed_path"), "{all}");
    // Against a path of a list.
    let listed = set(
        &set(&pg, "storage.postgres", "seed_path", "\"/opt/ansible/seed\""),
        "runner",
        "collections_paths",
        "[\"/opt/ansible\"]",
    );
    let all = errors_of(&f, &listed);
    assert!(
        all.contains("runner.collections_paths: expected a path that does not overlap storage.postgres.seed_path"),
        "{all}"
    );
    // Against a fixed path of the sandbox.
    let fixed = errors_of(&f, &set(&pg, "storage.postgres", "seed_path", "\"/usr/share/seed\""));
    assert!(
        fixed.contains("storage.postgres.seed_path: expected a path that does not overlap the fixed path \"/usr\""),
        "{fixed}"
    );
    // A seed folder that is apart from the others loads.
    assert!(f.load_text(&set(&pg, "storage.postgres", "seed_path", "\"/srv/seed\"")).is_ok());
}

/// The text with the file `name` of the fixture moved into the folder `folder` of the fixture, and the key that names
/// the file changed to the new place. The function gives the text and the new path.
fn move_into(f: &Fixture, text: &str, folder: &str, name: &str) -> (String, String) {
    let from = f.dir.path().join(name);
    let to = f.dir.path().join(folder).join(name);
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::rename(&from, &to).unwrap();
    let old = from.display().to_string();
    assert!(text.contains(&old), "the text names {old}");
    (text.replace(&old, &to.display().to_string()), to.display().to_string())
}

/// 6.16 C6: the configuration file and each `_file` path are not equal to, and not inside, the seed folder. The seed
/// would copy the secret into the store.
#[test]
fn p6_16_c6_a_file_value_inside_the_seed_folder_stops_the_start() {
    // Each secret file, then the two public files, one at a time.
    for (name, key) in [
        ("store-key", "storage.secret_key"),
        ("pg-password", "storage.postgres.password"),
        ("pdp-token", "access.pdp.token"),
        ("pg-user", "storage.postgres.user"),
        ("edge-keys.pem", "access.identity.public_keys"),
    ] {
        let f = Fixture::new();
        let seed = format!("{}/seed", f.dir.path().display());
        let pg = set(&f.reference(POSTGRES), "storage.postgres", "seed_path", &format!("\"{seed}\""));
        let (text, path) = move_into(&f, &pg, "seed", name);
        let all = errors_of(&f, &text);
        let line = format!(
            "{key}: expected the path of `{key}` not to be equal to or inside storage.postgres.seed_path, found \"{path}\" (inside \"{seed}\")"
        );
        assert!(all.lines().any(|l| l == line), "expected {line}\nin\n{all}");
    }
    let f = Fixture::new();
    let root = f.dir.path().display().to_string();
    // The configuration file.
    let all = errors_of(&f, &set(&f.reference(POSTGRES), "storage.postgres", "seed_path", &format!("\"{root}\"")));
    assert!(
        all.lines().any(|l| l.contains(
            "expected the path of the configuration file not to be equal to or inside storage.postgres.seed_path"
        ) && l.contains(&format!("{root}/pupitre.hcl"))),
        "{all}"
    );
}

/// 6.16 C6: a folder whose name starts with the name of the seed folder is a sibling, not a part of it.
#[test]
fn p6_16_c6_a_sibling_folder_with_a_similar_name_is_no_part_of_the_seed_folder() {
    let f = Fixture::new();
    let root = f.dir.path().display().to_string();
    let pg = set(&f.reference(POSTGRES), "storage.postgres", "seed_path", &format!("\"{root}/seed\""));
    let (text, _) = move_into(&f, &pg, "seed2", "store-key");
    let (text, _) = move_into(&f, &text, "seed2", "pg-password");
    assert!(f.load_text(&text).is_ok(), "{}", f.load_text(&text).err().map(|e| messages(&e)).unwrap_or_default());
}

/// 6.16 C6: the same rule holds in the profile `volume` for `storage.volume.path`.
#[test]
fn p6_16_c6_a_file_value_inside_the_volume_folder_stops_the_start() {
    let f = Fixture::new();
    let vol = f.reference(VOLUME);
    let (text, path) = move_into(&f, &vol, "files", "store-key");
    let root = f.dir.path().display().to_string();
    let text = set(&text, "storage.volume", "path", &format!("\"{root}/files\""));
    let all = errors_of(&f, &text);
    assert!(
        all.contains(&format!("expected the path of `storage.secret_key` not to be equal to or inside storage.volume.path, found \"{path}\"")),
        "{all}"
    );
}

/// The keys of C6 that hold a path of a file or of a program, with the block and the name that `set` takes. The first
/// three name a CA file that the load reads, so the test moves the file. The last three name a path that the start
/// reads later, so the test writes the new path only.
const NAMED_FILES: [(&str, &str, &str, Option<&str>); 6] = [
    ("storage.postgres.ca_file", "storage.postgres", "ca_file", Some("pg-ca.crt")),
    ("access.pdp.ca_file", "access.pdp", "ca_file", Some("pdp-ca.pem")),
    ("telemetry.ca_file", "telemetry", "ca_file", Some("otel-ca.pem")),
    ("runner.known_hosts_file", "runner", "known_hosts_file", None),
    ("runner.ansible_playbook", "runner", "ansible_playbook", None),
    ("runner.ansible_python", "runner", "ansible_python", None),
];

/// The text with the path of one key of `NAMED_FILES` inside the folder `folder` of the fixture.
fn named_inside(f: &Fixture, text: &str, folder: &str, entry: &(&str, &str, &str, Option<&str>)) -> (String, String) {
    let (_, block, name, moved) = entry;
    match moved {
        Some(file) => move_into(f, text, folder, file),
        None => {
            let path = format!("{}/{folder}/{name}", f.dir.path().display());
            (set(text, block, name, &format!("\"{path}\"")), path)
        }
    }
}

/// 6.16 C6: a path that a key names and that the server or the runner reads or starts is not equal to, and not inside,
/// the seed folder. A CA file, the host keys and the two programs of Ansible are such paths.
#[test]
fn p6_16_c6_a_named_file_inside_the_seed_folder_stops_the_start() {
    for entry in &NAMED_FILES {
        let f = Fixture::new();
        let seed = format!("{}/seed", f.dir.path().display());
        let pg =
            set(&f.with_telemetry(&f.reference(POSTGRES)), "storage.postgres", "seed_path", &format!("\"{seed}\""));
        let (text, path) = named_inside(&f, &pg, "seed", entry);
        let key = entry.0;
        let all = errors_of(&f, &text);
        let line = format!(
            "{key}: expected the path of `{key}` not to be equal to or inside storage.postgres.seed_path, found \"{path}\" (inside \"{seed}\")"
        );
        assert!(all.lines().any(|l| l == line), "expected {line}\nin\n{all}");
    }
}

/// 6.16 C6: the same rule holds in the profile `volume` for `storage.volume.path`. The key of the volume is the
/// data folder there, and only the keys of the runner exist as named files.
#[test]
fn p6_16_c6_a_named_file_inside_the_volume_folder_stops_the_start() {
    for entry in NAMED_FILES.iter().filter(|e| e.3.is_none()) {
        let f = Fixture::new();
        let root = f.dir.path().display().to_string();
        let vol = set(&f.reference(VOLUME), "storage.volume", "path", &format!("\"{root}/files\""));
        let (text, path) = named_inside(&f, &vol, "files", entry);
        let key = entry.0;
        let all = errors_of(&f, &text);
        let line = format!(
            "{key}: expected the path of `{key}` not to be equal to or inside storage.volume.path, found \"{path}\" (inside \"{root}/files\")"
        );
        assert!(all.lines().any(|l| l == line), "expected {line}\nin\n{all}");
    }
}

/// 6.16 C6: a path that a key names, in a sibling folder of the data folder with a similar name, is no part of it. And
/// `runner.ansible_python` inside a path of `runner.sandbox_read_paths` is the use that the key has by design.
#[test]
fn p6_16_c6_a_named_file_next_to_the_data_folder_is_no_part_of_it() {
    let f = Fixture::new();
    let root = f.dir.path().display().to_string();
    let mut text = set(&f.reference(VOLUME), "storage.volume", "path", &format!("\"{root}/files\""));
    for entry in NAMED_FILES.iter().filter(|e| e.3.is_none()) {
        let (_, block, name, _) = entry;
        text = set(&text, block, name, &format!("\"{root}/files2/{name}\""));
    }
    let text = set(&text, "runner", "sandbox_read_paths", &format!("[\"{root}/files2\"]"));
    assert!(f.load_text(&text).is_ok(), "{}", f.load_text(&text).err().map(|e| messages(&e)).unwrap_or_default());
}

// 6.16 C9 with the new count.

#[test]
fn p6_16_c9_a_read_only_store_has_one_action_less() {
    assert_eq!(c9_numbers(true, true, false, 64), (8, 66));
    assert_eq!(c9_numbers(true, true, true, 64), (6, 66));
    assert_eq!(c9_numbers(true, false, false, 1), (8, 3));
    assert_eq!(c9_numbers(true, false, true, 1), (6, 3));
    assert_eq!(c9_numbers(false, false, false, 1), (4, 3));
    assert_eq!(c9_numbers(false, false, true, 1), (2, 3));
}

#[test]
fn p6_16_c9_the_questions_of_a_read_only_store_may_be_below_the_number_of_a_writable_store() {
    let f = Fixture::new();
    let small =
        set(&set(&f.reference(POSTGRES), "limits", "max_inventories", "1"), "access", "options_max_questions", "6");
    let all = errors_of(&f, &small);
    assert!(all.contains("access.options_max_questions: expected 8 or more"), "{all}");
    assert!(all.contains("storage.read_only = false"), "{all}");
    assert!(f.load_text(&read_only(&small)).is_ok());
    let below = set(&read_only(&small), "access", "options_max_questions", "5");
    let all = errors_of(&f, &below);
    assert!(all.contains("access.options_max_questions: expected 6 or more"), "{all}");
    assert!(all.contains("storage.read_only = true"), "{all}");
}

// 6.20: the read mode None, for `check-files` (6.33).

fn load_none(f: &Fixture, text: &str) -> Result<LoadedCheckFiles, Vec<ConfigError>> {
    let file = f.dir.path().join("pupitre.hcl");
    std::fs::write(&file, text).expect("configuration file");
    load_for_check_files(&file)
}

#[test]
fn p6_20_the_mode_none_reads_no_env_value_and_no_file_value() {
    let f = Fixture::new();
    // The secrets come from `_file` paths that do not exist and from a variable that is not set.
    let text = set(
        &set(&f.reference(POSTGRES), "storage.postgres", "password_file", "\"/nonexistent/password\""),
        "storage.postgres",
        "ca_file",
        "\"/nonexistent/ca.crt\"",
    );
    let text =
        set(&unset(&text, "storage.postgres", "user_file"), "storage.postgres", "user_env", "\"NOT_SET_VARIABLE\"");
    let l = load_none(&f, &text).unwrap_or_else(|e| panic!("{}", messages(&e)));
    let shown = render_entries_of(&l.effective);
    assert!(shown.contains("storage.postgres.password = <not read>  # file:/nonexistent/password\n"), "{shown}");
    assert!(shown.contains("storage.postgres.user = <not read>  # env:NOT_SET_VARIABLE\n"), "{shown}");
    // The mode All stops on the same file.
    assert!(f.load_text(&text).is_err());
    // The form is still checked: two forms stop the mode None too.
    let two = set(&text, "storage.postgres", "user_file", "\"/x/y\"");
    assert!(load_none(&f, &two).is_err());
    // A configuration error stops the load with the errors of 6.16.
    let bad = set(&text, "storage", "read_only", "true");
    let all = messages(&load_none(&f, &bad).unwrap_err());
    assert!(all.contains("storage.volume \"web\".history_keep: not permitted with storage.read_only = true"), "{all}");
}

fn render_entries_of(entries: &[EffectiveEntry]) -> String {
    render::render_entries(entries)
}

#[test]
fn p6_33_the_typed_part_of_check_files_gives_the_layout_the_limits_and_the_folder() {
    let f = Fixture::new();
    let vol = loaded_none(&f, &set(&f.reference(VOLUME), "limits", "max_file_depth", "5"));
    assert!(!vol.config.read_only);
    assert_eq!(vol.config.target, CheckFilesTarget::Volume { path: "/srv/ansible".into() });
    assert_eq!(vol.config.volume.id, "web");
    assert_eq!(
        (vol.config.volume.inventories_dir.as_str(), vol.config.volume.playbooks_dir.as_str()),
        ("inventories", "playbooks")
    );
    assert_eq!(vol.config.volume.excluded_dirs, ["secrets"]);
    assert_eq!(vol.config.limits.max_file_depth, 5);
    assert_eq!(vol.config.limits.max_file_bytes, 262_144);
    assert_eq!(vol.config.playbooks.modules, ["ansible.builtin.template", "ansible.builtin.systemd_service"]);
    // The profile `postgres` with no seed: the target has no folder.
    let pg = loaded_none(&f, &f.reference(POSTGRES));
    assert_eq!(pg.config.target, CheckFilesTarget::Seed { path: None });
    let seeded = set(&f.reference(POSTGRES), "storage.postgres", "seed_path", "\"/srv/seed\"");
    assert_eq!(loaded_none(&f, &seeded).config.target, CheckFilesTarget::Seed { path: Some("/srv/seed".into()) });
    // With `runner.enabled = false` the block `playbooks` is absent, and both lists are empty.
    let off = drop_block(&set(&unset_runner(&f.reference(VOLUME)), "runner", "enabled", "false"), "playbooks");
    let l = loaded_none(&f, &off);
    assert!(l.config.playbooks.modules.is_empty() && l.config.playbooks.lookups.is_empty());
    let ro = loaded_none(&f, &read_only(&f.reference(VOLUME)));
    assert!(ro.config.read_only && ro.config.volume.history_keep.is_none());
}

fn loaded_none(f: &Fixture, text: &str) -> LoadedCheckFiles {
    load_none(f, text).unwrap_or_else(|e| panic!("{}", messages(&e)))
}

/// The block `runner` with the key `enabled` only.
fn unset_runner(text: &str) -> String {
    let start = text.find("\nrunner {").expect("runner");
    let end = start + text[start..].find("\n}\n").expect("end of runner") + 3;
    format!("{}\nrunner {{\n  enabled = false\n}}\n{}", &text[..start], &text[end..])
}

// 6.34: rewrite a 0.1.1 file.

/// The block `storage` of the part "Before" of 6.34, with the paths of the fixture.
fn before_block(f: &Fixture) -> String {
    let spec = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/06-configuration.md"),
    )
    .expect("the spec");
    let at = spec.find("### 6.34 ").expect("6.34");
    let from = spec[at..].find("Before:").expect("Before") + at;
    let a = spec[from..].find("```hcl\n").expect("a block") + from + 7;
    let b = spec[a..].find("```").expect("end") + a;
    let mut text = spec[a..b].to_string();
    for (placeholder, name, content) in [
        ("/run/secrets/pupitre/store-key", "store-key", STORE_KEY),
        ("/run/secrets/pg/username", "pg-user", "pupitre"),
        ("/run/secrets/pg/password", "pg-password", "pg-secret-value"),
        ("/run/secrets/pg-ca/ca.crt", "pg-ca.crt", CA_A),
    ] {
        text = text.replace(placeholder, &f.write(name, content));
    }
    text
}

/// The file `text` with its block `storage` replaced by `storage`.
fn with_storage(text: &str, storage: &str) -> String {
    let start = text.find("\nstorage {").expect("storage") + 1;
    let end = start + text[start..].find("\n}\n").expect("end of storage") + 3;
    format!("{}{}{}", &text[..start], storage, &text[end..])
}

#[test]
fn p6_34_a_file_of_0_1_1_stops_at_start_with_the_errors_of_the_table() {
    let f = Fixture::new();
    let old = with_storage(&f.reference(POSTGRES), &before_block(&f));
    let all = errors_of(&f, &old);
    // Row 1: no `read_only`. Rows 9 to 12: the old names.
    assert!(all.contains("storage.read_only: missing attribute; expected a boolean"), "{all}");
    assert!(all.contains("storage.postgres.sslmode: unknown attribute"), "{all}");
    assert!(all.contains("storage.postgres.tls: unknown block"), "{all}");
    // The file of 0.1.1 has no alias: the old name is not understood.
    let one = set(&f.reference(POSTGRES), "storage.postgres", "sslmode", "\"verify-full\"");
    assert!(errors_of(&f, &one).contains("storage.postgres.sslmode: unknown attribute"));
}

#[test]
fn p6_34_each_key_that_had_a_default_is_now_necessary() {
    let f = Fixture::new();
    let vol = f.reference(VOLUME);
    let pg = f.reference(POSTGRES);
    // Row 2: `history_keep` (C18, read_only = false).
    expect_line(
        &f,
        &unset(&vol, "storage.volume", "history_keep"),
        "storage.volume \"web\".history_keep: missing attribute; expected an integer from 1 to 10000, necessary with storage.read_only = false",
    );
    // Row 3 and 4: `rescan_interval` and `max_bytes`, in the profile `volume`.
    let all = errors_of(&f, &unset(&unset(&vol, "storage.volume", "rescan_interval"), "storage.sqlite", "max_bytes"));
    assert!(all.contains("storage.volume \"web\".rescan_interval: missing attribute"), "{all}");
    assert!(all.contains("storage.sqlite.max_bytes: missing attribute"), "{all}");
    // Rows 5 to 8: the four keys of the profile `postgres`.
    let mut text = pg.clone();
    for key in ["max_connections", "connect_timeout", "statement_timeout", "poll_interval"] {
        text = unset(&text, "storage.postgres", key);
    }
    let all = errors_of(&f, &text);
    for key in ["max_connections", "connect_timeout", "statement_timeout", "poll_interval"] {
        assert!(all.contains(&format!("storage.postgres.{key}: missing attribute")), "{key}: {all}");
    }
    // Rows 9 to 12 as a file of 0.1.2: `tls_mode`, `ca_file` and `server_name` in the block `postgres`.
    assert!(f.load_text(&pg).is_ok());
    // The values of the rewrite table are the old defaults, and they pass.
    let with_defaults = set(
        &set(&set(&vol, "storage.volume", "history_keep", "100"), "storage.volume", "rescan_interval", "\"5s\""),
        "storage.sqlite",
        "max_bytes",
        "4294967296",
    );
    assert!(f.load_text(&with_defaults).is_ok());
}
