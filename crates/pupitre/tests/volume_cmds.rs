// SPDX-License-Identifier: MIT OR Apache-2.0
//! The commands `import-volume` and `export-volume` (6.27, 2.29): the cases that need no PostgreSQL server. They
//! test the profile check, the configuration errors, the usage errors, the rules for a folder to read, and the
//! rules for a folder to write. A case stops before the command opens a connection, so a closed port shows it.

mod volume_support;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use volume_support::{
    KEY, Server, postgres_config, put, read_only, run, stderr, stdout, transfer, volume_profile_file, write,
};

/// A configuration file for the profile `postgres` with a port where no server listens.
fn closed_port_config(dir: &Path) -> std::path::PathBuf {
    let key = dir.join("key");
    write(&key, KEY);
    let (user, password) = (dir.join("user"), dir.join("password"));
    write(&user, "pupitre");
    write(&password, "secret");
    let config = dir.join("pupitre.hcl");
    write(
        &config,
        &postgres_config(
            &key,
            &Server {
                host: "127.0.0.1",
                port: 1,
                database: "pupitre",
                user_file: &user,
                password_file: &password,
                tls: None,
            },
        ),
    );
    config
}

/// 6.27: with the block `storage.sqlite`, each command stops with exit code 1 and the message of the spec.
#[test]
fn p6_27_the_block_sqlite_stops_the_command() {
    let dir = tempfile::tempdir().expect("a folder");
    let config = volume_profile_file(dir.path());
    let folder = dir.path().join("folder");
    std::fs::create_dir(&folder).expect("a folder");
    for command in ["import-volume", "export-volume"] {
        let output = transfer(command, &config, &folder);
        assert_eq!(output.status.code(), Some(1), "{command}");
        assert_eq!(
            stderr(&output),
            format!("{command}: expected the block \"storage.postgres\", found \"storage.sqlite\"\n")
        );
        assert_eq!(stdout(&output), "");
    }
    assert_eq!(std::fs::read_dir(&folder).expect("the folder").count(), 0, "the folder stays empty");
}

/// 6.27, 6.1: a configuration error gives exit code 1. The message names the key.
#[test]
fn p6_27_a_configuration_error_gives_exit_1_and_names_the_key() {
    let dir = tempfile::tempdir().expect("a folder");
    let config = closed_port_config(dir.path());
    // An unknown key stops the program (the closed schema).
    let text = std::fs::read_to_string(&config)
        .expect("the file")
        .replace("tls_mode = \"disable\"", "tls_mode = \"disable\"\n    unknown_key = 1");
    write(&config, &text);
    let folder = dir.path().join("folder");
    std::fs::create_dir(&folder).expect("a folder");
    let output = transfer("import-volume", &config, &folder);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("unknown_key"), "{}", stderr(&output));
    // A key file that is absent stops the program, and the error names the key and the path.
    write(&config, &std::fs::read_to_string(&config).expect("the file").replace("    unknown_key = 1\n", ""));
    std::fs::remove_file(dir.path().join("key")).expect("remove the key file");
    let output = transfer("export-volume", &config, &dir.path().join("out"));
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("storage.secret_key"), "{}", stderr(&output));
    assert!(!dir.path().join("out").exists(), "an error of the configuration makes no folder");
    // A file that does not exist.
    let output = transfer("import-volume", &dir.path().join("none.hcl"), &folder);
    assert_eq!(output.status.code(), Some(1));
}

/// 6.26, 6.27: a command line that is not valid gives exit code 2 and the usage text on the standard error.
#[test]
fn p6_27_a_command_line_that_is_not_valid_gives_exit_2() {
    let cases: [&[&str]; 6] = [
        &["import-volume"],
        &["import-volume", "--config", "/etc/x.hcl"],
        &["import-volume", "--config", "relative.hcl", "--from", "/srv/x"],
        &["import-volume", "--config", "/etc/x.hcl", "--from", "/srv/x", "--to", "/srv/y"],
        &["export-volume", "--config", "/etc/x.hcl", "--from", "/srv/x"],
        &["export-volume", "--config", "/etc/x.hcl", "--to", "/srv/x", "--config", "/etc/y.hcl"],
    ];
    for args in cases {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(stderr(&output).contains("usage: pupitre"), "{args:?}: {}", stderr(&output));
        assert_eq!(stdout(&output), "");
    }
}

