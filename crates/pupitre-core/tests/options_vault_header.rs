// SPDX-License-Identifier: MIT OR Apache-2.0
//! 2.6: the `ansible.cfg` that starts with `$ANSIBLE_VAULT` and holds only ASCII bytes is a vault file.
//! ansible-core tests the prefix with no `;`, so a header such as `$ANSIBLE_VAULTX;` is a vault file for it.
//! A file with the prefix and a byte above 0x7F is plain text for ansible-core, and Pupitre refuses it.

use pupitre_core::folder::model::{FileClass, FileEntry, RelPath};
use pupitre_core::options::{CfgError, ForcedInputs, RunPaths, effective_bytes};

const INPUTS: ForcedInputs = ForcedInputs { forks: 10 };

fn make(text: &str) -> Result<Vec<u8>, CfgError> {
    let file =
        FileEntry::new(RelPath::parse("ansible.cfg", 12).unwrap(), text.as_bytes().to_vec(), FileClass::AnsibleCfg);
    let paths = RunPaths {
        run: "/work/runs/r1",
        private: "/secrets/r1",
        inventory: "/work/runs/r1/copy/inventories/production/hosts.yml",
        roles: "/work/runs/r1/copy/roles",
        collections_paths: &[],
        sealed: true,
    };
    effective_bytes(Some(&file), &INPUTS, &paths)
}

#[test]
fn p2_6_a_vault_header_with_no_semicolon_gives_the_vault_error() {
    // The control: a plain file gives the effective bytes.
    assert!(make("[defaults]\nforks = 4\n").is_ok());
    for text in [
        "$ANSIBLE_VAULT;1.1;AES256\n6162\n",
        "$ANSIBLE_VAULTX;1.1;AES256\n6162\n",
        "$ANSIBLE_VAULT\n[defaults]\nforks = 4\n",
    ] {
        assert_eq!(make(text), Err(CfgError::Vault), "{text:?}");
    }
}

#[test]
fn p2_6_a_file_with_the_prefix_and_a_non_ascii_byte_is_refused_and_is_no_vault_file() {
    for text in [
        "$ANSIBLE_VAULT\n[defaults]\nforks = 4\n# caf\u{e9}\n",
        "$ANSIBLE_VAULT;1.1;AES256\n[defaults]\nforks = 4\n# caf\u{e9}\n",
    ] {
        assert_eq!(make(text), Err(CfgError::Refused), "{text:?}");
    }
}
