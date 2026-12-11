// SPDX-License-Identifier: MIT OR Apache-2.0
//! The command `check-files` (6.33, 2.29): it reads the volume folder or the seed folder, prints each fault in the
//! byte order of the paths, and opens no connection. The tests run the program as a process, so they test the exit
//! code and the two streams. No test needs a PostgreSQL server: the port of the database is closed.

mod volume_support;

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use volume_support::{
    HOSTS, KEY, Server, postgres_config, put, read_only, run, sqlite_config, stderr, stdout, with_limits,
    with_seed_path, write,
};

/// The program with the command and the configuration file.
fn check(config: &Path) -> std::process::Output {
    run(&["check-files", "--config", &config.display().to_string()])
}

/// The faults on the standard error: the lines of the output that are no warning (6.33 item 7).
fn faults(output: &std::process::Output) -> String {
    let text = stderr(output);
    text.lines().filter(|l| !l.starts_with("warning: ")).map(|l| format!("{l}\n")).collect()
}

/// A configuration file of the profile `postgres`, with the seed folder when `seed` is given. The files of the
/// secrets do not exist: the mode None reads no `_file` value (6.20).
fn postgres_file(dir: &Path, seed: Option<&Path>, limits: &[(&str, u64)]) -> PathBuf {
    let key = dir.join("key");
    write(&key, KEY);
    let text = postgres_config(
        &key,
        &Server {
            host: "127.0.0.1",
            port: 1,
            database: "pupitre",
            user_file: &dir.join("no-user"),
            password_file: &dir.join("no-password"),
            tls: None,
        },
    );
    let text = match seed {
        Some(folder) => with_seed_path(&text, folder),
        None => text,
    };
    let text = if limits.is_empty() { text } else { with_limits(&text, limits) };
    let config = dir.join("pupitre.hcl");
    write(&config, &text);
    config
}

/// A configuration file of the profile `volume` on the folder `files`.
fn volume_file(dir: &Path, files: &Path, read_only_store: bool, limits: &[(&str, u64)]) -> PathBuf {
    let key = dir.join("key");
    write(&key, KEY);
    let text = sqlite_config(&key, files, &dir.join("state.db"));
    let text = if read_only_store { read_only(&text) } else { text };
    let text = if limits.is_empty() { text } else { with_limits(&text, limits) };
    let config = dir.join("pupitre.hcl");
    write(&config, &text);
    config
}

/// A folder with a good inventory and a good group file.
fn good_folder(root: &Path) {
    put(root, "inventories/lab/hosts.yml", HOSTS);
    put(root, "inventories/lab/group_vars/all.yml", "x: 1\n");
}

/// 6.33 item 7: a good seed folder gives `ok: N files` on the standard output and exit code 0. The command ignores
/// a name that starts with a dot and an excluded folder, and it reads no secret and opens no connection.
#[test]
fn p6_33_a_good_seed_folder_gives_ok_and_the_count() {
    let dir = tempfile::tempdir().expect("a folder");
    let seed = dir.path().join("seed");
    good_folder(&seed);
    put(&seed, ".git/config", "x");
    put(&seed, ".history/a.yml/0000000001.bin", "x");
    put(&seed, "excluded/x.yml", "x");
    let output = check(&postgres_file(dir.path(), Some(&seed), &[]));
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "ok: 2 files\n");
    assert_eq!(faults(&output), "");
}

