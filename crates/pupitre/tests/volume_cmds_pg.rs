// SPDX-License-Identifier: MIT OR Apache-2.0
//! The commands `import-volume` and `export-volume` against a PostgreSQL server (6.27, 2.29). The tests run the
//! program as a process. They need the server that `tests/ci/store-pg.sh` starts: the variables
//! `PUPITRE_TEST_PG_*` name it. The tests are `ignored` in a normal run.

mod volume_support;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use pupitre_store::postgres::testing::{PgTestEnv, TestDb};
use volume_support::{KEY, Server, VOLUME, postgres_config, stderr, stdout, transfer, write};

/// The files of a folder with the bytes of each, by path. A name with a dot at its start is not a file of the volume.
fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, prefix: &str, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).expect("read a folder") {
            let entry = entry.expect("an entry");
            let name = entry.file_name().into_string().expect("a text name");
            let path = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
            if entry.file_type().expect("a type").is_dir() {
                walk(&entry.path(), &path, out);
            } else {
                out.insert(path, std::fs::read(entry.path()).expect("read a file"));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, "", &mut out);
    out
}

/// A variable `PUPITRE_TEST_PG_<name>` that `tests/ci/store-pg.sh` sets. A test reads it here: the rule of 6.25 is
/// for the program.
fn var(name: &str) -> String {
    std::env::var(format!("PUPITRE_TEST_PG_{name}")).unwrap_or_else(|_| {
        panic!("the variable PUPITRE_TEST_PG_{name} is not set: run these tests with tests/ci/store-pg.sh")
    })
}

/// One database, one configuration file and the folders of a test.
struct Setup {
    dir: tempfile::TempDir,
    config: PathBuf,
    db: TestDb,
}

impl Setup {
    async fn new() -> Setup {
        let env = PgTestEnv::require();
        let db = env.new_database().await;
        let dir = tempfile::tempdir().expect("a folder");
        let key = dir.path().join("key");
        write(&key, KEY);
        let (user, password) = (dir.path().join("user"), dir.path().join("password"));
        write(&user, &var("OWNER_USER"));
        write(&password, &var("OWNER_PASSWORD"));
        let ca = dir.path().join("ca.pem");
        std::fs::copy(var("CA_FILE"), &ca).expect("copy the CA file");
        let config = dir.path().join("pupitre.hcl");
        write(
            &config,
            &postgres_config(
                &key,
                &Server {
                    host: &db.env.host,
                    port: db.env.port,
                    database: &db.name,
                    user_file: &user,
                    password_file: &password,
                    tls: Some((&ca, &db.env.server_name)),
                },
            ),
        );
        Setup { dir, config, db }
    }

    fn folder(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::create_dir_all(&path).expect("a folder");
        path
    }
}

fn put(root: &Path, path: &str, text: &str) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().expect("a parent")).expect("a folder");
    std::fs::write(full, text).expect("a file");
}

/// 6.27, 2.29: an import then an export gives the same files with the same bytes. A name with a dot and a path
/// of `excluded_dirs` are not moved. The export writes the mode 0644 for a file and 0755 for a folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p6_27_an_import_then_an_export_gives_the_same_files() {
    let setup = Setup::new().await;
    let source = setup.folder("source");
    put(&source, "playbooks/site.yml", "---\n- hosts: all\n  tasks: []\n");
    put(&source, "inventories/production/hosts.yml", "---\nall:\n  hosts:\n    web-01:\n");
    put(&source, "files/notes.txt", "notes\n");
    put(&source, ".git/config", "hidden\n");
    put(&source, "excluded/secret.yml", "secret: 1\n");
    let output = transfer("import-volume", &setup.config, &source);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        format!("import-volume: wrote 3 files and deleted 0 files in the volume \"{VOLUME}\"\n")
    );
    let target = setup.dir.path().join("target");
    let output = transfer("export-volume", &setup.config, &target);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), format!("export-volume: wrote 3 files to {}\n", target.display()));
    let mut want = tree(&source);
    want.retain(|path, _| !path.starts_with(".git/") && !path.starts_with("excluded/"));
    assert_eq!(tree(&target), want);
    let mode = |path: &str| std::fs::metadata(target.join(path)).expect("metadata").permissions().mode() & 0o777;
    assert_eq!(mode("playbooks/site.yml"), 0o644);
    assert_eq!(mode("files"), 0o755);
    assert_eq!(mode("inventories/production"), 0o755);
    assert_eq!(mode(""), 0o755);
}