/// 6.27: a server that does not answer gives exit code 1 and a line that names the block.
#[test]
fn p6_27_a_server_that_does_not_answer_gives_exit_1() {
    let dir = tempfile::tempdir().expect("a folder");
    let config = closed_port_config(dir.path());
    let folder = dir.path().join("folder");
    std::fs::create_dir(&folder).expect("a folder");
    let output = transfer("import-volume", &config, &folder);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).starts_with("import-volume: storage.postgres: "), "{}", stderr(&output));
    let output = transfer("export-volume", &config, &folder);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).starts_with("export-volume: storage.postgres: "), "{}", stderr(&output));
    assert_eq!(std::fs::read_dir(&folder).expect("the folder").count(), 0, "a failed export writes no file");
}

/// One case of a folder that breaks a rule: the name, the function that makes the folder, and the text of the error.
type Case = (&'static str, Box<dyn Fn(&Path)>, &'static str);

/// 2.29: the import reads the folder first. A rule that the folder breaks stops the command before it opens a
/// connection: the closed port is never used, and the error names the path.
#[test]
fn p2_29_a_folder_that_breaks_a_rule_stops_the_import_before_the_connection() {
    let dir = tempfile::tempdir().expect("a folder");
    let config = closed_port_config(dir.path());
    let cases: Vec<Case> = vec![
        (
            "a symbolic link",
            Box::new(|f| {
                std::fs::create_dir_all(f.join("files")).expect("a folder");
                std::os::unix::fs::symlink("/etc/hostname", f.join("files/link.txt")).expect("a link");
            }),
            "\"files/link.txt\": expected a regular file, found a symbolic link",
        ),
        (
            "a named pipe",
            Box::new(|f| {
                let made = std::process::Command::new("mkfifo").arg(f.join("pipe")).status().expect("run mkfifo");
                assert!(made.success());
            }),
            "\"pipe\": expected a regular file, found a named pipe",
        ),
        (
            "a file with a link count above 1",
            Box::new(|f| {
                write(&f.join("a.yml"), "a: 1\n");
                std::fs::hard_link(f.join("a.yml"), f.join("b.yml")).expect("a hard link");
            }),
            "\"a.yml\": expected a regular file with one link, found a file with 2 links",
        ),
        (
            "a file above the limit",
            Box::new(|f| {
                std::fs::create_dir_all(f.join("files")).expect("a folder");
                std::fs::write(f.join("files/big.bin"), vec![b'x'; 1024 * 1024 + 1]).expect("a file");
            }),
            "\"files/big.bin\": ",
        ),
    ];
    for (what, make, expect) in cases {
        let folder = tempfile::tempdir().expect("a folder");
        make(folder.path());
        let output = transfer("import-volume", &config, folder.path());
        assert_eq!(output.status.code(), Some(1), "{what}");
        let text = stderr(&output);
        assert!(text.starts_with("import-volume: "), "{what}: {text}");
        assert!(text.contains(expect), "{what}: {text}");
        assert!(!text.contains("storage.postgres"), "{what}: the command does not open a connection: {text}");
    }
}

/// 2.29: the target of an export is an empty folder. A folder with a file, a file, and a link to a folder stop
/// the command before it opens a connection, and they stay as they are.
#[test]
fn p2_29_an_export_needs_an_empty_folder_or_a_path_that_does_not_exist() {
    let dir = tempfile::tempdir().expect("a folder");
    let config = closed_port_config(dir.path());
    let full = dir.path().join("full");
    std::fs::create_dir(&full).expect("a folder");
    write(&full.join("keep.txt"), "keep\n");
    let file = dir.path().join("file");
    write(&file, "a file\n");
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&full, &link).expect("a link");
    for target in [&full, &file, &link] {
        let output = transfer("export-volume", &config, target);
        assert_eq!(output.status.code(), Some(1), "{}", target.display());
        let text = stderr(&output);
        assert!(text.starts_with("export-volume: "), "{text}");
        assert!(text.contains("expected an empty folder"), "{text}");
        assert!(!text.contains("storage.postgres"), "the command does not open a connection: {text}");
    }
    assert_eq!(std::fs::read_to_string(full.join("keep.txt")).expect("the file"), "keep\n");
    assert_eq!(std::fs::read_to_string(&file).expect("the file"), "a file\n");
    // A path that does not exist: the command makes the folder with the mode 0755, then fails on the connection.
    let fresh = dir.path().join("fresh");
    let output = transfer("export-volume", &config, &fresh);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("storage.postgres"), "{}", stderr(&output));
    assert_eq!(std::fs::metadata(&fresh).expect("the folder").permissions().mode() & 0o777, 0o755);
}