/// 6.33 item 6: the command does not stop at the first fault. It prints one line for each fault in the byte order of
/// the paths, in the form `<key>: <cause> (path <path>)`, and it exits with 1.
#[test]
fn p6_33_a_folder_with_three_faults_gives_three_lines_in_the_byte_order() {
    let dir = tempfile::tempdir().expect("a folder");
    let seed = dir.path().join("seed");
    good_folder(&seed);
    put(&seed, "c.yml", &"x".repeat(1025));
    put(&seed, "a b.yml", "a: 1\n");
    let outside = dir.path().join("outside");
    write(&outside, "x");
    symlink(&outside, seed.join("b.yml")).expect("a link");
    let output = check(&postgres_file(dir.path(), Some(&seed), &[("max_file_bytes", 1024)]));
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");
    let text = faults(&output);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    for (line, path) in lines.iter().zip(["a b.yml", "b.yml", "c.yml"]) {
        assert!(line.starts_with("storage.postgres.seed_path: "), "{line}");
        assert!(line.ends_with(&format!("(path \"{path}\")")), "{line}");
    }
    assert!(lines[0].contains("(F4)"), "{}", lines[0]);
    assert!(lines[1].contains("found a symbolic link"), "{}", lines[1]);
    assert!(lines[2].contains("1025 bytes, expected at most 1024"), "{}", lines[2]);
}

/// 6.33 item 6 and 2.7: a refused file gives one line for each rule, with the id of 9.3.
#[test]
fn p6_33_a_refused_file_gives_its_rule_id() {
    let dir = tempfile::tempdir().expect("a folder");
    let seed = dir.path().join("seed");
    good_folder(&seed);
    put(&seed, "inventories/lab/group_vars/web.yml", "a: [1\n");
    let output = check(&postgres_file(dir.path(), Some(&seed), &[]));
    assert_eq!(output.status.code(), Some(1));
    let text = faults(&output);
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(text.contains("rule F5"), "{text}");
    assert!(text.trim_end().ends_with("(path \"inventories/lab/group_vars/web.yml\")"), "{text}");
}

/// 6.33 item 6, 2.29: a path is a JSON string. A name with a line end or an ESC byte stays on one line.
#[test]
fn p6_33_a_path_with_a_line_end_or_an_escape_is_a_json_string() {
    let dir = tempfile::tempdir().expect("a folder");
    let seed = dir.path().join("seed");
    good_folder(&seed);
    write(&seed.join("a\nb.yml"), "a: 1\n");
    write(&seed.join("c\u{1b}d.yml"), "a: 1\n");
    let output = check(&postgres_file(dir.path(), Some(&seed), &[]));
    assert_eq!(output.status.code(), Some(1));
    let text = faults(&output);
    assert_eq!(text.lines().count(), 2, "{text}");
    assert!(text.contains("(path \"a\\nb.yml\")"), "{text}");
    assert!(text.contains("(path \"c\\u001bd.yml\")"), "{text}");
}

/// 6.33 item 6, 6.22: a path escapes each character that a terminal can obey: the C1 controls, U+2028, U+2029, the
/// bidirectional controls and each other character of the category Cf. The line holds no such byte.
#[test]
fn p6_33_a_path_with_a_hidden_character_is_escaped_in_each_form() {
    let dir = tempfile::tempdir().expect("a folder");
    let seed = dir.path().join("seed");
    good_folder(&seed);
    for name in [
        "c1\u{9b}31m.yml",
        "bidi\u{202e}gnp.yml",
        "ls\u{2028}x.yml",
        "ps\u{2029}x.yml",
        "esc\u{1b}[31m.yml",
        "tag\u{e0001}x.yml",
    ] {
        write(&seed.join(name), "a: 1\n");
    }
    let output = check(&postgres_file(dir.path(), Some(&seed), &[]));
    assert_eq!(output.status.code(), Some(1));
    let text = faults(&output);
    assert_eq!(text.lines().count(), 6, "{text}");
    for needle in [
        "(path \"bidi\\u202egnp.yml\")",
        "(path \"c1\\u009b31m.yml\")",
        "(path \"esc\\u001b[31m.yml\")",
        "(path \"ls\\u2028x.yml\")",
        "(path \"ps\\u2029x.yml\")",
        "(path \"tag\\udb40\\udc01x.yml\")",
    ] {
        assert!(text.contains(needle), "{needle} in {text}");
    }
    assert!(
        text.chars()
            .all(|c| c == '\n' || !(c.is_control() || matches!(c, '\u{202e}' | '\u{2028}' | '\u{2029}' | '\u{e0001}')))
    );
}

