// SPDX-License-Identifier: MIT OR Apache-2.0
//! The command `pupitre --version` (8.11): the name with the version, then the licence.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::process::Command;

/// 8.11: each of the three forms of the command prints the two lines `pupitre <version>` and the licence.
#[test]
fn p8_11_the_version_command_prints_the_version_and_the_licence() {
    let want = format!("pupitre {}\nlicence: MIT OR Apache-2.0\n", env!("CARGO_PKG_VERSION"));
    for arg in ["--version", "-V", "version"] {
        let out = Command::new(env!("CARGO_BIN_EXE_pupitre")).arg(arg).env_clear().output().unwrap();
        assert!(out.status.success(), "{arg}");
        assert_eq!(String::from_utf8(out.stdout).unwrap(), want, "{arg}");
        assert!(out.stderr.is_empty(), "{arg}");
    }
}
