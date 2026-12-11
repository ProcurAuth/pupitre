// SPDX-License-Identifier: MIT OR Apache-2.0
//! The command line (6.26).
//!
//! The parser is written by hand. A subcommand is one variant of `Command`, one case of
//! `parse` and one case of `run_command`.
//!
//! Exit codes: 0 success, 1 configuration error or failure, 2 command line error.
//!
//! Each command of another part has its own file: `check_files`, `sandbox_exec`, `ssh_broker`, `ssh_signer` and
//! `volume_cmds`.
//! The body of `serve` is the work of the server (6.26).

mod check_files;
mod sandbox_exec;
mod ssh_broker;
mod ssh_signer;
mod volume_cmds;

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::config::{self, CapturedEnvironment, LoadedConfig, ReferenceFormat, StorageProfile};

/// Exit code of a success.
pub const EXIT_OK: u8 = 0;
/// Exit code of a configuration error or of a failure.
pub const EXIT_FAILURE: u8 = 1;
/// Exit code of a command line error.
pub const EXIT_USAGE: u8 = 2;

const USAGE: &str = "usage: pupitre <command> [options]\n\
commands:\n\
\x20 serve --config <path>\n\
\x20 check-config --config <path>\n\
\x20 print-config --config <path>\n\
\x20 print-reference --format hcl --profile volume|postgres\n\
\x20 print-reference --format markdown\n\
\x20 check-files --config <path>\n\
\x20 import-volume --config <path> --from <folder>\n\
\x20 export-volume --config <path> --to <folder>\n\
\x20 sandbox-exec --rules <path> -- <program> [<argument>]...   (the runner only)\n\
\x20 ssh-signer --rules <path>                                   (the runner only)\n\
\x20 ssh-broker --rules <path> --run <folder>                    (the runner only)\n\
\x20 version                           (also --version and -V)\n\
\x20 help                              (also --help and -h)\n\
each path is absolute; the short form of --config is -c\n\
exit codes:\n\
\x20 0  success\n\
\x20 1  a configuration error, or the command failed\n\
\x20 2  the command line is not valid";

/// A parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Serve { config: PathBuf },
    CheckConfig { config: PathBuf },
    CheckFiles { config: PathBuf },
    PrintConfig { config: PathBuf },
    PrintReference { format: ReferenceFormat, profile: Option<StorageProfile> },
    SandboxExec(sandbox_exec::Args),
    SshSigner { rules: PathBuf },
    SshBroker(ssh_broker::Args),
    VolumeTransfer(volume_cmds::Args),
}

/// A command line that is not valid. The text is the message for the standard error.
#[derive(Debug, Clone, PartialEq, Eq)]
struct UsageError(String);

fn usage<T>(message: impl Into<String>) -> Result<T, UsageError> {
    Err(UsageError(message.into()))
}

/// The options of one command line, each at most one time.
#[derive(Debug, Default)]
struct Options {
    values: Vec<(&'static str, String)>,
}

impl Options {
    fn take(&mut self, name: &str) -> Option<String> {
        let i = self.values.iter().position(|(n, _)| *n == name)?;
        Some(self.values.remove(i).1)
    }
}

/// Read the options of a command. `accepts` lists the options with a value.
fn parse_options(command: &str, args: &[OsString], accepts: &[&'static str]) -> Result<Options, UsageError> {
    let mut options = Options::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let Some(text) = arg.to_str() else {
            return usage(format!("{command}: an argument is not valid UTF-8"));
        };
        let (flag, inline) = match text.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (text, None),
        };
        let flag = if flag == "-c" { "--config" } else { flag };
        let Some(name) = accepts.iter().find(|a| **a == flag) else {
            if text.starts_with('-') {
                return usage(format!("{command}: unknown option {flag}"));
            }
            return usage(format!("{command}: unexpected argument {text}"));
        };
        let value = match inline {
            Some(v) => v,
            None => match iter.next().map(|v| v.to_str()) {
                Some(Some(v)) => v.to_string(),
                Some(None) => return usage(format!("{command}: the value of {name} is not valid UTF-8")),
                None => return usage(format!("{command}: the option {name} needs a value")),
            },
        };
        if options.values.iter().any(|(n, _)| n == name) {
            return usage(format!("{command}: the option {name} is given two times"));
        }
        options.values.push((name, value));
    }
    Ok(options)
}