/// A named pipe at `path` of the folder `root`.
fn fifo(root: &Path, path: &str) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().expect("a parent")).expect("a folder");
    rustix::fs::mknodat(rustix::fs::CWD, &full, rustix::fs::FileType::Fifo, rustix::fs::Mode::from_raw_mode(0o600), 0)
        .expect("a named pipe");
}

/// 2.29, 6.33 item 6: the walk counts each entry that it meets, the folders and the refused entries too, against
/// `limits.max_volume_files` times `limits.max_file_depth`. Five folders with 9 pipes each and a bound of 20 entries
/// end the read at the bound: the last line.
#[test]
fn p6_33_the_walk_of_the_seed_folder_counts_the_refused_entries_and_the_folders() {
    let dir = tempfile::tempdir().expect("a folder");
    let seed = dir.path().join("seed");
    good_folder(&seed);
    for folder in 0..5 {
        for n in 0..9 {
            fifo(&seed, &format!("d{folder}/p{n:02}"));
        }
    }
    let output = check(&postgres_file(dir.path(), Some(&seed), &[("max_volume_files", 10), ("max_file_depth", 2)]));
    assert_eq!(output.status.code(), Some(1));
    let text = faults(&output);
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines.len() <= 21, "{} lines", lines.len());
    let last = lines.last().expect("a line");
    assert!(last.contains("more than 20 entries (limits.max_volume_files times limits.max_file_depth)"), "{text}");
    // Empty folders count too: 3 folders with 8 empty folders each are 27 entries.
    let seed = dir.path().join("many");
    good_folder(&seed);
    for top in 0..3 {
        for n in 0..8 {
            std::fs::create_dir_all(seed.join(format!("empty{top}/e{n}"))).expect("a folder");
        }
    }
    let output = check(&postgres_file(dir.path(), Some(&seed), &[("max_volume_files", 10), ("max_file_depth", 2)]));
    assert_eq!(output.status.code(), Some(1));
    let text = faults(&output);
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(text.contains("more than 20 entries"), "{text}");
    // The same folder with the default bound passes.
    let output = check(&postgres_file(dir.path(), Some(&seed), &[]));
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

/// 6.33 item 6: the command writes 100 fault lines at most. Then it writes `and N more faults`, and the fault of a
/// limit stays the last line.
#[test]
fn p6_33_the_fault_list_is_capped_with_a_last_line_that_counts_the_rest() {
    let dir = tempfile::tempdir().expect("a folder");
    let seed = dir.path().join("seed");
    good_folder(&seed);
    for n in 0..300 {
        fifo(&seed, &format!("p{n:03}"));
    }
    let config = postgres_file(dir.path(), Some(&seed), &[("max_volume_files", 1000)]);
    let output = check(&config);
    assert_eq!(output.status.code(), Some(1));
    let text = faults(&output);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 101, "{text}");
    assert!(lines[0].ends_with("(path \"p000\")"), "{}", lines[0]);
    assert!(lines[99].ends_with("(path \"p099\")"), "{}", lines[99]);
    assert_eq!(lines[100], "and 200 more faults");
    // With a limit, the fault of the limit comes after the count. Four folders keep each folder under the limit.
    let seed = dir.path().join("four");
    good_folder(&seed);
    for n in 0..360 {
        fifo(&seed, &format!("d{}/p{n:03}", n % 4));
    }
    let config = postgres_file(dir.path(), Some(&seed), &[("max_volume_files", 250), ("max_file_depth", 1)]);
    let text = faults(&check(&config));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 102, "{text}");
    assert!(lines[100].starts_with("and ") && lines[100].ends_with(" more faults"), "{}", lines[100]);
    assert!(lines[101].contains("limits.max_volume_files times limits.max_file_depth"), "{}", lines[101]);
}

