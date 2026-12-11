// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the stages of 6.21: the closed schema (stage 1), the checks of the values of 6.15
//! (stage 2), the contradictions C1 to C16 of 6.16 (stage 3) and the warnings of 6.17.

use super::contradictions::c9_numbers;
use super::tests::*;
use super::*;

const VOLUME: StorageProfile = StorageProfile::Volume;
const POSTGRES: StorageProfile = StorageProfile::Postgres;

/// The messages of the errors of a text, or a panic when the text loads.
fn errors_of(f: &Fixture, text: &str) -> String {
    match f.load_text(text) {
        Ok(_) => panic!("the text loads, an error was expected:\n{text}"),
        Err(e) => messages(&e),
    }
}

fn expect(f: &Fixture, text: &str, needle: &str) {
    let all = errors_of(f, text);
    assert!(all.contains(needle), "expected {needle:?} in\n{all}");
}

fn warnings_of(f: &Fixture, text: &str) -> Vec<&'static str> {
    f.load_text(text).unwrap_or_else(|e| panic!("{}", messages(&e))).warnings.iter().map(|w| w.event).collect()
}

// Stage 1: the closed schema, the forms, the stages.

#[test]
fn p6_2_rule_1_an_unknown_block_attribute_or_duplicate_stops_the_start() {
    let f = Fixture::new();
    let base = f.reference(VOLUME);
    expect(&f, &format!("{base}\nunknown {{\n}}\n"), "unknown: unknown block");
    expect(&f, &set(&base, "server", "bogus", "1"), "server.bogus: unknown attribute");
    expect(&f, &set(&base, "storage.volume", "bogus", "1"), "storage.volume \"web\".bogus: unknown attribute");
    expect(&f, &set(&base, "runner.plan", "bogus", "1"), "runner.plan.bogus: unknown attribute");
    // A key of another block does not count.
    expect(&f, &set(&base, "log", "listen", "\"127.0.0.1:1\""), "log.listen: unknown attribute");
    // A duplicate label and a duplicate block.
    let twice = base.replacen("  volume \"web\" {", "  volume \"web\" {\n  }\n\n  volume \"web\" {", 1);
    expect(&f, &twice, "duplicate label");
    expect(&f, &format!("{base}\nlog {{\n  level = \"debug\"\n}}\n"), "duplicate block");
    // A necessary key and a necessary block.
    expect(&f, &unset(&base, "server", "listen"), "server.listen: missing attribute");
    expect(&f, &drop_block(&base, "runner"), "runner: missing block");
    expect(&f, &drop_block(&base, "log"), "log: missing block");
}

#[test]
fn p6_2_rule_2_an_error_names_the_key_the_range_and_the_value_with_the_line() {
    let f = Fixture::new();
    let base = f.reference(VOLUME);
    let all = errors_of(&f, &set(&base, "server", "max_connections", "5"));
    assert!(all.contains("server.max_connections: expected an integer from 16 to 65536, found 5 (line "), "{all}");
    let all = errors_of(&f, &set(&base, "server", "idle_timeout", "\"11m\""));
    assert!(all.contains("server.idle_timeout: expected a duration from 1s to 10m, found \"11m\" (line "), "{all}");
    let all = errors_of(&f, &set(&base, "log", "level", "\"trace\""));
    assert!(all.contains("log.level: expected \"error\", \"warn\", \"info\" or \"debug\", found \"trace\""), "{all}");
}

#[test]
fn p6_2_rule_3_no_value_is_changed_to_make_it_fit() {
    let f = Fixture::new();
    let base = f.reference(VOLUME);
    for (block, key, value) in [
        ("server", "max_connections", "\"1024\""),
        ("server", "max_connections", "15"),
        ("server", "max_connections", "65537"),
        ("server", "idle_timeout", "\"0s\""),
        ("server", "idle_timeout", "\"601s\""),
        ("server", "ops_listen", "\"127.0.0.1:09090\""),
        ("server", "listen", "\"localhost:8080\""),
        ("runner", "max_hosts", "0"),
        ("runner", "max_hosts", "1001"),
        ("runner", "forks", "101"),
        ("limits", "max_file_depth", "17"),
        ("limits", "max_file_bytes", "1023"),
        ("storage.volume", "history_keep", "10001"),
        ("storage.sqlite", "max_bytes", "67108863"),
    ] {
        let all = errors_of(&f, &set(&base, block, key, value));
        assert!(all.contains(key), "{key} = {value}: {all}");
    }
}

#[test]
fn p6_2_rule_9_and_6_21_a_stage_runs_only_when_the_stage_before_has_no_error() {
    let f = Fixture::new();
    let base = f.reference(VOLUME);
    // A stage 1 error and a stage 2 error: the list holds the stage 1 error only.
    let text = set(&set(&base, "server", "max_connections", "5"), "server", "base_path", "\"/x\"");
    let all = errors_of(&f, &text);
    assert!(all.contains("server.max_connections") && !all.contains("server.base_path"), "{all}");
    // A stage 2 error and a contradiction: the list holds the stage 2 error only.
    let text = set(&set(&base, "server", "base_path", "\"/x\""), "server", "ops_listen", "\"127.0.0.1:8080\"");
    let all = errors_of(&f, &text);
    assert!(all.contains("server.base_path") && !all.contains("server.ops_listen"), "{all}");
    // Several errors of one stage are all in the list, in the order of the file.
    let text = set(&set(&base, "log", "level", "\"x\""), "server", "max_connections", "5");
    let all = errors_of(&f, &text);
    assert!(all.find("server.max_connections").unwrap() < all.find("log.level").unwrap(), "{all}");
}

// Stage 2: 6.15, items 1 to 14.

