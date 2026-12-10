// SPDX-License-Identifier: MIT OR Apache-2.0
//! The permitted options of the folder `ansible.cfg` (4.12) and the rule `A17`.
//!
//! The folder file is a closed list. A row of the folder file reaches the effective file in two cases.
//! Its option is forced (`forced.rs`): Pupitre then writes its own value. Or its option is in this table.
//! An option is in this table in two cases. It changes only the look of the output. Or a play keyword or
//! a host variable that part 9 permits has the same effect. Each row of the table names that keyword or
//! that variable. So the folder file gives the folder no power that a playbook or an inventory lacks.
//!
//! A new option of ansible-core is not permitted until this table names it. The job `cfg-parity` reads the
//! keywords and the variables from ansible-core 2.19, 2.20 and 2.21. A test compares this table with the
//! table of 4.12.
//!
//! [`a17_refusals`] gives the rows that break the rule `A17` of 9.3. The analysis of part 9 calls it.

use super::forced;
use crate::folder::model::CfgRow;

/// What a permitted option does: the reason why the folder file may set it (4.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// The option changes only the look of the output.
    Look,
    /// The value must be at most `runner.forks`. No keyword or variable has this effect.
    Forks,
    /// The same effect as the play keyword of this name.
    Keyword(&'static str),
    /// The same effect as the host variable of this name.
    Variable(&'static str),
    /// The same effect as the play keyword, or as the host variable.
    KeywordOrVariable(&'static str, &'static str),
}

impl Effect {
    /// The play keyword that has the same effect, or `None`.
    pub fn keyword(self) -> Option<&'static str> {
        match self {
            Effect::Keyword(name) | Effect::KeywordOrVariable(name, _) => Some(name),
            Effect::Look | Effect::Forks | Effect::Variable(_) => None,
        }
    }

    /// The host variable that has the same effect, or `None`.
    pub fn variable(self) -> Option<&'static str> {
        match self {
            Effect::Variable(name) | Effect::KeywordOrVariable(_, name) => Some(name),
            Effect::Look | Effect::Forks | Effect::Keyword(_) => None,
        }
    }
}

/// One permitted option: a section, a key and the reason (4.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permitted {
    /// The section of `ansible.cfg`.
    pub section: &'static str,
    /// The key.
    pub key: &'static str,
    /// The reason why the folder file may set the option.
    pub effect: Effect,
}

const fn p(section: &'static str, key: &'static str, effect: Effect) -> Permitted {
    Permitted { section, key, effect }
}

/// The table of permitted options of 4.12, in its order. An option with more than one name or more than one
/// section has one row for each pair. The section `[colors]` has one row for each option of ansible-core.
pub const PERMITTED: &[Permitted] = &[
    p("defaults", "forks", Effect::Forks),
    p("defaults", "remote_user", Effect::KeywordOrVariable("remote_user", "ansible_user")),
    p("defaults", "remote_port", Effect::Variable("ansible_port")),
    p("defaults", "timeout", Effect::Variable("ansible_ssh_timeout")),
    p("ssh_connection", "timeout", Effect::Variable("ansible_ssh_timeout")),
    p("defaults", "pipelining", Effect::Variable("ansible_pipelining")),
    p("connection", "pipelining", Effect::Variable("ansible_pipelining")),
    p("ssh_connection", "pipelining", Effect::Variable("ansible_pipelining")),
    p("defaults", "gathering", Effect::Keyword("gather_facts")),
    p("defaults", "any_errors_fatal", Effect::Keyword("any_errors_fatal")),
    p("defaults", "interpreter_python", Effect::Variable("ansible_python_interpreter")),
    p("privilege_escalation", "become", Effect::Keyword("become")),
    p("privilege_escalation", "become_method", Effect::Keyword("become_method")),
    p("privilege_escalation", "become_user", Effect::Keyword("become_user")),
    p("privilege_escalation", "become_flags", Effect::Keyword("become_flags")),
    p("diff", "always", Effect::Keyword("diff")),
    p("diff", "context", Effect::Look),
    p("defaults", "nocolor", Effect::Look),
    p("defaults", "nocows", Effect::Look),
    p("defaults", "deprecation_warnings", Effect::Look),
    p("defaults", "system_warnings", Effect::Look),
    p("colors", "changed", Effect::Look),
    p("colors", "console_prompt", Effect::Look),
    p("colors", "debug", Effect::Look),
    p("colors", "deprecate", Effect::Look),
    p("colors", "diff_add", Effect::Look),
    p("colors", "diff_lines", Effect::Look),
    p("colors", "diff_remove", Effect::Look),
    p("colors", "doc_constant", Effect::Look),
    p("colors", "doc_deprecated", Effect::Look),
    p("colors", "doc_link", Effect::Look),
    p("colors", "doc_module", Effect::Look),
    p("colors", "doc_plugin", Effect::Look),
    p("colors", "doc_reference", Effect::Look),
    p("colors", "error", Effect::Look),
    p("colors", "highlight", Effect::Look),
    p("colors", "included", Effect::Look),
    p("colors", "ok", Effect::Look),
    p("colors", "skip", Effect::Look),
    p("colors", "unreachable", Effect::Look),
    p("colors", "verbose", Effect::Look),
    p("colors", "warn", Effect::Look),
];