/// 2.29: a second import makes the volume equal to the folder: it writes the files that differ and deletes the
/// files that the folder lacks. The history keeps the numbers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_a_second_import_deletes_the_files_that_the_folder_lacks() {
    let setup = Setup::new().await;
    let first = setup.folder("first");
    put(&first, "playbooks/a.yml", "---\n- hosts: all\n  tasks: []\n");
    put(&first, "files/old.txt", "old\n");
    let output = transfer("import-volume", &setup.config, &first);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let second = setup.folder("second");
    put(&second, "playbooks/a.yml", "---\n- hosts: web\n  tasks: []\n");
    put(&second, "files/new.txt", "new\n");
    let output = transfer("import-volume", &setup.config, &second);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        format!("import-volume: wrote 2 files and deleted 1 files in the volume \"{VOLUME}\"\n")
    );
    let target = setup.dir.path().join("target");
    let output = transfer("export-volume", &setup.config, &target);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(tree(&target), tree(&second));
    let admin = setup.db.admin_session().await;
    let rows = admin
        .query("SELECT version, kind FROM file_versions WHERE path = 'files/old.txt' ORDER BY version", &[])
        .await
        .expect("the versions");
    let kinds: Vec<(i64, String)> = rows.iter().map(|r| (r.get(0), r.get(1))).collect();
    assert_eq!(kinds, vec![(1, "import".to_string()), (2, "delete".to_string())]);
}

/// 2.29: a file that 2.7 refuses is imported with a warning on the standard error, and the export gives it back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_29_a_refused_file_gives_a_warning_and_is_moved() {
    let setup = Setup::new().await;
    let source = setup.folder("source");
    put(&source, "files/Bad Name.txt", "x\n");
    put(&source, "playbooks/a.yml", "---\n- hosts: all\n  tasks: []\n");
    let output = transfer("import-volume", &setup.config, &source);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stderr(&output).contains("import-volume: warning: \"files/Bad Name.txt\": "), "{}", stderr(&output));
    let target = setup.dir.path().join("target");
    let output = transfer("export-volume", &setup.config, &target);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(tree(&target), tree(&source));
}

/// 6.27: a wrong password gives exit code 1 and a line that names the block. The folder of the export stays empty.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p6_27_a_wrong_password_gives_exit_1_and_writes_no_file() {
    let setup = Setup::new().await;
    write(&setup.dir.path().join("password"), "not the password");
    let target = setup.folder("target");
    let output = transfer("export-volume", &setup.config, &target);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).starts_with("export-volume: storage.postgres: "), "{}", stderr(&output));
    assert!(!stderr(&output).contains("not the password"));
    assert_eq!(std::fs::read_dir(&target).expect("the folder").count(), 0);
}

/// 2.27: another secret key than the key of the store stops the command, and nothing is written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p2_27_another_secret_key_stops_the_command() {
    let setup = Setup::new().await;
    let source = setup.folder("source");
    put(&source, "files/a.txt", "a\n");
    let output = transfer("import-volume", &setup.config, &source);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    write(&setup.dir.path().join("key"), &"ab".repeat(32));
    let output = transfer("import-volume", &setup.config, &source);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).starts_with("import-volume: storage.postgres: "), "{}", stderr(&output));
}

/// 6.27, 6.22: the warning for a refused file writes its path with the escapes of the path form.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p6_27_a_warning_writes_the_path_with_the_escapes_of_the_path_form() {
    let setup = Setup::new().await;
    let source = setup.folder("source");
    put(&source, "files/esc\u{1b}[31mred\u{202e}txt.txt", "x\n");
    let output = transfer("import-volume", &setup.config, &source);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = stderr(&output);
    assert!(text.contains("import-volume: warning: \"files/esc\\u001b[31mred\\u202etxt.txt\": "), "{text:?}");
    assert!(!text.chars().any(|c| matches!(c, '\u{1b}' | '\u{202e}')), "{text:?}");
}