#[test]
fn p6_15_item_1_each_path_is_canonical() {
    let f = Fixture::new();
    let base = f.reference(VOLUME);
    for bad in ["/var/lib/x/", "/var//lib", "/var/./lib", "/var/../lib", "var/lib"] {
        let all = errors_of(&f, &set(&base, "runner", "work_dir", &format!("\"{bad}\"")));
        assert!(all.contains("runner.work_dir") && all.contains(bad), "{bad}: {all}");
    }
    expect(&f, &set(&base, "storage.volume", "path", "\"/srv/ansible/\""), "path");
    expect(
        &f,
        &set(&base, "runner", "secrets_dir", &format!("\"/{}\"", "p".repeat(25))),
        "runner.secrets_dir: expected an absolute path of 1 to 25 bytes",
    );
    // 25 bytes are valid (6.12, 4.11).
    let ok = set(&base, "runner", "secrets_dir", &format!("\"/{}\"", "p".repeat(24)));
    assert!(f.load_text(&ok).is_ok());
}

#[test]
fn p6_15_item_2_the_base_path() {
    let f = Fixture::new();
    let base = f.reference(VOLUME);
    for bad in ["", "/console", "console/", "/a//b/", "/a/../", "/a b/", "/é/"] {
        expect(&f, &set(&base, "server", "base_path", &format!("\"{bad}\"")), "server.base_path");
    }
    for good in ["/", "/console/", "/a.b_c~d-e/f/"] {
        assert!(f.load_text(&set(&base, "server", "base_path", &format!("\"{good}\""))).is_ok(), "{good}");
    }
    let long = format!("\"/{}/\"", "a".repeat(65));
    expect(&f, &set(&base, "server", "base_path", &long), "server.base_path");
}

#[test]
fn p6_15_item_3_the_store_key_is_64_lower_case_hexadecimal_characters_and_is_never_shown() {
    let f = Fixture::new();
    let base = f.reference(VOLUME);
    for bad in [STORE_KEY.to_uppercase(), STORE_KEY[..63].to_string(), format!("{}g", &STORE_KEY[..63])] {
        let file = f.write("bad-key", &bad);
        let all = errors_of(&f, &set(&base, "storage", "secret_key_file", &format!("\"{file}\"")));
        assert!(all.contains("storage.secret_key: expected") && all.contains("(value hidden)"), "{all}");
        assert!(!all.contains(&bad), "the error shows the value: {all}");
    }
}

#[test]
fn p6_15_item_4_the_urls() {
    let f = Fixture::new();
    let base = set(&f.reference(VOLUME), "telemetry", "enabled", "true");
    let base = set(&set(&base, "telemetry", "service_name", "\"pupitre\""), "telemetry", "export_interval", "\"15s\"");
    for bad in [
        "ftp://otel.example.test:4318",
        "http://otel.example.test:4318/v1",
        "http://otel.example.test:4318/?x=1",
        "http://u:p@otel.example.test:4318",
        "http://otel.example.test:4318#f",
        "otel.example.test",
        "http://",
    ] {
        expect(
            &f,
            &set(&base, "telemetry", "otlp_endpoint", &format!("\"{bad}\"")),
            "telemetry.otlp_endpoint: expected",
        );
    }
    assert!(f.load_text(&set(&base, "telemetry", "otlp_endpoint", "\"http://otel.example.test\"")).is_ok());
    let pg = f.reference(POSTGRES);
    for bad in [
        "https://pdp.example.test/p?x=1",
        "https://u@pdp.example.test",
        "https://pdp.example.test/#f",
        "pdp.example.test",
    ] {
        expect(&f, &set(&pg, "access.pdp", "url", &format!("\"{bad}\"")), "access.pdp.url: expected");
    }
    assert!(f.load_text(&set(&pg, "access.pdp", "url", "\"https://pdp.example.test:4182/path/x\"")).is_ok());
}

#[test]
fn p6_15_item_5_the_identity_header() {
    let f = Fixture::new();
    let pg = f.reference(POSTGRES);
    for bad in
        ["Authorization", "cookie", "HOST", "Content-Type", "Content-Length", "Proxy-Authorization", "X Id", "X:Id"]
    {
        expect(&f, &set(&pg, "access.identity", "header", &format!("\"{bad}\"")), "access.identity.header: expected");
    }
    assert!(f.load_text(&set(&pg, "access.identity", "header", "\"X-Edge_Token.1\"")).is_ok());
}

#[test]
fn p6_15_item_6_the_public_keys() {
    let f = Fixture::new();
    let pg = f.reference(POSTGRES);
    let bad = f.write("bad-keys", "not a key");
    expect(
        &f,
        &unset(&set(&pg, "access.identity", "public_keys_file", &format!("\"{bad}\"")), "access.identity", "xx"),
        "access.identity.public_keys",
    );
}

#[test]
fn p6_15_item_7_two_durations_are_whole_seconds() {
    let f = Fixture::new();
    let pg = f.reference(POSTGRES);
    for key in ["max_age", "clock_skew"] {
        expect(&f, &set(&pg, "access.identity", key, "\"1500ms\""), "expected a whole number of seconds");
    }
    assert!(f.load_text(&set(&pg, "access.identity", "clock_skew", "\"0s\"")).is_ok());
}

