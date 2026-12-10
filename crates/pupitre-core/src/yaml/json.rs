// SPDX-License-Identifier: MIT OR Apache-2.0
//! The JSON path of the reader.
//!
//! `from_yaml` of ansible-core calls `json.loads` first, and reads the text as YAML only when the
//! call fails. So a text that Python reads as JSON has the tree of JSON for Ansible, also when a
//! YAML parser would read another tree. An example is `1e3`: a float in JSON and a string in
//! YAML 1.1. The reader follows the same order. This file holds the grammar of the Python
//! decoder, which is wider than the one of 2.5: it accepts NaN, Infinity, big integers and a
//! repeated name. The reader accepts the grammar, then it refuses each value that it cannot hold
//! with the strictness of 2.5. The code has no recursion.
//!
//! A JSON object whose name is `__ansible_unsafe`, `__ansible_vault` or `__ansible_type` is
//! another case: the decoder of Ansible turns it into a special value. The reader refuses each
//! name that starts with `__ansible_`.

use super::build::Builder;
use super::{Node, Reason, Value, YamlError};

/// The result of the JSON path.
pub(super) enum Outcome {
    /// The text is valid JSON for Python, and the reader holds its tree.
    Tree(Node),
    /// The text is valid JSON for Python, and the reader refuses it.
    Refused(YamlError),
    /// Python cannot read the text as JSON: Ansible reads it as YAML.
    NotJson,
}

struct Scan<'a> {
    text: &'a str,
    b: &'a [u8],
    i: usize,
    line: u32,
    line_start: usize,
    /// The bytes of the current line minus its characters, for the column.
    extra: usize,
}

enum Pos {
    /// The text is not JSON.
    Invalid,
}

type Res<T> = Result<T, Pos>;

impl<'a> Scan<'a> {
    fn column(&self) -> u32 {
        u32::try_from(self.i - self.line_start - self.extra + 1).unwrap_or(u32::MAX)
    }

