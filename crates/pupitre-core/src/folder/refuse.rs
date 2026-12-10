// SPDX-License-Identifier: MIT OR Apache-2.0
//! The problems of a refused file (2.7) and the text check of 2.4. Each problem has the rule id
//! of 9.3 that names its kind: `F3` for the size, `F4` for a name and `F5` for a file that
//! Pupitre cannot read.
//!
//! A message never holds a value of the file. It holds a fixed text, a line and a limit.

use crate::problem::Problem;
use crate::yaml::text;

/// One refusal inside a reader, before the path is known: the line and the title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    /// The line of the text, from 1. `1` when no line applies.
    pub line: u32,
    /// The statement of the problem.
    pub title: String,
}

impl Refusal {
    pub(crate) fn new(line: u32, title: impl Into<String>) -> Refusal {
        Refusal { line, title: title.into() }
    }
}

/// A problem of the rule `F3` (2.7): the file is above `limits.max_file_bytes`.
pub(crate) fn too_big(path: &str, max: u64, found: u64) -> Problem {
    Problem {
        file: path.to_string(),
        line: 1,
        rule: "F3".to_string(),
        title: format!("The file has {found} bytes. The limit limits.max_file_bytes is {max} bytes."),
        change: "Split the file in smaller files.".to_string(),
    }
}

/// A problem of the rule `F4` (2.7): a name that 2.1 does not permit.
pub(crate) fn bad_name(path: &str, title: impl Into<String>) -> Problem {
    Problem {
        file: path.to_string(),
        line: 1,
        rule: "F4".to_string(),
        title: title.into(),
        change: "Rename the file or the folder. Use the names of the rules of 2.1.".to_string(),
    }
}

/// A problem of the rule `F5` (2.7): Pupitre cannot read the file as Ansible reads it.
pub(crate) fn unreadable(path: &str, refusal: &Refusal) -> Problem {
    Problem {
        file: path.to_string(),
        line: refusal.line,
        rule: "F5".to_string(),
        title: refusal.title.clone(),
        change: "Fix the file. Use only the forms that the specification permits.".to_string(),
    }
}

/// Check that the bytes are a text under 2.4 and give the text. The size bound is checked by the
/// caller. The check of a YAML file needs a final U+000A as well: the YAML reader checks it.
pub(crate) fn text_of(bytes: &[u8]) -> Result<&str, Refusal> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => {
            let line = bytes[..error.valid_up_to()].iter().filter(|b| **b == b'\n').count() + 1;
            return Err(Refusal::new(u32::try_from(line).unwrap_or(u32::MAX), "The file is not valid UTF-8."));
        }
    };
    match text::check(text) {
        Ok(()) => Ok(text),
        Err(problem) => Err(Refusal::new(problem.line, problem.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p2_4_a_text_passes_or_gives_the_line() {
        assert!(text_of(b"a: 1\n").is_ok());
        assert!(text_of(b"").is_ok());
        let error = text_of(b"a\nb\xffc\n").unwrap_err();
        assert_eq!(error.line, 2);
        let error = text_of(b"a\r\n").unwrap_err();
        assert_eq!(error.line, 1);
        assert!(error.title.contains("U+000D"));
    }
}