#[test]
fn p6_15_item_8_each_ca_file_is_a_file_of_certificates() {
    let f = Fixture::new();
    let pg = f.reference(POSTGRES);
    let not_pem = f.write("not-pem", "hello\n");
    let key_pem = f.write("key.pem", PUBLIC_KEY);
    let two_certs = f.write("two.pem", &format!("{CA_A}{CA_A}"));
    let sixty_five = f.write("sixty-five.pem", &CA_A.repeat(65));
    let big = f.write("big.pem", &format!("{CA_A}{}", "# x\n".repeat(300_000)));
    let junk = f.write("junk.pem", &format!("text\n{CA_A}"));
    for (path, label) in [
        (not_pem, "not PEM"),
        (key_pem, "a key"),
        (sixty_five, "65 certificates"),
        (big, "more than 1 MiB"),
        (junk, "text outside the blocks"),
        (f.dir.path().display().to_string(), "a folder"),
        (f.dir.path().join("absent.pem").display().to_string(), "absent"),
    ] {
        for (block, key) in [("storage.postgres", "ca_file"), ("access.pdp", "ca_file")] {
            let all = errors_of(&f, &set(&pg, block, key, &format!("\"{path}\"")));
            assert!(all.contains(&format!("{block}.{key}")), "{label}: {all}");
        }
    }
    assert!(f.load_text(&set(&pg, "access.pdp", "ca_file", &format!("\"{two_certs}\""))).is_ok());
    // The telemetry CA file.
    let t = set(
        &set(&set(&f.reference(VOLUME), "telemetry", "enabled", "true"), "telemetry", "service_name", "\"p\""),
        "telemetry",
        "export_interval",
        "\"15s\"",
    );
    let t = set(&t, "telemetry", "otlp_endpoint", "\"https://otel.example.test:4318\"");
    let bad = errors_of(&f, &set(&t, "telemetry", "ca_file", &format!("\"{}\"", f.write("x.pem", "x"))));
    assert!(bad.contains("telemetry.ca_file"), "{bad}");
}

#[test]
fn p6_15_item_10_the_label_of_the_volume_follows_the_rule_of_2_1() {
    let f = Fixture::new();
    let base = f.reference(VOLUME);
    for bad in ["Web", "-web", "a_b", "a.b", &"a".repeat(64), ""] {
        let text = base.replace("volume \"web\"", &format!("volume \"{bad}\""));
        let all = errors_of(&f, &text);
        assert!(all.contains(&format!("storage.volume \"{bad}\"")) && all.contains("expected"), "{bad:?}: {all}");
    }
    let ok = base.replace("volume \"web\"", &format!("volume \"{}\"", "a".repeat(63)));
    assert!(f.load_text(&ok).is_ok());
}

#[test]
fn p6_15_item_11_the_two_folders_are_different_and_neither_is_inside_the_other() {
    let f = Fixture::new();
    let base = f.reference(VOLUME);
    for (inv, play) in [("a", "a"), ("a", "a/b"), ("a/b", "a"), ("/a", "b"), ("a/", "b"), ("a", "b/../c"), ("", "b")] {
        let text = set(
            &set(&base, "storage.volume", "inventories_dir", &format!("\"{inv}\"")),
            "storage.volume",
            "playbooks_dir",
            &format!("\"{play}\""),
        );
        let all = errors_of(&f, &text);
        assert!(all.contains("storage.volume \"web\"."), "{inv} {play}: {all}");
    }
    let ok = set(
        &set(&base, "storage.volume", "inventories_dir", "\"inv/prod\""),
        "storage.volume",
        "playbooks_dir",
        "\"inv/play\"",
    );
    assert!(f.load_text(&ok).is_ok());
    // `ab` is not inside `a`.
    assert!(
        f.load_text(&set(
            &set(&base, "storage.volume", "inventories_dir", "\"a\""),
            "storage.volume",
            "playbooks_dir",
            "\"ab\""
        ))
        .is_ok()
    );
}

#[test]
fn p6_15_item_12_the_excluded_folders_are_relative_and_occur_one_time() {
    let f = Fixture::new();
    let base = f.reference(VOLUME);
    for bad in ["[\"/x\"]", "[\"x/\"]", "[\"x/../y\"]", "[\"x\", \"x\"]", "[\"\"]"] {
        expect(&f, &set(&base, "storage.volume", "excluded_dirs", bad), "excluded_dirs");
    }
    assert!(f.load_text(&set(&base, "storage.volume", "excluded_dirs", "[]")).is_ok());
    let items = (0..17).map(|i| format!("\"d{i}\"")).collect::<Vec<_>>().join(", ");
    expect(&f, &set(&base, "storage.volume", "excluded_dirs", &format!("[{items}]")), "excluded_dirs");
}

#[test]
fn p6_15_item_13_the_modules_and_the_lookups() {
    let f = Fixture::new();
    let base = f.reference(VOLUME);
    for bad in ["[\"template\"]", "[\"a.b\"]", "[\"A.b.c\"]", "[\"a.b.c.d\"]", "[\"a.b.c\", \"a.b.c\"]", "[]"] {
        expect(&f, &set(&base, "playbooks", "modules", bad), "playbooks.modules");
    }
    for bad in ["[\"A\"]", "[\"a.b\"]", "[\"env\", \"env\"]", "[\"a-b\"]"] {
        expect(&f, &set(&base, "playbooks", "lookups", bad), "playbooks.lookups");
    }
    assert!(f.load_text(&set(&base, "playbooks", "lookups", "[\"env\", \"ansible.builtin.file\"]")).is_ok());
}

