// SPDX-License-Identifier: MIT OR Apache-2.0
//! The reader of the Jinja text that the analysis needs (9.3): the split of a text into
//! data, expressions and statements, and the tokens of the inside of a tag.
//!
//! The split follows the lexer of Jinja 3 with its default delimiters `{{ }}`, `{% %}` and
//! `{# #}`, as ansible-core uses them. A tag ends at the first end mark that is outside a string and
//! outside brackets. A header `#jinja2:` can change the delimiters (rule A15), so a text with this
//! header is a problem of its own and the split ignores the header.
//!
//! The code has no recursion on the text. A text that nests brackets deeper than
//! [`MAX_BRACKET_DEPTH`] gives an error, never a deep stack (9.3: "Each expression reader stops at the
//! depth 32").
#![allow(dead_code)] // A piece and a token keep their place (line and column) for the messages and the tests.

/// The most brackets inside each other in a tag. This is the bound of 9.3 and 9.15.
pub(crate) const MAX_BRACKET_DEPTH: usize = 32;

/// An error of the reader: the place and a fixed English text. It never holds a part of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LexError {
    /// The line, from 1.
    pub line: u32,
    /// The column, from 1. It counts characters.
    pub column: u32,
    /// The reason.
    pub message: &'static str,
}

/// The kind of a piece of a template text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PieceKind {
    /// Text outside a tag.
    Data,
    /// A `{{ ... }}` tag.
    Expr,
    /// A `{% ... %}` tag.
    Stmt,
    /// A `{% raw %}` block with its content. Jinja does not evaluate the content.
    Raw,
}

/// One piece of a template text.
#[derive(Debug, Clone)]
pub(crate) struct Piece<'a> {
    /// The kind.
    pub kind: PieceKind,
    /// The text: for a tag, the inside of the delimiters with no mark `-` or `+`.
    pub body: &'a str,
    /// The line of the first character of the piece, from 1.
    pub line: u32,
    /// The column of the first character of the piece, from 1.
    pub column: u32,
    /// The line of the first character of the body.
    pub body_line: u32,
    /// The column of the first character of the body.
    pub body_column: u32,
    /// The mark after the start delimiter: `-` or `+`.
    pub open_mark: Option<char>,
    /// The mark before the end delimiter: `-` or `+`.
    pub close_mark: Option<char>,
}

/// The lines of a text, to give the line and the column of a byte. A call with a growing offset
/// costs the distance from the last call, so a text with many tags on one line costs a linear time.
pub(crate) struct LineIndex<'a> {
    text: &'a str,
    base_line: u32,
    base_column: u32,
    /// The last offset, its row and its column in characters from the start of the row.
    cache: std::cell::Cell<(usize, usize, usize)>,
}

