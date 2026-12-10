// SPDX-License-Identifier: MIT OR Apache-2.0
//! The text of a file (2.4).
//!
//! A text is a sequence of characters. Rust gives UTF-8 and no byte order mark, so these rules
//! check what is left: the characters that YAML 1.1 reads as a line end, the controls and the
//! format characters. A text that passes these rules reads the same in each parser.

use std::fmt;

use crate::text::is_format;

/// Why a character is not valid in the text of a file (2.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextReason {
    /// U+0000.
    Nul,
    /// U+000D. A line ends with U+000A only.
    CarriageReturn,
    /// U+0085. A reader of YAML 1.1 reads it as a line end.
    NextLine,
    /// U+2028. A reader of YAML 1.1 reads it as a line end.
    LineSeparator,
    /// U+2029. A reader of YAML 1.1 reads it as a line end.
    ParagraphSeparator,
    /// A character of U+0080 to U+009F, other than U+0085.
    C1Control,
    /// A character of U+0001 to U+001F other than U+0009 and U+000A, or U+007F.
    Control,
    /// A character of the Unicode category Cf, as in a free text (2.1).
    Format,
    /// U+FFFE or U+FFFF. A parser of YAML refuses them.
    NonCharacter,
}

impl TextReason {
    /// The reason, as a fixed English text.
    pub fn message(self) -> &'static str {
        match self {
            TextReason::Nul => "U+0000 is not valid in a file",
            TextReason::CarriageReturn => "U+000D is not valid in a file: a line ends with U+000A",
            TextReason::NextLine => "U+0085 is not valid in a file: a reader of YAML 1.1 reads it as a line end",
            TextReason::LineSeparator => "U+2028 is not valid in a file: a reader of YAML 1.1 reads it as a line end",
            TextReason::ParagraphSeparator => {
                "U+2029 is not valid in a file: a reader of YAML 1.1 reads it as a line end"
            }
            TextReason::C1Control => "a character of U+0080 to U+009F is not valid in a file",
            TextReason::Control => "a control character is not valid in a file",
            TextReason::Format => "a format character (Unicode category Cf) is not valid in a file",
            TextReason::NonCharacter => "U+FFFE and U+FFFF are not valid in a file",
        }
    }
}

/// The first character of a text that breaks 2.4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextProblem {
    /// The line, from 1.
    pub line: u32,
    /// The column, from 1. It counts characters.
    pub column: u32,
    /// The character.
    pub character: char,
    /// The reason.
    pub reason: TextReason,
}

impl fmt::Display for TextProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (U+{:04X}, column {})", self.reason.message(), u32::from(self.character), self.column)
    }
}

/// The reason why a character is not valid in a file, or `None` (2.4).
pub fn reason_of(c: char) -> Option<TextReason> {
    match u32::from(c) {
        0x0000 => Some(TextReason::Nul),
        0x000D => Some(TextReason::CarriageReturn),
        0x0009 | 0x000A => None,
        0x0085 => Some(TextReason::NextLine),
        0x2028 => Some(TextReason::LineSeparator),
        0x2029 => Some(TextReason::ParagraphSeparator),
        0x0080..=0x009F => Some(TextReason::C1Control),
        0x0001..=0x001F | 0x007F => Some(TextReason::Control),
        0xFFFE | 0xFFFF => Some(TextReason::NonCharacter),
        _ if is_format(c) => Some(TextReason::Format),
        _ => None,
    }
}

/// Check the text of a file with the rules of 2.4. The size bound is the business of the caller.
pub fn check(text: &str) -> Result<(), TextProblem> {
    let mut line: u32 = 1;
    let mut column: u32 = 0;
    for c in text.chars() {
        column = column.saturating_add(1);
        if let Some(reason) = reason_of(c) {
            return Err(TextProblem { line, column, character: c, reason });
        }
        if c == '\n' {
            line = line.saturating_add(1);
            column = 0;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_text_passes() {
        assert_eq!(check(""), Ok(()));
        assert_eq!(check("a: 1\n\tb: é日\u{1F600}\n"), Ok(()));
        // A bidirectional text is not a format character.
        assert_eq!(check("שלום"), Ok(()));
    }

    #[test]
    fn each_refused_character_of_9_9_gives_its_reason() {
        let cases = [
            ('\u{0}', TextReason::Nul),
            ('\r', TextReason::CarriageReturn),
            ('\u{85}', TextReason::NextLine),
            ('\u{2028}', TextReason::LineSeparator),
            ('\u{2029}', TextReason::ParagraphSeparator),
            ('\u{80}', TextReason::C1Control),
            ('\u{84}', TextReason::C1Control),
            ('\u{86}', TextReason::C1Control),
            ('\u{9F}', TextReason::C1Control),
            ('\u{1}', TextReason::Control),
            ('\u{1B}', TextReason::Control),
            ('\u{7F}', TextReason::Control),
            ('\u{200B}', TextReason::Format),
            ('\u{202E}', TextReason::Format),
            ('\u{2066}', TextReason::Format),
            ('\u{FEFF}', TextReason::Format),
            ('\u{AD}', TextReason::Format),
            ('\u{E0001}', TextReason::Format),
            ('\u{FFFE}', TextReason::NonCharacter),
            ('\u{FFFF}', TextReason::NonCharacter),
        ];
        for (c, reason) in cases {
            let text = format!("a: 1\nb: x{c}y\n");
            let problem = check(&text).unwrap_err();
            assert_eq!(problem.reason, reason, "U+{:04X}", u32::from(c));
            assert_eq!((problem.line, problem.column, problem.character), (2, 5, c));
        }
    }

    #[test]
    fn the_edges_of_the_c1_range_and_the_neighbours_pass() {
        for c in ['\u{A0}', '\u{A1}', '\u{2027}', '\u{202F}', '\u{FFFD}', '\u{1FFFE}', '\u{9}', '\n'] {
            assert_eq!(reason_of(c), None, "U+{:04X}", u32::from(c));
        }
    }

    #[test]
    fn the_message_names_the_character_and_never_its_neighbours() {
        let problem = check("secret-value \u{2028} more").unwrap_err();
        let text = problem.to_string();
        assert!(text.contains("U+2028"));
        assert!(!text.contains("secret"));
    }
}
