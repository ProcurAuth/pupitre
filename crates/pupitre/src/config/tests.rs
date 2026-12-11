// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of the configuration (part 6). This file holds the helpers and the tests of the files
//! of 6.18 and 6.19, of `print-config` and of the typed values. The other files of the tests are
//! `tests_keys.rs` (the table of keys), `tests_spec.rs` (the text of part 6) and
//! `tests_contradictions.rs` (stage 2 and stage 3).

use std::path::Path;

use super::*;

pub(super) const CA_A: &str = include_str!("../../../../tests/fixtures/config/ca-a.pem");
pub(super) const PUBLIC_KEY: &str = "-----BEGIN PUBLIC KEY-----\n\
MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEsLSyKzGGpeRVUv6AT96fhsbcSXy5\n\
I7y8Rw+JUIcXJBVKG1fbITNxtx2jDqNq08L3lzSLaNYAghAc3PwCtWm7GQ==\n\
-----END PUBLIC KEY-----\n";
pub(super) const STORE_KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

pub(super) struct Fixture {
    pub(super) dir: tempfile::TempDir,
}

pub(super) fn env(pairs: &[(&str, &str)]) -> CapturedEnvironment {
    CapturedEnvironment::from_pairs(pairs.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())))
}

impl Fixture {
    pub(super) fn new() -> Fixture {
        Fixture { dir: tempfile::tempdir().expect("temporary folder") }
    }

    /// Write a file in the folder of the fixture and give its path.
    pub(super) fn write(&self, name: &str, content: &str) -> String {
        let path = self.dir.path().join(name);
        std::fs::write(&path, content).expect("fixture file");
        path.display().to_string()
    }

    /// The reference file of a profile. Each file that it names exists in the fixture folder.
    pub(super) fn reference(&self, profile: StorageProfile) -> String {
        let mut text = render_reference(ReferenceFormat::Hcl, profile);
        let files: [(&str, &str, &str); 8] = [
            ("/run/secrets/pupitre/store-key", "store-key", STORE_KEY),
            ("/run/secrets/pg/username", "pg-user", "pupitre"),
            ("/run/secrets/pg/password", "pg-password", "pg-secret-value"),
            ("/run/secrets/pg-ca/ca.crt", "pg-ca.crt", CA_A),
            ("/run/secrets/edge/jwks.json", "edge-keys.pem", PUBLIC_KEY),
            ("/run/secrets/pdp/token", "pdp-token", "pdp-secret-value"),
            ("/run/secrets/pdp/ca.pem", "pdp-ca.pem", CA_A),
            ("/run/secrets/otel/ca.pem", "otel-ca.pem", CA_A),
        ];
        for (placeholder, name, content) in files {
            text = text.replace(placeholder, &self.write(name, content));
        }
        text
    }

    /// The text with the export of the spans on, an `https` endpoint and a CA file `otel-ca.pem` in the fixture folder.
    pub(super) fn with_telemetry(&self, text: &str) -> String {
        let ca = self.write("otel-ca.pem", CA_A);
        let text = set(text, "telemetry", "enabled", "true");
        let text = set(&text, "telemetry", "otlp_endpoint", "\"https://otel.example.org:4318\"");
        let text = set(&text, "telemetry", "service_name", "\"pupitre\"");
        let text = set(&text, "telemetry", "export_interval", "\"15s\"");
        set(&text, "telemetry", "ca_file", &format!("\"{ca}\""))
    }

    pub(super) fn load_text(&self, text: &str) -> Result<LoadedConfig, Vec<ConfigError>> {
        self.load_with_env(text, &[])
    }

    pub(super) fn load_with_env(&self, text: &str, pairs: &[(&str, &str)]) -> Result<LoadedConfig, Vec<ConfigError>> {
        let file = self.dir.path().join("pupitre.hcl");
        std::fs::write(&file, text).expect("configuration file");
        load(&file, &env(pairs))
    }

    pub(super) fn load_storage_text(
        &self,
        text: &str,
        pairs: &[(&str, &str)],
    ) -> Result<LoadedStorage, Vec<ConfigError>> {
        let file = self.dir.path().join("pupitre.hcl");
        std::fs::write(&file, text).expect("configuration file");
        load_storage(&file, &env(pairs))
    }

