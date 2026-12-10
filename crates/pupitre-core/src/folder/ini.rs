// SPDX-License-Identifier: MIT OR Apache-2.0
//! The reader of an INI hosts file: `hosts` and `hosts.ini` (2.2, 2.3).
//!
//! It reads the forms of the `ini` plugin of ansible-core that part 2 needs, and it refuses each
//! other form (2.7). The accepted forms are:
//!
//! - blank lines and comment lines that start with `#` or `;`;
//! - the sections `[group]`, `[group:children]` and `[group:vars]`, with an optional comment
//!   after the `]`;
//! - before the first section, the section `ungrouped` is open;
//! - in a hosts section, a line `<host> <key>=<value> ...`. The host is one name of 2.1. A
//!   variable has a key and a value. The line is cut as `shlex` of Python cuts it, so quotes
//!   group a value and a `#` outside a quote starts a comment;
//! - in a children section, a line with one group name and an optional comment;
//! - in a vars section, a line `<key>=<value>`.
//!
//! The reader refuses a host range such as `web[01:10]`, a host with a port such as `web:22`, a
//! line that holds a name outside 2.1, a child group that no section declares, a section
//! `[group:vars]` for a group that no section declares, a loop of children, and each section type
//! other than `children` and `vars`. A value is typed as `ast.literal_eval` types it for these
//! forms: `None`, `True`, `False`, a decimal integer, a decimal float and a quoted text. Another
//! text is a string. The reader refuses a text that `ast.literal_eval` can read as another value:
//! a list, a map, a tuple, a text with a string prefix or with more than one quote, a number with
//! `_`, `0x`, `0o`, `0b` or `j`, a number that is too large, a list of literals with commas, the
//! call `set()`, and each of these forms with a comment or a space around it (2.7, 2.13). The author
//! writes the quoted form for such a text.

use crate::yaml::{Node, Value};

use super::builder::{Builder, Parsed};
use super::model::VarModel;
use super::refuse::Refusal;

/// Cut a line like `shlex.split(line, comments=True)` of Python in the POSIX mode. A token has its
/// text and the column of its first character, from 1, counted in characters.
fn shlex(line: &str, lineno: u32) -> Result<Vec<(String, u32)>, Refusal> {
    let mut tokens: Vec<(String, u32)> = Vec::new();
    let mut current = String::new();
    let mut start = 0u32;
    let mut in_token = false;
    let mut chars = line.chars().enumerate().peekable();
    while let Some((at, c)) = chars.next() {
        let column = u32::try_from(at + 1).unwrap_or(u32::MAX);
        match c {
            ' ' | '\t' | '\r' | '\n' => {
                if in_token {
                    tokens.push((std::mem::take(&mut current), start));
                    in_token = false;
                }
            }
            '#' => {
                // A comment: it ends the token that is open and the line.
                break;
            }
            '\\' => {
                let Some((_, next)) = chars.next() else {
                    return Err(Refusal::new(lineno, "A host line ends with a backslash."));
                };
                if !in_token {
                    in_token = true;
                    start = column;
                }
                current.push(next);
            }
            '\'' | '"' => {
                if !in_token {
                    in_token = true;
                    start = column;
                }
                let quote = c;
                loop {
                    let Some((_, next)) = chars.next() else {
                        return Err(Refusal::new(lineno, "A quote in a host line has no end."));
                    };
                    if next == quote {
                        break;
                    }
                    if quote == '"' && next == '\\' {
                        match chars.peek().copied() {
                            Some((_, escaped)) if escaped == '"' || escaped == '\\' => {
                                current.push(escaped);
                                chars.next();
                                continue;
                            }
                            Some(_) => {
                                current.push('\\');
                                continue;
                            }
                            None => return Err(Refusal::new(lineno, "A quote in a host line has no end.")),
                        }
                    }
                    current.push(next);
                }
            }
            _ => {
                if !in_token {
                    in_token = true;
                    start = column;
                }
                current.push(c);
            }
        }
    }
    if in_token {
        tokens.push((current, start));
    }
    Ok(tokens)
}

/// Read a decimal integer as Python reads it, or `None`. A sign is allowed. The text has no `_`.
fn parse_int(text: &str) -> Option<i128> {
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if digits.len() > 1 && digits.starts_with('0') && digits.bytes().any(|b| b != b'0') {
        // Python refuses a decimal integer with a zero at the start.
        return None;
    }
    text.parse::<i128>().ok()
}

