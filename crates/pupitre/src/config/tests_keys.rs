// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tests of each key of the table (6.7 to 6.14): the range, the type, the forms and the modes.
//! They check stage 1 only, with the engine, on a small file for each key.

use hclconf::value::{format_duration, json_string};
use hclconf::{Applies, Forms, KeyDesc, Kind, TextRule};

use super::keys::{SCHEMA, scope_of};
use super::tests::*;
use super::*;

/// The text of a file that is valid for stage 1 and that can hold the key.
fn base_for(f: &Fixture, key: &KeyDesc) -> String {
    let path = key.path;
    let postgres = scope_of(path) == Scope::Postgres
        || path.starts_with("access.identity.")
        || path.starts_with("access.pdp.")
        || path.starts_with("access.options_")
        || path == "runner.key_rsa_min_bits";
    let mut text = f.reference(if postgres { StorageProfile::Postgres } else { StorageProfile::Volume });
    if path.starts_with("telemetry.") && path != "telemetry.enabled" {
        text = set(&text, "telemetry", "enabled", "true");
        for (k, v) in [
            ("otlp_endpoint", "\"http://otel.example.test:4318\""),
            ("service_name", "\"pupitre\""),
            ("export_interval", "\"15s\""),
        ] {
            text = set(&text, "telemetry", k, v);
        }
    }
    text
}

/// The key as the engine shows it in an error.
fn shown(path: &str) -> String {
    match path.strip_prefix("storage.volume.") {
        Some(rest) => format!("storage.volume \"web\".{rest}"),
        None => path.to_string(),
    }
}

/// The text of the file with the key set to `value`, and the errors of stage 1 for this key.
fn stage1(f: &Fixture, key: &KeyDesc, base: &str, name: &str, value: &str) -> Vec<String> {
    let block = key.block_path();
    let mut base = base.to_string();
    if name == key.name() && key.forms == Forms::Vef {
        // The file of the fixture gives the key with another form: remove it.
        base = unset(&unset(&base, block, &format!("{name}_file")), block, &format!("{name}_env"));
    }
    let text = set(&base, block, name, value);
    let env = env(&[]);
    match hclconf::check_text(&text, &SCHEMA, &env) {
        Ok(_) => Vec::new(),
        Err(errors) => {
            let wanted = shown(key.path);
            let wanted_attr = format!("{}.{}", block_display(block), name);
            let _ = f;
            let block = block_display(block);
            errors
                .iter()
                .filter(|e| e.key == wanted || e.key == wanted_attr || e.key == block)
                .map(ToString::to_string)
                .collect()
        }
    }
}

fn block_display(block: &str) -> String {
    match block.strip_prefix("storage.volume") {
        Some(rest) => format!("storage.volume \"web\"{rest}"),
        None => block.to_string(),
    }
}

fn dns_of(len: usize) -> String {
    // Labels of 60 characters, joined by dots, and a last label for the rest.
    let mut parts: Vec<String> = Vec::new();
    let mut left = len;
    while left > 61 {
        parts.push("a".repeat(60));
        left -= 61;
    }
    parts.push("a".repeat(left));
    parts.join(".")
}

/// A text of `len` bytes that passes the rule.
fn text_of(rule: TextRule, len: usize) -> String {
    match rule {
        TextRule::DnsName | TextRule::HostOrIp => dns_of(len),
        _ => "a".repeat(len),
    }
}

fn quoted(text: &str) -> String {
    json_string(text)
}