    /// The loaded reference file of a profile.
    pub(super) fn loaded(&self, profile: StorageProfile) -> LoadedConfig {
        self.load_text(&self.reference(profile)).unwrap_or_else(|e| panic!("{}", messages(&e)))
    }
}

pub(super) fn messages(errors: &[ConfigError]) -> String {
    errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
}

/// The block names that open on the lines of a text, with the depth of each line.
fn block_name(line: &str) -> Option<&str> {
    let t = line.trim();
    let head = t.strip_suffix('{')?.trim_end();
    head.split_whitespace().next()
}

fn parts(block: &str) -> Vec<&str> {
    if block.is_empty() { Vec::new() } else { block.split('.').collect() }
}

/// The index of the line that opens the block `wanted`.
fn find_header(lines: &[String], wanted: &[&str]) -> Option<usize> {
    let mut stack: Vec<String> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if let Some(n) = block_name(line) {
            stack.push(n.to_string());
            if stack.iter().map(String::as_str).eq(wanted.iter().copied()) {
                return Some(i);
            }
        } else if line.trim() == "}" {
            stack.pop();
        }
    }
    None
}

/// Add an empty block `leaf` inside the block `parent` (the top of the file when `parent` is empty).
fn add_empty_block(text: &str, parent: &str, leaf: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let wanted = parts(parent);
    if wanted.is_empty() {
        lines.push(String::new());
        lines.push(format!("{leaf} {{"));
        lines.push("}".to_string());
        return lines.join("\n") + "\n";
    }
    let Some(h) = find_header(&lines, &wanted) else {
        let (grand, name) = parent.rsplit_once('.').unwrap_or(("", parent));
        return add_empty_block(&add_empty_block(text, grand, name), parent, leaf);
    };
    let indent = "  ".repeat(wanted.len());
    lines.insert(h + 1, format!("{indent}}}"));
    lines.insert(h + 1, format!("{indent}{leaf} {{"));
    lines.join("\n") + "\n"
}

/// Set the attribute `name` of the block `block` (a path such as `runner.plan`, empty for the top)
/// to `value`. The function replaces the line of the attribute, or adds it at the start of the
/// block, and it makes the block when it does not exist.
pub(super) fn set(text: &str, block: &str, name: &str, value: &str) -> String {
    let wanted = parts(block);
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut stack: Vec<String> = Vec::new();
    for i in 0..lines.len() {
        let line = lines[i].clone();
        if let Some(n) = block_name(&line) {
            stack.push(n.to_string());
        } else if line.trim() == "}" {
            stack.pop();
        } else if stack.iter().map(String::as_str).eq(wanted.iter().copied())
            && line.trim_start().strip_prefix(name).is_some_and(|r| r.trim_start().starts_with('='))
        {
            let indent = &line[..line.len() - line.trim_start().len()];
            lines[i] = format!("{indent}{name} = {value}");
            return lines.join("\n") + "\n";
        }
    }
    if wanted.is_empty() {
        lines.insert(0, format!("{name} = {value}"));
        return lines.join("\n") + "\n";
    }
    match find_header(&lines, &wanted) {
        Some(h) => {
            lines.insert(h + 1, format!("{}{name} = {value}", "  ".repeat(wanted.len())));
            lines.join("\n") + "\n"
        }
        None => {
            let (parent, leaf) = block.rsplit_once('.').unwrap_or(("", block));
            set(&add_empty_block(text, parent, leaf), block, name, value)
        }
    }
}

/// Remove the attribute `name` of the block `block`.
pub(super) fn unset(text: &str, block: &str, name: &str) -> String {
    let wanted: Vec<&str> = if block.is_empty() { Vec::new() } else { block.split('.').collect() };
    let mut stack: Vec<String> = Vec::new();
    let mut out: Vec<&str> = Vec::new();
    for line in text.lines() {
        if let Some(n) = block_name(line) {
            stack.push(n.to_string());
        } else if line.trim() == "}" {
            stack.pop();
        } else if stack.iter().map(String::as_str).eq(wanted.iter().copied())
            && line.trim_start().strip_prefix(name).is_some_and(|r| r.trim_start().starts_with('='))
        {
            continue;
        }
        out.push(line);
    }
    out.join("\n") + "\n"
}

