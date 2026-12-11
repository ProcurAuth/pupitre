// SPDX-License-Identifier: MIT OR Apache-2.0
//! The seed of a PostgreSQL store and the check of a folder (2.29, 6.33).
//!
//! `serve` reads and checks the seed folder before it opens a store (`read_seed_folder`). After the start checks of
//! the store, it writes the files that the store never held (`run_seed`). `check-files` runs the same read and the
//! same checks, and it reports each fault (`check_folder`). A folder that passes `check-files` as the user of `serve`
//! also passes the seed.
//!
//! The reader of the folder is in `seed_walk.rs`. It reads each file one time. The seed writes these bytes.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Instant;

use pupitre_core::analysis::{self, AnalysisConfig};
use pupitre_core::folder::model::{FileEntry, FileMap, FolderError, FolderLimits, Layout, RelPath};
use pupitre_core::folder::{self};
use pupitre_core::log_event::LogEvent;
use pupitre_core::text::is_format;
use pupitre_store::types::{NewFileBytes, SeedReport};
use pupitre_store::{FileStore, StoreError};

#[path = "seed_walk.rs"]
pub mod walk;

pub use walk::Fault;

/// The key of the seed in the messages (6.16).
pub const SEED_KEY: &str = "storage.postgres.seed_path";

/// The key of the volume folder in the messages of `check-files` (6.33).
pub const VOLUME_KEY: &str = "storage.volume.path";

/// What the check of a folder needs: the layout keys, the limits and the lists of the analysis.
#[derive(Debug, Clone, Copy)]
pub struct Setup<'a> {
    /// The layout keys of the block `storage.volume`.
    pub layout: &'a Layout,
    /// The limits of 2.30.
    pub limits: &'a FolderLimits,
    /// The configuration of the analysis of part 9.
    pub analysis: &'a AnalysisConfig,
}

/// A path as a JSON string with the escapes of 6.22: the JSON escapes, and `\uXXXX` for each character that a
/// terminal or a log reader can obey or hide. These are the C0 controls, DEL, U+0080 to U+009F, U+2028, U+2029 and
/// each character of the category Cf. A character above U+FFFF is a pair of surrogates, so the result stays valid JSON.
pub fn path_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') || is_format(c) => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One line of a message: `<key>: <cause> (path <path>)`. The path is a JSON string (6.33, 6.22).
pub fn fault_line(key: &str, fault: &Fault) -> String {
    format!("{key}: {} (path {})", fault.cause, path_string(&fault.path))
}