#[test]
fn p6_7_each_key_accepts_the_two_ends_of_its_range_and_refuses_the_values_beyond() {
    let f = Fixture::new();
    let mut checked = 0;
    for key in SCHEMA.keys {
        if key.secret {
            continue;
        }
        let base = base_for(&f, key);
        let name = key.name();
        let ok = |value: String| {
            let errors = stage1(&f, key, &base, name, &value);
            assert!(errors.is_empty(), "{} = {value}: {errors:?}", key.path);
        };
        let bad = |value: String| {
            let errors = stage1(&f, key, &base, name, &value);
            assert!(!errors.is_empty(), "{} = {value} is accepted", key.path);
            assert!(errors.iter().any(|e| e.contains("expected")), "{} = {value}: {errors:?}", key.path);
        };
        match key.kind {
            Kind::Integer { min, max } | Kind::Size { min, max } => {
                ok(min.to_string());
                ok(max.to_string());
                if min > 0 {
                    bad((min - 1).to_string());
                }
                bad((max + 1).to_string());
            }
            Kind::Duration { min_ms, max_ms } => {
                ok(quoted(&format_duration(min_ms)));
                ok(quoted(&format_duration(max_ms)));
                if min_ms > 0 {
                    bad(quoted(&format!("{}ms", min_ms - 1)));
                }
                bad(quoted(&format!("{}ms", max_ms + 1)));
            }
            Kind::Bool => {
                ok("true".to_string());
                ok("false".to_string());
            }
            Kind::Enum(values) => {
                for v in values {
                    ok(quoted(v));
                }
                bad(quoted("other"));
                bad(quoted(&values[0].to_uppercase()));
            }
            Kind::Text { min, max, rule } => {
                ok(quoted(&text_of(rule, min.max(1))));
                ok(quoted(&text_of(rule, max)));
                if min > 1 {
                    bad(quoted(&text_of(rule, min - 1)));
                }
                bad(quoted(&text_of(rule, max + 1)));
                if matches!(rule, TextRule::NoControl | TextRule::NoControlNoSpace | TextRule::PrintableAscii) {
                    bad(quoted("a\u{1}b"));
                }
                if matches!(rule, TextRule::NoControlNoSpace) {
                    bad(quoted("a b"));
                }
            }
            Kind::TextList { min_items, max_items, item_min, item_max, rule } => {
                let list = |n: usize, len: usize| format!("[{}]", vec![quoted(&text_of(rule, len)); n].join(", "));
                // The items of this list can be equal at stage 1: only stage 2 checks that they are unique.
                ok(list(min_items, item_min.max(1)));
                ok(list(max_items, item_max));
                if min_items > 0 {
                    bad(list(min_items - 1, item_min.max(1)));
                }
                bad(list(max_items + 1, item_min.max(1)));
                bad(list(max_items.max(1), item_max + 1));
                bad(quoted("single"));
            }
            Kind::IntList { min_items, max_items, item_min, item_max } => {
                let list = |n: usize, v: u64| format!("[{}]", vec![v.to_string(); n].join(", "));
                ok(list(min_items, item_min));
                ok(list(max_items, item_max));
                bad(list(min_items - 1, item_min));
                bad(list(max_items + 1, item_min));
                bad(list(1, item_max + 1));
                if item_min > 0 {
                    bad(list(1, item_min - 1));
                }
            }
            Kind::Path { max } => {
                ok(quoted("/a/b"));
                ok(quoted(&format!("/{}", "a".repeat(max - 1))));
                bad(quoted("a/b"));
                bad(quoted(&format!("/{}", "a".repeat(max))));
                bad(quoted("/a\0b"));
            }
            Kind::SocketAddr => {
                ok(quoted("127.0.0.1:1"));
                ok(quoted("[::1]:65535"));
                bad(quoted("localhost:80"));
                bad(quoted("127.0.0.1"));
                bad(quoted("127.0.0.1:080"));
                bad(quoted("0:0:0:0:0:0:0:1"));
            }
        }
        checked += 1;
    }
    assert_eq!(checked, SCHEMA.keys.len() - 3, "the three secrets are tested with the forms");
}

fn wrong_type_for(kind: Kind) -> &'static str {
    match kind {
        Kind::Integer { .. } | Kind::Size { .. } => "\"5\"",
        Kind::Duration { .. } => "30",
        Kind::Bool => "\"true\"",
        Kind::Enum(_) | Kind::Text { .. } | Kind::Path { .. } | Kind::SocketAddr => "5",
        Kind::TextList { .. } | Kind::IntList { .. } => "\"a\"",
    }
}

#[test]
fn p6_2_rule_3_a_value_of_another_type_is_not_changed() {
    let f = Fixture::new();
    for key in SCHEMA.keys {
        let base = base_for(&f, key);
        let errors = stage1(&f, key, &base, key.name(), wrong_type_for(key.kind));
        if key.secret {
            // A secret in clear text is refused for any type, and the value is never shown.
            assert!(
                errors.iter().all(|e| e.contains("accepts only") && e.contains("(value hidden)")),
                "{}: {errors:?}",
                key.path
            );
            assert!(!errors.is_empty());
            continue;
        }
        assert!(!errors.is_empty() && errors.iter().all(|e| e.contains("expected")), "{}: {errors:?}", key.path);
        // Other wrong forms: a list, a number, a function call.
        for bad in ["[1]", "1.5", "max(1, 2)", "true"] {
            if (bad == "true" && matches!(key.kind, Kind::Bool))
                || (bad == "[1]" && matches!(key.kind, Kind::IntList { item_min: 0..=1, .. }))
            {
                continue;
            }
            let errors = stage1(&f, key, &base, key.name(), bad);
            assert!(!errors.is_empty(), "{} = {bad}", key.path);
        }
    }
}