/// Remove a whole block with its lines.
pub(super) fn drop_block(text: &str, block: &str) -> String {
    let wanted: Vec<&str> = block.split('.').collect();
    let mut stack: Vec<String> = Vec::new();
    let mut skipping: Option<usize> = None;
    let mut out: Vec<&str> = Vec::new();
    for line in text.lines() {
        if let Some(n) = block_name(line) {
            stack.push(n.to_string());
            if skipping.is_none() && stack.iter().map(String::as_str).eq(wanted.iter().copied()) {
                skipping = Some(stack.len());
            }
        } else if line.trim() == "}" {
            if skipping == Some(stack.len()) {
                skipping = None;
                stack.pop();
                continue;
            }
            stack.pop();
        }
        if skipping.is_none() {
            out.push(line);
        }
    }
    out.join("\n") + "\n"
}

#[test]
fn the_edit_helpers_work() {
    let t = "a {\n  x = 1\n  b {\n    y = 2\n  }\n}\n";
    assert_eq!(set(t, "a", "x", "9"), "a {\n  x = 9\n  b {\n    y = 2\n  }\n}\n");
    assert_eq!(set(t, "a.b", "z", "3"), "a {\n  x = 1\n  b {\n    z = 3\n    y = 2\n  }\n}\n");
    assert!(set(t, "a.c", "w", "4").contains("  c {\n    w = 4\n  }"));
    assert!(set(t, "d", "w", "4").ends_with("d {\n  w = 4\n}\n"));
    assert_eq!(unset(t, "a.b", "y"), "a {\n  x = 1\n  b {\n  }\n}\n");
    assert_eq!(drop_block(t, "a.b"), "a {\n  x = 1\n}\n");
}

// 6.18 and 6.19: the two files of the profiles.

#[test]
fn p6_18_the_reference_of_the_profile_volume_passes_check_config() {
    let f = Fixture::new();
    let loaded = f.loaded(StorageProfile::Volume);
    assert_eq!(loaded.config.storage.profile(), StorageProfile::Volume);
    assert!(matches!(loaded.config.access, AccessConfig::Open));
    let events: Vec<&str> = loaded.warnings.iter().map(|w| w.event).collect();
    assert_eq!(events, ["access.mode_open"]);
    assert_eq!(loaded.config.server.max_page_items, 200);
    assert_eq!(loaded.config.storage.volume.id, "web");
    assert_eq!(loaded.config.storage.volume.excluded_dirs, ["secrets"]);
    let runner = loaded.config.runner.enabled().expect("runner enabled");
    assert!(runner.execute());
    assert_eq!(runner.allow_apply_in_open_mode, Some(false));
    assert_eq!(runner.playbooks.modules, ["ansible.builtin.template", "ansible.builtin.systemd_service"]);
    // No key store on the server: no `limits.max_stored_keys`.
    assert_eq!(loaded.config.limits.max_stored_keys, None);
}

#[test]
fn p6_19_the_reference_of_the_profile_postgres_passes_check_config() {
    let f = Fixture::new();
    let loaded = f.loaded(StorageProfile::Postgres);
    assert_eq!(loaded.config.storage.profile(), StorageProfile::Postgres);
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    let StorageBackend::Postgres(pg) = &loaded.config.storage.backend else { panic!("not postgres") };
    assert_eq!((pg.host.as_str(), pg.port, pg.database.as_str()), ("db-01.example.test", 5432, "pupitre"));
    assert_eq!(pg.user, "pupitre");
    assert_eq!(pg.password.expose(), "pg-secret-value");
    assert!(
        matches!(&pg.tls, PostgresTls::VerifyFull { server_name, ca_pem } if server_name == "db-01.example.test" && !ca_pem.is_empty())
    );
    assert_eq!(pg.max_connections, 8);
    let AccessConfig::Authzen { link, options_max_questions, options_page_items } = &loaded.config.access else {
        panic!("not authzen")
    };
    assert_eq!((*options_max_questions, *options_page_items), (200, 50));
    assert_eq!(link.pdp_token.expose(), "pdp-secret-value");
    assert!(link.pdp_ca_pem.is_some());
    // The server key store is on, so the default of `limits.max_stored_keys` applies (6.14).
    assert_eq!(loaded.config.limits.max_stored_keys, Some(64));
    // `runner.allow_apply_in_open_mode` is absent in the mode `authzen`.
    assert_eq!(loaded.config.runner.enabled().expect("enabled").allow_apply_in_open_mode, None);
}

