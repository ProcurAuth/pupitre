// SPDX-License-Identifier: MIT OR Apache-2.0
//! Stage 2 (6.15): the checks of the values that the table of keys cannot express.

use hclconf::value::json_string;
use hclconf::{ConfigError, ResolvedKey, Value};
use pupitre_core::folder::model::VolumeId;
use pupitre_core::run::KeyType;

use super::url::{parse_http_url, rule_text};
use super::{View, ca, keys};

/// The values that stage 2 reads or parses, for the typed configuration.
#[derive(Debug, Clone)]
pub(crate) struct Stage2 {
    pub(crate) telemetry_ca: Option<Vec<u8>>,
    pub(crate) pdp_ca: Option<Vec<u8>>,
    pub(crate) postgres_ca: Option<Vec<u8>>,
}

fn err(key: &ResolvedKey, message: impl Into<String>) -> ConfigError {
    ConfigError::at(key.display.clone(), message, key.line)
}

fn shown(key: &ResolvedKey) -> String {
    if key.secret { "(value hidden)".to_string() } else { key.value.print() }
}

/// The rule of 6.6: an absolute path with no `.` or `..` segment, no repeated `/` and no `/`
/// at the end, except the path `/`.
pub(crate) fn canonical_path(text: &str) -> bool {
    if text == "/" {
        return true;
    }
    text.starts_with('/')
        && !text.ends_with('/')
        && text[1..].split('/').all(|s| !s.is_empty() && s != "." && s != "..")
}

/// The rule of 6.6 for a relative path of a key: no `/` at the start or at the end, and no empty,
/// `.` or `..` segment.
pub(crate) fn relative_path(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 4096
        && !text.contains('\0')
        && text.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
}

/// True when `inner` is `outer` or a path below `outer`. Both are relative paths of 6.6.
pub(crate) fn rel_inside(inner: &str, outer: &str) -> bool {
    inner == outer || (inner.starts_with(outer) && inner.as_bytes().get(outer.len()) == Some(&b'/'))
}

fn base_path_ok(text: &str) -> bool {
    if text == "/" {
        return true;
    }
    let Some(inner) = text.strip_prefix('/').and_then(|t| t.strip_suffix('/')) else {
        return false;
    };
    inner.split('/').all(|seg| {
        (1..=64).contains(&seg.len())
            && seg != "."
            && seg != ".."
            && seg.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-'))
    })
}

fn tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

const FORBIDDEN_HEADERS: [&str; 6] =
    ["authorization", "proxy-authorization", "cookie", "host", "content-type", "content-length"];

fn read_ca(v: &View<'_>, path: &str, errors: &mut Vec<ConfigError>) -> Option<Vec<u8>> {
    let key = v.key(path)?;
    let text = v.text(path)?;
    match ca::read_ca_file(text) {
        Ok(bytes) => Some(bytes),
        Err(message) => {
            errors.push(err(key, message));
            None
        }
    }
}

fn check_allowed_hosts(v: &View<'_>, errors: &mut Vec<ConfigError>) {
    match v.key("server.allowed_hosts") {
        Some(key) => {
            let Value::List(items) = &key.value else { return };
            let mut seen: Vec<super::hosts::HostPattern> = Vec::new();
            for item in items {
                let Value::Str(text) = item else { continue };
                match super::hosts::HostPattern::parse(text) {
                    Err(expected) => errors.push(err(key, format!("expected {expected}, found {}", json_string(text)))),
                    Ok(p) if seen.contains(&p) => {
                        errors.push(err(key, format!("the entry {} occurs two times", json_string(text))));
                    }
                    Ok(p) => seen.push(p),
                }
            }
        }
        None => {
            let Some(listen) = v.text("server.listen").and_then(|t| t.parse::<std::net::SocketAddr>().ok()) else {
                return;
            };
            if super::hosts::default_hosts(listen).is_none() {
                errors.push(ConfigError::new(
                    "server.allowed_hosts",
                    format!(
                        "missing attribute; necessary when `server.listen` is not a loopback address, found `server.listen` = {}",
                        json_string(&listen.to_string())
                    ),
                    v.key("server.listen").map(|k| k.line),
                ));
            }
        }
    }
}

/// Report each item that occurs two times in a list of the key `path`.
fn check_unique(v: &View<'_>, path: &str, errors: &mut Vec<ConfigError>) {
    let Some(key) = v.key(path) else { return };
    let Value::List(items) = &key.value else { return };
    let mut seen: Vec<&Value> = Vec::new();
    for item in items {
        if seen.contains(&item) {
            errors.push(err(key, format!("the entry {} occurs two times", item.print())));
        } else {
            seen.push(item);
        }
    }
}

