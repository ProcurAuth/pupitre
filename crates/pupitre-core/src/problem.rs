// SPDX-License-Identifier: MIT OR Apache-2.0
//! A problem: one result of the analysis (9.12). A problem of the plan has the same shape, with a
//! code of 10.19 as `rule`.

/// One finding of the analysis of part 9 or of the plan of part 10 (9.12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The path of the file, as 2.1 defines it.
    pub file: String,
    /// The line of the text, from 1.
    pub line: u32,
    /// The id of the rule: `A1` to `A17`, `F1` to `F6`, or a code of 10.19.
    pub rule: String,
    /// A short statement of the problem, in plain text.
    pub title: String,
    /// What the author does to fix it, in plain text.
    pub change: String,
}