#[test]
fn p6_16_a_not_loopback_listener_needs_allowed_hosts_and_a_loopback_one_gets_the_default_7_4() {
    let f = Fixture::new();
    let volume = f.loaded(StorageProfile::Volume);
    let names: Vec<String> = volume.config.server.allowed_hosts.iter().map(ToString::to_string).collect();
    assert_eq!(names, ["localhost", "127.0.0.1", "[::1]"]);
    let text = render_print_config(&volume);
    assert!(text.contains("server.allowed_hosts = [\"localhost\", \"127.0.0.1\", \"[::1]\"]  # default\n"), "{text}");
    assert!(!text.contains("base_path"), "{text}");
    assert!(text.find("server.ops_listen").unwrap() < text.find("server.allowed_hosts").unwrap());
    assert!(text.find("server.allowed_hosts").unwrap() < text.find("server.max_connections").unwrap());
    for listen in ["\"0.0.0.0:8080\"", "\"[::]:8080\"", "\"192.0.2.5:8080\""] {
        let base = set(&f.reference(StorageProfile::Volume), "server", "listen", listen);
        let errors = f.load_text(&base).unwrap_err();
        assert!(
            messages(&errors).contains(
                "server.allowed_hosts: missing attribute; necessary when `server.listen` is not a loopback address"
            ),
            "{listen}: {}",
            messages(&errors)
        );
        let ok = set(&base, "server", "allowed_hosts", "[\"pupitre.example.test\", \"edge.example.test:8443\"]");
        let loaded = f.load_text(&ok).unwrap_or_else(|e| panic!("{listen}: {}", messages(&e)));
        let names: Vec<String> = loaded.config.server.allowed_hosts.iter().map(ToString::to_string).collect();
        assert_eq!(names, ["pupitre.example.test", "edge.example.test:8443"]);
    }
}

#[test]
fn p6_15_item_9_a_bad_entry_of_the_allowed_hosts_stops_the_start() {
    let f = Fixture::new();
    let base = f.reference(StorageProfile::Volume);
    for (entry, needle) in [
        ("[\"*\"]", "found \"*\""),
        ("[\"*.example.test\"]", "found \"*.example.test\""),
        ("[\"example.test:0\"]", "found \"example.test:0\""),
        ("[\"::1\"]", "found \"::1\""),
        ("[\"a.example.test\", \"A.example.test\"]", "occurs two times"),
        ("[]", "a list of 1 to 32 texts"),
    ] {
        let errors = f.load_text(&set(&base, "server", "allowed_hosts", entry)).unwrap_err();
        let all = messages(&errors);
        assert!(all.contains("server.allowed_hosts") && all.contains(needle), "{entry}: {all}");
    }
}

// 6.22 `print-config`.

#[test]
fn p6_22_print_config_shows_the_value_and_the_source_of_each_key() {
    let f = Fixture::new();
    let loaded = f.loaded(StorageProfile::Volume);
    let text = render_print_config(&loaded);
    let key_file = f.dir.path().join("store-key").display().to_string();
    assert!(text.contains("server.listen = \"127.0.0.1:8080\"  # file\n"), "{text}");
    assert!(text.contains("server.max_connections = 1024  # default\n"));
    assert!(text.contains("storage.profile = volume (derived)\n"));
    assert!(text.contains(&format!("storage.secret_key = <hidden>  # file:{key_file}\n")));
    assert!(text.contains("storage.volume \"web\".path = \"/srv/ansible\"  # file\n"));
    assert!(text.contains("storage.read_only = false  # file\n"));
    assert!(text.contains("storage.volume \"web\".history_keep = 100  # file\n"));
    assert!(text.contains("storage.volume \"web\".rescan_interval = \"5s\"  # file\n"));
    assert!(text.contains("storage.volume \"web\".excluded_dirs = [\"secrets\"]  # file\n"));
    assert!(text.contains("storage.sqlite.max_bytes = 4294967296  # file\n"));
    assert!(text.contains("runner.ssh_ports = [22]  # default\n"));
    assert!(text.contains("runner.sandbox_read_paths = []  # default\n"));
    assert!(text.contains("runner.plan.timeout = \"60s\"  # default\n"));
    assert!(text.contains("limits.max_file_depth = 12  # default\n"));
    // A key that does not apply has no line: the postgres keys, the lease and the stored keys.
    for absent in [
        "storage.postgres",
        "runner.lease_ttl",
        "runner.input_ttl",
        "limits.max_stored_keys",
        "access.pdp",
        "telemetry.otlp",
    ] {
        assert!(!text.contains(absent), "{absent} in\n{text}");
    }
    // The line `storage.profile` is the first line of the block `storage` (6.22), after `telemetry`.
    let at = |needle: &str| text.find(needle).unwrap_or_else(|| panic!("no {needle}"));
    assert!(at("telemetry.enabled") < at("storage.profile"));
    assert!(at("storage.profile") < at("storage.secret_key"));
    assert!(at("storage.secret_key") < at("storage.volume \"web\".path"));
    assert!(at("storage.volume \"web\".history_keep") < at("storage.sqlite.path"));
    assert!(at("storage.sqlite.max_bytes") < at("access.mode"));
    assert!(at("access.mode") < at("runner.enabled"));
}