/// The faults of the model of a folder: the files that 2.7 refuses, with one fault for each rule of 9.3, and a count
/// above a limit of the model (2.30). A name that breaks 2.1 and a path that is too deep are faults with the rule `F4`.
/// The function adds the faults to the sink. It takes the files, so it makes no copy of their bytes, and it gives them
/// back.
fn model_faults(
    files: Vec<walk::ReadFile>,
    root: &str,
    setup: &Setup<'_>,
    faults: &mut walk::FaultSink,
) -> Vec<walk::ReadFile> {
    let depth = usize::try_from(setup.limits.max_file_depth).unwrap_or(usize::MAX);
    let mut returned = Vec::with_capacity(files.len());
    let mut map = FileMap::new(setup.layout.clone());
    for file in files {
        match RelPath::parse(&file.path, depth) {
            Ok(path) => {
                let class = folder::classify(&path, &file.bytes, setup.layout);
                map.insert(FileEntry::new(path, file.bytes, class));
            }
            Err(_) => {
                faults.push(if RelPath::parse(&file.path, usize::MAX).is_ok() {
                    Fault {
                        path: file.path.clone(),
                        cause: format!(
                            "the path has more segments than limits.max_file_depth ({}) (F4)",
                            setup.limits.max_file_depth
                        ),
                        ends_read: false,
                    }
                } else {
                    Fault {
                        path: file.path.clone(),
                        cause: "the name breaks the rule of 2.1 (F4)".to_string(),
                        ends_read: false,
                    }
                });
                returned.push(file);
            }
        }
    }
    match folder::read(&map, setup.limits) {
        Ok(mut model) => {
            let verdict = analysis::analyse(&map, setup.analysis, setup.limits);
            for (path, problems) in verdict.problems {
                match model.refused.iter_mut().find(|r| r.path == path.as_str()) {
                    Some(existing) => existing.problems.extend(problems),
                    None => model.refused.push(pupitre_core::folder::model::RefusedFile {
                        path: path.as_str().to_string(),
                        problems,
                        stale: false,
                    }),
                }
            }
            for refused in &model.refused {
                let mut rules = BTreeSet::new();
                let mut problems: Vec<_> = refused.problems.iter().collect();
                problems.sort_by_key(|p| p.line);
                for problem in problems {
                    if rules.insert(problem.rule.clone()) {
                        faults.push(Fault {
                            path: refused.path.clone(),
                            cause: format!(
                                "{} (rule {}, line {})",
                                problem.title.trim_end_matches('.'),
                                problem.rule,
                                problem.line
                            ),
                            ends_read: false,
                        });
                    }
                }
            }
        }
        Err(e @ FolderError::OverLimit { .. }) => {
            faults.push(Fault { path: root.to_string(), cause: e.to_string(), ends_read: true });
        }
    }
    returned.extend(map.into_entries().map(|e| walk::ReadFile { path: e.path.as_str().to_string(), bytes: e.bytes }));
    returned.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    returned
}

/// The result of the read and the check of a folder.
#[derive(Debug, Default)]
pub struct Checked {
    /// The files that the reader read, in the byte order of their paths. Each one passed the checks that did not
    /// give a fault.
    pub files: Vec<walk::ReadFile>,
    /// The count of regular files that the reader met.
    pub regular_seen: u64,
    /// The faults, in the byte order of their paths. A fault of a limit is the last one. With `collect`, the list holds
    /// at most `walk::FAULTS_KEPT` faults and the fault of a limit.
    pub faults: Vec<Fault>,
    /// The count of the faults that the check met and did not keep. It is 0 without `collect`.
    pub faults_dropped: u64,
}

/// How `check_folder` reads and checks.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Apply the owner rule and the mode rule of 2.29.
    pub check_owner: bool,
    /// Count each folder and each refused entry against `limits.max_volume_files` (the profile `volume`, 2.30). Else
    /// count the regular files only, as the seed and the import do.
    pub count_folders: bool,
    /// Go on after a fault of one entry (`check-files`). Else the call stops at the first fault (`serve`).
    pub collect: bool,
    /// A folder with no regular file is a fault (2.29, 2.32).
    pub require_file: bool,
}

/// Read a folder and check it with the rules of the seed (2.29): the reader, then the model of the folder with the
/// rules of 2.7 and part 9.
pub fn check_folder(root: &Path, setup: &Setup<'_>, options: Options) -> Checked {
    let Options { check_owner, count_folders, collect, require_file } = options;
    let rules = walk::Rules { layout: setup.layout, limits: setup.limits, check_owner, count_folders, collect };
    let read = walk::read(root, rules);
    let label = root.display().to_string();
    let mut files = read.files;
    let ended = read.faults.iter().any(|f| f.ends_read || f.path == label);
    let no_fault = read.faults.is_empty() && read.faults_dropped == 0;
    let mut faults = walk::FaultSink::from_parts(read.faults, read.faults_dropped);
    if !ended {
        if require_file && read.regular_seen == 0 && no_fault {
            faults.push(Fault {
                path: label.clone(),
                cause: "expected at least one regular file, found none".to_string(),
                ends_read: false,
            });
        }
        if collect || no_fault {
            files = model_faults(files, &label, setup, &mut faults);
        }
    }
    let (mut faults, faults_dropped) = faults.finish();
    if !collect {
        faults.truncate(1);
    }
    Checked { files, regular_seen: read.regular_seen, faults, faults_dropped }
}