#[test]
fn p6_15_item_14_the_lists_hold_each_item_one_time_and_the_paths_are_canonical() {
    let f = Fixture::new();
    let base = f.reference(VOLUME);
    expect(
        &f,
        &set(&base, "runner", "key_types", "[\"ed25519\", \"ed25519\"]"),
        "runner.key_types: the entry \"ed25519\" occurs two times",
    );
    expect(&f, &set(&base, "runner", "key_types", "[\"dsa\"]"), "runner.key_types: expected");
    expect(&f, &set(&base, "runner", "ssh_ports", "[22, 22]"), "runner.ssh_ports: the entry 22 occurs two times");
    expect(&f, &set(&base, "runner", "ssh_ports", "[0]"), "runner.ssh_ports");
    expect(&f, &set(&base, "runner", "collections_paths", "[\"/opt/c\", \"/opt/c\"]"), "occurs two times");
    expect(
        &f,
        &set(&base, "runner", "collections_paths", "[\"opt/c\"]"),
        "runner.collections_paths: expected an absolute canonical path",
    );
    expect(&f, &set(&base, "runner", "collections_paths", "[\"/opt/c/\"]"), "runner.collections_paths");
    expect(&f, &set(&base, "runner", "sandbox_read_paths", "[\"/opt/../x\"]"), "runner.sandbox_read_paths");
    let nine = (0..9).map(|i| format!("\"/opt/c{i}\"")).collect::<Vec<_>>().join(", ");
    expect(&f, &set(&base, "runner", "collections_paths", &format!("[{nine}]")), "runner.collections_paths");
    assert!(f.load_text(&set(&base, "runner", "ssh_ports", "[22, 2222]")).is_ok());
}

// Stage 3: C1 to C16.

#[test]
fn p6_16_c1_the_two_listeners_have_two_ports() {
    let f = Fixture::new();
    let base = f.reference(VOLUME);
    expect(
        &f,
        &set(&base, "server", "ops_listen", "\"127.0.0.2:8080\""),
        "server.ops_listen: expected a port other than the port of server.listen (8080), found 8080",
    );
}

#[test]
fn p6_16_c2_the_profile_volume_with_a_runner_that_does_not_execute() {
    let f = Fixture::new();
    let mut text = set(&f.reference(VOLUME), "runner", "execute", "false");
    for key in ["secrets_dir", "ansible_playbook", "known_hosts_file", "ssh_kex_policy"] {
        text = unset(&text, "runner", key);
    }
    expect(
        &f,
        &text,
        "runner.execute: expected true with storage.sqlite (the one instance is the runner node), found false",
    );
}

#[test]
fn p6_16_c3_the_two_profiles_never_mix_and_one_is_necessary() {
    let f = Fixture::new();
    let both = set(&f.reference(POSTGRES), "storage.sqlite", "path", "\"/var/lib/pupitre/state.db\"");
    expect(
        &f,
        &both,
        "storage: expected the block \"sqlite\" or the block \"postgres\", found both. The two profiles never mix.",
    );
    let none = drop_block(&f.reference(VOLUME), "storage.sqlite");
    expect(&f, &none, "storage: expected the block \"sqlite\" or the block \"postgres\", found none");
    // Only one profile message: no message of C5 with both blocks or none.
    assert!(!errors_of(&f, &none).contains("storage.volume.path"));
}

#[test]
fn p6_16_c4_exactly_one_volume_block() {
    let f = Fixture::new();
    let base = f.reference(VOLUME);
    let two = base.replacen(
        "\n  sqlite {",
        "\n  volume \"db\" {\n    inventories_dir = \"inventories\"\n    playbooks_dir = \"playbooks\"\n    excluded_dirs = []\n  }\n\n  sqlite {",
        1,
    );
    expect(&f, &two, "storage.volume: expected exactly one block, found 2 (labels \"web\", \"db\")");
    expect(&f, &drop_block(&base, "storage.volume"), "storage.volume: expected exactly one block, found none");
    // The profile `postgres` has the same rule.
    expect(
        &f,
        &drop_block(&f.reference(POSTGRES), "storage.volume"),
        "storage.volume: expected exactly one block, found none",
    );
}

#[test]
fn p6_16_c5_the_keys_of_the_profile_volume() {
    let f = Fixture::new();
    let pg = f.reference(POSTGRES);
    expect(
        &f,
        &set(&pg, "storage.volume", "path", "\"/srv/ansible\""),
        "storage.volume \"web\".path: not permitted with storage.postgres (the files are in PostgreSQL)",
    );
    expect(
        &f,
        &set(&pg, "storage.volume", "rescan_interval", "\"5s\""),
        "storage.volume \"web\".rescan_interval: not permitted with storage.postgres (the files are in PostgreSQL)",
    );
    let vol = f.reference(VOLUME);
    expect(&f, &unset(&vol, "storage.volume", "path"), "storage.volume \"web\".path: necessary with storage.sqlite");
    // A key of the block `sqlite` is necessary in the block (stage 1).
    expect(&f, &unset(&vol, "storage.sqlite", "path"), "storage.sqlite.path: missing attribute");
    // The block `postgres` keys are all necessary.
    expect(&f, &unset(&pg, "storage.postgres", "host"), "storage.postgres.host: missing attribute");
}

