// SPDX-License-Identifier: MIT OR Apache-2.0
//! Stage 3 (6.16): the contradictions between keys. And the warnings (6.17).

use std::path::Path;

use hclconf::value::json_string;
use hclconf::{ConfigError, Ref, Source};

use super::keys::SCHEMA;
use super::reach::{C6, FileItem, ListItem, NAMED_FILE_KEYS, PathItem, c6_errors};
use super::url::parse_http_url;
use super::{View, Warning};

/// The value of a duration key, or its default (6.16: a rule that names a key with a default
/// applies to the default when the key is absent).
fn duration_or_default(v: &View<'_>, path: &str) -> Option<std::time::Duration> {
    v.duration(path).or_else(|| match SCHEMA.key(path)?.doc_ref {
        Ref::Str(s) => hclconf::value::parse_duration(s).map(std::time::Duration::from_millis),
        _ => None,
    })
}

fn int_or_default(v: &View<'_>, path: &str) -> Option<u64> {
    v.int(path).or_else(|| match SCHEMA.key(path)?.doc_ref {
        Ref::Int(n) => Some(n),
        _ => None,
    })
}

fn path_item(v: &View<'_>, key: &'static str) -> Option<PathItem> {
    let k = v.key(key)?;
    let value = v.text(key)?.to_string();
    Some(PathItem { key, display: k.display.clone(), shown: value.clone(), value, line: Some(k.line) })
}

/// C6 on the paths as the file writes them (stage 3). The fixed paths of the sandbox apply to an instance with
/// `runner.enabled = true` only: the sandbox exists there only (4.20, 7.2 rule 6). The start check does the same
/// tests after `realpath` (`reach::check`).
fn c6(v: &View<'_>, config_file: &Path, errors: &mut Vec<ConfigError>) {
    // In the profile `postgres`, the seed folder takes the place of the volume folder (6.16).
    let postgres = v.has_block("storage.postgres");
    let first: Vec<PathItem> = [
        if postgres { "storage.postgres.seed_path" } else { "storage.volume.path" },
        "storage.sqlite.path",
        "runner.work_dir",
        "runner.secrets_dir",
    ]
    .into_iter()
    .filter_map(|k| path_item(v, k))
    .collect();
    let mut lists: Vec<ListItem> = Vec::new();
    for key in ["runner.sandbox_read_paths", "runner.collections_paths"] {
        if let (Some(k), Some(items)) = (v.key(key), v.texts(key)) {
            lists.push(ListItem {
                key,
                items: items.into_iter().map(|i| (i.to_string(), i.to_string())).collect(),
                line: Some(k.line),
            });
        }
    }
    let mut files = vec![FileItem {
        what: "the configuration file".to_string(),
        shown: config_file.display().to_string(),
        value: config_file.display().to_string(),
        secret: false,
    }];
    for key in v.checked.keys() {
        if let Source::FileOf(path) = &key.source {
            files.push(FileItem {
                what: format!("`{}`", key.display),
                shown: path.clone(),
                value: path.clone(),
                secret: key.secret,
            });
        }
    }
    let named: Vec<FileItem> = NAMED_FILE_KEYS
        .into_iter()
        .filter_map(|key| {
            let value = v.text(key)?.to_string();
            Some(FileItem { what: format!("`{key}`"), shown: value.clone(), value, secret: false })
        })
        .collect();
    let fixed = if v.bool("runner.enabled") == Some(true) {
        pupitre_runner::child::sandbox::fixed_paths().into_iter().map(str::to_string).collect()
    } else {
        Vec::new()
    };
    errors.extend(c6_errors(&C6 { first, lists, files, named, fixed }));
}