/// 6.33 item 2: the profile `postgres` with no `seed_path` stops the command with the message of the spec.
#[test]
fn p6_33_the_profile_postgres_with_no_seed_path_has_no_folder_to_check() {
    let dir = tempfile::tempdir().expect("a folder");
    let output = check(&postgres_file(dir.path(), None, &[]));
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(faults(&output), "storage.postgres.seed_path: absent, so check-files has no folder to check\n");
    assert_eq!(stdout(&output), "");
}

/// 2.29, 6.33 item 3: an absent folder, a file and a link to a folder are no folder. One fault names the folder.
#[test]
fn p6_33_an_absent_folder_a_file_and_a_link_are_one_fault() {
    let dir = tempfile::tempdir().expect("a folder");
    let real = dir.path().join("real");
    good_folder(&real);
    let file = dir.path().join("file");
    write(&file, "x");
    let link = dir.path().join("link");
    symlink(&real, &link).expect("a link");
    for (seed, words) in
        [(dir.path().join("absent"), "found nothing"), (file, "found a file"), (link, "found a symbolic link")]
    {
        let output = check(&postgres_file(dir.path(), Some(&seed), &[]));
        assert_eq!(output.status.code(), Some(1), "{}", seed.display());
        let text = faults(&output);
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(text.starts_with("storage.postgres.seed_path: expected a folder, "), "{text}");
        assert!(text.contains(words), "{text}");
        assert!(text.contains(&format!("(path \"{}\")", seed.display())), "{text}");
    }
}

/// 2.29, 6.33 item 5: a seed folder with no regular file is a fault.
#[test]
fn p6_33_a_seed_folder_with_no_regular_file_is_a_fault() {
    let dir = tempfile::tempdir().expect("a folder");
    let seed = dir.path().join("seed");
    std::fs::create_dir_all(seed.join("inventories")).expect("a folder");
    put(&seed, ".git/config", "x");
    let output = check(&postgres_file(dir.path(), Some(&seed), &[]));
    assert_eq!(output.status.code(), Some(1));
    assert!(faults(&output).contains("expected at least one regular file, found none"), "{}", stderr(&output));
}

/// 2.29, 6.33 item 3: the owner rule and the mode rule apply to the seed folder, and the limits end the read.
#[test]
fn p6_33_the_mode_rule_applies_to_the_seed_and_a_limit_is_the_last_line() {
    let dir = tempfile::tempdir().expect("a folder");
    let seed = dir.path().join("seed");
    good_folder(&seed);
    std::fs::set_permissions(seed.join("inventories/lab/hosts.yml"), std::fs::Permissions::from_mode(0o666))
        .expect("a mode");
    let output = check(&postgres_file(dir.path(), Some(&seed), &[]));
    assert_eq!(output.status.code(), Some(1));
    let text = faults(&output);
    assert!(text.contains("the mode 0666"), "{text}");
    assert!(text.contains("(path \"inventories/lab/hosts.yml\")"), "{text}");
    // A limit of the folder gives the last line.
    std::fs::set_permissions(seed.join("inventories/lab/hosts.yml"), std::fs::Permissions::from_mode(0o644))
        .expect("a mode");
    put(&seed, "z.yml", &"x".repeat(1025));
    let output = check(&postgres_file(dir.path(), Some(&seed), &[("max_file_bytes", 1024), ("max_volume_files", 2)]));
    assert_eq!(output.status.code(), Some(1));
    let text = faults(&output);
    let last = text.lines().last().expect("a line");
    assert!(last.contains("limits.max_volume_files"), "{text}");
}