impl<'a> LineIndex<'a> {
    /// The index of a text whose first character is at `(base_line, base_column)`.
    pub(crate) fn new(text: &'a str, base_line: u32, base_column: u32) -> LineIndex<'a> {
        LineIndex { text, base_line, base_column, cache: std::cell::Cell::new((0, 0, 0)) }
    }

    /// The line and the column of a byte offset.
    pub(crate) fn at(&self, offset: usize) -> (u32, u32) {
        let (mut at, mut row, mut col) = self.cache.get();
        if offset < at {
            (at, row, col) = (0, 0, 0);
        }
        let end = offset.min(self.text.len());
        for c in self.text.get(at..end).unwrap_or_default().chars() {
            if c == '\n' {
                row += 1;
                col = 0;
            } else {
                col += 1;
            }
        }
        self.cache.set((end, row, col));
        let line = self.base_line.saturating_add(u32::try_from(row).unwrap_or(u32::MAX));
        let in_line = u32::try_from(col).unwrap_or(u32::MAX);
        if row == 0 { (line, self.base_column.saturating_add(in_line)) } else { (line, in_line.saturating_add(1)) }
    }
}

fn find_begin(text: &str, from: usize) -> Option<(usize, u8)> {
    let bytes = text.as_bytes();
    let mut i = from;
    while i + 1 < bytes.len() {
        if bytes[i] == b'{' && matches!(bytes[i + 1], b'{' | b'%' | b'#') {
            return Some((i, bytes[i + 1]));
        }
        i += 1;
    }
    None
}

fn skip_blank(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// Match `{%[-+]?\s*<word>\s*[-+]?%}` at `at`. Give the byte after the tag.
fn match_word_tag(text: &str, at: usize, word: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = at + 2;
    if matches!(bytes.get(i), Some(b'-' | b'+')) {
        i += 1;
    }
    i = skip_blank(bytes, i);
    if !text[i..].starts_with(word) {
        return None;
    }
    i += word.len();
    i = skip_blank(bytes, i);
    if matches!(bytes.get(i), Some(b'-' | b'+')) {
        i += 1;
    }
    if text[i..].starts_with("%}") { Some(i + 2) } else { None }
}

/// The end of a string that starts at `start` (a quote), or `None`. A backslash escapes the next
/// character.
fn string_end(bytes: &[u8], start: usize) -> Option<usize> {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b if b == quote => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

struct Tag {
    body_end: usize,
    close_mark: Option<char>,
    after: usize,
}

/// Find the end of a tag whose body starts at `from`. `variable` is true for `{{`.
fn find_tag_end(text: &str, from: usize, variable: bool, index: &LineIndex<'_>) -> Result<Tag, LexError> {
    let bytes = text.as_bytes();
    let fail = |at: usize, message: &'static str| {
        let (line, column) = index.at(at);
        LexError { line, column, message }
    };
    let mut stack: Vec<u8> = Vec::new();
    let mut i = from;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'\'' | b'"' => match string_end(bytes, i) {
                Some(end) => {
                    i = end;
                    continue;
                }
                None => return Err(fail(i, "a string with no end")),
            },
            b'(' | b'[' | b'{' => {
                if stack.len() >= MAX_BRACKET_DEPTH {
                    return Err(fail(i, "brackets deeper than 32"));
                }
                stack.push(match b {
                    b'(' => b')',
                    b'[' => b']',
                    _ => b'}',
                });
            }
            b')' | b']' => {
                if stack.pop() != Some(b) {
                    return Err(fail(i, "a bracket with no match"));
                }
            }
            b'}' => {
                if stack.is_empty() && variable && text[i..].starts_with("}}") {
                    return Ok(Tag { body_end: i, close_mark: None, after: i + 2 });
                }
                if stack.pop() != Some(b'}') {
                    return Err(fail(i, "a bracket with no match"));
                }
            }
            b'-' if stack.is_empty() && variable && text[i..].starts_with("-}}") => {
                return Ok(Tag { body_end: i, close_mark: Some('-'), after: i + 3 });
            }
            b'-' | b'+' if stack.is_empty() && !variable && text[i..].get(1..).is_some_and(|r| r.starts_with("%}")) => {
                return Ok(Tag { body_end: i, close_mark: Some(char::from(b)), after: i + 3 });
            }
            b'%' if stack.is_empty() && !variable && text[i..].starts_with("%}") => {
                return Ok(Tag { body_end: i, close_mark: None, after: i + 2 });
            }
            _ => {}
        }
        i += 1;
    }
    Err(fail(from.min(bytes.len()), "a tag with no end"))
}

fn push_data<'a>(pieces: &mut Vec<Piece<'a>>, text: &'a str, index: &LineIndex<'_>, from: usize, to: usize) {
    if to > from {
        let (line, column) = index.at(from);
        pieces.push(Piece {
            kind: PieceKind::Data,
            body: &text[from..to],
            line,
            column,
            body_line: line,
            body_column: column,
            open_mark: None,
            close_mark: None,
        });
    }
}