    fn skip_ws(&mut self) {
        while let Some(&c) = self.b.get(self.i) {
            match c {
                b' ' | b'\t' | b'\r' => self.i += 1,
                b'\n' => {
                    self.i += 1;
                    self.line = self.line.saturating_add(1);
                    self.line_start = self.i;
                    self.extra = 0;
                }
                _ => break,
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn starts_with(&self, word: &str) -> bool {
        self.b[self.i..].starts_with(word.as_bytes())
    }

    /// A string. `self.i` is on the opening quote. The second value is the first problem that the
    /// reader refuses in the decoded text (a character, a lone surrogate).
    fn string(&mut self) -> Res<(String, Option<&'static str>)> {
        self.i += 1;
        let mut out = String::new();
        let mut refusal: Option<&'static str> = None;
        loop {
            let c = *self.b.get(self.i).ok_or(Pos::Invalid)?;
            match c {
                b'"' => {
                    self.i += 1;
                    return Ok((out, refusal));
                }
                b'\\' => {
                    let e = *self.b.get(self.i + 1).ok_or(Pos::Invalid)?;
                    self.i += 2;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let first = self.hex4()?;
                            let code = if (0xD800..0xDC00).contains(&first)
                                && self.b.get(self.i) == Some(&b'\\')
                                && self.b.get(self.i + 1) == Some(&b'u')
                            {
                                let save = self.i;
                                self.i += 2;
                                match self.hex4() {
                                    Ok(second) if (0xDC00..0xE000).contains(&second) => {
                                        0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
                                    }
                                    _ => {
                                        // Python keeps the first escape alone, then reads the next one.
                                        self.i = save;
                                        first
                                    }
                                }
                            } else {
                                first
                            };
                            match char::from_u32(code) {
                                Some(ch) => ch,
                                None => {
                                    refusal.get_or_insert("a string has a lone surrogate");
                                    continue;
                                }
                            }
                        }
                        _ => return Err(Pos::Invalid),
                    };
                    if crate::yaml::text::reason_of(ch).is_some() {
                        refusal.get_or_insert("a string has a character that 2.4 refuses");
                    }
                    out.push(ch);
                }
                0..=0x1F => return Err(Pos::Invalid),
                0x20..=0x7F => {
                    out.push(char::from(c));
                    self.i += 1;
                }
                _ => {
                    let ch = self.text[self.i..].chars().next().ok_or(Pos::Invalid)?;
                    if crate::yaml::text::reason_of(ch).is_some() {
                        refusal.get_or_insert("a string has a character that 2.4 refuses");
                    }
                    out.push(ch);
                    self.i += ch.len_utf8();
                    self.extra += ch.len_utf8() - 1;
                }
            }
        }
    }

    fn hex4(&mut self) -> Res<u32> {
        let digits = self.b.get(self.i..self.i + 4).ok_or(Pos::Invalid)?;
        let mut v = 0u32;
        for d in digits {
            v = v * 16 + char::from(*d).to_digit(16).ok_or(Pos::Invalid)?;
        }
        self.i += 4;
        Ok(v)
    }

    /// A number: the Python grammar `-?(0|[1-9]\d*)(\.\d+)?([eE][-+]?\d+)?`. The result is the
    /// value, or the reason of a refusal.
    fn number(&mut self) -> Res<Result<Value, &'static str>> {
        let start = self.i;
        let mut j = self.i;
        if self.b.get(j) == Some(&b'-') {
            j += 1;
        }
        match self.b.get(j) {
            Some(b'0') => j += 1,
            Some(b'1'..=b'9') => {
                while self.b.get(j).is_some_and(u8::is_ascii_digit) {
                    j += 1;
                }
            }
            _ => return Err(Pos::Invalid),
        }
        let mut float = false;
        if self.b.get(j) == Some(&b'.') && self.b.get(j + 1).is_some_and(u8::is_ascii_digit) {
            j += 1;
            while self.b.get(j).is_some_and(u8::is_ascii_digit) {
                j += 1;
            }
            float = true;
        }
        if matches!(self.b.get(j), Some(b'e' | b'E')) {
            let mut k = j + 1;
            if matches!(self.b.get(k), Some(b'+' | b'-')) {
                k += 1;
            }
            if self.b.get(k).is_some_and(u8::is_ascii_digit) {
                while self.b.get(k).is_some_and(u8::is_ascii_digit) {
                    k += 1;
                }
                j = k;
                float = true;
            }
        }
        let text = &self.text[start..j];
        self.i = j;
        if float {
            return Ok(match text.parse::<f64>() {
                Ok(f) => Ok(Value::Float(f)),
                Err(_) => Err("a number that the reader cannot hold"),
            });
        }
        Ok(match text.parse::<i128>() {
            Ok(n) => Ok(Value::Int(n)),
            Err(_) => Err("an integer that has more than 127 bits"),
        })
    }
}