/// Check that each item of a list of paths is an absolute canonical path (6.15 item 14).
fn check_path_list(v: &View<'_>, path: &str, errors: &mut Vec<ConfigError>) {
    let (Some(key), Some(items)) = (v.key(path), v.texts(path)) else { return };
    for item in items {
        if !canonical_path(item) || item.len() > 4096 || item.contains('\0') {
            errors.push(err(
                key,
                format!(
                    "expected an absolute canonical path of 1 to 4096 bytes with no `.` or `..` segment, no repeated `/` and no `/` at the end, found {}",
                    json_string(item)
                ),
            ));
        }
    }
}

fn check_relative(key: &ResolvedKey, text: &str, errors: &mut Vec<ConfigError>) {
    if !relative_path(text) {
        errors.push(err(
            key,
            format!(
                "expected a relative path of 1 to 4096 bytes with no `/` at the start or at the end and no empty, `.` or `..` segment, found {}",
                json_string(text)
            ),
        ));
    }
}

/// `^[a-z0-9_]+$`
fn short_name(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// `^[a-z0-9_]+\.[a-z0-9_]+\.[a-z0-9_]+$`
fn full_module_name(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| short_name(p))
}

fn check_names(v: &View<'_>, errors: &mut Vec<ConfigError>) {
    if let (Some(key), Some(items)) = (v.key("playbooks.modules"), v.texts("playbooks.modules")) {
        for item in items {
            if !full_module_name(item) {
                errors.push(err(
                    key,
                    format!(
                        "expected `<namespace>.<collection>.<module>` with `a-z`, `0-9` and `_`, found {}",
                        json_string(item)
                    ),
                ));
            }
        }
    }
    if let (Some(key), Some(items)) = (v.key("playbooks.lookups"), v.texts("playbooks.lookups")) {
        for item in items {
            if !short_name(item) && !full_module_name(item) {
                errors.push(err(
                    key,
                    format!(
                        "expected a short name of `a-z`, `0-9` and `_`, or `<namespace>.<collection>.<module>`, found {}",
                        json_string(item)
                    ),
                ));
            }
        }
    }
    check_unique(v, "playbooks.modules", errors);
    check_unique(v, "playbooks.lookups", errors);
}