#[test]
fn p6_5_each_key_accepts_the_forms_of_the_table_and_no_other() {
    let f = Fixture::new();
    for key in SCHEMA.keys {
        let base = base_for(&f, key);
        let name = key.name();
        match key.forms {
            Forms::V => {
                for (suffix, value) in [("_env", "\"VAR\""), ("_file", "\"/x\"")] {
                    let attr = format!("{name}{suffix}");
                    let errors = stage1(&f, key, &base, &attr, value);
                    assert!(
                        errors.iter().any(|e| e.contains(&format!("`{name}` accepts only a value in the file"))),
                        "{}{suffix}: {errors:?}",
                        key.path
                    );
                }
            }
            Forms::Ef => {
                let errors = stage1(&f, key, &base, name, "\"x\"");
                assert!(errors.iter().any(|e| e.contains("accepts only")), "{}: {errors:?}", key.path);
                assert!(errors.iter().all(|e| !e.contains("\"x\"")), "{}: {errors:?}", key.path);
            }
            Forms::Vef => {
                // The three forms are known to the engine: the error is about the missing variable or file, not about the form.
                for (suffix, value) in [("_env", "\"VAR\""), ("_file", "\"/absent\"")] {
                    let attr = format!("{name}{suffix}");
                    let errors = stage1(&f, key, &base, &attr, value);
                    assert!(errors.iter().all(|e| !e.contains("accepts only")), "{}{suffix}: {errors:?}", key.path);
                }
            }
        }
        // The attribute names that are not the key.
        let errors = stage1(&f, key, &base, &format!("{name}_x"), "1");
        assert!(errors.iter().any(|e| e.contains("unknown attribute")), "{}_x: {errors:?}", key.path);
    }
    // The text keys that accept the forms E and F are the text keys of 6.8 to 6.14.
    let vef: Vec<&str> = SCHEMA.keys.iter().filter(|k| k.forms == Forms::Vef).map(|k| k.path).collect();
    assert_eq!(
        vef,
        ["telemetry.otlp_endpoint", "storage.postgres.user", "access.identity.public_keys", "access.pdp.url"]
    );
    let ef: Vec<&str> = SCHEMA.keys.iter().filter(|k| k.forms == Forms::Ef).map(|k| k.path).collect();
    assert_eq!(ef, ["storage.secret_key", "storage.postgres.password", "access.pdp.token"]);
}

/// A valid value for a key, for the test of the modes.
fn sample(kind: Kind) -> String {
    match kind {
        Kind::Integer { min, .. } | Kind::Size { min, .. } => min.to_string(),
        Kind::Duration { min_ms, .. } => quoted(&format_duration(min_ms)),
        Kind::Bool => "true".to_string(),
        Kind::Enum(v) => quoted(v[0]),
        Kind::Text { min, rule, .. } => quoted(&text_of(rule, min.max(1))),
        Kind::Path { .. } => quoted("/a/b"),
        Kind::SocketAddr => quoted("127.0.0.1:1"),
        Kind::TextList { min_items, rule, .. } => {
            format!("[{}]", vec![quoted(&text_of(rule, 1)); min_items.max(1)].join(", "))
        }
        Kind::IntList { min_items, item_min, .. } => {
            format!("[{}]", vec![item_min.to_string(); min_items.max(1)].join(", "))
        }
    }
}

#[test]
fn p6_7_a_key_that_does_not_apply_is_forbidden_when_the_runner_is_off() {
    let f = Fixture::new();
    let mut seen = 0;
    for key in SCHEMA.keys {
        let (Applies::When(terms) | Applies::WhenOptional(terms)) = key.applies else { continue };
        if terms.first().map(|t| (t.key, t.equals)) != Some(("runner.enabled", "true")) || key.path == "runner.execute"
        {
            continue;
        }
        if key.secret || key.forms != Forms::V {
            continue;
        }
        let base = set(&f.reference(StorageProfile::Volume), "runner", "enabled", "false");
        let errors = stage1(&f, key, &base, key.name(), &sample(key.kind));
        assert!(
            errors.iter().any(|e| e.contains("not permitted when `runner.enabled` is false")),
            "{}: {errors:?}",
            key.path
        );
        seen += 1;
    }
    // 6.12 lists these keys as the keys of each instance and of the runner node, and `runner.plan`.
    assert!(seen >= 38, "{seen}");
}