/// Read a float literal as Python reads it, or `None`. A text with no point and no exponent is an
/// integer, not a float.
fn parse_float(text: &str) -> Option<f64> {
    let body = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(at) => (&body[..at], Some(&body[at + 1..])),
        None => (body, None),
    };
    let (whole, fraction) = match mantissa.find('.') {
        Some(at) => (&mantissa[..at], Some(&mantissa[at + 1..])),
        None => (mantissa, None),
    };
    if fraction.is_none() && exponent.is_none() {
        return None;
    }
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let part = |s: &str| s.is_empty() || digits(s);
    if !(digits(whole) || (whole.is_empty() && fraction.is_some_and(digits))) || !fraction.is_none_or(part) {
        return None;
    }
    if let Some(exp) = exponent {
        let exp = exp.strip_prefix(['+', '-']).unwrap_or(exp);
        if !digits(exp) {
            return None;
        }
    }
    let value: f64 = text.parse().ok()?;
    value.is_finite().then_some(value)
}

/// True when the text is one Python number token: an integer, a float or an imaginary number, with
/// `_` between digits, or with a radix prefix. The test is wide: it can say yes for a text that
/// Python refuses, for example `1__0`. It says no for a decimal integer with a zero at the start
/// and no other mark (`0644`): Python refuses it, so it is a text.
fn is_number_token(body: &str) -> bool {
    let radix = |digits: &str, valid: fn(char) -> bool| {
        !digits.is_empty() && digits.chars().all(|c| c == '_' || valid(c)) && digits.chars().any(|c| c != '_')
    };
    match body.get(..2) {
        Some("0x" | "0X") => return radix(&body[2..], |c| c.is_ascii_hexdigit()),
        Some("0o" | "0O") => return radix(&body[2..], |c| ('0'..='7').contains(&c)),
        Some("0b" | "0B") => return radix(&body[2..], |c| c == '0' || c == '1'),
        _ => {}
    }
    if body.bytes().all(|b| b.is_ascii_digit()) && body.len() > 1 && body.starts_with('0') {
        return body.bytes().all(|b| b == b'0');
    }
    let rest = body.strip_suffix(['j', 'J']).unwrap_or(body);
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit() || c == '_');
    let (mantissa, exponent) = match rest.find(['e', 'E']) {
        Some(at) => (&rest[..at], Some(&rest[at + 1..])),
        None => (rest, None),
    };
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (mantissa, None),
    };
    if !digits(whole) || !fraction.is_none_or(digits) {
        return false;
    }
    if !whole.chars().chain(fraction.unwrap_or("").chars()).any(|c| c.is_ascii_digit()) {
        return false;
    }
    match exponent {
        None => true,
        Some(exp) => {
            let exp = exp.strip_prefix(['+', '-']).unwrap_or(exp);
            !exp.is_empty() && digits(exp) && exp.starts_with(|c: char| c.is_ascii_digit())
        }
    }
}

/// True when the text is a number with an optional sign and spacing after it.
fn is_signed_number(text: &str) -> bool {
    let body = text.strip_prefix(['-', '+']).map_or(text, |rest| rest.trim_start_matches([' ', '\t']));
    is_number_token(body)
}

/// True when the text is a number, or a sum or a difference with an imaginary number (`1+2j`).
fn is_numeric_literal(text: &str) -> bool {
    if is_signed_number(text) {
        return true;
    }
    text.char_indices().filter(|(at, c)| *at > 0 && matches!(c, '+' | '-')).any(|(at, _)| {
        let right = text[at + 1..].trim_matches([' ', '\t']);
        is_signed_number(text[..at].trim_matches([' ', '\t'])) && right.ends_with(['j', 'J']) && is_number_token(right)
    })
}

/// True when the text is a number in brackets after a sign (`-(5)`), or a number, a sign and an
/// imaginary number in brackets (`1+(2j)`). `literal_eval` drops the brackets and reads a number, so the
/// reader refuses the text, as it refuses `1+2j`. A text that starts with `(` is refused before.
fn is_bracketed_number(text: &str) -> bool {
    let blank = [' ', '\t'];
    let after_sign = text.strip_prefix(['-', '+']).unwrap_or(text).trim_start_matches(blank);
    if after_sign.starts_with('(') {
        return true;
    }
    text.char_indices().filter(|(at, c)| *at > 0 && matches!(c, '+' | '-')).any(|(at, _)| {
        text[at + 1..].trim_start_matches(blank).starts_with('(') && is_signed_number(text[..at].trim_matches(blank))
    })
}