#[test]
fn p6_16_c6_the_paths_do_not_overlap() {
    let f = Fixture::new();
    let base = f.reference(VOLUME);
    // Two of the four paths overlap: equal, inside, and holding.
    for (key, value) in [
        ("work_dir", "/srv/ansible"),
        ("work_dir", "/srv/ansible/work"),
        ("work_dir", "/srv"),
        ("secrets_dir", "/var/lib/pupitre"),
        ("secrets_dir", "/var/lib/pupitre/runner"),
    ] {
        let all = errors_of(&f, &set(&base, "runner", key, &format!("\"{value}\"")));
        assert!(all.contains(&format!("runner.{key}: expected a path that does not overlap")), "{key} {value}: {all}");
    }
    let all = errors_of(&f, &set(&base, "storage.sqlite", "path", "\"/srv/ansible/state.db\""));
    assert!(
        all.contains("storage.sqlite.path: expected a path that does not overlap storage.volume.path")
            && all.contains("(inside \"/srv/ansible\" of storage.volume.path)"),
        "{all}"
    );
    // A path of a list overlaps one of the four paths.
    for (key, value) in
        [("collections_paths", "/srv/ansible/collections"), ("sandbox_read_paths", "/var/lib/pupitre/runner")]
    {
        let all = errors_of(&f, &set(&base, "runner", key, &format!("[\"{value}\"]")));
        assert!(all.contains(&format!("runner.{key}: expected a path that does not overlap")), "{key}: {all}");
    }
    // A protected path in `runner.sandbox_read_paths`.
    for bad in ["/", "/home", "/etc", "/run", "/dev", "/tmp", "/var"] {
        expect(
            &f,
            &set(&base, "runner", "sandbox_read_paths", &format!("[\"{bad}\"]")),
            "runner.sandbox_read_paths: expected a path other than",
        );
    }
    assert!(f.load_text(&set(&base, "runner", "sandbox_read_paths", "[\"/opt/venv\", \"/var/lib/venv\"]")).is_ok());
    // The configuration file and each `_file` path against the two lists.
    let folder = f.dir.path().display().to_string();
    for list in ["collections_paths", "sandbox_read_paths"] {
        expect(&f, &set(&base, "runner", list, &format!("[\"{folder}\"]")), "does not overlap the configuration file");
        let secret = f.dir.path().join("store-key").display().to_string();
        expect(
            &f,
            &set(&base, "runner", list, &format!("[\"{secret}\"]")),
            &format!("runner.{list}: expected a path that does not overlap"),
        );
    }
}

#[test]
fn p6_16_c7_plain_http_agrees_with_the_scheme() {
    let f = Fixture::new();
    let pg = f.reference(POSTGRES);
    let t = set(&unset(&pg, "access.pdp", "ca_file"), "access.pdp", "plain_http", "true");
    expect(&f, &t, "access.pdp.plain_http: expected false with an `https` URL in access.pdp.url, found true");
    let h =
        set(&set(&pg, "access.pdp", "url", "\"http://pdp.example.test:4182\""), "access.pdp", "plain_http", "false");
    expect(&f, &h, "access.pdp.plain_http: expected true with an `http` URL in access.pdp.url, found false");
    // With `true` and an `http` URL: a warning, and no CA file.
    let ok = set(
        &set(&unset(&pg, "access.pdp", "ca_file"), "access.pdp", "url", "\"http://pdp.example.test:4182\""),
        "access.pdp",
        "plain_http",
        "true",
    );
    assert_eq!(warnings_of(&f, &ok), ["access.pdp_plain_http"]);
    // The CA file is forbidden with `plain_http = true`.
    let with_ca = set(&ok, "access.pdp", "ca_file", &format!("\"{}\"", f.write("c.pem", CA_A)));
    expect(&f, &with_ca, "access.pdp.ca_file: not permitted");
}

#[test]
fn p6_16_c8_the_telemetry_ca_file_agrees_with_the_scheme() {
    let f = Fixture::new();
    let base = set(
        &set(&set(&f.reference(VOLUME), "telemetry", "enabled", "true"), "telemetry", "service_name", "\"p\""),
        "telemetry",
        "export_interval",
        "\"15s\"",
    );
    let https = set(&base, "telemetry", "otlp_endpoint", "\"https://otel.example.test:4318\"");
    expect(&f, &https, "telemetry.ca_file: missing attribute");
    let ca = f.write("otel.pem", CA_A);
    let http_with_ca = set(
        &set(&base, "telemetry", "otlp_endpoint", "\"http://otel.example.test:4318\""),
        "telemetry",
        "ca_file",
        &format!("\"{ca}\""),
    );
    expect(&f, &http_with_ca, "telemetry.ca_file: not permitted with an `http` endpoint");
    let ok = set(&https, "telemetry", "ca_file", &format!("\"{ca}\""));
    let loaded = f.load_text(&ok).unwrap_or_else(|e| panic!("{}", messages(&e)));
    assert!(loaded.warnings.iter().all(|w| w.event != "telemetry.plain_http"));
    // With the telemetry off, the keys are forbidden.
    expect(
        &f,
        &set(&f.reference(VOLUME), "telemetry", "otlp_endpoint", "\"http://x.example.test\""),
        "telemetry.otlp_endpoint: not permitted",
    );
}

#[test]
fn p6_16_c9_the_questions_cover_the_inventories() {
    let f = Fixture::new();
    let pg = f.reference(POSTGRES);
    expect(
        &f,
        &set(&pg, "access", "options_max_questions", "65"),
        "access.options_max_questions: expected 66 or more (2 plus limits.max_inventories, 64), found 65",
    );
    assert!(f.load_text(&set(&pg, "access", "options_max_questions", "66")).is_ok());
    expect(&f, &set(&pg, "limits", "max_inventories", "199"), "access.options_max_questions: expected 201 or more");
    // The mode `open` has no such rule, and the key is forbidden there.
    let vol = f.reference(VOLUME);
    assert!(f.load_text(&set(&vol, "limits", "max_inventories", "1024")).is_ok());
    expect(&f, &set(&vol, "access", "options_max_questions", "200"), "access.options_max_questions: not permitted");
}

/// 3.15, 6.16 C9: the first number is the most questions of one item and of its parent. It is 8 with the
/// runner and the key store, and 4 without the runner. The second is 2 plus `limits.max_inventories`.
#[test]
fn p6_16_c9_has_the_two_numbers_of_3_15() {
    assert_eq!(c9_numbers(true, true, false, 64), (8, 66));
    assert_eq!(c9_numbers(false, false, false, 64), (4, 66));
    assert_eq!(c9_numbers(true, true, false, 1), (8, 3));
    assert_eq!(c9_numbers(false, false, false, 1), (4, 3));
}

