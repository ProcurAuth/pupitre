// SPDX-License-Identifier: MIT OR Apache-2.0
//! The contradiction C6 (6.16) and its start check after `realpath` (6.15).
//!
//! C6 compares the paths that the sandbox must keep apart. Stage 3 compares the paths as the file writes them. The start
//! check of [`check`] resolves each path with `realpath` first, so a symbolic link cannot hide an overlap. It runs on
//! each instance, before any port opens. An instance with `runner.enabled = false` has the data folder, the SQLite file
//! of the profile `volume` and the files only. Both use the same rules: [`c6_errors`].

use std::path::{Path, PathBuf};

use hclconf::ConfigError;
use hclconf::value::json_string;

use super::{HIDDEN_VALUE, LoadedConfig, StorageBackend};
use crate::seed::path_string;

/// The key of an error about the configuration file. The file has no key, so the error names it by this text.
const CONFIG_FILE_KEY: &str = "config file";

/// The keys with a value that names a file or a program that the server or the runner reads or starts. The value of
/// each key is a path, not a `_file` form. None of these paths is equal to or inside the data folder (6.16, C6).
pub(super) const NAMED_FILE_KEYS: [&str; 6] = [
    "storage.postgres.ca_file",
    "access.pdp.ca_file",
    "telemetry.ca_file",
    "runner.known_hosts_file",
    "runner.ansible_playbook",
    "runner.ansible_python",
];

/// The folders that a path of `runner.sandbox_read_paths` never names: each phase of the child would read them whole
/// (6.16, C6).
const PROTECTED: [&str; 7] = ["/", "/home", "/etc", "/run", "/dev", "/tmp", "/var"];

/// The place of the path `a` against the path `b`: `None` when they do not overlap.
pub(super) fn overlap(a: &str, b: &str) -> Option<&'static str> {
    let inside = |inner: &str, outer: &str| {
        outer == "/" || inner == outer || (inner.starts_with(outer) && inner.as_bytes().get(outer.len()) == Some(&b'/'))
    };
    if a == b {
        Some("equal to")
    } else if inside(a, b) {
        Some("inside")
    } else if inside(b, a) {
        Some("which holds")
    } else {
        None
    }
}

/// A path of C6 with its key. `shown` is the text of the file, and `value` is the text that the rules compare. They
/// are the same in stage 3. After `realpath`, `value` is the resolved path.
pub(super) struct PathItem {
    pub key: &'static str,
    pub display: String,
    pub shown: String,
    pub value: String,
    pub line: Option<u32>,
}

/// A list of paths of C6: `runner.sandbox_read_paths` or `runner.collections_paths`.
pub(super) struct ListItem {
    pub key: &'static str,
    pub items: Vec<(String, String)>,
    pub line: Option<u32>,
}

/// The configuration file, the path of a `_file` value, or the path that a key of [`NAMED_FILE_KEYS`] holds.
pub(super) struct FileItem {
    /// The text of the error: `the configuration file` or the key in back quotes.
    pub what: String,
    pub shown: String,
    pub value: String,
    /// True for a secret: the sentence about the fixed paths of the sandbox applies to it.
    pub secret: bool,
}

impl FileItem {
    /// The key of an error about this item: the key in back quotes, or `config file` for the configuration file.
    fn key(&self) -> &str {
        if self.what.starts_with('`') { self.what.trim_matches('`') } else { CONFIG_FILE_KEY }
    }
}

/// The input of C6.
pub(super) struct C6 {
    /// `storage.volume.path` (`storage.postgres.seed_path` in the profile `postgres`), `storage.sqlite.path`,
    /// `runner.work_dir` and `runner.secrets_dir`.
    pub first: Vec<PathItem>,
    pub lists: Vec<ListItem>,
    /// The configuration file and each `_file` path.
    pub files: Vec<FileItem>,
    /// The paths of the keys of [`NAMED_FILE_KEYS`]. Only the rule of the data folder reads them: a Python
    /// environment of the list `runner.sandbox_read_paths` holds `runner.ansible_python` by design.
    pub named: Vec<FileItem>,
    /// The fixed paths of the sandbox (4.20, 4.22). Empty when the instance has no runner.
    pub fixed: Vec<String>,
}