/// True when the text starts with a string prefix of Python and a quote, for example `u'a'`.
fn has_string_prefix(text: &str) -> bool {
    const PREFIXES: [&str; 11] = ["u", "r", "b", "f", "t", "br", "rb", "fr", "rf", "tr", "rt"];
    [1usize, 2].into_iter().any(|n| {
        text.get(..n).is_some_and(|prefix| PREFIXES.contains(&prefix.to_ascii_lowercase().as_str()))
            && text[n..].starts_with(['\'', '"'])
    })
}

/// How `ast.literal_eval` reads the text of a value.
enum Literal {
    /// A string: `literal_eval` refuses the text, and Ansible keeps it as it is.
    Text,
    /// A value that the reader models.
    Typed(Value),
    /// A value of another type, or a form that the reader does not model.
    Other,
}

/// A text between two quotes of one kind, with no backslash and no quote of that kind inside.
fn simple_quoted(text: &str) -> Option<&str> {
    let quote = text.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let body = text.get(1..text.len().checked_sub(1)?)?;
    (text.len() >= 2 && text.ends_with(quote) && !body.contains([quote, '\\', '\n'])).then_some(body)
}

/// True when the text is the call `set()`, which `literal_eval` reads as an empty set.
fn is_empty_set_call(text: &str) -> bool {
    text.strip_prefix("set")
        .and_then(|rest| rest.trim_start_matches([' ', '\t']).strip_prefix('('))
        .and_then(|rest| rest.trim_matches([' ', '\t']).strip_suffix(')'))
        .is_some_and(|inside| inside.trim().is_empty())
}

/// Classify a text with no space around it and no comment.
fn classify_literal(text: &str) -> Literal {
    match text {
        "None" => return Literal::Typed(Value::Null),
        "True" => return Literal::Typed(Value::Bool(true)),
        "False" => return Literal::Typed(Value::Bool(false)),
        // `literal_eval` reads the ellipsis, and Ansible turns it back into this text.
        "..." => return Literal::Typed(Value::Str("...".to_string())),
        _ => {}
    }
    if let Some(body) = simple_quoted(text) {
        return Literal::Typed(Value::Str(body.to_string()));
    }
    if text.starts_with(['\'', '"', '[', '{', '(']) || has_string_prefix(text) || is_empty_set_call(text) {
        return Literal::Other;
    }
    if is_bracketed_number(text) {
        return Literal::Other;
    }
    if let Some(int) = parse_int(text) {
        return Literal::Typed(Value::Int(int));
    }
    if let Some(float) = parse_float(text) {
        return Literal::Typed(Value::Float(float));
    }
    if is_numeric_literal(text) || is_tuple_without_brackets(text) { Literal::Other } else { Literal::Text }
}

/// True when the text is a tuple with no brackets, for example `1,2` or `'a',`. A list of items with a
/// comma is a tuple for `literal_eval` when each item is a literal. One item that is not a literal makes
/// the whole text a string.
fn is_tuple_without_brackets(text: &str) -> bool {
    if !text.contains(',') {
        return false;
    }
    let mut items: Vec<&str> = text.split(',').map(|item| item.trim_matches([' ', '\t'])).collect();
    // A comma at the end is valid, as in `1,`.
    if items.len() > 1 && items.last().is_some_and(|last| last.is_empty()) {
        items.pop();
    }
    items.iter().all(|item| !item.is_empty() && !matches!(classify_literal(item), Literal::Text))
}

