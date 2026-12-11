// SPDX-License-Identifier: MIT OR Apache-2.0
//! The commands `import-volume` and `export-volume` (6.24, 6.27): read a folder into the volume
//! of the profile `postgres`, and write that volume into an empty folder (2.29).
//!
//! The command line is read in `parse`. `run` loads the block `storage` in the read mode Storage (6.20), opens
//! the store, and does the transfer. It never reads the environment: `main` gives the captured copy (6.25).
//!
//! The import reads the folder first and stops before it writes anything when the folder breaks a rule of
//! 2.29. The store then writes all files in one transaction. At the end, each command checks the etag of each
//! file again (2.29).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::DirBuilder;
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pupitre_core::etag::Etag;
use pupitre_core::folder::model::{FileEntry, FileMap, FolderError, FolderLimits, Layout, RelPath, VolumeId};
use pupitre_core::folder::{self};
use pupitre_store::mac::SecretKey;
use pupitre_store::postgres::files::{PgFileStore, PgFilesSettings, RawFile};
use pupitre_store::postgres::{PgPassword, PgRunStore, PgTls, PostgresSettings};
use pupitre_store::volume;

use crate::seed::{path_string, walk};
use crate::server::startup::store_history_keep;

use super::{EXIT_FAILURE, EXIT_OK, UsageError, need_path, parse_options};
use crate::config::{self, CapturedEnvironment, LoadedStorage, PostgresTls, StorageBackend};

/// The mode of a folder that the export writes (2.29).
const FOLDER_MODE: u32 = 0o755;

/// The time that sealed inputs wait for the runner node. These commands never use the run state, so the value
/// has no effect. The spec gives no value for a command: this is the default of `runner.input_ttl` (6.12).
const UNUSED_INPUT_TTL: Duration = Duration::from_secs(300);

/// The direction of the transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Direction {
    /// `import-volume --from <folder>`
    Import,
    /// `export-volume --to <folder>`
    Export,
}

impl Direction {
    /// The name of the command.
    pub(super) fn command(self) -> &'static str {
        match self {
            Direction::Import => "import-volume",
            Direction::Export => "export-volume",
        }
    }

    fn folder_option(self) -> &'static str {
        match self {
            Direction::Import => "--from",
            Direction::Export => "--to",
        }
    }
}

/// The options of the command: the configuration file and the folder. Each path is absolute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Args {
    /// The direction.
    pub direction: Direction,
    /// `--config`
    pub config: PathBuf,
    /// `--from` for the import, `--to` for the export.
    pub folder: PathBuf,
}

/// Read the options of the command (6.24).
pub(super) fn parse(direction: Direction, rest: &[OsString]) -> Result<Args, UsageError> {
    let command = direction.command();
    let folder_option = direction.folder_option();
    let mut o = parse_options(command, rest, &["--config", folder_option])?;
    Ok(Args {
        direction,
        config: need_path(command, &mut o, "--config")?,
        folder: need_path(command, &mut o, folder_option)?,
    })
}

/// Run the command. The answer is the exit code.
pub(super) fn run(args: &Args, env: &CapturedEnvironment) -> u8 {
    execute(args, env, &mut std::io::stdout().lock(), &mut std::io::stderr().lock())
}

/// Run the command with the two streams that the caller gives. A failure writes one line or more on `err`.
fn execute(args: &Args, env: &CapturedEnvironment, out: &mut impl Write, err: &mut impl Write) -> u8 {
    match transfer(args, env, out, err) {
        Ok(()) => EXIT_OK,
        Err(lines) => {
            for line in lines {
                let _ = writeln!(err, "{line}");
            }
            EXIT_FAILURE
        }
    }
}

/// The settings that the command reads from the block `storage` and the block `limits`.
struct Setup {
    volume: VolumeId,
    layout: Layout,
    limits: FolderLimits,
}