fn named(shown: &str, value: &str) -> String {
    if shown == value {
        path_string(shown)
    } else {
        format!("{} (resolved to {})", path_string(shown), path_string(value))
    }
}

/// The errors of C6 (6.16).
pub(super) fn c6_errors(input: &C6) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    // Two of the four paths.
    for (i, a) in input.first.iter().enumerate() {
        for b in &input.first[i + 1..] {
            if let Some(place) = overlap(&b.value, &a.value) {
                errors.push(ConfigError::new(
                    b.display.clone(),
                    format!(
                        "expected a path that does not overlap {}, found {} ({place} {} of {})",
                        a.key,
                        named(&b.shown, &b.value),
                        path_string(&a.value),
                        a.key
                    ),
                    b.line,
                ));
            }
        }
    }
    // A path of a list against the four paths.
    for list in &input.lists {
        for (shown, value) in &list.items {
            for a in &input.first {
                if let Some(place) = overlap(value, &a.value) {
                    errors.push(ConfigError::new(
                        list.key,
                        format!(
                            "expected a path that does not overlap {}, found {} ({place} {})",
                            a.key,
                            named(shown, value),
                            path_string(&a.value)
                        ),
                        list.line,
                    ));
                }
            }
        }
    }
    // The protected folders.
    for list in input.lists.iter().filter(|l| l.key == "runner.sandbox_read_paths") {
        for (shown, value) in &list.items {
            if PROTECTED.contains(&value.as_str()) {
                errors.push(ConfigError::new(
                    list.key,
                    format!(
                        "expected a path other than \"/\", \"/home\", \"/etc\", \"/run\", \"/dev\", \"/tmp\" and \"/var\", found {}",
                        named(shown, value)
                    ),
                    list.line,
                ));
            }
        }
    }
    // The configuration file and each `_file` path against the two lists.
    for list in &input.lists {
        for (shown, value) in &list.items {
            for file in &input.files {
                if let Some(place) = overlap(&file.value, value) {
                    errors.push(ConfigError::new(
                        list.key,
                        format!(
                            "expected a path that does not overlap {}, found {} ({} {place} {})",
                            file.what,
                            named(shown, value),
                            named(&file.shown, &file.value),
                            path_string(value)
                        ),
                        list.line,
                    ));
                }
            }
        }
    }
    // The configuration file and each `_file` path against the data folder: the seed folder in the profile `postgres`,
    // `storage.volume.path` in the profile `volume`. A file inside the folder would become a file of the store.
    if let Some(data) =
        input.first.iter().find(|a| a.key == "storage.postgres.seed_path" || a.key == "storage.volume.path")
    {
        for file in input.files.iter().chain(&input.named) {
            if let Some(place @ ("equal to" | "inside")) = overlap(&file.value, &data.value) {
                errors.push(ConfigError::new(
                    file.key(),
                    format!(
                        "expected the path of {} not to be equal to or inside {}, found {} ({place} {})",
                        file.what,
                        data.key,
                        named(&file.shown, &file.value),
                        path_string(&data.value)
                    ),
                    None,
                ));
            }
        }
    }
    // The fixed paths of the sandbox against the four paths, the configuration file and the `_file` path of a secret.
    for fixed in &input.fixed {
        for a in &input.first {
            if let Some(place) = overlap(&a.value, fixed) {
                errors.push(ConfigError::new(
                    a.display.clone(),
                    format!(
                        "expected a path that does not overlap the fixed path {} of the sandbox (4.20), found {} ({place} {})",
                        path_string(fixed),
                        named(&a.shown, &a.value),
                        path_string(fixed)
                    ),
                    a.line,
                ));
            }
        }
        for file in input.files.iter().filter(|f| f.secret || f.what == "the configuration file") {
            if let Some(place) = overlap(&file.value, fixed) {
                errors.push(ConfigError::new(
                    file.key(),
                    format!(
                        "expected the path of {} not to overlap the fixed path {} of the sandbox (4.20), found {} ({place} {})",
                        file.what,
                        path_string(fixed),
                        named(&file.shown, &file.value),
                        path_string(fixed)
                    ),
                    None,
                ));
            }
        }
    }
    errors
}