fn storage_profile(v: &View<'_>, errors: &mut Vec<ConfigError>) {
    let (sqlite, postgres) = (v.has_block("storage.sqlite"), v.has_block("storage.postgres"));
    // C3
    if sqlite && postgres {
        errors.push(ConfigError::new(
            "storage",
            "expected the block \"sqlite\" or the block \"postgres\", found both. The two profiles never mix.",
            None,
        ));
    } else if !sqlite && !postgres {
        errors.push(ConfigError::new(
            "storage",
            "expected the block \"sqlite\" or the block \"postgres\", found none",
            None,
        ));
    }
    // C4
    let labels = v.checked.labels("storage.volume");
    if labels.len() != 1 {
        let message = if labels.is_empty() {
            "expected exactly one block, found none".to_string()
        } else {
            let names: Vec<String> = labels.iter().map(|l| json_string(l)).collect();
            format!("expected exactly one block, found {} (labels {})", labels.len(), names.join(", "))
        };
        errors.push(ConfigError::new("storage.volume", message, None));
    }
    if sqlite == postgres {
        return;
    }
    // C5
    let line = |path: &str| v.key(path).map(|k| k.line);
    // The key is in the form of `print-config`, with the label of the block (6.16).
    for path in ["storage.volume.path", "storage.volume.rescan_interval"] {
        if postgres && let Some(k) = v.key(path) {
            errors.push(ConfigError::at(
                k.display.clone(),
                "not permitted with storage.postgres (the files are in PostgreSQL)",
                k.line,
            ));
        }
    }
    if sqlite && v.key("storage.volume.path").is_none() && v.has_block("storage.volume") {
        errors.push(ConfigError::new(
            super::display_of(v, "storage.volume.path"),
            "necessary with storage.sqlite",
            None,
        ));
    }
    // The necessary keys of the block of the profile. The engine cannot see them, as it reads no profile.
    let wanted: &[&str] = if sqlite {
        &["storage.volume.rescan_interval", "storage.sqlite.path", "storage.sqlite.max_bytes"]
    } else {
        &[
            "storage.postgres.host",
            "storage.postgres.port",
            "storage.postgres.database",
            "storage.postgres.user",
            "storage.postgres.password",
            "storage.postgres.tls_mode",
            "storage.postgres.max_connections",
            "storage.postgres.connect_timeout",
            "storage.postgres.statement_timeout",
            "storage.postgres.poll_interval",
        ]
    };
    for path in wanted {
        if v.key(path).is_none()
            && let Some(key) = super::SCHEMA.key(path)
        {
            // The key of the volume shows the label of its block (6.16).
            errors.push(ConfigError::new(super::display_of(v, path), missing_key_message(key), None));
        }
    }
    // C10
    if sqlite {
        for path in ["runner.lease_ttl", "runner.input_ttl"] {
            if v.key(path).is_some() {
                errors.push(ConfigError::new(
                    path,
                    "not permitted with storage.sqlite (one instance, no lease)",
                    line(path),
                ));
            }
        }
        // C2
        if v.bool("runner.enabled") == Some(true)
            && let Some(k) = v.key("runner.execute")
            && v.bool("runner.execute") == Some(false)
        {
            errors.push(ConfigError::at(
                k.display.clone(),
                "expected true with storage.sqlite (the one instance is the runner node), found false",
                k.line,
            ));
        }
    }
}

/// The text of a Boolean mode that the file gives, or `None`.
fn read_only(v: &View<'_>) -> Option<bool> {
    v.bool("storage.read_only")
}