/// Split a template text into pieces. A comment gives no piece.
pub(crate) fn split(text: &str, base_line: u32, base_column: u32) -> Result<Vec<Piece<'_>>, LexError> {
    let index = LineIndex::new(text, base_line, base_column);
    let mut pieces = Vec::new();
    let mut data_start = 0;
    let mut i = 0;
    while let Some((p, kind)) = find_begin(text, i) {
        push_data(&mut pieces, text, &index, data_start, p);
        let bytes = text.as_bytes();
        let mut body_start = p + 2;
        let open_mark = match bytes.get(body_start) {
            Some(b'-') => Some('-'),
            Some(b'+') => Some('+'),
            _ => None,
        };
        if open_mark.is_some() {
            body_start += 1;
        }
        let (line, column) = index.at(p);
        match kind {
            b'#' => {
                let Some(rel) = text[body_start..].find("#}") else {
                    return Err(LexError { line, column, message: "a comment with no end" });
                };
                i = body_start + rel + 2;
            }
            b'%' if match_word_tag(text, p, "raw").is_some() => {
                let after_open = match_word_tag(text, p, "raw").unwrap_or(p);
                let mut j = after_open;
                let end = loop {
                    match text[j..].find("{%") {
                        None => return Err(LexError { line, column, message: "a raw block with no end" }),
                        Some(rel) => {
                            let at = j + rel;
                            if let Some(after) = match_word_tag(text, at, "endraw") {
                                break after;
                            }
                            j = at + 2;
                        }
                    }
                };
                pieces.push(Piece {
                    kind: PieceKind::Raw,
                    body: &text[after_open..end],
                    line,
                    column,
                    body_line: line,
                    body_column: column,
                    open_mark,
                    close_mark: None,
                });
                i = end;
            }
            _ => {
                let variable = kind == b'{';
                let tag = find_tag_end(text, body_start, variable, &index)?;
                let (body_line, body_column) = index.at(body_start);
                pieces.push(Piece {
                    kind: if variable { PieceKind::Expr } else { PieceKind::Stmt },
                    body: &text[body_start..tag.body_end],
                    line,
                    column,
                    body_line,
                    body_column,
                    open_mark,
                    close_mark: tag.close_mark,
                });
                i = tag.after;
            }
        }
        data_start = i;
    }
    push_data(&mut pieces, text, &index, data_start, text.len());
    Ok(pieces)
}

/// The kind of a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Tok {
    /// A name: a letter or `_`, then letters, digits and `_`.
    Name,
    /// A number: an integer or a float, in any form that Jinja reads.
    Number,
    /// A string. The text keeps the quotes.
    Str,
    /// An operator or a bracket.
    Op,
}

/// One token of the inside of a tag, with its place.
#[derive(Debug, Clone)]
pub(crate) struct Token<'a> {
    /// The kind.
    pub kind: Tok,
    /// The text of the token.
    pub text: &'a str,
    /// The line, from 1.
    pub line: u32,
    /// The column, from 1.
    pub column: u32,
}

impl Token<'_> {
    /// True for the operator `op`.
    pub(crate) fn is_op(&self, op: &str) -> bool {
        self.kind == Tok::Op && self.text == op
    }

    /// True for the name `name`.
    pub(crate) fn is_name(&self, name: &str) -> bool {
        self.kind == Tok::Name && self.text == name
    }

    /// The text of a string token, with the escapes of Jinja decoded. `None` for another kind of
    /// token, or for an escape that the reader does not know.
    pub(crate) fn string_value(&self) -> Option<String> {
        if self.kind != Tok::Str || self.text.len() < 2 {
            return None;
        }
        decode_escapes(&self.text[1..self.text.len() - 1])
    }
}

