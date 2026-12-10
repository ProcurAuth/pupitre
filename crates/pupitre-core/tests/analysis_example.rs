// SPDX-License-Identifier: MIT OR Apache-2.0
//! The example folder `tests/fixtures/folder/example-ansible` and the real analysis (part 9, 10.11).
//!
//! The example folder is the data of the page tests, and the real binary serves it too. So the real
//! analysis must agree with the pairs that the example shows as usable. A task file that has a template in
//! its name gives rule A8, so the pair that uses it would be refused.

mod analysis_support;

use analysis_support::{add, flatten, layout, limits};
use pupitre_core::analysis::{AnalysisConfig, analyse};
use pupitre_core::folder::model::FileMap;

/// The example folder, read from disk as the store reads a volume.
fn example() -> FileMap {
    fn walk(base: &std::path::Path, dir: &std::path::Path, map: &mut FileMap) {
        let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(base, &path, map);
            } else {
                let rel = path.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
                add(map, &rel, &std::fs::read(&path).unwrap());
            }
        }
    }
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/folder/example-ansible");
    let mut map = FileMap::new(layout());
    walk(&base, &base, &mut map);
    map
}

/// The modules that the example needs. `ansible.builtin.shell` is not in the list, so that `secrets_local.yml`
/// has one problem of rule A1 (the seed shows it).
const MODULES: [&str; 25] = [
    "assert",
    "command",
    "copy",
    "cron",
    "debug",
    "fail",
    "file",
    "find",
    "get_url",
    "git",
    "group",
    "import_tasks",
    "include_role",
    "include_tasks",
    "meta",
    "pause",
    "service",
    "set_fact",
    "slurp",
    "stat",
    "systemd_service",
    "template",
    "unarchive",
    "uri",
    "user",
];

/// The configuration of the analysis for the example: the modules above, no lookup, role depth 8, 5 forks.
fn config() -> AnalysisConfig {
    let modules: Vec<String> = MODULES.iter().map(|m| format!("ansible.builtin.{m}")).collect();
    AnalysisConfig { modules, lookups: vec![], max_role_depth: 8, max_forks: 5 }
}

/// The problems that the example has on purpose, so that the page shows refused pairs: `(path, line, rule)`.
/// They are the problems of the seed of the page tests (`tests/page/seed/default.json`).
const ON_PURPOSE: [(&str, u32, &str); 6] = [
    ("roles/mailer_service/tasks/legacy.yml", 10, "A3"),
    ("roles/proxy_service/tasks/prepare.yml", 45, "A8"),
    ("roles/proxy_service/tasks/prepare.yml", 73, "A8"),
    ("roles/proxy_service/tasks/secrets_local.yml", 10, "A3"),
    ("roles/proxy_service/tasks/secrets_local.yml", 32, "A1"),
    ("roles/proxy_service/tasks/secrets_local.yml", 44, "A3"),
];

#[test]
fn p10_11_the_example_folder_has_only_the_problems_of_the_seed() {
    let found = flatten(&analyse(&example(), &config(), &limits()));
    let want: Vec<(String, u32, String)> =
        ON_PURPOSE.iter().map(|(p, l, r)| ((*p).to_string(), *l, (*r).to_string())).collect();
    assert_eq!(found, want);
}

#[test]
fn p10_11_the_pair_update_job_of_the_example_folder_has_no_problem() {
    // The files of the pair `production` + `update-job.yml`: the playbook, its variables file and the role.
    let analysis = analyse(&example(), &config(), &limits());
    let bad: Vec<_> = flatten(&analysis)
        .into_iter()
        .filter(|(path, _, _)| {
            path.starts_with("roles/job_runner/")
                || path.starts_with("playbooks/job/")
                || path.starts_with("inventories/")
                || path == "ansible.cfg"
        })
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
}