/// The permitted option of a section and a key, or `None`.
pub(crate) fn find(section: &str, key: &str) -> Option<&'static Permitted> {
    PERMITTED.iter().find(|row| row.section == section && row.key == key)
}

/// True when the folder `ansible.cfg` can set the option (4.12, 10.17). A forced option is not permitted: the
/// folder file does not set it, Pupitre writes its value.
pub fn is_permitted(section: &str, key: &str) -> bool {
    find(section, key).is_some()
}

/// The permitted options, in the order of 4.12.
pub fn permitted_rows() -> impl Iterator<Item = &'static Permitted> {
    PERMITTED.iter()
}

/// True when the text is a decimal integer at most `max` (4.12, rule `A17`). A sign, a space, an empty
/// text and a number that does not fit are not.
pub(crate) fn forks_fit(value: &str, max: u32) -> bool {
    !value.is_empty()
        && value.bytes().all(|b| b.is_ascii_digit())
        && value.parse::<u64>().is_ok_and(|n| n <= u64::from(max))
}

/// Why a row of the folder `ansible.cfg` breaks the rule `A17` (9.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalReason {
    /// The option is neither forced nor permitted (4.12).
    NotPermitted,
    /// `forks` is not a decimal integer at most `runner.forks` (6.12).
    ForksAboveLimit,
}

/// One row of the folder `ansible.cfg` that breaks the rule `A17` (9.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The line of the row, from 1.
    pub line: u32,
    /// The section of the row.
    pub section: String,
    /// The key of the row.
    pub key: String,
    /// The reason.
    pub reason: RefusalReason,
}

/// The rows of the folder `ansible.cfg` that break the rule `A17` (9.3), in the order of the file.
///
/// A row breaks the rule in two cases. Its option is neither forced nor permitted (4.12). Or it sets `forks`
/// to a value that is not a decimal integer at most `max_forks` (`runner.forks`, 6.12). A row of a forced
/// option is not a refusal: Pupitre writes its own value over it (4.12, 9.4). The analysis of part 9 gives
/// the problem `A17` at the line of each row of the answer. The effective file never holds such a row, also
/// when the analysis misses one ([`super::effective_bytes`]).
pub fn a17_refusals(rows: &[CfgRow], max_forks: u32) -> Vec<Refusal> {
    let mut found = Vec::new();
    for row in rows {
        let reason = if forced::is_forced(&row.section, &row.key) {
            continue;
        } else if row.section == "defaults" && row.key == "forks" {
            if forks_fit(&row.value, max_forks) {
                continue;
            }
            RefusalReason::ForksAboveLimit
        } else if is_permitted(&row.section, &row.key) {
            continue;
        } else {
            RefusalReason::NotPermitted
        };
        found.push(Refusal { line: row.line, section: row.section.clone(), key: row.key.clone(), reason });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(section: &str, key: &str, value: &str, line: u32) -> CfgRow {
        CfgRow { section: section.into(), key: key.into(), value: value.into(), line }
    }

    #[test]
    fn p9_3_a17_a_row_of_another_option_is_refused_at_its_line() {
        let rows = [
            row("defaults", "forks", "3", 2),
            row("defaults", "cowpath", "/usr/bin/perl", 3),
            row("unknown", "x", "1", 5),
            row("defaults", "inventory", "/x", 6),
            row("defaults", "remote_user", "deploy", 7),
        ];
        let found = a17_refusals(&rows, 5);
        assert_eq!(
            found.iter().map(|r| (r.line, r.reason)).collect::<Vec<_>>(),
            vec![(3, RefusalReason::NotPermitted), (5, RefusalReason::NotPermitted)]
        );
    }

    #[test]
    fn p9_3_a17_forks_above_the_limit_or_not_a_number_is_refused() {
        for value in ["6", "", "-1", "+1", " 1", "1 ", "0x1", "99999999999999999999", "1.0"] {
            let found = a17_refusals(&[row("defaults", "forks", value, 1)], 5);
            assert_eq!(found.len(), 1, "{value:?}");
            assert_eq!(found[0].reason, RefusalReason::ForksAboveLimit, "{value:?}");
        }
        for value in ["0", "1", "5", "05"] {
            assert!(a17_refusals(&[row("defaults", "forks", value, 1)], 5).is_empty(), "{value:?}");
        }
    }

    #[test]
    fn p4_12_the_permitted_table_has_no_forced_option_and_no_pair_two_times() {
        for (i, a) in PERMITTED.iter().enumerate() {
            assert!(!forced::is_forced(a.section, a.key), "[{}] {} is forced", a.section, a.key);
            assert!(PERMITTED[i + 1..].iter().all(|b| (a.section, a.key) != (b.section, b.key)), "{a:?}");
        }
    }
}
