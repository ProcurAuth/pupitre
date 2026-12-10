// SPDX-License-Identifier: MIT OR Apache-2.0
//! The reader of `ansible.cfg` (2.2, 2.13).
//!
//! `ansible-core` reads this file with `configparser.ConfigParser(inline_comment_prefixes=(';',))`
//! of Python. This reader follows the same rules for the forms that it accepts:
//!
//! - A line that starts with `#` or `;` after the spacing is a comment. A `;` after a space ends
//!   the text of a line.
//! - A line that starts with `[` is a section line, as for Python. It ends with `]`, and the name
//!   has no `[` and no `]`. Another line that starts with `[` is refused. The section `DEFAULT` is
//!   refused too, because Python gives its rows to each other section. A section that occurs two
//!   times is refused, as Python refuses it.
//! - `key = value` and `key: value` are rows. The key has ASCII characters with no space. The
//!   reader gives the key in lower case, as `ConfigParser` does. A key that occurs two times in
//!   one section is refused. A row before the first section is refused.
//! - A line with more spacing than its row continues the value. The spacing counts in characters,
//!   as Python counts it, so U+3000 is one character. The value then holds U+000A
//!   between its lines. A reader of one value (2.13) refuses such a value.
//!
//! A line that has none of these forms makes the file a refused file (2.7).

use super::model::CfgRow;
use super::refuse::Refusal;

/// The name of the section that Python gives to each other section (`default_section`).
const DEFAULT_SECTION: &str = "DEFAULT";

/// Cut the text of a line at a comment that starts with `;` at the start or after a space.
fn without_comment(line: &str) -> &str {
    let mut previous_space = true;
    for (at, c) in line.char_indices() {
        if c == ';' && previous_space {
            return &line[..at];
        }
        previous_space = c.is_whitespace();
    }
    line
}

/// The lines of one section: its name and its last line that holds text. A comment line and a blank
/// line after the last row do not count. A continuation line of a row does count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SectionSpan {
    /// The name of the section.
    pub(crate) name: String,
    /// The line of the section line, from 1.
    pub(crate) header: u32,
    /// The last line of the section that holds a row, a continuation line or the section line.
    pub(crate) last: u32,
}

/// The rows of an `ansible.cfg` text and the lines of its sections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Scan {
    /// The rows, in the order of the file.
    pub(crate) rows: Vec<CfgRow>,
    /// The sections, in the order of the file.
    pub(crate) sections: Vec<SectionSpan>,
}

/// Read the rows of an `ansible.cfg` text.
pub(crate) fn parse(text: &str) -> Result<Vec<CfgRow>, Refusal> {
    scan(text).map(|scan| scan.rows)
}

/// The number of white space characters at the start of a line. Python counts characters
/// (`NONSPACECRE`), so a character of two or three bytes counts as one.
fn indent_of(raw: &str) -> usize {
    raw.chars().take_while(|c| c.is_whitespace()).count()
}