#[test]
fn p6_22_print_config_of_the_profile_postgres_shows_the_lease_and_the_stored_keys() {
    let f = Fixture::new();
    let text = render_print_config(&f.loaded(StorageProfile::Postgres));
    assert!(text.contains("storage.profile = postgres (derived)\n"), "{text}");
    assert!(text.contains("runner.lease_ttl = \"30s\"  # default\n"));
    assert!(text.contains("runner.input_ttl = \"2m\"  # default\n"));
    assert!(text.contains("limits.max_stored_keys = 64  # default\n"));
    assert!(text.contains("access.options_max_questions = 200  # default\n"));
    assert!(text.contains("storage.postgres.password = <hidden>  # file:"));
    assert!(text.contains("access.pdp.token = <hidden>  # file:"));
    assert!(text.contains("storage.postgres.user = \"pupitre\"  # file:"));
    assert!(!text.contains("pg-secret-value") && !text.contains("pdp-secret-value") && !text.contains(STORE_KEY));
    assert!(!text.contains("storage.sqlite") && !text.contains("rescan_interval"));
}

#[test]
fn p6_22_the_value_of_a_line_is_json_so_that_the_start_log_can_use_it_6_24() {
    let f = Fixture::new();
    for profile in [StorageProfile::Volume, StorageProfile::Postgres] {
        for entry in &f.loaded(profile).effective {
            if entry.value == HIDDEN_VALUE {
                continue;
            }
            let ok = entry.value.starts_with('"') && entry.value.ends_with('"')
                || entry.value.starts_with('[') && entry.value.ends_with(']')
                || entry.value == "true"
                || entry.value == "false"
                || entry.value.bytes().all(|b| b.is_ascii_digit());
            assert!(ok, "{} = {}", entry.key, entry.value);
            assert!(
                ["file", "default", DERIVED_SOURCE].contains(&entry.source.as_str())
                    || entry.source.starts_with("file:")
            );
        }
    }
}

#[test]
fn p6_22_a_value_from_the_environment_shows_the_source_env() {
    let f = Fixture::new();
    let base = f.reference(StorageProfile::Volume);
    let text = set(&unset(&base, "storage", "secret_key_file"), "storage", "secret_key_env", "\"PUPITRE_KEY\"");
    let loaded = f.load_with_env(&text, &[("PUPITRE_KEY", STORE_KEY)]).unwrap_or_else(|e| panic!("{}", messages(&e)));
    assert!(render_print_config(&loaded).contains("storage.secret_key = <hidden>  # env:PUPITRE_KEY\n"));
    assert_eq!(loaded.config.storage.secret_key.expose(), STORE_KEY);
}

// 6.20 read modes.

