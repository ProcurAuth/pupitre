// SPDX-License-Identifier: MIT OR Apache-2.0
//! The fixed lists of part 9: the forbidden keywords (9.4), the refused connection variables
//! (9.5) and the reserved names (9.10). The rules and the Rules page (9.14) read these lists, so
//! the two always agree.

use super::rule::Rule;

/// A forbidden keyword (9.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForbiddenKeyword {
    /// The keyword.
    pub keyword: &'static str,
    /// The rule that refuses it.
    pub rule: Rule,
    /// Why Pupitre refuses it.
    pub why: &'static str,
}

/// The forbidden keywords of 9.4, in the order of the table.
pub const FORBIDDEN_KEYWORDS: [ForbiddenKeyword; 7] = [
    ForbiddenKeyword {
        keyword: "delegate_to",
        rule: Rule::A3,
        why: "The task runs on another host. The play does not cover it.",
    },
    ForbiddenKeyword {
        keyword: "local_action",
        rule: Rule::A2,
        why: "The task runs a module on the runner node. It is the same as delegate_to: localhost.",
    },
    ForbiddenKeyword {
        keyword: "connection",
        rule: Rule::A3,
        why: "The task changes how Pupitre reaches the host. A play can set connection: local on the play header.",
    },
    ForbiddenKeyword {
        keyword: "add_host",
        rule: Rule::A14,
        why: "The task changes the inventory during the run. Pupitre resolves the hosts before the run.",
    },
    ForbiddenKeyword {
        keyword: "ansible_connection",
        rule: Rule::A14,
        why: "A task that sets this variable changes the connection. Set it in the inventory.",
    },
    ForbiddenKeyword {
        keyword: "remote_user",
        rule: Rule::A16,
        why: "A run has one SSH user for each host. Set the user on the play or on the host.",
    },
    ForbiddenKeyword {
        keyword: "validate_argspec",
        rule: Rule::A10,
        why: "The play reads a file next to the playbook that the analysis does not read.",
    },
];

/// A refused connection variable (9.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefusedVariable {
    /// The name of the variable. The last row names `ansible_connection` with its condition.
    pub name: &'static str,
    /// Why Pupitre refuses it.
    pub why: &'static str,
}

/// The name of the conditional row of 9.5. The variable `ansible_connection` is refused with a value
/// other than `ssh` or `local` only.
pub const ANSIBLE_CONNECTION: &str = "ansible_connection";