/// Read the rows of an `ansible.cfg` text, with the lines of its sections. The edit (2.13) takes
/// the place of a new row from the spans, so it has no second rule for a section line.
pub(crate) fn scan(text: &str) -> Result<Scan, Refusal> {
    let mut rows: Vec<CfgRow> = Vec::new();
    let mut sections: Vec<SectionSpan> = Vec::new();
    // The row that a continuation line extends, with the spacing of its first line.
    let mut open: Option<(usize, usize)> = None;
    let mut blanks = 0usize;
    for (index, raw) in text.lines().enumerate() {
        let lineno = u32::try_from(index + 1).unwrap_or(u32::MAX);
        let trimmed = raw.trim();
        if trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        let content = without_comment(raw).trim();
        if content.is_empty() {
            if open.is_some() {
                blanks += 1;
            }
            continue;
        }
        let indent = indent_of(raw);
        if let Some((row, row_indent)) = open
            && indent > row_indent
        {
            let value = &mut rows[row].value;
            for _ in 0..blanks {
                value.push('\n');
            }
            value.push('\n');
            value.push_str(content);
            blanks = 0;
            if let Some(span) = sections.last_mut() {
                span.last = lineno;
            }
            continue;
        }
        blanks = 0;
        open = None;
        if let Some(inner) = content.strip_prefix('[') {
            let name = match inner.strip_suffix(']') {
                Some(name) if !name.is_empty() && !name.contains(['[', ']']) => name.to_string(),
                _ => return Err(Refusal::new(lineno, "A line that starts with [ is not exactly [name].")),
            };
            if name == DEFAULT_SECTION {
                return Err(Refusal::new(lineno, "The section DEFAULT gives its rows to each section."));
            }
            if sections.iter().any(|s| s.name == name) {
                return Err(Refusal::new(lineno, "A section occurs two times."));
            }
            sections.push(SectionSpan { name, header: lineno, last: lineno });
            continue;
        }
        let Some(span) = sections.last_mut() else {
            return Err(Refusal::new(lineno, "A line comes before the first section."));
        };
        let Some(at) = content.find(['=', ':']) else {
            return Err(Refusal::new(lineno, "A line has no = and no :."));
        };
        let key = content[..at].trim();
        if key.is_empty() || !key.is_ascii() || key.contains(char::is_whitespace) {
            return Err(Refusal::new(lineno, "A key is empty, or it has a space or a character that is not ASCII."));
        }
        let key = key.to_ascii_lowercase();
        if rows.iter().any(|r| r.section == span.name && r.key == key) {
            return Err(Refusal::new(lineno, "A key occurs two times in one section."));
        }
        span.last = lineno;
        rows.push(CfgRow {
            section: span.name.clone(),
            key,
            value: content[at + 1..].trim().to_string(),
            line: lineno,
        });
        open = Some((rows.len() - 1, indent));
    }
    Ok(Scan { rows, sections })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(section: &str, key: &str, value: &str, line: u32) -> CfgRow {
        CfgRow { section: section.into(), key: key.into(), value: value.into(), line }
    }

    #[test]
    fn p2_2_rows_have_a_section_a_key_a_value_and_a_line() {
        let text = "# note\n[defaults]\nforks = 5\nremote_user: deploy ; the user\n\n[ssh_connection]\n; off\npipelining=True\n";
        assert_eq!(
            parse(text).unwrap(),
            vec![
                row("defaults", "forks", "5", 3),
                row("defaults", "remote_user", "deploy", 4),
                row("ssh_connection", "pipelining", "True", 8),
            ]
        );
    }

    #[test]
    fn p2_2_the_key_is_lower_case_and_the_value_keeps_its_case() {
        assert_eq!(parse("[defaults]\nFORKS = 5\nname = Value ;x\n").unwrap()[0], row("defaults", "forks", "5", 2));
        assert_eq!(parse("[a]\nk = a;b\n").unwrap()[0].value, "a;b");
        assert_eq!(parse("[a]\nk = a #b\n").unwrap()[0].value, "a #b");
    }

    #[test]
    fn p2_2_a_line_with_more_spacing_continues_the_value() {
        let text = "[defaults]\nhost_key_checking = a\n  b\n\n  c\nforks = 2\n";
        let rows = parse(text).unwrap();
        assert_eq!(rows[0].value, "a\nb\n\nc");
        assert_eq!(rows[1], row("defaults", "forks", "2", 6));
        // A blank line at the end is not part of the value.
        assert_eq!(parse("[a]\nk = v\n\n").unwrap()[0].value, "v");
    }

    #[test]
    fn p2_2_a_section_line_is_exactly_a_name_between_brackets() {
        assert_eq!(parse("[a b]\nk = 1\n").unwrap(), vec![row("a b", "k", "1", 2)]);
        assert_eq!(parse("[a] ; note\nk = 1\n").unwrap(), vec![row("a", "k", "1", 2)]);
        assert_eq!(parse("  [a]\nk = 1\n").unwrap(), vec![row("a", "k", "1", 2)]);
        // The names `default` and `DEFAULTS` are no `DEFAULT`.
        assert_eq!(parse("[default]\nk = 1\n").unwrap(), vec![row("default", "k", "1", 2)]);
        assert_eq!(parse("[DEFAULTS]\nk = 1\n").unwrap(), vec![row("DEFAULTS", "k", "1", 2)]);
        // A deeper line after a row continues the value, even when it looks like a section line.
        assert_eq!(parse("[a]\nk = v\n  [zz]x = 1\n").unwrap(), vec![row("a", "k", "v\n[zz]x = 1", 2)]);
    }

    #[test]
    fn p2_2_the_spacing_counts_in_characters() {
        // U+3000 has three bytes and is one character. Python reads the line `  [zz]` as a
        // continuation of the row `k`, and the row `forks` as a row of the section `defaults`.
        let rows = parse("[defaults]\n\u{3000}k = 1\n  [zz]\nforks = 3\n").unwrap();
        assert_eq!(rows, vec![row("defaults", "k", "1\n[zz]", 2), row("defaults", "forks", "3", 4)]);
        // U+00A0 (two bytes) and U+2003 (three bytes) count as one character each.
        let rows = parse("[a]\n\u{a0}k = 1\n  more\n").unwrap();
        assert_eq!(rows, vec![row("a", "k", "1\nmore", 2)]);
        let rows = parse("[a]\n\u{2003}k = 1\n  more\n").unwrap();
        assert_eq!(rows, vec![row("a", "k", "1\nmore", 2)]);
        // Two characters of spacing do not continue a row that has two.
        let rows = parse("[a]\n\u{3000}\u{3000}k = 1\n  j = 2\n").unwrap();
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn p2_13_the_scan_gives_the_last_line_of_each_section() {
        let found = scan("# c\n[a]\nk = v\n  more\n; note\n\n[b]\n[c]\nj = 1\n# end\n").unwrap();
        let spans: Vec<(&str, u32, u32)> = found.sections.iter().map(|s| (s.name.as_str(), s.header, s.last)).collect();
        assert_eq!(spans, vec![("a", 2, 4), ("b", 7, 7), ("c", 8, 9)]);
        // A line that looks like a section line and continues a row is no section.
        let found = scan("[a]\nk = v\n  [zz]\nj = 1\n").unwrap();
        assert_eq!(found.sections.len(), 1);
        assert_eq!(found.sections[0].last, 4);
    }

    #[test]
    fn p2_2_an_empty_file_has_no_row() {
        assert_eq!(parse("").unwrap(), vec![]);
        assert_eq!(parse("# only\n").unwrap(), vec![]);
        assert_eq!(parse("[defaults]\n").unwrap(), vec![]);
    }

    #[test]
    fn p2_7_each_form_that_the_reader_does_not_accept_gives_a_line() {
        let cases: [(&str, u32); 14] = [
            // A line that starts with [ and is not exactly [name] (Python reads `[zz]x` as `zz`).
            ("[a]\n[zz]x = 1\n", 2),
            ("[a]\n[a]b]c = 1\n", 2),
            ("[a]\n[zz] x = 1\n", 2),
            ("[a]\n[b\n", 2),
            ("[a]\n[]\n", 2),
            ("[a]\n[x[y]\n", 2),
            ("[DEFAULT]\nprivate_key_file = /k\n", 1),
            ("[a]\n  [DEFAULT]\n", 2),
            ("forks = 5\n", 1),
            ("[a]\nnovalue\n", 2),
            ("[a]\nk = 1\nk = 2\n", 3),
            ("[a]\n[a]\n", 2),
            ("[a]\n = 1\n", 2),
            ("[a]\nk e y = 1\n", 2),
        ];
        for (text, line) in cases {
            let error = parse(text).unwrap_err();
            assert_eq!(error.line, line, "{text:?}: {}", error.title);
        }
    }
}