#[test]
fn p6_20_the_mode_storage_reads_the_values_of_the_block_storage_only() {
    let f = Fixture::new();
    let base = f.reference(StorageProfile::Postgres);
    // The token of the PDP names a variable that is not set. The mode All stops, the mode Storage does not.
    let text = set(&unset(&base, "access.pdp", "token_file"), "access.pdp", "token_env", "\"NOT_SET_VARIABLE\"");
    let all = messages(&f.load_text(&text).unwrap_err());
    assert!(all.contains("access.pdp.token_env") || all.contains("NOT_SET_VARIABLE"), "{all}");
    let storage = f.load_storage_text(&text, &[]).unwrap_or_else(|e| panic!("{}", messages(&e)));
    assert_eq!(storage.storage.profile(), StorageProfile::Postgres);
    let shown = render::render_entries(&storage.effective);
    assert!(shown.contains("access.pdp.token = <not read>  # env:NOT_SET_VARIABLE\n"), "{shown}");
    // Its form is still checked: two forms stop the start in both modes.
    let two = set(&text, "access.pdp", "token_file", "\"/x/y\"");
    assert!(f.load_storage_text(&two, &[]).is_err());
    // A value of the block `storage` that is not set stops the mode Storage.
    let storage_env = set(
        &unset(&base, "storage.postgres", "password_file"),
        "storage.postgres",
        "password_env",
        "\"NOT_SET_VARIABLE\"",
    );
    assert!(f.load_storage_text(&storage_env, &[]).is_err());
}

// 6.1 and 6.2: the environment is not a source.

#[test]
fn p6_2_rule_5_an_otel_variable_changes_nothing() {
    let f = Fixture::new();
    let base = f.reference(StorageProfile::Volume);
    let otel = [
        ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://192.0.2.1:4318"),
        ("OTEL_SERVICE_NAME", "other"),
        ("OTEL_SDK_DISABLED", "false"),
        ("HTTP_PROXY", "http://192.0.2.1:3128"),
    ];
    let with = f.load_with_env(&base, &otel).unwrap_or_else(|e| panic!("{}", messages(&e)));
    let without = f.load_text(&base).unwrap_or_else(|e| panic!("{}", messages(&e)));
    assert_eq!(with.effective, without.effective);
    assert_eq!(with.config.telemetry, TelemetryConfig::Disabled);
    // With the telemetry on, each value comes from the file.
    let on = set(&base, "telemetry", "enabled", "true");
    let on = set(&on, "telemetry", "otlp_endpoint", "\"http://otel.example.test:4318\"");
    let on = set(&on, "telemetry", "service_name", "\"pupitre\"");
    let on = set(&on, "telemetry", "export_interval", "\"15s\"");
    let loaded = f.load_with_env(&on, &otel).unwrap_or_else(|e| panic!("{}", messages(&e)));
    let TelemetryConfig::Enabled { otlp_endpoint, service_name, .. } = loaded.config.telemetry else { panic!("off") };
    assert_eq!((otlp_endpoint.as_str(), service_name.as_str()), ("http://otel.example.test:4318", "pupitre"));
    assert!(loaded.warnings.iter().any(|w| w.event == "telemetry.plain_http"));
}

// The settings of the runner.

#[test]
fn p6_12_the_settings_of_the_runner_come_from_the_keys() {
    let f = Fixture::new();
    let volume = f.loaded(StorageProfile::Volume);
    let s = volume.config.runner.enabled().expect("enabled").settings().expect("the runner node");
    assert!(s.enabled && s.execute && !s.allow_apply_in_open_mode);
    assert_eq!((s.max_hosts, s.max_parallel, s.runs_keep, s.forks), (100, 1, 1000, 5));
    assert_eq!(s.work_dir, Path::new("/var/lib/pupitre/runner"));
    assert_eq!(s.secrets_dir, Path::new("/run/pupitre"));
    assert_eq!(s.ansible_playbook, Path::new("/usr/bin/ansible-playbook"));
    assert_eq!(s.ssh_kex_policy, pupitre_runner::settings::KexPolicy::Prefer);
    assert_eq!(s.run_timeout, std::time::Duration::from_secs(7200));
    assert_eq!(s.sandbox, pupitre_runner::settings::SandboxMode::Landlock);
    assert_eq!(s.cgroup, pupitre_runner::settings::CgroupMode::NoCgroup);
    assert_eq!(s.ssh_ports, [22]);
    assert_eq!(s.key_types.iter().map(|k| k.name()).collect::<Vec<_>>(), ["ed25519", "ecdsa-p256"]);
    assert_eq!((s.lease_ttl, s.input_ttl), (None, None));
    assert_eq!((s.key_rsa_min_bits, s.stored_key_max_age), (None, Some(std::time::Duration::from_secs(720 * 3600))));
    assert_eq!(s.plan, pupitre_runner::settings::PlanLimits::default());
    assert_eq!((s.server_key_store, s.browser_key_store, s.key_min_kdf_rounds), (false, true, 100));

    let postgres = f.loaded(StorageProfile::Postgres);
    let s = postgres.config.runner.enabled().expect("enabled").settings().expect("the runner node");
    assert_eq!(s.lease_ttl, Some(std::time::Duration::from_secs(30)));
    assert_eq!(s.input_ttl, Some(std::time::Duration::from_secs(120)));
    assert_eq!(s.key_rsa_min_bits, Some(3072));
    assert_eq!(s.cgroup, pupitre_runner::settings::CgroupMode::Delegated);
    assert!(s.server_key_store);
}