fn setup(loaded: &LoadedStorage) -> Result<Setup, String> {
    let v = &loaded.storage.volume;
    let depth = usize::try_from(loaded.limits.max_file_depth).unwrap_or(usize::MAX);
    let rel = |key: &str, text: &str| {
        RelPath::parse(text, depth)
            .map_err(|e| format!("storage.volume.{key}: expected a relative path, found {text:?}: {e}"))
    };
    Ok(Setup {
        volume: VolumeId::parse(&v.id).map_err(|e| format!("storage.volume: {e}"))?,
        layout: Layout {
            inventories_dir: rel("inventories_dir", &v.inventories_dir)?,
            playbooks_dir: rel("playbooks_dir", &v.playbooks_dir)?,
            excluded_dirs: v.excluded_dirs.iter().map(|d| rel("excluded_dirs", d)).collect::<Result<Vec<_>, _>>()?,
        },
        limits: loaded.limits.folder_limits(),
    })
}

/// Open the files of the volume on the database of the block `storage.postgres` (2.19). The command resolves
/// `storage.postgres.host` with the lookup of the libc, as `serve` does. So `name_source` checks the name sources
/// of the host first (6.15, 4.20): its arguments are the key and the host. An error stops the command before the
/// connection. The open of the store checks the key and the schema number (2.27, 2.28).
async fn open_files(
    loaded: &LoadedStorage,
    setup: &Setup,
    name_source: impl FnOnce(&'static str, &str) -> Result<(), config::ConfigError>,
) -> Result<PgFileStore, String> {
    let StorageBackend::Postgres(p) = &loaded.storage.backend else {
        return Err("storage.postgres: the block is absent".to_string());
    };
    name_source("storage.postgres.host", &p.host).map_err(|e| e.to_string())?;
    let key = SecretKey::parse_hex(loaded.storage.secret_key.expose())
        .ok_or_else(|| "storage.secret_key: expected 64 lower-case hexadecimal characters".to_string())?;
    let runs = PgRunStore::open(&PostgresSettings {
        host: p.host.clone(),
        port: p.port,
        database: p.database.clone(),
        user: p.user.clone(),
        password: PgPassword::new(p.password.expose().to_string()),
        tls: match &p.tls {
            PostgresTls::Disable => PgTls::Disable,
            PostgresTls::VerifyFull { ca_pem, server_name } => {
                PgTls::VerifyFull { ca_pem: ca_pem.clone(), server_name: server_name.clone() }
            }
        },
        max_connections: p.max_connections,
        connect_timeout: p.connect_timeout,
        statement_timeout: p.statement_timeout,
        poll_interval: p.poll_interval,
        input_ttl: UNUSED_INPUT_TTL,
        secret_key: key,
    })
    .await
    .map_err(|e| format!("storage.postgres: {e}"))?;
    PgFileStore::open(
        runs.shared(),
        &PgFilesSettings {
            volume: setup.volume.clone(),
            layout: setup.layout.clone(),
            limits: setup.limits,
            history_keep: store_history_keep(loaded.storage.read_only, loaded.storage.volume.history_keep)
                .map_err(|e| format!("storage.volume.history_keep: {e}"))?,
            read_only: loaded.storage.read_only,
        },
    )
    .await
    .map_err(|e| format!("storage.volume: {e}"))
}

/// The work of a command. An error is the list of the lines for the standard error.
fn transfer(
    args: &Args,
    env: &CapturedEnvironment,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<(), Vec<String>> {
    let command = args.direction.command();
    let line = |text: String| vec![format!("{command}: {text}")];
    let loaded = config::load_storage(&args.config, env)
        .map_err(|errors| errors.iter().map(ToString::to_string).collect::<Vec<_>>())?;
    if !matches!(loaded.storage.backend, StorageBackend::Postgres(_)) {
        return Err(line(r#"expected the block "storage.postgres", found "storage.sqlite""#.to_string()));
    }
    // 2.32, 6.27: an import writes to the store, so a read-only store stops it before it reads the folder. An export
    // only reads.
    if args.direction == Direction::Import && loaded.storage.read_only {
        return Err(vec![
            "storage.read_only: expected false for a command that writes to the store, found true".to_string(),
        ]);
    }
    let setup = setup(&loaded).map_err(line)?;
    // The folder of an import is read before the store opens, so a folder that breaks 2.29 stops the command
    // with no connection and no write.
    let read = match args.direction {
        Direction::Import => Some(read_folder(&args.folder, &setup).map_err(line)?),
        Direction::Export => {
            prepare_target(&args.folder).map_err(line)?;
            None
        }
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| line(format!("the runtime does not start: {e}")))?;
    runtime.block_on(async {
        let files = open_files(&loaded, &setup, config::reach::check_host_name_source_of_system).await.map_err(line)?;
        match read {
            Some(read) => {
                for warning in &read.warnings {
                    let _ = writeln!(err, "{command}: warning: {warning}");
                }
                let report = files.import_raw(&read.files).await.map_err(|e| line(e.to_string()))?;
                let stored = files.export_raw().await.map_err(|e| line(e.to_string()))?;
                check_etags(&read.files, &stored).map_err(line)?;
                let _ = writeln!(
                    out,
                    "{command}: wrote {} files and deleted {} files in the volume \"{}\"",
                    report.imported,
                    report.deleted,
                    setup.volume.as_str()
                );
            }
            None => {
                let stored = files.export_raw().await.map_err(|e| line(e.to_string()))?;
                volume::export_files(&args.folder, &stored).map_err(line)?;
                volume::check_exported(&args.folder, &stored).map_err(line)?;
                let _ = writeln!(out, "{command}: wrote {} files to {}", stored.len(), args.folder.display());
            }
        }
        Ok(())
    })
}

/// The result of the read of a folder (2.29): the files and the warnings for the files that 2.7 refuses.
#[derive(Debug, Default)]
struct FolderRead {
    files: Vec<RawFile>,
    warnings: Vec<String>,
}

/// Read a folder with the rules of 2.2 to 2.7 and the layout keys (2.29). The folder is not changed. The reader of
/// the seed walks it from open descriptors and never follows a link (`seed_walk.rs`). A rule that stops the command
/// gives an error with the path. A regular file that breaks another rule of 2.7 is in the files, with a warning.
fn read_folder(root: &Path, setup: &Setup) -> Result<FolderRead, String> {
    let rules = walk::Rules {
        layout: &setup.layout,
        limits: &setup.limits,
        check_owner: true,
        count_folders: false,
        collect: false,
    };
    let read = walk::read(root, rules);
    if let Some(fault) = read.faults.first() {
        return Err(format!("{}: {}", path_string(&fault.path), fault.cause));
    }
    let files: Vec<RawFile> = read.files.into_iter().map(|f| RawFile { path: f.path, bytes: f.bytes }).collect();
    let warnings = refused_warnings(&files, setup);
    Ok(FolderRead { files, warnings })
}

/// The warnings for the files that 2.7 refuses and that the store keeps: a name outside 2.1, a path above
/// `limits.max_file_depth`, a text that fails 2.4 or 2.5, and a folder above a limit of 2.30. The rules of
/// part 9 need the block `runner`, which the read mode Storage does not read, so they give no warning here.
fn refused_warnings(files: &[RawFile], setup: &Setup) -> Vec<String> {
    let depth = usize::try_from(setup.limits.max_file_depth).unwrap_or(usize::MAX);
    let mut warnings = Vec::new();
    let mut map = FileMap::new(setup.layout.clone());
    for file in files {
        match RelPath::parse(&file.path, depth) {
            Ok(path) => {
                let class = folder::classify(&path, &file.bytes, &setup.layout);
                map.insert(FileEntry::new(path, file.bytes.clone(), class));
            }
            Err(_) if RelPath::parse(&file.path, usize::MAX).is_ok() => warnings.push(format!(
                "{}: the path has more segments than limits.max_file_depth ({}) (F4)",
                path_string(&file.path),
                setup.limits.max_file_depth
            )),
            Err(_) => warnings.push(format!("{}: the name breaks the rule of 2.1 (F4)", path_string(&file.path))),
        }
    }
    match folder::read(&map, &setup.limits) {
        Ok(model) => {
            for refused in &model.refused {
                for problem in &refused.problems {
                    warnings.push(format!(
                        "{}: {} ({})",
                        path_string(refused.path.as_str()),
                        problem.title,
                        problem.rule
                    ));
                }
            }
        }
        Err(e @ FolderError::OverLimit { .. }) => {
            warnings.push(format!("{e}: each instance keeps no file until an operator fixes the folder (2.30)"));
        }
    }
    warnings
}

/// Check the files that the store holds against the files of the folder (2.29). The command stops with the
/// first path that differs.
fn check_etags(folder: &[RawFile], stored: &[RawFile]) -> Result<(), String> {
    let etags = |files: &[RawFile]| -> BTreeMap<String, Etag> {
        files.iter().map(|f| (f.path.clone(), Etag::of(&f.bytes))).collect()
    };
    let (want, have) = (etags(folder), etags(stored));
    for (path, etag) in &want {
        match have.get(path) {
            Some(found) if found == etag => {}
            Some(found) => {
                return Err(format!("{}: the etag in the store is {found}, expected {etag}", path_string(path)));
            }
            None => return Err(format!("{}: the file is not in the store after the import", path_string(path))),
        }
    }
    if let Some(extra) = have.keys().find(|p| !want.contains_key(*p)) {
        return Err(format!("{}: the store holds a file that the folder lacks after the import", path_string(extra)));
    }
    Ok(())
}

/// Make sure that the target of an export is an empty folder that follows the rule of the import for a folder (2.29).
/// A folder that does not exist is made.
fn prepare_target(folder: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(folder) {
        Ok(meta) if meta.is_dir() => {
            let mut entries = std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
            if entries.next().is_some() {
                return Err(format!("{}: expected an empty folder, found a folder that holds files", folder.display()));
            }
            // The rule of the import for a folder applies to the target (2.29): the user of the command or root owns
            // it, and the group and the other users cannot write it.
            volume::check_export_target(folder)
        }
        Ok(meta) => Err(format!(
            "{}: expected an empty folder, found {}",
            folder.display(),
            if meta.file_type().is_symlink() { "a symbolic link" } else { "a file" }
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            DirBuilder::new().mode(FOLDER_MODE).create(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
            // The umask can clear bits of the mode of `mkdir`. The store sets the mode with `fchmod` on the
            // descriptor of the folder, opened with `O_NOFOLLOW`, so a link in place of the folder is never followed.
            volume::set_export_root_mode(folder)
        }
        Err(e) => Err(format!("{}: {e}", folder.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<OsString> {
        line.split_whitespace().map(OsString::from).collect()
    }

    #[test]
    fn p6_24_the_two_commands_read_their_options() {
        let import = parse(Direction::Import, &words("--config /etc/pupitre.hcl --from /srv/ansible")).unwrap();
        assert_eq!(import.folder, PathBuf::from("/srv/ansible"));
        let export = parse(Direction::Export, &words("-c /etc/pupitre.hcl --to /srv/out")).unwrap();
        assert_eq!((export.direction, export.folder), (Direction::Export, PathBuf::from("/srv/out")));
    }

    /// 2.29: the command makes a new target folder with the mode 0755, set on the descriptor of the folder. A target
    /// that is a link is refused, and the file that the link names keeps its mode.
    #[test]
    fn p2_29_a_new_target_folder_has_the_mode_0755_and_a_link_is_refused() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("out");
        prepare_target(&target).unwrap();
        assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o7777, 0o755);
        let secret = t.path().join("secret.key");
        std::fs::write(&secret, b"x").unwrap();
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = t.path().join("link");
        symlink(&secret, &link).unwrap();
        assert!(prepare_target(&link).unwrap_err().contains("a symbolic link"));
        assert_eq!(std::fs::metadata(&secret).unwrap().permissions().mode() & 0o7777, 0o600);
    }

    /// 2.29: the target of an export follows the rule of the import for a folder. An empty target that the group or the
    /// other users can write stops the command before it opens the store.
    #[test]
    fn p2_29_a_target_that_the_group_or_the_other_users_can_write_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("out");
        std::fs::create_dir(&target).unwrap();
        for mode in [0o777, 0o775, 0o757] {
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode)).unwrap();
            let error = prepare_target(&target).unwrap_err();
            assert!(error.contains("expected a folder that only the user of the command or root owns"), "{error}");
        }
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).unwrap();
        prepare_target(&target).unwrap();
    }

    /// The blocks that do not depend on the storage.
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

    /// A configuration file with the profile `postgres` and the host that the test gives. The closed schema needs the
    /// other blocks, although the mode Storage does not read them.
    fn postgres_storage(dir: &Path, host: &str) -> LoadedStorage {
        use std::os::unix::fs::PermissionsExt;
        let secret = |name: &str, text: &str| {
            let path = dir.join(name);
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            path
        };
        let key = secret("key", "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0");
        let user = secret("user", "pupitre");
        let password = secret("password", "secret");
        let text = format!(
            "storage {{\n  secret_key_file = \"{}\"\n  read_only       = false\n  volume \"web\" {{\n    inventories_dir = \"inventories\"\n    playbooks_dir   = \"playbooks\"\n    excluded_dirs   = [\"excluded\"]\n    history_keep    = 100\n  }}\n  postgres {{\n    host          = \"{host}\"\n    port          = 5432\n    database      = \"pupitre\"\n    user_file     = \"{}\"\n    password_file = \"{}\"\n    tls_mode      = \"disable\"\n    max_connections = 8\n    connect_timeout = \"1s\"\n    statement_timeout = \"10s\"\n    poll_interval = \"5s\"\n  }}\n}}\n{OTHER_BLOCKS}",
            key.display(),
            user.display(),
            password.display()
        );
        let file = dir.join("pupitre.hcl");
        std::fs::write(&file, text).unwrap();
        config::load_storage(&file, &CapturedEnvironment::from_pairs(std::iter::empty()))
            .unwrap_or_else(|e| panic!("{}", e.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")))
    }

    /// 6.15, 4.20 and 6.24: `import-volume` and `export-volume` resolve `storage.postgres.host` with the lookup of the
    /// libc, so they run the check of the name sources of `serve`. A name with a source other than `files` and `dns`
    /// stops the command before the connection, and the error names the key and the word. Before the fix, `open_files`
    /// had no such check and went on to the connection.
    #[tokio::test]
    async fn p6_15_the_volume_commands_check_the_name_sources_of_the_database_host() {
        use crate::config::reach::check_host_name_source;
        let t = tempfile::tempdir().unwrap();
        let name = postgres_storage(t.path(), "db-01.example.test");
        let setup = setup(&name).unwrap();
        let foreign =
            |key: &'static str, host: &str| check_host_name_source(key, host, Some("hosts: files mdns4_minimal dns\n"));
        let Err(error) = open_files(&name, &setup, foreign).await else { panic!("the check stops the command") };
        assert!(error.starts_with("storage.postgres.host: expected a host name"), "{error}");
        assert!(error.contains("found the word \"mdns4_minimal\" in a line hosts of /etc/nsswitch.conf"), "{error}");
        assert!(error.contains("\"db-01.example.test\""), "{error}");
        // The sources files and dns pass the check, so the command goes on to the connection. The port is closed, so
        // the error is the error of the connection and not of the check.
        let ip = postgres_storage(t.path(), "127.0.0.1");
        let Err(error) = open_files(&ip, &setup, foreign).await else { panic!("no server listens") };
        assert!(error.starts_with("storage.postgres: "), "an IP address is no name: {error}");
        assert!(!error.contains("nsswitch"), "{error}");
    }

    #[test]
    fn p6_24_a_wrong_option_or_a_relative_path_is_a_usage_error() {
        assert!(parse(Direction::Import, &words("--config /c.hcl --to /x")).is_err());
        assert!(parse(Direction::Export, &words("--config /c.hcl --from /x")).is_err());
        assert!(parse(Direction::Import, &words("--config /c.hcl")).is_err());
        assert!(parse(Direction::Import, &words("--config /c.hcl --from relative")).is_err());
    }
}