/// 2.32, 6.27: `import-volume` stops with a read-only store before it reads the folder and before it opens a
/// connection. The message is the message of the specification, and the folder is not read: a folder that breaks a
/// rule gives the same message. `export-volume` accepts the store and goes on to the connection.
#[test]
fn p6_27_a_read_only_store_stops_the_import_and_not_the_export() {
    let dir = tempfile::tempdir().expect("a folder");
    let config = closed_port_config(dir.path());
    let text = std::fs::read_to_string(&config).expect("the file");
    write(&config, &read_only(&text));
    let bad = dir.path().join("bad");
    put(&bad, "a b.yml", "a: 1\n");
    for folder in [dir.path().join("empty-folder"), bad] {
        std::fs::create_dir_all(&folder).expect("a folder");
        let output = transfer("import-volume", &config, &folder);
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(
            stderr(&output),
            "storage.read_only: expected false for a command that writes to the store, found true\n"
        );
        assert_eq!(stdout(&output), "");
    }
    let target = dir.path().join("target");
    let output = transfer("export-volume", &config, &target);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("storage.postgres"), "the export went on to the connection: {}", stderr(&output));
}

/// 2.29: the import reads a folder with the reader of the seed. A regular file that breaks a rule of 2.7 is imported
/// with a warning, but a link, a mode that the group can write and a link count stop the command with the path.
#[test]
fn p2_29_the_import_reads_the_folder_with_the_reader_of_the_seed() {
    let dir = tempfile::tempdir().expect("a folder");
    let config = closed_port_config(dir.path());
    let folder = dir.path().join("folder");
    put(&folder, "a.yml", "a: 1\n");
    std::fs::set_permissions(folder.join("a.yml"), std::fs::Permissions::from_mode(0o664)).expect("a mode");
    let output = transfer("import-volume", &config, &folder);
    assert_eq!(output.status.code(), Some(1));
    let text = stderr(&output);
    assert!(text.starts_with("import-volume: \"a.yml\": expected a file that only the user"), "{text}");
    assert!(text.contains("the mode 0664"), "{text}");
    assert!(!text.contains("storage.postgres"), "{text}");
}

/// 6.27, 6.22: a path in a message of `import-volume` is a JSON string with the escapes of 6.22. A name with an
/// escape character or a character that reorders text shows as `\uXXXX`, never as raw bytes.
#[test]
fn p6_27_a_path_in_a_message_of_the_import_has_the_escapes_of_the_path_form() {
    let dir = tempfile::tempdir().expect("a folder");
    let config = closed_port_config(dir.path());
    let folder = dir.path().join("folder");
    std::fs::create_dir(&folder).expect("a folder");
    for (name, shown) in [
        ("esc\u{1b}[31mred.txt", "\"esc\\u001b[31mred.txt\""),
        ("bidi\u{202e}gnp.txt", "\"bidi\\u202egnp.txt\""),
        ("line\u{2028}break.txt", "\"line\\u2028break.txt\""),
    ] {
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).expect("a folder");
        std::os::unix::fs::symlink("/etc/hostname", folder.join(name)).expect("a link");
        let output = transfer("import-volume", &config, &folder);
        assert_eq!(output.status.code(), Some(1));
        let text = stderr(&output);
        assert!(text.contains(&format!("import-volume: {shown}: expected a regular file")), "{text:?}");
        assert!(!text.chars().any(|c| matches!(c, '\u{1b}' | '\u{202e}' | '\u{2028}')), "{text:?}");
    }
}