#[test]
fn p6_12_an_instance_that_is_not_a_runner_node_has_no_settings_and_no_node_key() {
    let f = Fixture::new();
    let mut text = set(&f.reference(StorageProfile::Postgres), "runner", "execute", "false");
    // The keys of the runner node are forbidden now.
    let errors = f.load_text(&text).unwrap_err();
    assert!(
        messages(&errors).contains("runner.secrets_dir: not permitted when `runner.execute` is false"),
        "{}",
        messages(&errors)
    );
    for key in ["secrets_dir", "ansible_playbook", "known_hosts_file", "ssh_kex_policy"] {
        text = unset(&text, "runner", key);
    }
    let loaded = f.load_text(&text).unwrap_or_else(|e| panic!("{}", messages(&e)));
    let runner = loaded.config.runner.enabled().expect("enabled");
    assert!(!runner.execute() && runner.node.is_none() && runner.settings().is_none());
    assert_eq!(runner.instance.max_hosts, 100);
}

#[test]
fn p6_12_a_disabled_runner_has_no_other_key_and_no_playbooks_block() {
    let f = Fixture::new();
    let base = f.reference(StorageProfile::Volume);
    let mut text = base.clone();
    for key in [
        "execute",
        "allow_apply_in_open_mode",
        "max_hosts",
        "work_dir",
        "secrets_dir",
        "ansible_playbook",
        "ansible_python",
        "path",
        "known_hosts_file",
        "ssh_kex_policy",
        "run_timeout",
        "sandbox",
        "cgroup",
        "collections_paths",
        "key_types",
        "key_require_passphrase",
        "key_min_kdf_rounds",
        "server_key_store",
        "browser_key_store",
        "stored_key_max_age",
    ] {
        text = unset(&text, "runner", key);
    }
    text = set(&text, "runner", "enabled", "false");
    // The block `playbooks` is forbidden when the runner is off.
    let errors = f.load_text(&text).unwrap_err();
    assert!(messages(&errors).contains("playbooks"), "{}", messages(&errors));
    let text = drop_block(&text, "playbooks");
    let loaded = f.load_text(&text).unwrap_or_else(|e| panic!("{}", messages(&e)));
    assert!(matches!(loaded.config.runner, RunnerConfig::Disabled));
    assert!(!render_print_config(&loaded).contains("runner.forks"));
}

#[test]
fn p6_14_the_limits_are_read_and_give_the_folder_limits() {
    let f = Fixture::new();
    let text = set(&f.reference(StorageProfile::Volume), "limits", "max_file_depth", "9");
    let loaded = f.load_text(&text).unwrap_or_else(|e| panic!("{}", messages(&e)));
    let folder = loaded.config.limits.folder_limits();
    assert_eq!((folder.max_file_depth, folder.max_volume_files, folder.max_yaml_depth), (9, 20_000, 32));
    assert_eq!(loaded.config.limits.max_run_vars, 200);
}

// 6.28 limits of the file.