fn node(line: u32, column: u32, value: Value) -> Node {
    Node { line, column, unsafe_tag: false, value }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Expect {
    Value,
    Key,
}

pub(super) fn read(text: &str, max_depth: usize) -> Outcome {
    // A quick look at the first byte keeps the cost of the YAML texts that are not JSON at zero.
    let first = text.bytes().find(|c| !matches!(c, b' ' | b'\t' | b'\r' | b'\n'));
    if !matches!(first, Some(b'{' | b'[' | b'"' | b'-' | b'0'..=b'9' | b't' | b'f' | b'n' | b'N' | b'I')) {
        return Outcome::NotJson;
    }
    let mut s = Scan { text, b: text.as_bytes(), i: 0, line: 1, line_start: 0, extra: 0 };
    let mut tree = Builder::new(max_depth);
    // The first policy refusal. The grammar decides first: a refusal counts only for a text that
    // Python reads as JSON. After a refusal the reader checks the grammar only.
    let mut refusal: Option<YamlError> = None;
    // The open collections: true for an object.
    let mut kinds: Vec<bool> = Vec::new();
    let mut expect = Expect::Value;
    s.skip_ws();

    macro_rules! build {
        ($e:expr) => {
            if refusal.is_none() {
                if let Err(err) = $e {
                    refusal = Some(err);
                }
            }
        };
    }
    macro_rules! refuse {
        ($line:expr, $column:expr, $reason:expr, $message:expr) => {
            if refusal.is_none() {
                refusal = Some(YamlError::new($line, $column, $reason, $message));
            }
        };
    }

    loop {
        let (line, column) = (s.line, s.column());
        if expect == Expect::Key {
            if s.peek() != Some(b'"') {
                return Outcome::NotJson;
            }
            let Ok((name, problem)) = s.string() else { return Outcome::NotJson };
            if let Some(p) = problem {
                refuse!(line, column, Reason::Scalar, p);
            }
            if name.starts_with("__ansible_") {
                refuse!(
                    line,
                    column,
                    Reason::Json,
                    "a JSON name that starts with __ansible_ is special for ansible-core"
                );
            }
            // Ansible does not trust the names of a JSON object for templates, only the values.
            let mut key = node(line, column, Value::Str(name));
            key.unsafe_tag = true;
            build!(tree.scalar(key));
            s.skip_ws();
            if s.peek() != Some(b':') {
                return Outcome::NotJson;
            }
            s.i += 1;
            s.skip_ws();
            expect = Expect::Value;
            continue;
        }
        let mut finished: Option<Node> = None;
        match s.peek() {
            Some(open @ (b'[' | b'{')) => {
                let object = open == b'{';
                if kinds.len() >= max_depth {
                    return Outcome::Refused(YamlError::new(
                        line,
                        column,
                        Reason::Depth,
                        format!("the depth is above limits.max_yaml_depth ({max_depth})"),
                    ));
                }
                s.i += 1;
                kinds.push(object);
                if object {
                    build!(tree.open_map(line, column));
                } else {
                    build!(tree.open_seq(line, column));
                }
                s.skip_ws();
                if s.peek() == Some(if object { b'}' } else { b']' }) {
                    s.i += 1;
                    kinds.pop();
                    build!(tree.close());
                } else {
                    expect = if object { Expect::Key } else { Expect::Value };
                    continue;
                }
            }
            Some(b'"') => {
                let Ok((value, problem)) = s.string() else { return Outcome::NotJson };
                if let Some(p) = problem {
                    refuse!(line, column, Reason::Scalar, p);
                }
                finished = Some(node(line, column, Value::Str(value)));
            }
            Some(b't') if s.starts_with("true") => {
                s.i += 4;
                finished = Some(node(line, column, Value::Bool(true)));
            }
            Some(b'f') if s.starts_with("false") => {
                s.i += 5;
                finished = Some(node(line, column, Value::Bool(false)));
            }
            Some(b'n') if s.starts_with("null") => {
                s.i += 4;
                finished = Some(node(line, column, Value::Null));
            }
            Some(b'N') if s.starts_with("NaN") => {
                s.i += 3;
                refuse!(line, column, Reason::Json, "NaN is not valid in a JSON text");
                finished = Some(node(line, column, Value::Null));
            }
            Some(b'I') if s.starts_with("Infinity") => {
                s.i += 8;
                refuse!(line, column, Reason::Json, "Infinity is not valid in a JSON text");
                finished = Some(node(line, column, Value::Null));
            }
            Some(b'-') if s.starts_with("-Infinity") => {
                s.i += 9;
                refuse!(line, column, Reason::Json, "-Infinity is not valid in a JSON text");
                finished = Some(node(line, column, Value::Null));
            }
            Some(b'-' | b'0'..=b'9') => {
                let Ok(number) = s.number() else { return Outcome::NotJson };
                match number {
                    Ok(value) => finished = Some(node(line, column, value)),
                    Err(why) => {
                        refuse!(line, column, Reason::Scalar, why);
                        finished = Some(node(line, column, Value::Null));
                    }
                }
            }
            _ => return Outcome::NotJson,
        }
        if let Some(n) = finished.take() {
            build!(tree.scalar(n));
        }
        // Read what follows a finished value: a comma, the end of the collection, or the end of
        // the text.
        loop {
            s.skip_ws();
            let Some(&in_object) = kinds.last() else {
                if s.i != s.b.len() {
                    return Outcome::NotJson;
                }
                return match (refusal, tree.finish()) {
                    (Some(e), _) => Outcome::Refused(e),
                    (None, Some(root)) => Outcome::Tree(root),
                    (None, None) => Outcome::NotJson,
                };
            };
            match s.peek() {
                Some(b',') => {
                    s.i += 1;
                    s.skip_ws();
                    expect = if in_object { Expect::Key } else { Expect::Value };
                    break;
                }
                Some(b']') if !in_object => {
                    s.i += 1;
                    kinds.pop();
                    build!(tree.close());
                }
                Some(b'}') if in_object => {
                    s.i += 1;
                    kinds.pop();
                    build!(tree.close());
                }
                _ => return Outcome::NotJson,
            }
        }
    }
}