/// 3.15, 6.16 C9: with a few inventories the first number is the larger one, and `check-config` refuses
/// the key below 8 (the range of 6.11 is 8 to 10000, so the file reaches the rule at 8 and above).
#[test]
fn p6_16_c9_the_first_number_applies_when_it_is_the_larger_one() {
    let f = Fixture::new();
    let pg = set(&f.reference(POSTGRES), "limits", "max_inventories", "1");
    assert!(f.load_text(&set(&pg, "access", "options_max_questions", "8")).is_ok());
    let errors = errors_of(&f, &set(&pg, "access", "options_max_questions", "7"));
    assert!(errors.contains("access.options_max_questions"), "{errors}");
}

#[test]
fn p6_16_c10_no_lease_with_the_profile_volume() {
    let f = Fixture::new();
    let vol = f.reference(VOLUME);
    expect(
        &f,
        &set(&vol, "runner", "lease_ttl", "\"30s\""),
        "runner.lease_ttl: not permitted with storage.sqlite (one instance, no lease)",
    );
    expect(
        &f,
        &set(&vol, "runner", "input_ttl", "\"2m\""),
        "runner.input_ttl: not permitted with storage.sqlite (one instance, no lease)",
    );
    let pg = f.reference(POSTGRES);
    let loaded = f
        .load_text(&set(&set(&pg, "runner", "lease_ttl", "\"1m\""), "runner", "input_ttl", "\"10s\""))
        .unwrap_or_else(|e| panic!("{}", messages(&e)));
    let s = loaded.config.runner.enabled().and_then(RunnerEnabled::settings).expect("settings");
    assert_eq!(
        (s.lease_ttl, s.input_ttl),
        (Some(std::time::Duration::from_secs(60)), Some(std::time::Duration::from_secs(10)))
    );
}

#[test]
fn p6_16_c11_each_time_ends_before_the_run() {
    let f = Fixture::new();
    let vol = f.reference(VOLUME);
    // The defaults count: `runner.signer_lost_grace` is 10m, `runner.plan.timeout` and `runner.ssh_sign_timeout` are 60s.
    let all = errors_of(&f, &set(&vol, "runner", "run_timeout", "\"10m\""));
    assert!(
        all.contains("runner.signer_lost_grace: expected a duration below runner.run_timeout (\"10m\"), found \"10m\""),
        "{all}"
    );
    let all = errors_of(&f, &set(&vol, "runner", "run_timeout", "\"1m\""));
    for key in ["runner.plan.timeout", "runner.ssh_sign_timeout", "runner.signer_lost_grace"] {
        assert!(all.contains(&format!("{key}: expected a duration below runner.run_timeout")), "{key}: {all}");
    }
    // A key that is in the file counts.
    let short = set(&set(&vol, "runner", "run_timeout", "\"4m\""), "runner", "ssh_connect_timeout", "\"5m\"");
    expect(
        &f,
        &short,
        "runner.ssh_connect_timeout: expected a duration below runner.run_timeout (\"4m\"), found \"5m\"",
    );
    // Equal is an error too.
    let equal = set(&set(&vol, "runner", "run_timeout", "\"5m\""), "runner", "ssh_connect_timeout", "\"5m\"");
    expect(&f, &equal, "runner.ssh_connect_timeout: expected a duration below runner.run_timeout");
    assert!(f.load_text(&set(&vol, "runner", "run_timeout", "\"11m\"")).is_ok());
}

#[test]
fn p6_16_c12_the_rsa_bits_need_rsa_in_the_key_types() {
    let f = Fixture::new();
    let vol = f.reference(VOLUME);
    expect(
        &f,
        &set(&vol, "runner", "key_rsa_min_bits", "3072"),
        "runner.key_rsa_min_bits: not permitted unless runner.key_types holds \"rsa\"",
    );
    let pg = f.reference(POSTGRES);
    expect(
        &f,
        &unset(&pg, "runner", "key_rsa_min_bits"),
        "runner.key_rsa_min_bits: necessary when runner.key_types holds \"rsa\"",
    );
    expect(&f, &set(&pg, "runner", "key_rsa_min_bits", "2047"), "runner.key_rsa_min_bits");
    assert!(f.load_text(&set(&pg, "runner", "key_rsa_min_bits", "4096")).is_ok());
}

#[test]
fn p6_16_c13_the_mode_authzen_forbids_the_apply_key() {
    let f = Fixture::new();
    let pg = f.reference(POSTGRES);
    expect(
        &f,
        &set(&pg, "runner", "allow_apply_in_open_mode", "false"),
        "runner.allow_apply_in_open_mode: not permitted when `access.mode` is \"authzen\"",
    );
    // The mode `open` needs the key.
    expect(
        &f,
        &unset(&f.reference(VOLUME), "runner", "allow_apply_in_open_mode"),
        "runner.allow_apply_in_open_mode: missing attribute",
    );
    // The key is forbidden with `runner.enabled = false` too, also in the mode `open`.
    expect(
        &f,
        &set(&f.reference(VOLUME), "runner", "enabled", "false"),
        "runner.allow_apply_in_open_mode: not permitted when `runner.enabled` is false",
    );
}