/// Type the value of a variable as `ast.literal_eval` types it, for the forms that the reader
/// knows. Another text is a string with its text. A text that `literal_eval` reads as another
/// value gives a refusal, so that the reader and Ansible never read two types (2.13).
pub(crate) fn parse_value(text: &str, line: u32, column: u32) -> Result<Node, Refusal> {
    // `literal_eval` ignores the spaces around a value, and a comment after it.
    let core = text.trim_matches([' ', '\t']);
    let literal = match classify_literal(core) {
        Literal::Text => match core.find('#') {
            Some(at) => match classify_literal(core[..at].trim_end_matches([' ', '\t'])) {
                Literal::Text => Literal::Text,
                _ => Literal::Other,
            },
            None => Literal::Text,
        },
        other => other,
    };
    let value = match literal {
        Literal::Text => Value::Str(text.to_string()),
        Literal::Typed(value) if core.len() == text.len() => value,
        Literal::Typed(_) | Literal::Other => {
            return Err(Refusal::new(
                line,
                "A value has a form that Python reads as a value of another type. Write it as a quoted text.",
            ));
        }
    };
    Ok(Node { line, column, unsafe_tag: false, value })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Hosts,
    Children,
    Vars,
}

/// A section header, or `None` when the line is not one.
fn header(line: &str, lineno: u32) -> Result<Option<(String, State)>, Refusal> {
    if !line.starts_with('[') {
        return Ok(None);
    }
    let Some(end) = line.find(']') else {
        return Err(Refusal::new(lineno, "A section header has no ]."));
    };
    let rest = line[end + 1..].trim_start();
    if !(rest.is_empty() || rest.starts_with('#')) {
        // The text after the header is not a comment: Ansible reads the line as a host line, and
        // a host name that starts with `[` is outside 2.1.
        return Err(Refusal::new(lineno, "A section header has text after the ]."));
    }
    let inner = &line[1..end];
    if inner.is_empty() || inner.contains(char::is_whitespace) || inner.contains('[') {
        return Err(Refusal::new(lineno, "A section header has a space or a character that is not valid."));
    }
    let (name, state) = match inner.split_once(':') {
        None => (inner, State::Hosts),
        Some((name, tag)) => {
            let state = match tag {
                "children" => State::Children,
                "vars" => State::Vars,
                "hosts" => State::Hosts,
                _ => return Err(Refusal::new(lineno, "A section type is not children or vars.")),
            };
            (name, state)
        }
    };
    if name.is_empty() || name.contains(':') {
        return Err(Refusal::new(lineno, "A section header has a group name that is not valid."));
    }
    Ok(Some((name.to_string(), state)))
}