/// The path with `realpath`. For a path that does not exist, the function resolves the longest part of it that
/// exists and adds the rest (6.15). The paths of the configuration are canonical, so the rest has no `..`.
pub(crate) fn resolve(path: &Path) -> PathBuf {
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let mut current = path.to_path_buf();
    loop {
        if let Ok(real) = std::fs::canonicalize(&current) {
            return rest.iter().rev().fold(real, |mut acc, part| {
                acc.push(part);
                acc
            });
        }
        match (current.file_name(), current.parent()) {
            (Some(name), Some(parent)) => {
                rest.push(name.to_owned());
                current = parent.to_path_buf();
            }
            _ => return path.to_path_buf(),
        }
    }
}

fn resolved(path: &Path) -> (String, String) {
    (path.display().to_string(), resolve(path).display().to_string())
}

/// The start check of C6 after `realpath` (6.15, 4.20, 7.2 rule 6). The paths are the four paths, the two lists, the
/// configuration file, the `_file` paths, the paths of [`NAMED_FILE_KEYS`] and the fixed paths of the sandbox (`fixed`, from
/// `child::sandbox::fixed_paths`). A path that does not exist is resolved as far as it exists. The error names the
/// key, the path and the other path. An instance with `runner.enabled = false` has the data folder (the seed folder or
/// `storage.volume.path`), `storage.sqlite.path`, the configuration file and the `_file` paths only: they must not overlap. The check of the
/// name lookup (6.15, 4.20) is
/// [`check_name_sources_of_system`]: it runs on each instance and is not part of this function.
pub fn check(loaded: &LoadedConfig, fixed: &[PathBuf]) -> Result<(), Vec<ConfigError>> {
    match check_paths(loaded, fixed) {
        Ok(()) => Ok(()),
        Err(errors) => Err(hclconf::error::limit_errors(errors)),
    }
}

fn check_paths(loaded: &LoadedConfig, fixed: &[PathBuf]) -> Result<(), Vec<ConfigError>> {
    let config = &loaded.config;
    let runner = config.runner.enabled();
    let mut first: Vec<PathItem> = Vec::new();
    let mut push = |key: &'static str, display: String, path: &Path| {
        let (shown, value) = resolved(path);
        first.push(PathItem { key, display, shown, value, line: None });
    };
    match &config.storage.backend {
        StorageBackend::Volume(v) => {
            push(
                "storage.volume.path",
                format!("storage.volume {}.path", json_string(&config.storage.volume.id)),
                &v.path,
            );
            // The SQLite file is outside the volume with or without the runner (2.18).
            push("storage.sqlite.path", "storage.sqlite.path".to_string(), &v.sqlite_path);
        }
        // The seed folder takes the place of the volume folder (6.16).
        StorageBackend::Postgres(p) => {
            if let Some(seed) = &p.seed_path {
                push("storage.postgres.seed_path", "storage.postgres.seed_path".to_string(), seed);
            }
        }
    }
    let mut lists = Vec::new();
    if let Some(runner) = runner {
        push("runner.work_dir", "runner.work_dir".to_string(), &runner.instance.work_dir);
        if let Some(node) = &runner.node {
            push("runner.secrets_dir", "runner.secrets_dir".to_string(), &node.secrets_dir);
        }
        let list = |key: &'static str, items: &[PathBuf]| ListItem {
            key,
            items: items.iter().map(|p| resolved(p)).collect(),
            line: None,
        };
        lists.push(list("runner.sandbox_read_paths", &runner.instance.sandbox_read_paths));
        lists.push(list("runner.collections_paths", &runner.instance.collections_paths));
    }
    let (shown, value) = resolved(&loaded.config_file);
    let mut files = vec![FileItem { what: "the configuration file".to_string(), shown, value, secret: false }];
    for entry in &loaded.effective {
        if let Some(path) = entry.source.strip_prefix("file:") {
            let (shown, value) = resolved(Path::new(path));
            files.push(FileItem {
                what: format!("`{}`", entry.key),
                shown,
                value,
                secret: entry.value == HIDDEN_VALUE,
            });
        }
    }
    // The paths of the keys that name a file or a program. The effective configuration holds each value as a JSON
    // string; a key that is absent or has a value that the mode did not read has no usable entry.
    let mut named = Vec::new();
    for entry in &loaded.effective {
        if NAMED_FILE_KEYS.contains(&entry.key.as_str())
            && let Ok(path) = serde_json::from_str::<String>(&entry.value)
        {
            let (shown, value) = resolved(Path::new(&path));
            named.push(FileItem { what: format!("`{}`", entry.key), shown, value, secret: false });
        }
    }
    // The fixed paths of the sandbox apply to an instance with a runner only.
    let fixed: Vec<String> =
        if runner.is_some() { fixed.iter().map(|p| resolve(p).display().to_string()).collect() } else { Vec::new() };
    let errors = c6_errors(&C6 { first, lists, files, named, fixed });
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// The path of the file of the name sources of the lookup of the libc.
pub const NSSWITCH_PATH: &str = "/etc/nsswitch.conf";