/// Read and check the folder of the seed (2.29, 6.15). It runs before `serve` opens a store, so a bad folder stops
/// the start with no connection to the database. The error is the list of the lines of the message, each one in the
/// form of 6.16. The files are the files to seed, with the bytes that the reader read.
pub fn read_seed_folder(root: &Path, setup: &Setup<'_>) -> Result<Vec<NewFileBytes>, Vec<String>> {
    let checked = check_folder(
        root,
        setup,
        Options { check_owner: true, count_folders: false, collect: false, require_file: true },
    );
    if let Some(first) = checked.faults.first() {
        return Err(vec![fault_line(SEED_KEY, first)]);
    }
    let depth = usize::try_from(setup.limits.max_file_depth).unwrap_or(usize::MAX);
    checked
        .files
        .into_iter()
        .map(|f| {
            RelPath::parse(&f.path, depth).map(|path| NewFileBytes { path, bytes: f.bytes }).map_err(|e| {
                vec![fault_line(SEED_KEY, &Fault { path: f.path, cause: e.to_string(), ends_read: false })]
            })
        })
        .collect()
}

/// The result of the seed with the time that it took.
#[derive(Debug)]
pub struct Seeded {
    /// The counts of the store.
    pub report: SeedReport,
    /// The time of the seed in milliseconds.
    pub duration_ms: u64,
}

/// Write the files that the store never held (2.29, step 3). A fault of a limit stops the start with a message that
/// names `storage.postgres.seed_path`, the limit key and the path of the folder. Another fault of the store stops the
/// start with a message that names `storage.postgres` (6.15).
pub async fn run_seed(store: &impl FileStore, files: &[NewFileBytes], root: &Path) -> Result<Seeded, String> {
    let started = Instant::now();
    match store.seed_files(files).await {
        Ok(report) => {
            Ok(Seeded { report, duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX) })
        }
        Err(StoreError::LimitExceeded { limit, max }) => Err(fault_line(
            SEED_KEY,
            &Fault {
                path: root.display().to_string(),
                cause: format!("the files to create take the store above {limit}: expected at most {max}"),
                ends_read: true,
            },
        )),
        Err(StoreError::InvalidFile(reason)) => Err(fault_line(
            SEED_KEY,
            &Fault {
                path: root.display().to_string(),
                cause: format!("the store refuses a file: {reason}"),
                ends_read: false,
            },
        )),
        Err(e) => Err(format!("storage.postgres: {e}")),
    }
}