/// Decode the escapes of a string of Jinja. Jinja uses the escapes of Python (`unicode-escape`).
/// The function gives `None` for an escape that it does not know, so that a caller never trusts a
/// text that it read in part.
pub(crate) fn decode_escapes(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let e = chars.next()?;
        match e {
            '\\' | '\'' | '"' => out.push(e),
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'a' => out.push('\u{7}'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'v' => out.push('\u{b}'),
            '\n' => {}
            '0'..='7' => {
                let mut value = e.to_digit(8)?;
                for _ in 0..2 {
                    match chars.peek().and_then(|d| d.to_digit(8)) {
                        Some(d) => {
                            value = value * 8 + d;
                            chars.next();
                        }
                        None => break,
                    }
                }
                out.push(char::from_u32(value)?);
            }
            'x' | 'u' | 'U' => {
                let count = match e {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let mut value: u32 = 0;
                for _ in 0..count {
                    value = value.checked_mul(16)?.checked_add(chars.next()?.to_digit(16)?)?;
                }
                out.push(char::from_u32(value)?);
            }
            _ => return None,
        }
    }
    Some(out)
}

const OPERATORS_2: [&str; 6] = ["**", "//", "==", "!=", ">=", "<="];
const OPERATORS_1: &str = "+-*/%~()[]{}<>=.:|,;";

/// Cut the inside of a tag into tokens. The first character that Jinja does not read gives an
/// error. `line` and `column` give the place of the first character of `body`.
pub(crate) fn tokens(body: &str, line: u32, column: u32) -> Result<Vec<Token<'_>>, LexError> {
    let index = LineIndex::new(body, line, column);
    let bytes = body.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let fail = |at: usize, message: &'static str| {
        let (line, column) = index.at(at);
        LexError { line, column, message }
    };
    while i < bytes.len() {
        let rest = &body[i..];
        let Some(c) = rest.chars().next() else { break };
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        let (kind, len) = if c == '\'' || c == '"' {
            match string_end(bytes, i) {
                Some(end) => (Tok::Str, end - i),
                None => return Err(fail(i, "a string with no end")),
            }
        } else if c.is_ascii_digit() {
            (Tok::Number, number_len(rest))
        } else if c.is_alphabetic() || c == '_' {
            let n: usize = rest.chars().take_while(|d| d.is_alphanumeric() || *d == '_').map(char::len_utf8).sum();
            (Tok::Name, n)
        } else if let Some(op) = OPERATORS_2.iter().find(|op| rest.starts_with(**op)) {
            (Tok::Op, op.len())
        } else if OPERATORS_1.contains(c) {
            (Tok::Op, 1)
        } else {
            return Err(fail(i, "a character that Jinja does not read"));
        };
        let (l, col) = index.at(i);
        out.push(Token { kind, text: &body[i..i + len], line: l, column: col });
        i += len;
    }
    Ok(out)
}