/// Read an INI hosts file (2.2).
pub(crate) fn parse(text: &str) -> Result<Parsed, Refusal> {
    let mut builder = Builder::new();
    let mut group = 1usize; // `ungrouped`
    let mut state = State::Hosts;
    // The groups that a `[g:vars]` section or a children line named before a declaration, with the
    // line of the first mention and the kind of the mention.
    let mut pending: Vec<(usize, u32, State)> = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let lineno = u32::try_from(index + 1).unwrap_or(u32::MAX);
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some((name, new_state)) = header(line, lineno)? {
            group = builder.group(&name, lineno)?;
            state = new_state;
            if matches!(name.as_str(), "all" | "ungrouped") {
                builder.name_builtin(group, lineno);
            }
            if state == State::Vars {
                if !builder.is_declared(group) {
                    pending.push((group, lineno, State::Vars));
                }
            } else {
                builder.declare(group, lineno);
            }
            continue;
        }
        let column = u32::try_from(raw.chars().take_while(|c| c.is_whitespace()).count() + 1).unwrap_or(u32::MAX);
        match state {
            State::Hosts => {
                let tokens = shlex(line, lineno)?;
                let Some((name, _)) = tokens.first() else {
                    return Err(Refusal::new(lineno, "A host line has no host name."));
                };
                if name.contains(['[', ']', ':']) {
                    return Err(Refusal::new(
                        lineno,
                        "A host range, a port or an address with a colon is not valid. Use one host name of 2.1.",
                    ));
                }
                let host = builder.host(name, lineno)?;
                builder.add_host_to_group(host, group);
                for (token, token_column) in &tokens[1..] {
                    let Some((key, value)) = token.split_once('=') else {
                        return Err(Refusal::new(lineno, "A host variable has no =."));
                    };
                    if key.is_empty() {
                        return Err(Refusal::new(lineno, "A host variable has no name."));
                    }
                    let offset = u32::try_from(raw.chars().take_while(|c| c.is_whitespace()).count()).unwrap_or(0);
                    let node = parse_value(value, lineno, token_column + offset)?;
                    builder.set_host_var(host, VarModel { name: key.to_string(), line: lineno, value: node });
                }
            }
            State::Children => {
                let (name, rest) = match line.split_once(char::is_whitespace) {
                    Some((name, rest)) => (name, rest.trim_start()),
                    None => (line, ""),
                };
                if !(rest.is_empty() || rest.starts_with('#')) || name.contains([':', ']']) {
                    return Err(Refusal::new(lineno, "A children line has more than one group name."));
                }
                let child = builder.group(name, lineno)?;
                if !builder.is_declared(child) {
                    pending.push((child, lineno, State::Children));
                }
                builder.add_child(group, child, lineno)?;
            }
            State::Vars => {
                let Some((key, value)) = line.split_once('=') else {
                    return Err(Refusal::new(lineno, "A group variable has no =."));
                };
                let (key, value) = (key.trim(), value.trim());
                if key.is_empty() {
                    return Err(Refusal::new(lineno, "A group variable has no name."));
                }
                let node = parse_value(value, lineno, column)?;
                builder.set_group_var(group, VarModel { name: key.to_string(), line: lineno, value: node });
            }
        }
    }
    for (child, lineno, kind) in pending {
        if !builder.is_declared(child) {
            let title = if kind == State::Vars {
                "A section [group:vars] names a group that no section declares."
            } else {
                "A children section names a group that no section declares."
            };
            return Err(Refusal::new(lineno, title));
        }
    }
    Ok(builder.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names<T: std::fmt::Display>(items: &[T]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn p2_2_shlex_cuts_a_host_line_as_python_does() {
        let cut = |s: &str| shlex(s, 1).unwrap().into_iter().map(|(t, _)| t).collect::<Vec<_>>();
        assert_eq!(cut("web-01 a=1 b=\"x y\" c='p q'"), ["web-01", "a=1", "b=x y", "c=p q"]);
        assert_eq!(cut("web-01 a=1 # note"), ["web-01", "a=1"]);
        assert_eq!(cut("web-01 a=p#q"), ["web-01", "a=p"]);
        assert_eq!(cut("web-01 a=\"p#q\""), ["web-01", "a=p#q"]);
        assert_eq!(cut(r"web-01 a=x\ y"), ["web-01", "a=x y"]);
        assert_eq!(cut(r#"web-01 a="x\"y""#), ["web-01", "a=x\"y"]);
        assert_eq!(cut(r#"web-01 a="x\ny""#), ["web-01", r"a=x\ny"]);
        assert!(shlex("web-01 a=\"x", 3).is_err());
        assert!(shlex("web-01 a=x\\", 3).is_err());
        assert_eq!(shlex("  web-01   a=1", 1).unwrap()[1], ("a=1".to_string(), 12));
    }

    #[test]
    fn p2_13_a_number_in_brackets_after_a_sign_is_refused() {
        // `literal_eval` reads each of these as a number or a complex number.
        for text in ["-(5)", "+(5)", "- (5)", "-((1.5))", "-(0x10)", "1+(2j)", "1 + ( 2j )", "-(1)+(2j)", "1e3-(2j)"] {
            assert!(parse_value(text, 1, 1).is_err(), "{text}");
        }
        // A text that `literal_eval` refuses stays a string.
        let value = |s: &str| parse_value(s, 1, 1).unwrap().value;
        for text in ["--(5)", "a-(b)", "web-(1)", "a+(2j)"] {
            assert_eq!(value(text), Value::Str(text.into()), "{text}");
        }
    }

    #[test]
    fn p2_2_a_value_has_the_type_that_literal_eval_gives() {
        let value = |s: &str| parse_value(s, 1, 1).unwrap().value;
        assert_eq!(value("22"), Value::Int(22));
        assert_eq!(value("-5"), Value::Int(-5));
        assert_eq!(value("+5"), Value::Int(5));
        assert_eq!(value("0"), Value::Int(0));
        assert_eq!(value("00"), Value::Int(0));
        // Python refuses a decimal integer with a zero at the start: the value is a text.
        assert_eq!(value("007"), Value::Str("007".into()));
        assert_eq!(value("0644"), Value::Str("0644".into()));
        assert_eq!(value("1.5"), Value::Float(1.5));
        assert_eq!(value("1e3"), Value::Float(1000.0));
        assert_eq!(value(".5"), Value::Float(0.5));
        assert_eq!(value("1."), Value::Float(1.0));
        assert_eq!(value("True"), Value::Bool(true));
        assert_eq!(value("False"), Value::Bool(false));
        assert_eq!(value("None"), Value::Null);
        assert_eq!(value("true"), Value::Str("true".into()));
        assert_eq!(value("'a b'"), Value::Str("a b".into()));
        assert_eq!(value("\"22\""), Value::Str("22".into()));
        assert_eq!(value("\"it's\""), Value::Str("it's".into()));
        assert_eq!(value("''"), Value::Str(String::new()));
        assert_eq!(value("a b"), Value::Str("a b".into()));
        assert_eq!(value(""), Value::Str(String::new()));
        assert_eq!(value("1.2.3"), Value::Str("1.2.3".into()));
        assert_eq!(value("10.0.0.1"), Value::Str("10.0.0.1".into()));
        assert_eq!(value("e5"), Value::Str("e5".into()));
        assert_eq!(value("1+2"), Value::Str("1+2".into()));
        assert_eq!(value("--5"), Value::Str("--5".into()));
        assert_eq!(value("-inf"), Value::Str("-inf".into()));
        assert_eq!(value("10mb"), Value::Str("10mb".into()));
        assert_eq!(value("it's"), Value::Str("it's".into()));
        assert_eq!(value("..."), Value::Str("...".into()));
        assert_eq!(value("a#b"), Value::Str("a#b".into()));
        assert_eq!(value("x # note"), Value::Str("x # note".into()));
    }

    #[test]
    fn p2_13_a_value_that_literal_eval_reads_as_another_value_is_refused() {
        // Python reads another type or another text for each of these forms (the reader refuses it).
        let refused = [
            "[1, 2]",
            "[]",
            "{'k': 'v'}",
            "(1, 2)",
            "u'admin'",
            "U\"admin\"",
            "b'x'",
            "r'x'",
            "f'x'",
            "br'x'",
            "'a' 'b'",
            "'''a'''",
            "'a\\nb'",
            "'a",
            "1_0.5",
            "1_000",
            "0x_1f",
            "0x1F",
            "0X1f",
            "0o17",
            "0b101",
            "5j",
            "1.5J",
            "1+2j",
            "1 - 2j",
            "- 5",
            "99999999999999999999999999999999999999999",
            "1e999",
            "22 # ssh",
            "None # none",
            "'a' # b",
            "0x10#c",
        ];
        for text in refused {
            let error = parse_value(text, 3, 1).err().unwrap_or_else(|| panic!("the reader accepts {text:?}"));
            assert_eq!(error.line, 3, "{text:?}");
        }
        // A space around a typed value changes nothing for Python: the reader refuses the form.
        assert!(parse_value(" 5", 1, 1).is_err());
        assert!(parse_value("5\t", 1, 1).is_err());
        assert!(parse_value("' a'", 1, 1).is_ok());
    }

    #[test]
    fn p2_2_the_implicit_group_ungrouped_is_open_before_the_first_section() {
        let parsed = parse("solo\n\n[web]\nweb-01 ansible_port=2222 x=\"a b\" n=5\nweb-02\n").unwrap();
        assert_eq!(
            names(&parsed.hosts.iter().map(|h| h.name.clone()).collect::<Vec<_>>()),
            ["solo", "web-01", "web-02"]
        );
        assert_eq!(names(&parsed.hosts[0].groups), ["ungrouped"]);
        assert_eq!(names(&parsed.hosts[1].groups), ["web"]);
        let web01 = &parsed.hosts[1];
        assert_eq!(web01.line, 4);
        assert_eq!(web01.vars.len(), 3);
        assert_eq!(web01.vars[0].name, "ansible_port");
        assert_eq!(web01.vars[0].value.value, Value::Int(2222));
        assert_eq!(web01.vars[1].value.value, Value::Str("a b".into()));
        let groups: Vec<String> = parsed.groups.iter().map(|g| g.name.to_string()).collect();
        assert_eq!(groups, ["all", "ungrouped", "web"]);
        assert_eq!(parsed.groups[2].line, 3);
        assert_eq!(parsed.groups[1].line, 0);
        assert_eq!(names(&parsed.groups[0].children), ["ungrouped", "web"]);
    }

    #[test]
    fn p2_2_children_and_vars_sections() {
        let text = "[db:children]\nprimary # the first\nreplica\n\n[primary]\ndb-01\n[replica]\ndb-02\n[db:vars]\nk = v\nport=5432\n";
        let parsed = parse(text).unwrap();
        let db = parsed.groups.iter().find(|g| g.name.as_str() == "db").unwrap();
        assert_eq!(names(&db.children), ["primary", "replica"]);
        assert_eq!(db.vars.len(), 2);
        assert_eq!(db.vars[1].value.value, Value::Int(5432));
        assert_eq!(db.line, 1);
        // `primary` and `replica` have a parent, so only `db` and `ungrouped` are children of `all`.
        assert_eq!(names(&parsed.groups[0].children), ["ungrouped", "db"]);
    }

    #[test]
    fn p2_2_a_host_in_all_only_is_in_ungrouped() {
        let parsed = parse("[all]\nonly-all\n[g]\nin-g\n").unwrap();
        assert_eq!(names(&parsed.hosts[0].groups), ["ungrouped"]);
        assert_eq!(names(&parsed.hosts[1].groups), ["g"]);
        assert_eq!(names(&parsed.groups[0].hosts), ["only-all", "in-g"]);
        assert_eq!(names(&parsed.groups[1].hosts), ["only-all"]);
    }

    #[test]
    fn p2_2_a_host_and_a_group_that_the_file_names_twice_are_merged() {
        let parsed = parse("[a]\nh1 x=1\n[b]\nh1 x=2 y=3\n[a]\nh2\n").unwrap();
        assert_eq!(parsed.hosts.len(), 2);
        assert_eq!(names(&parsed.hosts[0].groups), ["a", "b"]);
        assert_eq!(parsed.hosts[0].vars[0].value.value, Value::Int(2));
        assert_eq!(parsed.hosts[0].vars[0].line, 4);
        assert_eq!(parsed.hosts[0].line, 2);
        let a = parsed.groups.iter().find(|g| g.name.as_str() == "a").unwrap();
        assert_eq!(names(&a.hosts), ["h1", "h2"]);
        assert_eq!(a.line, 1);
    }

    #[test]
    fn p2_7_each_form_that_the_reader_does_not_accept_gives_a_line() {
        let cases: [(&str, u32); 19] = [
            // A value that Python reads as another type (2.13).
            ("[web]\nweb-01 a=[1,2]\n", 2),
            ("[web]\nweb-01 a=\"u'x'\"\n", 2),
            ("[web]\nweb-01 a=0x10\n", 2),
            ("[web:vars]\nk = {'a': 1}\n", 2),
            ("[web:vars]\nk = 1_000\n", 2),
            ("[web]\nweb[01:03]\n", 2),
            ("[web]\nweb-01:22\n", 2),
            ("[web]\nweb-01 key\n", 2),
            ("[web]\nweb-01 =v\n", 2),
            ("[web:bad]\nweb-01\n", 1),
            ("[web\nweb-01\n", 1),
            ("[web] junk\n", 1),
            ("[we b]\n", 1),
            ("[web:children]\nnobody\n", 2),
            ("[ghost:vars]\nk=v\n", 1),
            ("[a:children]\nb\n[b:children]\na\n", 4),
            ("[a:children]\na\n", 2),
            ("[web]\n_bad\n", 2),
            ("[web:vars]\nnoequal\n", 2),
        ];
        for (text, line) in cases {
            let error = parse(text).unwrap_err_or_else(text);
            assert_eq!(error.line, line, "{text:?}: {}", error.title);
        }
    }

    trait UnwrapErr {
        fn unwrap_err_or_else(self, text: &str) -> Refusal;
    }

    impl UnwrapErr for Result<Parsed, Refusal> {
        fn unwrap_err_or_else(self, text: &str) -> Refusal {
            match self {
                Err(error) => error,
                Ok(_) => panic!("the reader accepts {text:?}"),
            }
        }
    }

    #[test]
    fn p2_2_a_group_that_is_declared_after_its_use_is_valid() {
        assert!(parse("[a:children]\nb\n[b]\nh\n").is_ok());
        assert!(parse("[a:vars]\nk=v\n[a]\nh\n").is_ok());
        assert!(parse("[all:vars]\nk=v\n").is_ok());
        assert!(parse("[ungrouped:vars]\nk=v\n").is_ok());
    }
}