/// True for a white space of the C locale, as the `isspace` of glibc reads it.
fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// The first word of the line `hosts` of the text of `nsswitch.conf` that is not `files` or `dns`, or `None`. The
/// function reads the text as glibc does (6.15). A line that starts with `#` is a comment. In another line, the name of
/// the database ends at a white space or at `:`, and the name `hosts` is case sensitive. After the name, a white space
/// and `:` come before each word. A word ends at a white space or at `[`. An action in `[` and `]` is no word. A `#`
/// inside a line is a word. A `[` with no `]` is a fault: the function gives the rest of the line. A line with no `:`
/// counts. Each line `hosts` counts, because glibc keeps the last one and the check is closed.
pub(super) fn foreign_hosts_word(text: &str) -> Option<String> {
    for line in text.split('\n') {
        let bytes = line.as_bytes();
        if bytes.first() == Some(&b'#') {
            continue;
        }
        let mut at = 0;
        while at < bytes.len() && is_space(bytes[at]) {
            at += 1;
        }
        let name = at;
        while at < bytes.len() && !is_space(bytes[at]) && bytes[at] != b':' {
            at += 1;
        }
        if &bytes[name..at] != b"hosts" {
            continue;
        }
        loop {
            while at < bytes.len() && (is_space(bytes[at]) || bytes[at] == b':') {
                at += 1;
            }
            if at >= bytes.len() {
                break;
            }
            if bytes[at] == b'[' {
                match bytes[at..].iter().position(|b| *b == b']') {
                    Some(end) => at += end + 1,
                    None => return Some(line[at..].trim_end().to_string()),
                }
                continue;
            }
            let start = at;
            while at < bytes.len() && !is_space(bytes[at]) && bytes[at] != b'[' {
                at += 1;
            }
            // A word ends at an ASCII byte, so the slice is on a character boundary.
            let word = &line[start..at];
            if word != "files" && word != "dns" {
                return Some(word.to_string());
            }
        }
    }
    None
}

/// A host of the configuration that the libc resolves by a name: the key and the host. An IP address and a path of a
/// Unix socket are not names.
pub(super) fn named_hosts(config: &super::Config) -> Vec<(&'static str, String)> {
    let mut all = Vec::new();
    if let super::AccessConfig::Authzen { link, .. } = &config.access
        && let Some((url, _)) = super::url::parse_http_url(&link.pdp_url, true)
    {
        all.push(("access.pdp.url", url.host));
    }
    if let super::TelemetryConfig::Enabled { otlp_endpoint, .. } = &config.telemetry
        && let Some((url, _)) = super::url::parse_http_url(otlp_endpoint, true)
    {
        all.push(("telemetry.otlp_endpoint", url.host));
    }
    if let StorageBackend::Postgres(p) = &config.storage.backend {
        all.push(("storage.postgres.host", p.host.clone()));
    }
    all.retain(|(_, host)| is_host_name(host));
    all
}