/// An absolute path option. A relative path stops the command (6.24).
fn need_path(command: &str, options: &mut Options, name: &str) -> Result<PathBuf, UsageError> {
    match options.take(name) {
        Some(v) if v.starts_with('/') => Ok(PathBuf::from(v)),
        Some(v) if v.is_empty() => usage(format!("{command}: the value of {name} is empty")),
        Some(_) => usage(format!("{command}: the value of {name} is not an absolute path")),
        None => usage(format!("{command}: the option {name} <path> is necessary")),
    }
}

fn parse(args: &[OsString]) -> Result<Command, UsageError> {
    let Some(first) = args.first() else {
        return usage("no command");
    };
    let rest = &args[1..];
    let Some(name) = first.to_str() else {
        return usage("the command is not valid UTF-8");
    };
    let config_only = |command: &str| -> Result<PathBuf, UsageError> {
        let mut o = parse_options(command, rest, &["--config"])?;
        need_path(command, &mut o, "--config")
    };
    match name {
        "help" | "--help" | "-h" => {
            parse_options(name, rest, &[])?;
            Ok(Command::Help)
        }
        "version" | "--version" | "-V" => {
            parse_options(name, rest, &[])?;
            Ok(Command::Version)
        }
        "serve" => Ok(Command::Serve { config: config_only("serve")? }),
        "check-config" => Ok(Command::CheckConfig { config: config_only("check-config")? }),
        "print-config" => Ok(Command::PrintConfig { config: config_only("print-config")? }),
        "check-files" => Ok(Command::CheckFiles { config: config_only("check-files")? }),
        "print-reference" => {
            let mut o = parse_options(name, rest, &["--format", "--profile"])?;
            let format = match o.take("--format").as_deref() {
                Some("hcl") => ReferenceFormat::Hcl,
                Some("markdown") => ReferenceFormat::Markdown,
                Some(other) => return usage(format!("print-reference: unknown format {other:?}; use hcl or markdown")),
                None => return usage("print-reference: the option --format is necessary"),
            };
            let profile = match o.take("--profile").as_deref() {
                Some("volume") => Some(StorageProfile::Volume),
                Some("postgres") => Some(StorageProfile::Postgres),
                Some(other) => {
                    return usage(format!("print-reference: unknown profile {other:?}; use volume or postgres"));
                }
                None => None,
            };
            match (format, profile) {
                (ReferenceFormat::Hcl, None) => {
                    usage("print-reference: the option --profile is necessary with --format hcl")
                }
                (ReferenceFormat::Markdown, Some(_)) => {
                    usage("print-reference: the option --profile does not apply to --format markdown")
                }
                _ => Ok(Command::PrintReference { format, profile }),
            }
        }
        "sandbox-exec" => sandbox_exec::parse(rest).map(Command::SandboxExec),
        "ssh-signer" => {
            let mut o = parse_options(name, rest, &["--rules"])?;
            Ok(Command::SshSigner { rules: need_path(name, &mut o, "--rules")? })
        }
        "ssh-broker" => ssh_broker::parse(rest).map(Command::SshBroker),
        "import-volume" => volume_cmds::parse(volume_cmds::Direction::Import, rest).map(Command::VolumeTransfer),
        "export-volume" => volume_cmds::parse(volume_cmds::Direction::Export, rest).map(Command::VolumeTransfer),
        other => usage(format!("unknown command {other:?}")),
    }
}

fn write_errors(errors: &[config::ConfigError]) {
    let mut err = std::io::stderr().lock();
    for e in errors {
        let _ = writeln!(err, "{e}");
    }
}

fn load(path: &Path, env: &CapturedEnvironment) -> Result<LoadedConfig, u8> {
    config::load(path, env).map_err(|errors| {
        write_errors(&errors);
        EXIT_FAILURE
    })
}