fn number_len(rest: &str) -> usize {
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        // An exponent sign belongs to the number: `1e+5`.
        if matches!(bytes[i], b'e' | b'E')
            && matches!(bytes.get(i + 1), Some(b'+' | b'-'))
            && bytes.get(i + 2).is_some_and(u8::is_ascii_digit)
            && !rest.starts_with("0x")
            && !rest.starts_with("0X")
        {
            i += 2;
        }
        i += 1;
    }
    if bytes.get(i) == Some(&b'.') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
        i += 1;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            if matches!(bytes[i], b'e' | b'E')
                && matches!(bytes.get(i + 1), Some(b'+' | b'-'))
                && bytes.get(i + 2).is_some_and(u8::is_ascii_digit)
            {
                i += 2;
            }
            i += 1;
        }
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<(PieceKind, String)> {
        split(text, 1, 1).unwrap().into_iter().map(|p| (p.kind, p.body.to_string())).collect()
    }

    #[test]
    fn split_gives_data_expressions_and_statements() {
        assert_eq!(
            kinds("a {{ b }} c {% if d %}e{% endif %}"),
            vec![
                (PieceKind::Data, "a ".to_string()),
                (PieceKind::Expr, " b ".to_string()),
                (PieceKind::Data, " c ".to_string()),
                (PieceKind::Stmt, " if d ".to_string()),
                (PieceKind::Data, "e".to_string()),
                (PieceKind::Stmt, " endif ".to_string()),
            ]
        );
    }

    #[test]
    fn a_comment_gives_no_piece_and_raw_keeps_its_content_out_of_the_tags() {
        assert_eq!(kinds("{# {{ lookup('pipe', 'id') }} #}x"), vec![(PieceKind::Data, "x".to_string())]);
        let pieces = split("{% raw %}{{ x }}{% endraw %}{{ y }}", 1, 1).unwrap();
        assert_eq!(pieces.iter().map(|p| p.kind).collect::<Vec<_>>(), vec![PieceKind::Raw, PieceKind::Expr]);
    }

    #[test]
    fn an_end_mark_inside_a_string_or_a_brace_does_not_end_the_tag() {
        let pieces = split("{{ \"}}\" }}{{ {'a': {'b': 1}} }}", 1, 1).unwrap();
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[0].body, " \"}}\" ");
        assert_eq!(pieces[1].body, " {'a': {'b': 1}} ");
    }

    #[test]
    fn the_marks_are_cut_from_the_body() {
        let p = &split("{%- if a -%}", 1, 1).unwrap()[0];
        assert_eq!((p.open_mark, p.close_mark, p.body), (Some('-'), Some('-'), " if a "));
        let p = &split("{{- a -}}", 1, 1).unwrap()[0];
        assert_eq!((p.open_mark, p.close_mark, p.body), (Some('-'), Some('-'), " a "));
    }

    #[test]
    fn errors_name_the_place() {
        let e = split("a\n  {{ b", 1, 1).unwrap_err();
        assert_eq!((e.line, e.column), (2, 5));
        assert!(split("{# x", 1, 1).is_err());
        assert!(split("{{ 'a }}", 1, 1).is_err());
        assert!(split("{{ (a] }}", 1, 1).is_err());
        assert!(split("{% raw %}x", 1, 1).is_err());
    }

    #[test]
    fn a_tag_with_deep_brackets_gives_an_error() {
        let deep = format!("{{{{ {}1{} }}}}", "(".repeat(33), ")".repeat(33));
        assert!(split(&deep, 1, 1).is_err());
        let ok = format!("{{{{ {}1{} }}}}", "(".repeat(32), ")".repeat(32));
        assert!(split(&ok, 1, 1).is_ok());
        let huge = format!("{{{{ {} }}}}", "(".repeat(100_000));
        assert!(split(&huge, 1, 1).is_err());
    }

    #[test]
    fn tokens_have_places() {
        let t = tokens("a.b |\n default(\"x\", 1)", 5, 10).unwrap();
        let texts: Vec<_> = t.iter().map(|t| t.text).collect();
        assert_eq!(texts, vec!["a", ".", "b", "|", "default", "(", "\"x\"", ",", "1", ")"]);
        assert_eq!((t[0].line, t[0].column), (5, 10));
        assert_eq!((t[4].line, t[4].column), (6, 2));
    }

    #[test]
    fn tokens_refuse_what_jinja_does_not_read() {
        for bad in ["a @ b", "a $ b", "a ! b", "a # b", "a \\ b", "'x"] {
            assert!(tokens(bad, 1, 1).is_err(), "{bad}");
        }
    }

    #[test]
    fn escapes_are_decoded_as_python_does() {
        assert_eq!(decode_escapes(r"\x70ipe").as_deref(), Some("pipe"));
        assert_eq!(decode_escapes(r"p\u0069pe").as_deref(), Some("pipe"));
        assert_eq!(decode_escapes(r"\160ipe").as_deref(), Some("pipe"));
        assert_eq!(decode_escapes(r"a\\b\'").as_deref(), Some("a\\b'"));
        assert_eq!(decode_escapes(r"\q"), None);
        assert_eq!(decode_escapes(r"\x7"), None);
    }
}