/// 6.33 items 2 and 4: in the profile `volume` the command reads `storage.volume.path`. It takes no lock, makes no
/// file and prints `ok: N files`, also when another process holds the lock of the folder.
#[test]
fn p6_33_the_profile_volume_reads_the_folder_with_no_lock_and_no_write() {
    let dir = tempfile::tempdir().expect("a folder");
    let files = dir.path().join("files");
    good_folder(&files);
    std::fs::create_dir_all(files.join("playbooks")).expect("a folder");
    let config = volume_file(dir.path(), &files, false, &[]);
    let held = std::fs::File::open(&files).expect("open the folder");
    rustix::fs::flock(&held, rustix::fs::FlockOperation::NonBlockingLockExclusive).expect("take the lock");
    let before = names(&files);
    let output = check(&config);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "ok: 2 files\n");
    assert_eq!(names(&files), before, "the command wrote nothing");
    assert!(!dir.path().join("state.db").exists(), "the command opened no SQLite file");
}

fn names(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("read a folder") {
            let entry = entry.expect("an entry");
            let path = format!("{prefix}/{}", entry.file_name().to_string_lossy());
            out.push(path.clone());
            if entry.file_type().expect("a type").is_dir() {
                walk(&entry.path(), &path, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, "", &mut out);
    out.sort();
    out
}

/// 6.33 item 5: the profile `volume` with `read_only = true` and an empty folder is one fault. With `false`, a folder
/// with no file is no fault.
#[test]
fn p6_33_an_empty_volume_is_a_fault_only_with_a_read_only_store() {
    let dir = tempfile::tempdir().expect("a folder");
    let files = dir.path().join("files");
    std::fs::create_dir_all(files.join("inventories")).expect("a folder");
    std::fs::create_dir_all(files.join("playbooks")).expect("a folder");
    let output = check(&volume_file(dir.path(), &files, true, &[]));
    assert_eq!(output.status.code(), Some(1));
    let text = faults(&output);
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(text.starts_with("storage.volume.path: expected at least one regular file"), "{text}");
    let output = check(&volume_file(dir.path(), &files, false, &[]));
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "ok: 0 files\n");
}

/// 6.33 item 3: in the profile `volume` the command applies no owner rule and no mode rule, and it reports each
/// refused file. The same mode is a fault in the profile `postgres`.
#[test]
fn p6_33_the_profile_volume_has_no_mode_rule_and_reports_each_refused_file() {
    let dir = tempfile::tempdir().expect("a folder");
    let files = dir.path().join("files");
    good_folder(&files);
    std::fs::create_dir_all(files.join("playbooks")).expect("a folder");
    std::fs::set_permissions(files.join("inventories/lab/hosts.yml"), std::fs::Permissions::from_mode(0o666))
        .expect("a mode");
    let config = volume_file(dir.path(), &files, false, &[]);
    assert_eq!(check(&config).status.code(), Some(0));
    put(&files, "inventories/lab/group_vars/web.yml", "a: [1\n");
    let outside = dir.path().join("outside");
    write(&outside, "x");
    symlink(&outside, files.join("link.yml")).expect("a link");
    let output = check(&config);
    assert_eq!(output.status.code(), Some(1));
    let text = faults(&output);
    assert_eq!(text.lines().count(), 2, "{text}");
    assert!(text.contains("(path \"inventories/lab/group_vars/web.yml\")") && text.contains("rule F5"), "{text}");
    assert!(text.contains("(path \"link.yml\")") && text.contains("found a symbolic link"), "{text}");
    assert!(text.lines().all(|l| l.starts_with("storage.volume.path: ")), "{text}");
    // The same mode in the seed folder of the profile `postgres` is a fault.
    let postgres = postgres_file(dir.path(), Some(&files), &[]);
    let output = check(&postgres);
    assert!(faults(&output).contains("the mode 0666"), "{}", stderr(&output));
}

/// 6.33 item 1: a configuration error stops the command with the errors of 6.16 before it reads a folder. A key
/// that names a file that does not exist is no error: the mode None reads no `_file` value.
#[test]
fn p6_33_a_configuration_error_stops_before_the_folder() {
    let dir = tempfile::tempdir().expect("a folder");
    let seed = dir.path().join("seed");
    good_folder(&seed);
    let config = postgres_file(dir.path(), Some(&seed), &[]);
    let good = check(&config);
    assert_eq!(good.status.code(), Some(0), "{}", stderr(&good));
    let text = std::fs::read_to_string(&config).expect("the file");
    write(&config, &text.replace("tls_mode", "tls_mode_unknown"));
    let output = check(&config);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("tls_mode_unknown"), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");
}

/// 6.26: the command line of `check-files` has the option `--config` only. Each other form gives exit code 2.
#[test]
fn p6_26_a_command_line_that_is_not_valid_gives_exit_2() {
    for args in [
        vec!["check-files"],
        vec!["check-files", "--config", "relative.hcl"],
        vec!["check-files", "--config", "/a.hcl", "--config", "/b.hcl"],
        vec!["check-files", "--from", "/a"],
    ] {
        let output = run(&args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(stderr(&output).contains("usage: pupitre"), "{args:?}: {}", stderr(&output));
    }
}

/// A configuration text with `runner.enabled = true` and the key `forks` when `forks` is given (6.12).
fn with_runner(text: &str, dir: &Path, forks: Option<u32>) -> String {
    let forks = forks.map(|n| format!("  forks                    = {n}\n")).unwrap_or_default();
    text.replace(
        "runner {\n  enabled = false\n}",
        &format!(
            "runner {{\n  enabled                  = true\n  execute                  = false\n  allow_apply_in_open_mode = true\n  max_hosts                = 100\n  work_dir                 = \"{work}\"\n  ansible_python           = \"{python}\"\n  path                     = \"/usr/bin:/bin\"\n  run_timeout              = \"2h\"\n  sandbox                  = \"none\"\n  cgroup                   = \"none\"\n  collections_paths        = []\n  key_types                = [\"ed25519\"]\n  key_require_passphrase   = true\n  key_min_kdf_rounds       = 100\n  server_key_store         = false\n  browser_key_store        = true\n  stored_key_max_age       = \"720h\"\n{forks}}}\nplaybooks {{\n  modules = [\"ansible.builtin.debug\"]\n  lookups = []\n}}\n",
            work = dir.join("work").display(),
            python = dir.join("python").display(),
        ),
    )
}

/// 6.33 item 3, 2.29: the command applies the cap `runner.forks` of the rule A17 as `serve` does. A folder with
/// `forks = 20` and the default cap 5 is a fault. The same folder passes with `runner.forks = 20`, and with no runner.
#[test]
fn p6_33_the_cap_runner_forks_applies_as_in_serve() {
    let dir = tempfile::tempdir().expect("a folder");
    let seed = dir.path().join("seed");
    good_folder(&seed);
    put(&seed, "ansible.cfg", "[defaults]\nforks = 20\n");
    let plain = postgres_file(dir.path(), Some(&seed), &[]);
    let base = std::fs::read_to_string(&plain).expect("the file");
    let config = dir.path().join("with-runner.hcl");
    write(&config, &with_runner(&base, dir.path(), None));
    let output = check(&config);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let text = faults(&output);
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(
        text.starts_with("storage.postgres.seed_path: ansible.cfg sets an option that is neither forced"),
        "{text}"
    );
    assert!(text.contains("ansible.cfg sets forks above runner.forks (6.12) (rule A17, line 2)"), "{text}");
    assert!(text.trim_end().ends_with("(path \"ansible.cfg\")"), "{text}");
    // The cap is inside the limit: the folder passes.
    write(&config, &with_runner(&base, dir.path(), Some(20)));
    let output = check(&config);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "ok: 3 files\n");
    // A file with no runner has no cap, as in `serve`.
    let output = check(&plain);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}