/// The refused connection variables of 9.5, in the order of the table. The row of `ansible_connection`
/// is the conditional one: its name is a text that no variable has.
pub const REFUSED_VARIABLES: [RefusedVariable; 27] = [
    RefusedVariable { name: "ansible_ssh_common_args", why: "It changes the SSH arguments of the broker." },
    RefusedVariable { name: "ansible_ssh_args", why: "It changes the SSH arguments of the broker." },
    RefusedVariable { name: "ansible_ssh_extra_args", why: "It adds SSH arguments that the broker does not control." },
    RefusedVariable { name: "ansible_scp_extra_args", why: "It adds SCP arguments." },
    RefusedVariable { name: "ansible_sftp_extra_args", why: "It adds SFTP arguments." },
    RefusedVariable { name: "ansible_ssh_executable", why: "It names another program for the SSH connection." },
    RefusedVariable { name: "ansible_private_key_file", why: "A run uses the key of the page only (4.22)." },
    RefusedVariable { name: "ansible_ssh_private_key_file", why: "A run uses the key of the page only (4.22)." },
    RefusedVariable {
        name: "ansible_host_key_checking",
        why: "The pinned host keys are the only trust anchor (4.22).",
    },
    RefusedVariable {
        name: "ansible_ssh_host_key_checking",
        why: "The pinned host keys are the only trust anchor (4.22).",
    },
    RefusedVariable { name: "ansible_control_path", why: "It changes the control socket of the SSH connection." },
    RefusedVariable { name: "ansible_control_path_dir", why: "It changes the folder of the control socket." },
    RefusedVariable { name: "ansible_password", why: "A run has no password login." },
    RefusedVariable { name: "ansible_ssh_pass", why: "A run has no password login." },
    RefusedVariable { name: "ansible_ssh_password", why: "A run has no password login." },
    RefusedVariable { name: "ansible_scp_executable", why: "It names another program for the file transfer." },
    RefusedVariable { name: "ansible_sftp_executable", why: "It names another program for the file transfer." },
    RefusedVariable { name: "ansible_private_key", why: "A run uses the key of the page only (4.22)." },
    RefusedVariable { name: "ansible_ssh_private_key", why: "A run uses the key of the page only (4.22)." },
    RefusedVariable { name: "ansible_private_key_passphrase", why: "A run uses the key of the page only (4.22)." },
    RefusedVariable { name: "ansible_ssh_private_key_passphrase", why: "A run uses the key of the page only (4.22)." },
    RefusedVariable { name: "ansible_ssh_pkcs11_provider", why: "It names a library that the SSH program loads." },
    RefusedVariable {
        name: "ansible_ssh_user",
        why: "An alias that wins over ansible_user. It would change the lock keys and the user check (4.5, 4.13).",
    },
    RefusedVariable {
        name: "ansible_ssh_host",
        why: "An alias that wins over ansible_host. It would change the lock keys and the user check (4.5, 4.13).",
    },
    RefusedVariable {
        name: "ansible_ssh_port",
        why: "An alias that wins over ansible_port. It would change the lock keys and the user check (4.5, 4.13).",
    },
    RefusedVariable {
        name: "ansible_connection with a value other than ssh or local",
        why: "Another connection plugin does not pass through the broker.",
    },
    RefusedVariable { name: "ansible_facts_modules", why: "It names the modules that gather_facts runs." },
];

/// A Pupitre variable (9.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PupitreVariable {
    /// The name.
    pub name: &'static str,
    /// The type: `boolean`, `text` or `path`.
    pub kind: &'static str,
    /// The meaning.
    pub meaning: &'static str,
    /// Where a play reads it.
    pub read: &'static str,
}

/// The three reserved variables of 9.10.
pub const PUPITRE_VARIABLES: [PupitreVariable; 3] = [
    PupitreVariable {
        name: "pupitre_check",
        kind: "boolean",
        meaning: "True in a Check, false in an Apply.",
        read: "In a condition, for example when: not pupitre_check.",
    },
    PupitreVariable {
        name: "pupitre_run_id",
        kind: "text",
        meaning: "The id of the run.",
        read: "In a template or a value, for example {{ pupitre_run_id }}.",
    },
    PupitreVariable {
        name: "pupitre_render_dir",
        kind: "path",
        meaning: "The folder of the run where a controller play can write.",
        read: "In dest of a task of a controller play (9.7).",
    },
];

/// True when a file of the folder must not set the variable (rules `A14`): a name of 9.5 other than
/// the conditional `ansible_connection`, or a name that starts with `pupitre_` (9.10). The name of the
/// conditional row has a text with white space, which no variable name has.
pub fn is_protected_name(name: &str) -> bool {
    name.starts_with("pupitre_") || REFUSED_VARIABLES.iter().any(|row| row.name == name && !name.contains(' '))
}

/// True when the text of a name has a template marker.
pub fn has_marker(text: &str) -> bool {
    text.contains("{{") || text.contains("{%") || text.contains("{#")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p9_5_the_protected_names_are_the_rows_of_the_table() {
        for row in REFUSED_VARIABLES.iter().filter(|row| !row.name.contains(' ')) {
            assert!(is_protected_name(row.name), "{}", row.name);
        }
        assert!(is_protected_name("ansible_facts_modules"));
        assert!(!is_protected_name("ansible_connection with a value other than ssh or local"));
        for name in ["ansible_user", "ansible_host", "ansible_port", "ansible_connection", "ansible_become"] {
            assert!(!is_protected_name(name), "{name}");
        }
        assert!(is_protected_name("pupitre_anything"));
        assert!(!is_protected_name("pupitre"));
    }
}
