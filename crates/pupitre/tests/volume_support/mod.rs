// SPDX-License-Identifier: MIT OR Apache-2.0
//! Help for the tests of `import-volume` and `export-volume` (6.27): a configuration file and a run of the
//! binary. A test runs the program as a process, so it tests the exit code and the two streams.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The secret key of the tests: 64 lower-case hexadecimal characters (2.27).
pub const KEY: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0";

/// The id of the volume in the tests.
pub const VOLUME: &str = "web";

/// The file blocks that do not depend on the storage: all other blocks of a valid file.
const OTHER_BLOCKS: &str = r#"
server {
  listen        = "127.0.0.1:18080"
  ops_listen    = "127.0.0.1:19090"
  base_path     = "/"
  allowed_hosts = ["pupitre.example.test"]
}

log {
  level = "info"
}

telemetry {
  enabled = false
}

access {
  mode = "open"
}

runner {
  enabled = false
}
"#;

/// The place of the PostgreSQL server in a configuration file.
pub struct Server<'a> {
    pub host: &'a str,
    pub port: u16,
    pub database: &'a str,
    pub user_file: &'a Path,
    pub password_file: &'a Path,
    /// The CA file and the server name for `verify-full`. `None` gives `tls_mode = "disable"`.
    pub tls: Option<(&'a Path, &'a str)>,
}

/// The block `storage` with the volume of the tests.
fn volume_block() -> String {
    format!(
        "  volume \"{VOLUME}\" {{\n    inventories_dir = \"inventories\"\n    playbooks_dir   = \"playbooks\"\n    excluded_dirs   = [\"excluded\"]\n    history_keep    = 100\n"
    )
}

/// A file with the block `storage.postgres`.
pub fn postgres_config(key_file: &Path, server: &Server<'_>) -> String {
    let tls = match server.tls {
        Some((ca, name)) => format!(
            "    tls_mode = \"verify-full\"\n    ca_file     = \"{}\"\n    server_name = \"{name}\"\n",
            ca.display()
        ),
        None => "    tls_mode = \"disable\"\n".to_string(),
    };
    format!(
        "storage {{\n  secret_key_file = \"{key}\"\n  read_only       = false\n{volume}  }}\n  postgres {{\n    host          = \"{host}\"\n    port          = {port}\n    database      = \"{db}\"\n    user_file     = \"{user}\"\n    password_file = \"{password}\"\n{tls}    max_connections = 8\n    connect_timeout = \"1s\"\n    statement_timeout = \"10s\"\n    poll_interval = \"5s\"\n  }}\n}}\n{OTHER_BLOCKS}",
        key = key_file.display(),
        volume = volume_block(),
        host = server.host,
        port = server.port,
        db = server.database,
        user = server.user_file.display(),
        password = server.password_file.display(),
    )
}

/// A file with the block `storage.sqlite`.
pub fn sqlite_config(key_file: &Path, files: &Path, db: &Path) -> String {
    format!(
        "storage {{\n  secret_key_file = \"{key}\"\n  read_only       = false\n  volume \"{VOLUME}\" {{\n    path            = \"{files}\"\n    rescan_interval = \"5s\"\n    inventories_dir = \"inventories\"\n    playbooks_dir   = \"playbooks\"\n    excluded_dirs   = [\"excluded\"]\n    history_keep    = 100\n  }}\n  sqlite {{\n    path      = \"{db}\"\n    max_bytes = 4294967296\n  }}\n}}\n{OTHER_BLOCKS}",
        key = key_file.display(),
        files = files.display(),
        db = db.display(),
    )
}

/// Write a file of the tests.
pub fn write(path: &Path, text: &str) {
    std::fs::write(path, text).expect("write a test file");
}

/// The standard error of a run as text.
pub fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The standard output of a run as text.
pub fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Run the program with an empty environment. The program never needs a variable here (6.25).
pub fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pupitre")).args(args).env_clear().output().expect("run the program")
}

/// Run `import-volume` or `export-volume` with a configuration file and a folder.
pub fn transfer(command: &str, config: &Path, folder: &Path) -> Output {
    let option = if command == "import-volume" { "--from" } else { "--to" };
    run(&[command, "--config", &config.display().to_string(), option, &folder.display().to_string()])
}

/// Make a configuration file for the profile `volume` in a folder, and give its path.
pub fn volume_profile_file(dir: &Path) -> PathBuf {
    let key = dir.join("key");
    write(&key, KEY);
    let config = dir.join("pupitre.hcl");
    write(&config, &sqlite_config(&key, &dir.join("files"), &dir.join("state.db")));
    config
}

/// A configuration text with `storage.read_only = true`: the key `history_keep` is not permitted then (C18).
pub fn read_only(text: &str) -> String {
    text.replace("read_only       = false", "read_only       = true").replace("    history_keep    = 100\n", "")
}

/// A configuration text of the profile `postgres` with the key `seed_path`.
pub fn with_seed_path(text: &str, folder: &Path) -> String {
    text.replace(
        "    poll_interval = \"5s\"\n",
        &format!("    poll_interval = \"5s\"\n    seed_path     = \"{}\"\n", folder.display()),
    )
}

/// A configuration text with a block `limits` that sets the keys of `pairs`.
pub fn with_limits(text: &str, pairs: &[(&str, u64)]) -> String {
    let body: String = pairs.iter().map(|(k, v)| format!("  {k} = {v}\n")).collect();
    format!("{text}\nlimits {{\n{body}}}\n")
}

/// Write a file of a folder with the folders above it.
pub fn put(root: &Path, path: &str, text: &str) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().expect("a parent")).expect("make the folders");
    std::fs::write(full, text).expect("write a file");
}

/// A valid hosts file of one inventory.
pub const HOSTS: &str = "all:\n  hosts:\n    h1:\n      ansible_connection: local\n";