fn run_command(command: Command, env: &CapturedEnvironment) -> u8 {
    let mut out = std::io::stdout().lock();
    match command {
        Command::Help => {
            let _ = writeln!(out, "{USAGE}");
            EXIT_OK
        }
        Command::Version => {
            let _ = writeln!(out, "pupitre {}\nlicence: MIT OR Apache-2.0", env!("CARGO_PKG_VERSION"));
            EXIT_OK
        }
        Command::PrintReference { format, profile } => {
            // `parse` makes sure that the profile is present for the format `hcl`.
            let _ = write!(out, "{}", config::render_reference(format, profile.unwrap_or(StorageProfile::Volume)));
            EXIT_OK
        }
        Command::Serve { config } => match load(&config, env) {
            Ok(loaded) => serve(loaded),
            Err(code) => code,
        },
        Command::CheckConfig { config } => match load(&config, env) {
            Ok(loaded) => {
                for w in &loaded.warnings {
                    let _ = writeln!(std::io::stderr().lock(), "warning: {}: {}", w.event, w.message);
                }
                let _ = writeln!(out, "the configuration is valid");
                EXIT_OK
            }
            Err(code) => code,
        },
        Command::CheckFiles { config } => check_files::run(&config),
        Command::PrintConfig { config } => match load(&config, env) {
            Ok(loaded) => {
                let _ = write!(out, "{}", config::render_print_config(&loaded));
                EXIT_OK
            }
            Err(code) => code,
        },
        Command::SandboxExec(args) => sandbox_exec::run(&args),
        Command::SshSigner { rules } => ssh_signer::run(&ssh_signer::Args { rules }),
        Command::SshBroker(args) => ssh_broker::run(&args),
        Command::VolumeTransfer(args) => volume_cmds::run(&args, env),
    }
}

/// The command `serve` (6.26). The configuration is valid here. The start order, the signals and
/// the stop are in `server::startup`.
fn serve(loaded: LoadedConfig) -> u8 {
    crate::server::startup::run(loaded)
}