/// True when the libc resolves the host by a name. An IP address and a path of a Unix socket are not names.
fn is_host_name(host: &str) -> bool {
    !host.starts_with('/') && host.parse::<std::net::IpAddr>().is_err()
}

/// The start check of the name sources (6.15, 4.20): `access.pdp.url`, `telemetry.otlp_endpoint` or
/// `storage.postgres.host` names a host by a name, and a line `hosts` of `nsswitch.conf` holds a word other than
/// `files` and `dns`. The lookup of the static glibc then loads a module and the libc of the host. The text is `None`
/// when the file does not exist: the lookup then uses its default, and the check passes. The error names the key, the
/// host and the word. The commands `import-volume` and `export-volume` run the same check on
/// `storage.postgres.host` with [`check_host_name_source_of_system`].
pub fn check_name_sources(config: &super::Config, nsswitch: Option<&str>) -> Result<(), Vec<ConfigError>> {
    let errors: Vec<ConfigError> = named_hosts(config)
        .into_iter()
        .filter_map(|(key, host)| check_host_name_source(key, &host, nsswitch).err())
        .collect();
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// The check of one host (6.15, 4.20). The key names the setting that holds the host. An IP address and a path of a
/// Unix socket pass. The text is `None` when the file `nsswitch.conf` does not exist, and the check passes. The error
/// names the key, the host and the word.
pub fn check_host_name_source(key: &'static str, host: &str, nsswitch: Option<&str>) -> Result<(), ConfigError> {
    if !is_host_name(host) {
        return Ok(());
    }
    let Some(word) = nsswitch.and_then(foreign_hosts_word) else { return Ok(()) };
    Err(ConfigError::new(
        key,
        format!(
            "expected a host name that the lookup resolves with the words files and dns only, found the word {} in a line hosts of {NSSWITCH_PATH} for the host {}",
            json_string(&word),
            json_string(host)
        ),
        None,
    ))
}

/// [`check_host_name_source`] with the file of the system. A file that does not exist passes. A file that the process
/// cannot read stops the command when the host is a name: the check fails closed. The commands `import-volume` and
/// `export-volume` use it for `storage.postgres.host` (6.15).
pub fn check_host_name_source_of_system(key: &'static str, host: &str) -> Result<(), ConfigError> {
    match std::fs::read_to_string(NSSWITCH_PATH) {
        Ok(text) => check_host_name_source(key, host, Some(&text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) if is_host_name(host) => Err(ConfigError::new(
            key,
            format!(
                "expected {NSSWITCH_PATH} to be readable to check the sources of the host {}, found: {e}",
                json_string(host)
            ),
            None,
        )),
        Err(_) => Ok(()),
    }
}

/// [`check_name_sources`] with the file of the system. A file that does not exist passes. A file that the process
/// cannot read stops the start, when the configuration has a host name: the check fails closed.
pub fn check_name_sources_of_system(config: &super::Config) -> Result<(), Vec<ConfigError>> {
    match std::fs::read_to_string(NSSWITCH_PATH) {
        Ok(text) => check_name_sources(config, Some(&text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => match named_hosts(config).first() {
            Some((key, host)) => Err(vec![ConfigError::new(
                *key,
                format!(
                    "expected {NSSWITCH_PATH} to be readable to check the sources of the host {}, found: {e}",
                    json_string(host)
                ),
                None,
            )]),
            None => Ok(()),
        },
    }
}

#[cfg(test)]
mod name_source_tests {
    use super::*;

    /// 6.15: the parser reads `nsswitch.conf` as glibc does. The five texts below each load a module in glibc 2.41
    /// (`strace` of `getent hosts`), so each one gives a word. A parser that reads only the lines that start with
    /// `hosts:`, cuts each line at `#` and splits the rest at white space gives no word for them.
    #[test]
    fn p6_15_the_five_texts_that_glibc_reads_as_a_module_give_a_word() {
        let word = |text: &str| foreign_hosts_word(text);
        // The control.
        assert_eq!(word("hosts: files mdns4_minimal dns\n").as_deref(), Some("mdns4_minimal"));
        // A `#` inside a line is a word, and the words after it count.
        assert_eq!(word("hosts: files dns # mdns4_minimal\n").as_deref(), Some("#"));
        // A space before the colon.
        assert_eq!(word("hosts : files mdns4_minimal dns\n").as_deref(), Some("mdns4_minimal"));
        // No colon.
        assert_eq!(word("hosts files mdns4_minimal dns\n").as_deref(), Some("mdns4_minimal"));
        // A word that follows `]` with no space.
        assert_eq!(word("hosts: files [SUCCESS=return]mdns4_minimal dns\n").as_deref(), Some("mdns4_minimal"));
        // More forms that glibc reads as a module.
        assert_eq!(word("hosts resolve\n").as_deref(), Some("resolve"));
        assert_eq!(word("hosts :resolve\n").as_deref(), Some("resolve"));
        assert_eq!(word("  \thosts:\tfiles\tmyhostname\n").as_deref(), Some("myhostname"));
        // A word that ends at `[`.
        assert_eq!(word("hosts: files[NOTFOUND=return] dns\n"), None);
        assert_eq!(word("hosts: files mdns[NOTFOUND=return]\n").as_deref(), Some("mdns"));
        // The last line wins in glibc, so each line `hosts` counts.
        assert_eq!(word("hosts: dns\nhosts: files resolve\n").as_deref(), Some("resolve"));
        assert_eq!(word("hosts: resolve\nhosts: files\n").as_deref(), Some("resolve"));
        // A `[` with no `]` is a fault: the word is the rest of the line.
        assert_eq!(word("hosts: files [NOTFOUND=return dns\n").as_deref(), Some("[NOTFOUND=return dns"));
    }

    /// 6.15: the cases that pass. A comment line starts with `#`. The name of the database is case sensitive. An action
    /// is no word, with a space or a tab inside. A word with a `:` inside is one word.
    #[test]
    fn p6_15_the_cases_that_pass_and_the_comment_rules() {
        let word = |text: &str| foreign_hosts_word(text);
        assert_eq!(word("hosts: files dns\n"), None);
        assert_eq!(word("hosts:          files dns\n"), None);
        assert_eq!(word("hosts: files dns"), None, "no line end");
        assert_eq!(word("hosts: files dns\r\n"), None, "a carriage return is a white space");
        assert_eq!(word("passwd: files systemd\nhosts: files\n"), None, "another database is not the line hosts");
        assert_eq!(word("# hosts: files resolve\nhosts: files dns\n"), None, "a line that starts with # is a comment");
        assert_eq!(word("#hosts: resolve\n"), None);
        assert_eq!(word("Hosts: resolve\nHOSTS: resolve\n"), None, "the name is case sensitive");
        assert_eq!(word("hostsx: resolve\nxhosts: resolve\n"), None);
        assert_eq!(word("hosts: files [NOTFOUND=return] dns [!UNAVAIL=return SUCCESS=continue]\n"), None);
        assert_eq!(word("hosts: files [NOTFOUND=return\tUNAVAIL=return] dns\n"), None);
        assert_eq!(word("hosts: files :dns\n"), None, "a colon before a word is skipped");
        assert_eq!(word("hosts: files:dns\n").as_deref(), Some("files:dns"), "glibc reads one word");
        assert_eq!(word("hosts:\n"), None);
        assert_eq!(word(""), None);
    }

    /// 6.15, 4.20: the kept check stops the start for each of the five texts above, and for `hosts resolve`.
    /// A comment line and a name in capital letters pass.
    #[test]
    fn p6_15_the_kept_check_stops_the_start_for_each_form_that_glibc_reads() {
        use crate::config::StorageProfile;
        use crate::config::tests::Fixture;
        let f = Fixture::new();
        let loaded = f.loaded(StorageProfile::Postgres);
        for text in [
            "hosts: files mdns4_minimal dns\n",
            "hosts: files dns # mdns4_minimal\n",
            "hosts : files mdns4_minimal dns\n",
            "hosts files mdns4_minimal dns\n",
            "hosts: files [SUCCESS=return]mdns4_minimal dns\n",
            "hosts resolve\n",
            "hosts :resolve\n",
            "hosts: files dns\nhosts: resolve\n",
        ] {
            assert!(check_name_sources(&loaded.config, Some(text)).is_err(), "{text:?}");
        }
        for text in
            ["hosts: files dns\n", "# hosts: resolve\n", "HOSTS: resolve\n", "hosts files dns\n", "hosts : dns files\n"]
        {
            check_name_sources(&loaded.config, Some(text)).unwrap_or_else(|e| panic!("{text:?}: {e:?}"));
        }
    }

    const SYSTEM: &str = "hosts: files mdns4_minimal [NOTFOUND=return] dns\n";

    /// 6.15, 4.20: a word other than `files` and `dns` in a line `hosts` stops the start when a host of the
    /// configuration is a name. The error names the key and the word. An IP address or a missing file passes.
    #[test]
    fn p6_15_a_foreign_name_source_stops_the_start_for_a_host_name() {
        use crate::config::tests::{Fixture, messages, set};
        use crate::config::{StorageProfile, TelemetryConfig};
        let f = Fixture::new();
        let loaded = f.loaded(StorageProfile::Postgres);
        let config = &loaded.config;
        let errors = check_name_sources(config, Some(SYSTEM)).unwrap_err();
        let keys: Vec<&str> = errors.iter().map(|e| e.key.as_str()).collect();
        assert!(keys.contains(&"storage.postgres.host") && keys.contains(&"access.pdp.url"), "{keys:?}");
        let text = messages(&errors);
        assert!(text.contains("storage.postgres.host: expected a host name"), "{text}");
        assert!(text.contains("found the word \"mdns4_minimal\" in a line hosts of /etc/nsswitch.conf"), "{text}");
        // The sources files and dns, with the actions, and a missing file, pass.
        check_name_sources(config, Some("hosts: files [NOTFOUND=return] dns\n")).unwrap();
        check_name_sources(config, Some("passwd: files systemd\n")).unwrap();
        check_name_sources(config, None).unwrap();
        // A host with an IP address is not a name: the lookup does not read `nsswitch.conf` for it.
        let ip = set(&f.reference(StorageProfile::Postgres), "storage.postgres", "host", "\"192.0.2.10\"");
        let ip = set(&ip, "access.pdp", "url", "\"https://[2001:db8::1]:8443\"");
        let ip = f.load_text(&ip).unwrap_or_else(|e| panic!("{}", messages(&e)));
        check_name_sources(&ip.config, Some(SYSTEM)).unwrap();
        // The telemetry with a name adds its key.
        let on = set(&f.reference(StorageProfile::Postgres), "telemetry", "enabled", "true");
        let on = set(&on, "telemetry", "otlp_endpoint", "\"http://otel.example.test:4318\"");
        let on = set(&on, "telemetry", "service_name", "\"pupitre\"");
        let on = set(&on, "telemetry", "export_interval", "\"15s\"");
        let on = f.load_text(&on).unwrap_or_else(|e| panic!("{}", messages(&e)));
        assert!(matches!(on.config.telemetry, TelemetryConfig::Enabled { .. }));
        let errors = check_name_sources(&on.config, Some(SYSTEM)).unwrap_err();
        let keys: Vec<String> = errors.into_iter().map(|e| e.key).collect();
        assert!(keys.contains(&"telemetry.otlp_endpoint".to_string()), "{keys:?}");
    }
}