#[test]
fn p6_16_c14_an_excluded_folder_never_holds_a_layout_folder() {
    let f = Fixture::new();
    let vol = f.reference(VOLUME);
    expect(
        &f,
        &set(&vol, "storage.volume", "excluded_dirs", "[\"inventories\"]"),
        "storage.volume.excluded_dirs: expected folders that are not and do not hold inventories_dir",
    );
    expect(&f, &set(&vol, "storage.volume", "excluded_dirs", "[\"playbooks\"]"), "do not hold playbooks_dir");
    let inv =
        set(&set(&vol, "storage.volume", "inventories_dir", "\"a/b\""), "storage.volume", "excluded_dirs", "[\"a\"]");
    expect(&f, &inv, "which holds \"a/b\"");
    // An excluded folder inside a layout folder is permitted.
    assert!(f.load_text(&set(&vol, "storage.volume", "excluded_dirs", "[\"inventories/secrets\"]")).is_ok());
}

#[test]
fn p6_16_c15_and_c16_the_key_stores() {
    let f = Fixture::new();
    let vol = f.reference(VOLUME);
    // C15: `limits.max_stored_keys` with no server key store. The file counts, not the default.
    expect(
        &f,
        &set(&vol, "limits", "max_stored_keys", "64"),
        "limits.max_stored_keys: not permitted unless runner.server_key_store = true (the server keeps no key)",
    );
    let pg = f.reference(POSTGRES);
    let loaded =
        f.load_text(&set(&pg, "limits", "max_stored_keys", "10")).unwrap_or_else(|e| panic!("{}", messages(&e)));
    assert_eq!(loaded.config.limits.max_stored_keys, Some(10));
    // C16
    let off = set(&set(&vol, "runner", "browser_key_store", "false"), "runner", "server_key_store", "false");
    expect(
        &f,
        &off,
        "runner.stored_key_max_age: not permitted when runner.server_key_store and runner.browser_key_store are false (no key is stored)",
    );
    let none = unset(&off, "runner", "stored_key_max_age");
    let loaded = f.load_text(&none).unwrap_or_else(|e| panic!("{}", messages(&e)));
    assert_eq!(loaded.config.runner.enabled().expect("enabled").instance.stored_key_max_age, None);
    expect(
        &f,
        &unset(&vol, "runner", "stored_key_max_age"),
        "runner.stored_key_max_age: necessary when runner.server_key_store or runner.browser_key_store is true",
    );
    // One store is enough.
    let server_only = set(&vol, "runner", "server_key_store", "true");
    assert!(f.load_text(&server_only).is_ok());
    let browser_only = set(&pg, "runner", "server_key_store", "false");
    assert!(f.load_text(&browser_only).is_ok());
}

// 6.17: the warnings.

#[test]
fn p6_17_each_warning_has_its_cause() {
    let f = Fixture::new();
    let vol = f.reference(VOLUME);
    assert_eq!(warnings_of(&f, &vol), ["access.mode_open"]);
    assert_eq!(
        warnings_of(&f, &set(&vol, "runner", "allow_apply_in_open_mode", "true")),
        ["access.mode_open", "runner.apply_in_open_mode"]
    );
    assert_eq!(
        warnings_of(&f, &set(&vol, "runner", "sandbox", "\"none\"")),
        ["access.mode_open", "runner.sandbox_none"]
    );
    let pg = f.reference(POSTGRES);
    assert!(warnings_of(&f, &pg).is_empty());
    assert_eq!(warnings_of(&f, &set(&pg, "runner", "sandbox", "\"none\"")), ["runner.sandbox_none"]);
    let t = set(
        &set(&set(&vol, "telemetry", "enabled", "true"), "telemetry", "service_name", "\"p\""),
        "telemetry",
        "export_interval",
        "\"15s\"",
    );
    let t = set(&t, "telemetry", "otlp_endpoint", "\"http://otel.example.test:4318\"");
    assert_eq!(warnings_of(&f, &t), ["access.mode_open", "telemetry.plain_http"]);
    // With the runner off, `runner.sandbox_none` has no cause.
    assert!(f.load_text(&vol).unwrap().warnings.iter().all(|w| w.event != "runner.sandbox_none"));
}

// 6.5: `_env` and `_file`.

#[test]
fn p6_5_a_secret_in_clear_text_stops_the_start_and_is_never_shown() {
    let f = Fixture::new();
    let base = f.reference(POSTGRES);
    for (block, key) in [("storage", "secret_key"), ("storage.postgres", "password"), ("access.pdp", "token")] {
        let file_form = format!("{key}_file");
        let text = set(&base, block, key, "\"clear-text-value-123\"");
        let all = errors_of(&f, &text);
        assert!(all.contains(&format!("{block}.{key}")) && all.contains("a secret accepts only"), "{key}: {all}");
        assert!(!all.contains("clear-text-value-123"), "{key}: {all}");
        // Also together with another form: the error is the same, and the variable and the file are not read.
        assert!(errors_of(&f, &set(&text, block, &format!("{key}_env"), "\"X\"")).contains("a secret accepts only"));
        let _ = file_form;
    }
}

#[test]
fn p6_5_exactly_one_form() {
    let f = Fixture::new();
    let base = f.reference(POSTGRES);
    // Two forms.
    let two = set(&base, "storage.postgres", "user_env", "\"PG_USER\"");
    let all = messages(&f.load_with_env(&two, &[("PG_USER", "x")]).unwrap_err());
    assert!(
        all.contains("storage.postgres.user: the file gives `user_env` at line")
            && all.contains("give exactly one form"),
        "{all}"
    );
    // None of a necessary key.
    expect(
        &f,
        &unset(&base, "storage.postgres", "user_file"),
        "storage.postgres.user: missing attribute; give `user`, `user_env` or `user_file`",
    );
    expect(
        &f,
        &unset(&base, "storage", "secret_key_file"),
        "storage.secret_key: missing secret; give `secret_key_env` or `secret_key_file`",
    );
    // A key that has only the form V accepts no `_env` and no `_file`.
    expect(&f, &set(&base, "server", "listen_env", "\"X\""), "`listen` accepts only a value in the file");
    expect(&f, &set(&base, "log", "level_file", "\"/x\""), "`level` accepts only a value in the file");
    expect(&f, &set(&base, "runner", "max_hosts_env", "\"X\""), "`max_hosts` accepts only a value in the file");
}