/// Run the command line. The answer is the exit code.
pub fn run<I: IntoIterator<Item = OsString>>(args: I, env: &CapturedEnvironment) -> u8 {
    let args: Vec<OsString> = args.into_iter().collect();
    match parse(&args) {
        Ok(command) => run_command(command, env),
        Err(UsageError(message)) => {
            let _ = writeln!(std::io::stderr().lock(), "{message}\n{USAGE}");
            EXIT_USAGE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(line: &str) -> Result<Command, UsageError> {
        parse(&line.split_whitespace().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn p6_26_the_commands() {
        assert_eq!(
            p("check-config -c /etc/pupitre.hcl"),
            Ok(Command::CheckConfig { config: "/etc/pupitre.hcl".into() })
        );
        assert_eq!(
            p("print-config --config=/etc/pupitre.hcl"),
            Ok(Command::PrintConfig { config: "/etc/pupitre.hcl".into() })
        );
        assert_eq!(p("--version"), Ok(Command::Version));
        assert_eq!(p("-h"), Ok(Command::Help));
        assert_eq!(
            p("print-reference --format hcl --profile postgres"),
            Ok(Command::PrintReference { format: ReferenceFormat::Hcl, profile: Some(StorageProfile::Postgres) })
        );
        assert_eq!(p("serve --config /etc/pupitre.hcl"), Ok(Command::Serve { config: "/etc/pupitre.hcl".into() }));
        assert_eq!(p("check-files -c /etc/pupitre.hcl"), Ok(Command::CheckFiles { config: "/etc/pupitre.hcl".into() }));
        // The commands of the runner (6.26): the parser reads their command lines.
        assert_eq!(
            p("sandbox-exec --rules /run/sandbox.json -- /usr/bin/ansible-playbook --check /p.yml"),
            Ok(Command::SandboxExec(sandbox_exec::Args {
                rules: "/run/sandbox.json".into(),
                program: "/usr/bin/ansible-playbook".into(),
                args: vec!["--check".into(), "/p.yml".into()],
            }))
        );
        assert_eq!(p("ssh-signer --rules /r.json"), Ok(Command::SshSigner { rules: "/r.json".into() }));
        assert_eq!(
            p("ssh-broker --rules /r.json --run /w/runs/1"),
            Ok(Command::SshBroker(ssh_broker::Args { rules: "/r.json".into(), run: "/w/runs/1".into() }))
        );
    }

    #[test]
    fn refusals() {
        for bad in [
            "",
            "serve",
            "serve --config etc/pupitre.hcl",
            "check-config",
            "check-config --config pupitre.hcl",
            "check-config --config /a --config /b",
            "check-files",
            "check-files --config pupitre.hcl",
            "check-files --config /a --from /b",
            "check-config --other /a",
            "print-reference --format hcl",
            "print-reference --format markdown --profile local",
            "ssh-signer",
            "ssh-signer --rules r.json",
            "sandbox-exec --rules /r.json",
            "sandbox-exec --rules /r.json --",
            "sandbox-exec --rules r.json -- /bin/true",
            "fetch --rules /r.json --run /w/runs/1",
            "unknown",
        ] {
            assert!(p(bad).is_err(), "{bad}");
        }
    }

    fn args(line: &str) -> Vec<OsString> {
        line.split_whitespace().map(OsString::from).collect()
    }

    /// A folder with a valid file of the profile `volume`. The file names a store key that exists.
    fn valid_file() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("temporary folder");
        let key = dir.path().join("store-key");
        std::fs::write(&key, "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff").expect("key file");
        let text = config::render_reference(ReferenceFormat::Hcl, StorageProfile::Volume)
            .replace("/run/secrets/pupitre/store-key", &key.display().to_string());
        let file = dir.path().join("pupitre.hcl");
        std::fs::write(&file, text).expect("configuration file");
        (dir, file)
    }

    #[test]
    fn p6_26_the_exit_code_0_is_a_success() {
        let env = CapturedEnvironment::from_pairs([]);
        let (_dir, file) = valid_file();
        let file = file.display();
        for line in [
            "version".to_string(),
            "--version".to_string(),
            "-V".to_string(),
            "help".to_string(),
            "--help".to_string(),
            "print-reference --format markdown".to_string(),
            "print-reference --format hcl --profile volume".to_string(),
            format!("check-config --config {file}"),
            format!("print-config --config {file}"),
        ] {
            assert_eq!(run(args(&line), &env), EXIT_OK, "{line}");
        }
    }

    #[test]
    fn p6_26_the_exit_code_1_is_a_configuration_error_or_a_failure() {
        let env = CapturedEnvironment::from_pairs([]);
        let dir = tempfile::tempdir().expect("temporary folder");
        let missing = dir.path().join("absent.hcl");
        let bad = dir.path().join("bad.hcl");
        std::fs::write(&bad, "unknown {\n}\n").expect("file");
        let empty = dir.path().join("empty.hcl");
        std::fs::write(&empty, "").expect("file");
        for command in ["check-config", "print-config"] {
            for file in [&missing, &bad, &empty] {
                assert_eq!(
                    run(args(&format!("{command} --config {}", file.display())), &env),
                    EXIT_FAILURE,
                    "{command} {file:?}"
                );
            }
        }
    }

    #[test]
    fn p6_26_the_exit_code_2_is_a_command_line_that_is_not_valid() {
        let env = CapturedEnvironment::from_pairs([]);
        for line in [
            "",
            "unknown",
            "check-config",
            "check-config --config relative.hcl",
            "check-config --config /a.hcl --config /b.hcl",
            "check-config --unknown /a.hcl",
            "print-config --config",
            "print-reference",
            "print-reference --format hcl",
            "print-reference --format markdown --profile volume --profile postgres",
            "version extra",
            "help extra",
        ] {
            assert_eq!(run(args(line), &env), EXIT_USAGE, "{line:?}");
        }
    }

    /// 6.26: `help` lists each command of the table, with `check-files`.
    #[test]
    fn p6_26_the_usage_text_lists_check_files() {
        assert!(USAGE.contains("check-files --config <path>"));
        for command in ["serve", "check-config", "print-config", "print-reference", "import-volume", "export-volume"] {
            assert!(USAGE.contains(command), "{command}");
        }
    }

    #[test]
    fn p6_26_a_valid_file_is_checked_with_no_secret_in_the_output() {
        // The command `print-config` never prints a secret (6.22): the line has the hidden value.
        let env = CapturedEnvironment::from_pairs([]);
        let (dir, file) = valid_file();
        let loaded = load(&file, &env).expect("valid");
        let text = config::render_print_config(&loaded);
        assert!(text.contains("storage.secret_key = <hidden>"));
        assert!(!text.contains("00112233"));
        drop(dir);
    }
}