#[test]
fn p6_28_the_limits_of_the_file() {
    let f = Fixture::new();
    let base = f.reference(StorageProfile::Volume);
    // 130 unknown attributes: 100 errors, then one line.
    let mut many = base.clone();
    for i in 0..130 {
        many = set(&many, "log", &format!("unknown_{i}"), "1");
    }
    let errors = f.load_text(&many).unwrap_err();
    assert_eq!(errors.len(), 101);
    assert_eq!(errors[100].to_string(), "and 30 more errors");
    // A file of more than 1 MiB.
    let big = format!("{base}# {}\n", "x".repeat(1_048_576));
    let errors = f.load_text(&big).unwrap_err();
    assert!(messages(&errors).contains("1048576"), "{}", messages(&errors));
    // A file of exactly 1 MiB passes.
    let head = format!("{base}# ");
    let exact = format!("{head}{}\n", "x".repeat(1_048_576 - head.len() - 1));
    assert_eq!(exact.len(), 1_048_576);
    f.load_text(&exact).unwrap_or_else(|e| panic!("{}", messages(&e)));
    // A content of a `_file` value of more than 65,536 bytes.
    let long = f.write("long", &"a".repeat(65_537));
    let text = set(&base, "storage", "secret_key_file", &format!("\"{long}\""));
    assert!(messages(&f.load_text(&text).unwrap_err()).contains("65536"));
}

#[test]
fn p6_3_the_syntax_is_a_closed_subset() {
    let f = Fixture::new();
    let base = f.reference(StorageProfile::Volume);
    for (block, key, value) in [
        ("server", "max_connections", "\"1024\""),
        ("server", "max_connections", "1024.0"),
        ("server", "max_connections", "var.x"),
        ("server", "max_connections", "1 + 1"),
        ("server", "max_connections", "null"),
        ("server", "idle_timeout", "\"1m30s\""),
        ("server", "idle_timeout", "\"1.5s\""),
        ("server", "idle_timeout", "\"30\""),
        ("server", "idle_timeout", "30"),
        ("server", "max_request_bytes", "\"1MiB\""),
        ("log", "level", "info"),
        ("telemetry", "enabled", "\"true\""),
    ] {
        assert!(f.load_text(&set(&base, block, key, value)).is_err(), "{key} = {value}");
    }
    // A duplicate attribute and a duplicate block.
    assert!(f.load_text(&format!("{base}\nlog {{\n  level = \"info\"\n}}\n")).is_err());
    let twice = set(&set(&base, "log", "level", "\"info\""), "log", "level", "\"debug\"");
    assert!(f.load_text(&twice).is_ok(), "the helper replaces the line");
    let dup = base.replacen("level = \"info\"", "level = \"info\"\n  level = \"debug\"", 1);
    assert!(messages(&f.load_text(&dup).unwrap_err()).contains("level"));
}

#[test]
fn p6_3_a_block_of_the_old_model_is_an_unknown_block() {
    let f = Fixture::new();
    for block in ["github", "backend", "command", "environment"] {
        let text = format!("{}\n{block} {{\n}}\n", f.reference(StorageProfile::Volume));
        let all = messages(&f.load_text(&text).unwrap_err());
        assert!(all.contains("unknown block"), "{block}: {all}");
    }
}

/// 6.10, 6.11: the secret keys have bounds, and the engine tests them on the content of the `_file` value. The
/// generic test of the bounds skips the secrets.
#[test]
fn p6_10_the_bounds_of_a_secret_apply_to_the_content_of_its_file() {
    let f = Fixture::new();
    let base = f.reference(StorageProfile::Postgres);
    for (block, name, min, max, bad) in
        [("storage.postgres", "password", 1usize, 1024usize, "a b"), ("access.pdp", "token", 1, 4096, "a b")]
    {
        let key = format!("{block}.{name}");
        let load = |content: &str| {
            let path = f.write(&format!("{name}-secret"), content);
            f.load_text(&set(&base, block, &format!("{name}_file"), &format!("\"{path}\"")))
        };
        for content in [&"a".repeat(min), &"a".repeat(max)] {
            load(content).unwrap_or_else(|e| panic!("{key} with {} bytes: {}", content.len(), messages(&e)));
        }
        for content in ["".to_string(), "a".repeat(max + 1)] {
            let all = messages(&load(&content).unwrap_err());
            assert!(all.contains(&key), "{key} with {} bytes: {all}", content.len());
            assert!(!all.contains(&content) || content.is_empty(), "the error shows the secret: {all}");
        }
        if name == "token" {
            let all = messages(&load(bad).unwrap_err());
            assert!(all.contains(&key), "{all}");
        }
    }
}