/// The event `store.seed.done` of a seed (6.30).
pub fn done_event(root: &Path, seeded: &Seeded) -> LogEvent {
    let r = &seeded.report;
    LogEvent::StoreSeedDone {
        path: root.display().to_string(),
        files: r.files,
        created: r.created,
        unchanged: r.unchanged,
        kept: r.kept,
        deleted: r.deleted,
        kept_paths: r.kept_paths.iter().map(|p| p.as_str().to_string()).collect(),
        duration_ms: seeded.duration_ms,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rp(text: &str) -> RelPath {
        RelPath::parse(text, 12).expect("a valid path")
    }

    fn layout() -> Layout {
        Layout {
            inventories_dir: rp("inventories"),
            playbooks_dir: rp("playbooks"),
            excluded_dirs: vec![rp("secrets")],
        }
    }

    fn limits() -> FolderLimits {
        FolderLimits {
            max_volume_files: 100,
            max_volume_bytes: 1_048_576,
            max_file_bytes: 4096,
            max_file_depth: 6,
            max_inventories: 2,
            max_hosts_per_inventory: 100,
            max_playbooks: 2,
            max_yaml_depth: 32,
        }
    }

    fn analysis() -> AnalysisConfig {
        AnalysisConfig {
            modules: vec!["ansible.builtin.template".to_string()],
            lookups: Vec::new(),
            max_role_depth: 8,
            max_forks: 50,
        }
    }

    fn write(root: &Path, path: &str, text: &str) {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }

    fn check(root: &Path, owner: bool, collect: bool) -> Checked {
        let (layout, limits, analysis) = (layout(), limits(), analysis());
        check_folder(
            root,
            &Setup { layout: &layout, limits: &limits, analysis: &analysis },
            Options { check_owner: owner, count_folders: false, collect, require_file: true },
        )
    }

    /// 2.29: a folder with a good file passes. A folder with no regular file, with a dot name or a folder only, is a
    /// fault that names the folder.
    #[test]
    fn p2_29_a_folder_with_no_regular_file_is_a_fault() {
        let t = tempfile::tempdir().unwrap();
        write(t.path(), "inventories/lab/hosts.yml", "all:\n  hosts:\n    h1:\n      ansible_connection: local\n");
        assert!(check(t.path(), true, false).faults.is_empty());
        let empty = tempfile::tempdir().unwrap();
        std::fs::create_dir(empty.path().join("inventories")).unwrap();
        write(empty.path(), ".git/config", "x");
        let r = check(empty.path(), true, false);
        assert_eq!(r.faults.len(), 1, "{:?}", r.faults);
        assert_eq!(r.faults[0].path, empty.path().display().to_string());
        assert!(r.faults[0].cause.contains("at least one regular file"), "{:?}", r.faults);
    }

    /// 2.29: a regular file that breaks a rule of 2.7 stops the seed, and the message names the rule.
    #[test]
    fn p2_29_a_file_that_breaks_a_rule_of_2_7_is_a_fault_with_the_rule_id() {
        let t = tempfile::tempdir().unwrap();
        write(t.path(), "playbooks/site.yml", "- hosts: all\n  tasks:\n    - ansible.builtin.template: {}\n");
        write(t.path(), "a b.yml", "a: 1\n");
        write(t.path(), "playbooks/bad.yml", "a: [1\n");
        let r = check(t.path(), true, true);
        let by: Vec<(&str, &str)> = r.faults.iter().map(|f| (f.path.as_str(), f.cause.as_str())).collect();
        assert!(by.iter().any(|(p, c)| *p == "a b.yml" && c.contains("(F4)")), "{by:?}");
        assert!(by.iter().any(|(p, c)| *p == "playbooks/bad.yml" && c.contains("rule F5")), "{by:?}");
        // The stop mode gives the first fault only.
        let first = check(t.path(), true, false);
        assert_eq!(first.faults.len(), 1, "{:?}", first.faults);
    }

    /// 6.33: the line has the form `<key>: <cause> (path <path>)` with the path as a JSON string.
    #[test]
    fn p6_16_the_line_of_a_fault_has_the_key_the_cause_and_the_path_as_a_json_string() {
        let fault = Fault { path: "a \"b\"\n.yml".to_string(), cause: "the cause".to_string(), ends_read: false };
        assert_eq!(fault_line(SEED_KEY, &fault), "storage.postgres.seed_path: the cause (path \"a \\\"b\\\"\\n.yml\")");
    }

    /// 2.29: the walk of the seed counts each entry that it meets, a folder and a refused entry too, against
    /// `limits.max_volume_files` times `limits.max_file_depth`. A folder with many empty folders stops the read. A
    /// folder with as many folders as the bound allows passes.
    #[test]
    fn p2_29_the_seed_walk_counts_the_folders_and_the_refused_entries() {
        let t = tempfile::tempdir().unwrap();
        write(t.path(), "inventories/lab/hosts.yml", "all:\n  hosts:\n    h1: {}\n");
        // 3 folders with 8 empty folders each: 27 entries, with the folders above the file.
        for top in 0..3 {
            for n in 0..8 {
                std::fs::create_dir_all(t.path().join(format!("empty{top}/d{n}"))).unwrap();
            }
        }
        let (layout, mut limits, analysis) = (layout(), limits(), analysis());
        limits.max_volume_files = 10;
        limits.max_file_depth = 3;
        let setup = Setup { layout: &layout, limits: &limits, analysis: &analysis };
        // The bound is 30 entries: 2 folders and 1 file for the inventory, then 3 + 24 folders.
        assert!(read_seed_folder(t.path(), &setup).is_ok());
        limits.max_file_depth = 2;
        let setup = Setup { layout: &layout, limits: &limits, analysis: &analysis };
        let err = read_seed_folder(t.path(), &setup).unwrap_err();
        assert_eq!(err.len(), 1, "{err:?}");
        assert!(
            err[0].contains("more than 20 entries (limits.max_volume_files times limits.max_file_depth)"),
            "{err:?}"
        );
        assert!(err[0].starts_with("storage.postgres.seed_path: "), "{err:?}");
        // The count of the regular files keeps its own bound: 10 files in 1 folder pass with the file bound of 10.
        let flat = tempfile::tempdir().unwrap();
        for n in 0..10 {
            write(flat.path(), &format!("f{n}.txt"), "x\n");
        }
        limits.max_file_depth = 1;
        let setup = Setup { layout: &layout, limits: &limits, analysis: &analysis };
        assert!(read_seed_folder(flat.path(), &setup).is_ok());
    }

    /// 2.29: the check takes the bytes and gives them back, also for a file with a name that breaks 2.1. The files are
    /// in the byte order of their paths, and the bytes are the bytes of the folder.
    #[test]
    fn p2_29_the_check_gives_back_each_file_with_its_bytes_in_path_order() {
        let t = tempfile::tempdir().unwrap();
        write(t.path(), "inventories/lab/hosts.yml", "all:\n  hosts:\n    h1: {}\n");
        write(t.path(), "b c.yml", "b: 1\n");
        write(t.path(), "a.yml", "a: 1\n");
        let checked = check(t.path(), true, true);
        assert_eq!(checked.faults.len(), 1, "{:?}", checked.faults);
        let got: Vec<(&str, &[u8])> = checked.files.iter().map(|f| (f.path.as_str(), f.bytes.as_slice())).collect();
        let expected: [(&str, &[u8]); 3] = [
            ("a.yml", b"a: 1\n"),
            ("b c.yml", b"b: 1\n"),
            ("inventories/lab/hosts.yml", b"all:\n  hosts:\n    h1: {}\n"),
        ];
        assert_eq!(got, expected);
    }

    /// 2.29: more inventories than `limits.max_inventories` is a fault of a limit.
    #[test]
    fn p2_29_more_inventories_than_the_limit_is_a_fault_of_the_folder() {
        let t = tempfile::tempdir().unwrap();
        for name in ["a", "b", "c"] {
            write(t.path(), &format!("inventories/{name}/hosts.yml"), "all:\n  hosts:\n    h1: {}\n");
        }
        let r = check(t.path(), true, true);
        let last = r.faults.last().unwrap();
        assert!(last.ends_read && last.cause.contains("limits.max_inventories"), "{:?}", r.faults);
        assert_eq!(last.path, t.path().display().to_string());
    }

    /// 2.29: the seed reads the folder one time: the files in the result are the bytes that the reader read.
    #[test]
    fn p2_29_the_seed_gets_the_bytes_that_the_reader_read() {
        let t = tempfile::tempdir().unwrap();
        write(t.path(), "inventories/lab/hosts.yml", "all:\n  hosts:\n    h1: {}\n");
        write(t.path(), "inventories/lab/group_vars/all.yml", "x: 1\n");
        let (layout, limits, analysis) = (layout(), limits(), analysis());
        let files =
            read_seed_folder(t.path(), &Setup { layout: &layout, limits: &limits, analysis: &analysis }).unwrap();
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["inventories/lab/group_vars/all.yml", "inventories/lab/hosts.yml"]);
        assert_eq!(files[0].bytes, b"x: 1\n");
    }
}