/// Run the checks of stage 2 (6.15). The answer is the list of errors of the stage. With `read_cas = false`, the stage
/// reads no CA file.
pub(crate) fn stage2(v: &View<'_>, read_cas: bool) -> Result<Stage2, Vec<ConfigError>> {
    let mut errors = Vec::new();

    // 1. Each path of the file is canonical (6.6, 7.7).
    for key in v.checked.keys() {
        let is_path = keys::SCHEMA.key(key.path).is_some_and(|d| matches!(d.kind, hclconf::Kind::Path { .. }));
        if let (true, Value::Str(text)) = (is_path, &key.value)
            && !canonical_path(text)
        {
            errors.push(err(
                key,
                format!(
                    "expected a canonical absolute path with no `.` or `..` segment, no repeated `/` and no `/` at the end, found {}",
                    shown(key)
                ),
            ));
        }
    }
    // 2.
    if let (Some(key), Some(text)) = (v.key("server.base_path"), v.text("server.base_path"))
        && !base_path_ok(text)
    {
        errors.push(err(
            key,
            format!(
                "expected `/` or a path that starts and ends with `/` with segments of 1 to 64 characters from `A-Z a-z 0-9 . _ ~ -`, found {}",
                shown(key)
            ),
        ));
    }
    // 3.
    if let (Some(key), Some(text)) = (v.key("storage.secret_key"), v.text("storage.secret_key"))
        && !(text.len() == 64 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
    {
        errors.push(err(key, "expected 64 lower-case hexadecimal characters, found (value hidden)"));
    }
    // 4.
    if let (Some(key), Some(text)) = (v.key("telemetry.otlp_endpoint"), v.text("telemetry.otlp_endpoint"))
        && parse_http_url(text, false).is_none()
    {
        errors.push(err(key, format!("expected {}, found {}", rule_text(false), shown(key))));
    }
    if let (Some(key), Some(text)) = (v.key("access.pdp.url"), v.text("access.pdp.url"))
        && parse_http_url(text, true).is_none()
    {
        errors.push(err(key, format!("expected {}, found {}", rule_text(true), shown(key))));
    }
    // 5.
    if let (Some(key), Some(text)) = (v.key("access.identity.header"), v.text("access.identity.header"))
        && (!text.bytes().all(tchar) || FORBIDDEN_HEADERS.contains(&text.to_ascii_lowercase().as_str()))
    {
        errors.push(err(
            key,
            format!("expected 1 to 64 token characters that do not name a reserved header, found {}", shown(key)),
        ));
    }
    // 6.
    if let (Some(key), Some(text)) = (v.key("access.identity.public_keys"), v.text("access.identity.public_keys"))
        && let Err(message) = crate::access::check_public_keys(text)
    {
        errors.push(err(key, message));
    }
    // 7.
    for path in ["access.identity.max_age", "access.identity.clock_skew"] {
        if let (Some(key), Some(d)) = (v.key(path), v.duration(path))
            && d.subsec_millis() != 0
        {
            errors.push(err(key, format!("expected a whole number of seconds, found {}", shown(key))));
        }
    }
    // 8. `check-files` reads no CA file (6.33).
    let (telemetry_ca, pdp_ca, postgres_ca) = if read_cas {
        (
            read_ca(v, "telemetry.ca_file", &mut errors),
            read_ca(v, "access.pdp.ca_file", &mut errors),
            read_ca(v, "storage.postgres.ca_file", &mut errors),
        )
    } else {
        (None, None, None)
    };
    // 9.
    check_allowed_hosts(v, &mut errors);
    // 10.
    for label in v.checked.labels("storage.volume") {
        if let Err(e) = VolumeId::parse(label) {
            let line = v.checked.blocks().iter().find(|b| b.path == "storage.volume").map_or(0, |b| b.line);
            errors.push(ConfigError::at(
                format!("storage.volume {}", json_string(label)),
                format!("expected {}, found {}", e.rule, e.found),
                line,
            ));
        }
    }
    // 11.
    let (inventories, playbooks) = (v.key("storage.volume.inventories_dir"), v.key("storage.volume.playbooks_dir"));
    for key in [inventories, playbooks].into_iter().flatten() {
        if let Value::Str(text) = &key.value {
            check_relative(key, text, &mut errors);
        }
    }
    if let (Some(a), Some(b)) = (inventories, playbooks)
        && let (Value::Str(ta), Value::Str(tb)) = (&a.value, &b.value)
        && relative_path(ta)
        && relative_path(tb)
        && (rel_inside(ta, tb) || rel_inside(tb, ta))
    {
        errors.push(err(
            b,
            format!(
                "expected a folder that is different from `inventories_dir` and not inside it, or holding it, found {} and {}",
                json_string(tb),
                json_string(ta)
            ),
        ));
    }
    // 12.
    if let (Some(key), Some(items)) = (v.key("storage.volume.excluded_dirs"), v.texts("storage.volume.excluded_dirs")) {
        for item in items {
            check_relative(key, item, &mut errors);
        }
    }
    check_unique(v, "storage.volume.excluded_dirs", &mut errors);
    // 13.
    check_names(v, &mut errors);
    // 14.
    if let (Some(key), Some(items)) = (v.key("runner.key_types"), v.texts("runner.key_types")) {
        for item in items {
            if KeyType::from_name(item).is_none() {
                errors.push(err(
                    key,
                    format!("expected `ed25519`, `ecdsa-p256`, `ecdsa-p384` or `rsa`, found {}", json_string(item)),
                ));
            }
        }
    }
    for path in ["runner.key_types", "runner.ssh_ports", "runner.collections_paths", "runner.sandbox_read_paths"] {
        check_unique(v, path, &mut errors);
    }
    check_path_list(v, "runner.collections_paths", &mut errors);
    check_path_list(v, "runner.sandbox_read_paths", &mut errors);

    if errors.is_empty() {
        Ok(Stage2 { telemetry_ca, pdp_ca, postgres_ca })
    } else {
        Err(hclconf::error::limit_errors(errors))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p6_6_paths() {
        assert!(canonical_path("/var/lib/pupitre"));
        assert!(canonical_path("/"));
        for bad in ["/a/", "/a//b", "/a/./b", "/a/../b", "a/b", ""] {
            assert!(!canonical_path(bad), "{bad}");
        }
        for good in ["inventories", "a/b", "x.y/z"] {
            assert!(relative_path(good), "{good}");
        }
        for bad in ["", "/a", "a/", "a//b", "./a", "a/../b", "."] {
            assert!(!relative_path(bad), "{bad}");
        }
        assert!(rel_inside("a/b", "a"));
        assert!(rel_inside("a", "a"));
        assert!(!rel_inside("ab", "a"));
    }

    #[test]
    fn p6_15_base_paths() {
        assert!(base_path_ok("/"));
        assert!(base_path_ok("/console/"));
        assert!(!base_path_ok("/console"));
        assert!(!base_path_ok("/../"));
    }

    #[test]
    fn p6_15_item_13_module_and_lookup_names() {
        assert!(full_module_name("ansible.builtin.template"));
        for bad in ["template", "a.b", "a.b.c.d", "A.b.c", "a..c", "a.b-c.d"] {
            assert!(!full_module_name(bad), "{bad}");
        }
        assert!(short_name("env"));
        assert!(!short_name("a.b"));
        assert!(!short_name(""));
    }
}