/// C17 to C20 (6.16): the rules of `storage.read_only` and of `storage.postgres.tls_mode`.
fn storage_modes(v: &View<'_>, errors: &mut Vec<ConfigError>) {
    let ro = read_only(v);
    // C17
    if ro == Some(true)
        && let Some(k) = v.key("storage.postgres.seed_path")
    {
        errors.push(ConfigError::at(
            k.display.clone(),
            "not permitted with storage.read_only = true (a read-only store takes no seed)",
            k.line,
        ));
    }
    // C18
    match (ro, v.key("storage.volume.history_keep")) {
        (Some(true), Some(k)) => errors.push(ConfigError::at(
            k.display.clone(),
            "not permitted with storage.read_only = true (a read-only store keeps no version)",
            k.line,
        )),
        (Some(false), None) if v.has_block("storage.volume") => errors.push(ConfigError::new(
            super::display_of(v, "storage.volume.history_keep"),
            "missing attribute; expected an integer from 1 to 10000, necessary with storage.read_only = false",
            v.key("storage.read_only").map(|k| k.line),
        )),
        _ => {}
    }
    if !v.has_block("storage.postgres") {
        return;
    }
    let (ca_file, server_name) = (v.key("storage.postgres.ca_file"), v.key("storage.postgres.server_name"));
    match v.text("storage.postgres.tls_mode") {
        // C19 and C20
        Some("verify-full") => {
            if ca_file.is_none() {
                errors.push(ConfigError::new(
                    "storage.postgres.ca_file",
                    "missing attribute; expected an absolute path of 1 to 4096 bytes, necessary with storage.postgres.tls_mode = \"verify-full\"",
                    v.key("storage.postgres.tls_mode").map(|k| k.line),
                ));
            }
            if server_name.is_none()
                && let Some(host) = v.text("storage.postgres.host")
                && host.parse::<std::net::IpAddr>().is_ok()
            {
                errors.push(ConfigError::new(
                    "storage.postgres.server_name",
                    format!(
                        "missing attribute; expected a DNS name that the certificate holds, because the host of storage.postgres ({}) is an IP address",
                        json_string(host)
                    ),
                    v.key("storage.postgres.host").map(|k| k.line),
                ));
            }
        }
        // C19
        Some("disable") => {
            for key in [ca_file, server_name].into_iter().flatten() {
                errors.push(ConfigError::at(
                    key.display.clone(),
                    "not permitted with storage.postgres.tls_mode = \"disable\"",
                    key.line,
                ));
            }
        }
        _ => {}
    }
}