#[test]
fn p6_7_a_key_of_the_runner_node_is_forbidden_when_the_instance_does_not_execute() {
    let f = Fixture::new();
    let node: Vec<&str> = SCHEMA
        .keys
        .iter()
        .filter(|k| matches!(k.applies, Applies::When(t) | Applies::WhenOptional(t) if t.len() == 2 && t[1].key == "runner.execute"))
        .map(|k| k.path)
        .collect();
    assert_eq!(
        node,
        [
            "runner.runs_keep",
            "runner.secrets_dir",
            "runner.ansible_playbook",
            "runner.known_hosts_file",
            "runner.ssh_kex_policy",
            "runner.cancel_grace",
            "runner.lease_ttl",
            "runner.max_log_bytes",
            "runner.max_events",
            "runner.max_event_bytes",
            "runner.ssh_connect_timeout"
        ]
    );
    for path in node {
        let key = SCHEMA.key(path).unwrap();
        let base = set(&f.reference(StorageProfile::Postgres), "runner", "execute", "false");
        let errors = stage1(&f, key, &base, key.name(), &sample(key.kind));
        assert!(
            errors.iter().any(|e| e.contains("not permitted when `runner.execute` is false")),
            "{path}: {errors:?}"
        );
    }
}

#[test]
fn p6_7_the_blocks_and_the_keys_of_the_mode_authzen_and_of_the_telemetry() {
    let f = Fixture::new();
    // The blocks `access.identity` and `access.pdp` are forbidden in the mode `open`, necessary in `authzen`.
    let vol = f.reference(StorageProfile::Volume);
    let with_identity = set(&vol, "access.identity", "header", "\"X-Id\"");
    let errors = hclconf::check_text(&with_identity, &SCHEMA, &env(&[])).unwrap_err();
    assert!(
        messages(&errors).contains("access.identity: not permitted when `access.mode` is \"open\""),
        "{}",
        messages(&errors)
    );
    let pg = f.reference(StorageProfile::Postgres);
    for block in ["access.identity", "access.pdp"] {
        let errors = hclconf::check_text(&drop_block(&pg, block), &SCHEMA, &env(&[])).unwrap_err();
        assert!(messages(&errors).contains(&format!("{block}: missing block")), "{}", messages(&errors));
    }
    // The block `storage.postgres.tls`.
    let errors = hclconf::check_text(&drop_block(&pg, "storage.postgres.tls"), &SCHEMA, &env(&[])).unwrap_err();
    assert!(messages(&errors).contains("storage.postgres.tls: missing block"), "{}", messages(&errors));
    let disabled = set(&pg, "storage.postgres", "sslmode", "\"disable\"");
    let errors = hclconf::check_text(&disabled, &SCHEMA, &env(&[])).unwrap_err();
    assert!(messages(&errors).contains("storage.postgres.tls: not permitted"), "{}", messages(&errors));
    assert!(f.load_text(&drop_block(&disabled, "storage.postgres.tls")).is_ok());
    // The keys of the telemetry are necessary when it is on.
    let on = set(&vol, "telemetry", "enabled", "true");
    let all = errors_of_text(&on);
    for key in ["otlp_endpoint", "service_name", "export_interval"] {
        assert!(all.contains(&format!("telemetry.{key}: missing attribute")), "{all}");
    }
    assert!(
        errors_of_text(&set(&vol, "telemetry", "service_name", "\"x\""))
            .contains("telemetry.service_name: not permitted")
    );
}

fn errors_of_text(text: &str) -> String {
    messages(&hclconf::check_text(text, &SCHEMA, &env(&[])).unwrap_err())
}

#[test]
fn p6_2_a_key_that_sets_exposure_identity_storage_access_or_the_runner_has_no_default() {
    // 6.2: examples of keys with no default.
    let defaults: Vec<&str> = super::keys::DEFAULT_KEYS.to_vec();
    for path in [
        "server.listen",
        "server.ops_listen",
        "server.base_path",
        "storage.volume.path",
        "storage.sqlite.path",
        "access.mode",
        "runner.enabled",
        "runner.max_hosts",
        "runner.sandbox",
        "runner.cgroup",
        "runner.ssh_kex_policy",
        "runner.work_dir",
        "log.level",
        "telemetry.enabled",
        "storage.secret_key",
        "playbooks.modules",
    ] {
        assert!(!defaults.contains(&path), "{path} has a default");
    }
    // The other keys with no default are all necessary when they apply (6.7).
    for key in SCHEMA.keys {
        if !defaults.contains(&key.path) {
            assert!(!key.description.contains("The default is"), "{}", key.path);
        }
    }
}
