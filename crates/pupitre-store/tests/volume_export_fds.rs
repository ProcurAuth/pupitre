// SPDX-License-Identifier: MIT OR Apache-2.0
//! The export of a volume with many folders (2.29). This file has one test: the test lowers the limit of open
//! descriptors of the process, so no other test may run in the same process.

use pupitre_store::postgres::files::RawFile;
use pupitre_store::volume::{check_exported, export_files};
use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

/// 2.29: the export holds the descriptors of the folders of the current path only. A volume with more folders than
/// the limit of open descriptors (here 300 folders and a room of 48 descriptors) is exported with no error.
#[test]
fn p2_29_the_export_of_many_folders_holds_the_descriptors_of_one_path_only() {
    let target = tempfile::tempdir().expect("a temporary folder");
    let files: Vec<RawFile> = (0..300)
        .flat_map(|n| {
            [
                RawFile { path: format!("d{n:04}/a.yml"), bytes: b"a: 1\n".to_vec() },
                RawFile { path: format!("d{n:04}/sub/b.yml"), bytes: b"b: 1\n".to_vec() },
            ]
        })
        .collect();
    let open_now = std::fs::read_dir("/proc/self/fd").expect("the descriptors of the process").count() as u64;
    let old = getrlimit(Resource::Nofile);
    let lowered = Rlimit { current: Some(open_now + 48), maximum: old.maximum };
    setrlimit(Resource::Nofile, lowered).expect("a lower limit");
    let result = export_files(target.path(), &files).and_then(|()| check_exported(target.path(), &files));
    setrlimit(Resource::Nofile, old).expect("the old limit");
    result.expect("the export of 600 folders needs no more than a few descriptors");
}