fn runner_keys(v: &View<'_>, errors: &mut Vec<ConfigError>) {
    // C11
    if let Some(run) = duration_or_default(v, "runner.run_timeout")
        && v.bool("runner.enabled") == Some(true)
    {
        let node = v.bool("runner.execute") == Some(true);
        for path in
            ["runner.plan.timeout", "runner.ssh_connect_timeout", "runner.ssh_sign_timeout", "runner.signer_lost_grace"]
        {
            if path == "runner.ssh_connect_timeout" && !node {
                continue;
            }
            if let Some(d) = duration_or_default(v, path)
                && d >= run
            {
                let found = hclconf::value::format_duration(u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
                let limit = hclconf::value::format_duration(u64::try_from(run.as_millis()).unwrap_or(u64::MAX));
                errors.push(ConfigError::new(
                    v.key(path).map_or_else(|| path.to_string(), |k| k.display.clone()),
                    format!(
                        "expected a duration below runner.run_timeout ({}), found {}",
                        json_string(&limit),
                        json_string(&found)
                    ),
                    v.key(path).map(|k| k.line),
                ));
            }
        }
    }
    // C12
    if v.bool("runner.enabled") != Some(true)
        && let Some(k) = v.key("runner.key_rsa_min_bits")
    {
        errors.push(ConfigError::at(
            k.display.clone(),
            "not permitted when runner.enabled is false (the keys of the runner do not apply)",
            k.line,
        ));
    }
    if let Some(types) = v.texts("runner.key_types") {
        let has_rsa = types.contains(&"rsa");
        let present = v.key("runner.key_rsa_min_bits");
        match (present, has_rsa) {
            (Some(k), false) => errors.push(ConfigError::at(
                k.display.clone(),
                "not permitted unless runner.key_types holds \"rsa\"",
                k.line,
            )),
            (None, true) => errors.push(ConfigError::new(
                "runner.key_rsa_min_bits",
                "necessary when runner.key_types holds \"rsa\"",
                v.key("runner.key_types").map(|k| k.line),
            )),
            _ => {}
        }
    }
    // C15 and C16: an absent store key is not `true`. The messages name the file, not the default.
    let server = v.bool("runner.server_key_store");
    let browser = v.bool("runner.browser_key_store");
    if let Some(k) = v.key("limits.max_stored_keys")
        && server != Some(true)
    {
        errors.push(ConfigError::at(
            k.display.clone(),
            "not permitted unless runner.server_key_store = true (the server keeps no key)",
            k.line,
        ));
    }
    let any_store = server == Some(true) || browser == Some(true);
    let both_off = server != Some(true) && browser != Some(true);
    // With `runner.enabled = false`, stage 1 has refused each key of the runner already.
    match v.key("runner.stored_key_max_age") {
        Some(k) if both_off => errors.push(ConfigError::at(
            k.display.clone(),
            "not permitted when runner.server_key_store and runner.browser_key_store are false (no key is stored)",
            k.line,
        )),
        None if any_store => errors.push(ConfigError::new(
            "runner.stored_key_max_age",
            "necessary when runner.server_key_store or runner.browser_key_store is true",
            v.key("runner.enabled").map(|k| k.line),
        )),
        _ => {}
    }
}

/// The two numbers of 3.15: the most questions of one item of the options route and of its parent, for the
/// actions that the file publishes, and 2 plus `limits.max_inventories`.
pub(super) fn c9_numbers(
    runner_enabled: bool,
    server_key_store: bool,
    read_only: bool,
    max_inventories: u64,
) -> (u64, u64) {
    use crate::access::{most_questions_of_one_item, published};
    // The action `file.write` does not exist with `storage.read_only = true` (3.3).
    let actions = published(runner_enabled, server_key_store, read_only);
    let of_one_item = most_questions_of_one_item(&actions) as u64;
    (of_one_item, 2 + max_inventories)
}

/// C9 (3.15, 6.16): in the mode `authzen`, `access.options_max_questions` is not below the larger of two
/// numbers. The first is the most questions of one item of the options route and of its parent, for the
/// actions that the file publishes (`runner.enabled`, `runner.server_key_store` and `storage.read_only`). The second is 2 plus
/// `limits.max_inventories`. The rule applies to the default of a key that the file does not write.
fn c9(v: &View<'_>, errors: &mut Vec<ConfigError>, line: &dyn Fn(&str) -> Option<u32>) {
    if v.text("access.mode") != Some("authzen") {
        return;
    }
    let (Some(questions), Some(inventories)) =
        (int_or_default(v, "access.options_max_questions"), int_or_default(v, "limits.max_inventories"))
    else {
        return;
    };
    let runner = v.bool("runner.enabled") == Some(true);
    let key_store = runner && v.bool("runner.server_key_store") == Some(true);
    let read_only = read_only(v) == Some(true);
    let (of_one_item, of_inventories) = c9_numbers(runner, key_store, read_only, inventories);
    if questions >= of_one_item.max(of_inventories) {
        return;
    }
    let message = if of_one_item > of_inventories {
        format!(
            "expected {of_one_item} or more (the most questions of one item and of its parent, with runner.enabled = {runner}, runner.server_key_store = {key_store} and storage.read_only = {read_only}), found {questions}"
        )
    } else {
        format!("expected {of_inventories} or more (2 plus limits.max_inventories, {inventories}), found {questions}")
    };
    errors.push(ConfigError::new(
        v.key("access.options_max_questions")
            .map_or_else(|| "access.options_max_questions".to_string(), |k| k.display.clone()),
        message,
        line("access.options_max_questions"),
    ));
}

/// The contradictions of 6.16. Each one is an error with the keys.
pub(crate) fn contradictions(v: &View<'_>, config_file: &Path) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let line = |path: &str| v.key(path).map(|k| k.line);
    // C1: two listeners on one port.
    if let (Some(a), Some(b)) = (v.text("server.listen"), v.text("server.ops_listen")) {
        let port = |t: &str| t.parse::<std::net::SocketAddr>().ok().map(|s| s.port());
        if let (Some(pa), Some(pb)) = (port(a), port(b))
            && pa == pb
        {
            errors.push(ConfigError::new(
                "server.ops_listen",
                format!("expected a port other than the port of server.listen ({pa}), found {pb}"),
                line("server.ops_listen"),
            ));
        }
    }
    storage_profile(v, &mut errors);
    storage_modes(v, &mut errors);
    c6(v, config_file, &mut errors);
    // C7: plain_http and the scheme of the PDP URL agree.
    if let (Some(url), Some(plain)) = (v.text("access.pdp.url"), v.bool("access.pdp.plain_http"))
        && let Some((parsed, _)) = parse_http_url(url, true)
        && parsed.https == plain
    {
        errors.push(ConfigError::new(
            "access.pdp.plain_http",
            if plain {
                "expected false with an `https` URL in access.pdp.url, found true"
            } else {
                "expected true with an `http` URL in access.pdp.url, found false"
            },
            line("access.pdp.plain_http"),
        ));
    }
    // C8: telemetry.ca_file and the scheme of the endpoint agree.
    if v.bool("telemetry.enabled") == Some(true)
        && let Some((parsed, _)) = v.text("telemetry.otlp_endpoint").and_then(|u| parse_http_url(u, false))
    {
        match (parsed.https, v.key("telemetry.ca_file").is_some()) {
            (true, false) => errors.push(ConfigError::new(
                "telemetry.ca_file",
                "missing attribute; an `https` endpoint needs a CA file",
                line("telemetry.otlp_endpoint"),
            )),
            (false, true) => errors.push(ConfigError::new(
                "telemetry.ca_file",
                "not permitted with an `http` endpoint",
                line("telemetry.ca_file"),
            )),
            _ => {}
        }
    }
    c9(v, &mut errors, &line);
    runner_keys(v, &mut errors);
    // C14
    if let Some(excluded) = v.texts("storage.volume.excluded_dirs") {
        for (name, path) in
            [("inventories_dir", "storage.volume.inventories_dir"), ("playbooks_dir", "storage.volume.playbooks_dir")]
        {
            let Some(dir) = v.text(path) else { continue };
            for item in &excluded {
                if super::checks::rel_inside(dir, item) {
                    errors.push(ConfigError::new(
                        "storage.volume.excluded_dirs",
                        format!(
                            "expected folders that are not and do not hold {name}, found {} ({} {})",
                            json_string(item),
                            if *item == dir { "equal to" } else { "which holds" },
                            json_string(dir)
                        ),
                        line("storage.volume.excluded_dirs"),
                    ));
                }
            }
        }
    }
    errors
}

/// The warnings of 6.17.
pub(crate) fn warnings(v: &View<'_>) -> Vec<Warning> {
    let mut out = Vec::new();
    if v.text("access.mode") == Some("open") {
        out.push(Warning {
            event: "access.mode_open",
            message: "the access mode is open: Pupitre asks no question, and the proxy is the only guard".to_string(),
        });
    }
    if v.bool("access.pdp.plain_http") == Some(true) {
        out.push(Warning { event: "access.pdp_plain_http", message: "the link to the PDP has no TLS".to_string() });
    }
    if v.bool("runner.allow_apply_in_open_mode") == Some(true) {
        out.push(Warning {
            event: "runner.apply_in_open_mode",
            message: "runner.allow_apply_in_open_mode is true: each person who reaches the page can start an Apply"
                .to_string(),
        });
    }
    if v.text("telemetry.otlp_endpoint").and_then(|u| parse_http_url(u, false)).is_some_and(|(p, _)| !p.https) {
        out.push(Warning { event: "telemetry.plain_http", message: "the OTLP endpoint has no TLS".to_string() });
    }
    if v.bool("runner.enabled") == Some(true) && v.text("runner.sandbox") == Some("none") {
        out.push(Warning {
            event: "runner.sandbox_none",
            message: "runner.sandbox is none: the processes of a run have no sandbox".to_string(),
        });
    }
    out
}

/// The message of a necessary key that the file does not give. The engine writes the same text
/// for the other keys.
fn missing_key_message(key: &hclconf::KeyDesc) -> String {
    let name = key.name();
    let expected = key.kind.expected();
    match key.forms {
        hclconf::Forms::V => format!("missing attribute; expected {expected}"),
        hclconf::Forms::Vef => format!("missing attribute; give `{name}`, `{name}_env` or `{name}_file` ({expected})"),
        hclconf::Forms::Ef if key.secret => format!("missing secret; give `{name}_env` or `{name}_file`"),
        hclconf::Forms::Ef => format!("missing attribute; give `{name}_env` or `{name}_file` ({expected})"),
    }
}