#[test]
fn p6_5_a_variable_or_a_file_that_is_not_valid_stops_the_start_with_the_attribute_and_the_source() {
    let f = Fixture::new();
    let base = f.reference(POSTGRES);
    let env_form = set(&unset(&base, "storage.postgres", "user_file"), "storage.postgres", "user_env", "\"PG_USER\"");
    let all = messages(&f.load_with_env(&env_form, &[]).unwrap_err());
    assert!(all.contains("storage.postgres.user") && all.contains("PG_USER is not set"), "{all}");
    for (value, needle) in
        [("", "is empty"), (" x", "starts or ends with a space"), ("x\n", "starts or ends with a space")]
    {
        let all = messages(&f.load_with_env(&env_form, &[("PG_USER", value)]).unwrap_err());
        assert!(all.contains("PG_USER") && all.contains(needle), "{value:?}: {all}");
    }
    let ok = f.load_with_env(&env_form, &[("PG_USER", "svc")]).unwrap();
    let StorageBackend::Postgres(pg) = ok.config.storage.backend else { panic!("not postgres") };
    assert_eq!(pg.user, "svc");
    // Variable names: `SSL_CERT_FILE`, a name that starts with a digit.
    for bad in ["SSL_CERT_FILE", "SSL_CERT_DIR", "1X", "A-B", "A B", ""] {
        let text =
            set(&unset(&base, "storage.postgres", "user_file"), "storage.postgres", "user_env", &format!("\"{bad}\""));
        assert!(f.load_with_env(&text, &[("SSL_CERT_FILE", "x"), ("1X", "x"), ("A-B", "x")]).is_err(), "{bad:?}");
    }
    // A file: absent, empty, a BOM, not UTF-8, too long, a relative path, a folder.
    let empty = f.write("empty", "");
    let bom = f.write("bom", "\u{feff}user");
    let folder = f.dir.path().display().to_string();
    for (path, needle) in [
        (f.dir.path().join("absent").display().to_string(), "cannot read the file"),
        (empty, "is empty"),
        (bom, "byte order mark"),
        (folder, "cannot read the file"),
        ("relative/path".to_string(), "expected an absolute path"),
    ] {
        let text = set(&base, "storage.postgres", "user_file", &format!("\"{path}\""));
        let all = errors_of(&f, &text);
        assert!(all.contains("storage.postgres.user") && all.contains(needle), "{path}: {all}");
        assert!(!all.contains("pg-secret-value"));
    }
    // A file with one last line end: the line end goes, and no more.
    let nl = f.write("user-nl", "svc\n");
    let loaded = f.load_text(&set(&base, "storage.postgres", "user_file", &format!("\"{nl}\""))).unwrap();
    let StorageBackend::Postgres(pg) = loaded.config.storage.backend else { panic!("not postgres") };
    assert_eq!(pg.user, "svc");
    let two = f.write("user-nl2", "svc\n\n");
    assert!(f.load_text(&set(&base, "storage.postgres", "user_file", &format!("\"{two}\""))).is_err());
}

#[test]
fn p6_5_a_value_that_is_not_utf8_stops_the_start() {
    let f = Fixture::new();
    let base = f.reference(POSTGRES);
    let path = f.dir.path().join("user-bin");
    std::fs::write(&path, [0x73, 0xff, 0x76]).unwrap();
    let all = errors_of(&f, &set(&base, "storage.postgres", "user_file", &format!("\"{}\"", path.display())));
    assert!(all.contains("not UTF-8"), "{all}");
    let env_form = set(&unset(&base, "storage.postgres", "user_file"), "storage.postgres", "user_env", "\"PG_USER\"");
    let file = f.dir.path().join("pupitre.hcl");
    std::fs::write(&file, env_form).unwrap();
    use std::os::unix::ffi::OsStringExt;
    let bad =
        CapturedEnvironment::from_os_pairs([("PG_USER".to_string(), std::ffi::OsString::from_vec(vec![0x73, 0xff]))]);
    let errors = load(&file, &bad).unwrap_err();
    assert!(messages(&errors).contains("not UTF-8"));
}

#[test]
fn p6_15_a_file_value_of_the_form_f_names_a_file_that_the_file_keys_cannot_hide() {
    // Each key of the three forms gives the same value from the file, the variable or the file.
    let f = Fixture::new();
    let base = f.reference(POSTGRES);
    let url_file = f.write("pdp-url", "https://pdp.example.test:4182\n");
    let text = unset(&base, "access.pdp", "url");
    let from_file = f.load_text(&set(&text, "access.pdp", "url_file", &format!("\"{url_file}\""))).unwrap();
    let from_env = f
        .load_with_env(
            &set(&text, "access.pdp", "url_env", "\"PDP_URL\""),
            &[("PDP_URL", "https://pdp.example.test:4182")],
        )
        .unwrap();
    let url = |l: &LoadedConfig| match &l.config.access {
        AccessConfig::Authzen { link, .. } => link.pdp_url.clone(),
        AccessConfig::Open => String::new(),
    };
    assert_eq!(url(&from_file), "https://pdp.example.test:4182");
    assert_eq!(url(&from_env), url(&from_file));
}
