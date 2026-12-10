// SPDX-License-Identifier: MIT OR Apache-2.0
//! A small matcher for the host patterns of 10.10: the glob of `fnmatch` and the regular
//! expression of Python `re.match`.
//!
//! The regular expression comes from a playbook, so it is not trusted. The matcher compiles it to
//! a program and runs it as an NFA (a set of states, one pass over the text). So its time is
//! bounded by the size of the program times the length of the text: no input makes it slow.
//!
//! The regular expression has this subset of Python: literals, `.`, classes `[...]`, the escapes
//! `\d \D \w \W \s \S`, the anchors `^` and `$`, groups `( )` and `(?: )`, alternation `|` and the
//! quantifiers `* + ? {m} {m,} {m,n}`, greedy or lazy. A construct outside this subset (a
//! look-around, a back reference, a flag, `\b`) is an error: the pattern is then unreadable, and
//! the plan never guesses.

/// The most instructions of a compiled program. A repeat count above it is an error.
const MAX_PROGRAM: usize = 4096;
/// The deepest nesting of groups.
const MAX_NESTING: usize = 32;

/// A fault of a pattern: the text is a fixed English reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegexError(pub &'static str);

#[derive(Debug, Clone, PartialEq, Eq)]
enum ClassItem {
    Range(char, char),
    Digit(bool),
    Word(bool),
    Space(bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Ast {
    Empty,
    Char(char),
    /// `.` of a regular expression: any character but a line end.
    Any,
    /// `?` of a glob: any character.
    AnyAll,
    Class {
        items: Vec<ClassItem>,
        negated: bool,
    },
    Start,
    End,
    Seq(Vec<Ast>),
    Alt(Vec<Ast>),
    Repeat {
        node: Box<Ast>,
        min: usize,
        max: Option<usize>,
    },
}

#[derive(Debug, Clone)]
enum Inst {
    Char(char),
    Any,
    AnyAll,
    Class { items: Vec<ClassItem>, negated: bool },
    Start,
    End,
    Split(usize, usize),
    Jump(usize),
    Match,
}

/// A compiled pattern.
#[derive(Debug, Clone)]
pub struct Regex {
    program: Vec<Inst>,
    /// True when the pattern must match the whole text (a glob). Else a prefix is enough, as
    /// `re.match` is.
    full: bool,
}

// ---- the parser of the regular expression -------------------------------------------------------

struct Parser {
    chars: Vec<char>,
    at: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn alternation(&mut self) -> Result<Ast, RegexError> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return Err(RegexError("groups are nested too deep"));
        }
        let mut branches = vec![self.sequence()?];
        while self.peek() == Some('|') {
            self.at += 1;
            branches.push(self.sequence()?);
        }
        self.depth -= 1;
        Ok(if branches.len() == 1 { branches.remove(0) } else { Ast::Alt(branches) })
    }

    fn sequence(&mut self) -> Result<Ast, RegexError> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom()?;
            items.push(self.quantified(atom)?);
        }
        Ok(match items.len() {
            0 => Ast::Empty,
            1 => items.remove(0),
            _ => Ast::Seq(items),
        })
    }

    fn quantified(&mut self, atom: Ast) -> Result<Ast, RegexError> {
        let Some((min, max, length)) = self.quantifier()? else { return Ok(atom) };
        self.at += length;
        // A lazy mark `?` does not change the set of matches.
        if self.peek() == Some('?') {
            self.at += 1;
        }
        if self.quantifier()?.is_some() {
            return Err(RegexError("a repeat of a repeat"));
        }
        if matches!(atom, Ast::Start | Ast::End) {
            return Err(RegexError("a repeat of an anchor"));
        }
        Ok(Ast::Repeat { node: Box::new(atom), min, max })
    }

    /// The quantifier at the cursor, with its length in characters. `None` when there is none.
    /// A `{` that is no repeat is a literal, as in Python.
    fn quantifier(&self) -> Result<Option<(usize, Option<usize>, usize)>, RegexError> {
        match self.peek() {
            Some('*') => Ok(Some((0, None, 1))),
            Some('+') => Ok(Some((1, None, 1))),
            Some('?') => Ok(Some((0, Some(1), 1))),
            Some('{') => self.braces(),
            _ => Ok(None),
        }
    }

    /// Read `{m}`, `{m,}`, `{,n}` or `{m,n}` at the cursor. The cursor does not move.
    fn braces(&self) -> Result<Option<(usize, Option<usize>, usize)>, RegexError> {
        let rest: Vec<char> = self.chars[self.at..].to_vec();
        let Some(close) = rest.iter().position(|c| *c == '}') else { return Ok(None) };
        let body: String = rest[1..close].iter().collect();
        let number = |s: &str| -> Option<usize> {
            if s.is_empty() || s.len() > 4 || !s.bytes().all(|b| b.is_ascii_digit()) { None } else { s.parse().ok() }
        };
        let bounds = match body.split_once(',') {
            None => number(&body).map(|n| (n, Some(n))),
            Some((a, b)) => {
                let min = if a.is_empty() { Some(0) } else { number(a) };
                let max = if b.is_empty() { Some(None) } else { number(b).map(Some) };
                min.zip(max)
            }
        };
        let Some((min, max)) = bounds else { return Ok(None) };
        if max.is_some_and(|m| m < min) || min > 1000 || max.is_some_and(|m| m > 1000) {
            return Err(RegexError("a repeat count is out of range"));
        }
        Ok(Some((min, max, close + 1)))
    }

    fn atom(&mut self) -> Result<Ast, RegexError> {
        let c = self.peek().ok_or(RegexError("the pattern ends too early"))?;
        self.at += 1;
        match c {
            '.' => Ok(Ast::Any),
            '^' => Ok(Ast::Start),
            '$' => Ok(Ast::End),
            '(' => {
                if self.peek() == Some('?') {
                    if self.chars.get(self.at + 1) == Some(&':') {
                        self.at += 2;
                    } else {
                        return Err(RegexError("a group with an extension is not supported"));
                    }
                }
                let inner = self.alternation()?;
                if self.peek() != Some(')') {
                    return Err(RegexError("a group is not closed"));
                }
                self.at += 1;
                Ok(inner)
            }
            '[' => self.class(),
            '\\' => self.escape(false).map(|item| match item {
                Escaped::Char(c) => Ast::Char(c),
                Escaped::Class(item) => Ast::Class { items: vec![item], negated: false },
            }),
            '*' | '+' | '?' => Err(RegexError("a repeat with nothing to repeat")),
            c => Ok(Ast::Char(c)),
        }
    }

    fn escape(&mut self, in_class: bool) -> Result<Escaped, RegexError> {
        let c = self.peek().ok_or(RegexError("a backslash ends the pattern"))?;
        self.at += 1;
        Ok(match c {
            'd' => Escaped::Class(ClassItem::Digit(true)),
            'D' => Escaped::Class(ClassItem::Digit(false)),
            'w' => Escaped::Class(ClassItem::Word(true)),
            'W' => Escaped::Class(ClassItem::Word(false)),
            's' => Escaped::Class(ClassItem::Space(true)),
            'S' => Escaped::Class(ClassItem::Space(false)),
            'n' => Escaped::Char('\n'),
            't' => Escaped::Char('\t'),
            'r' => Escaped::Char('\r'),
            'b' if in_class => Escaped::Char('\u{8}'),
            c if c.is_ascii_alphanumeric() => return Err(RegexError("this escape is not supported")),
            c => Escaped::Char(c),
        })
    }

    fn class(&mut self) -> Result<Ast, RegexError> {
        let mut negated = false;
        if self.peek() == Some('^') {
            negated = true;
            self.at += 1;
        }
        let mut items = Vec::new();
        let mut first = true;
        loop {
            let c = self.peek().ok_or(RegexError("a class is not closed"))?;
            self.at += 1;
            if c == ']' && !first {
                break;
            }
            first = false;
            let low = match c {
                '\\' => match self.escape(true)? {
                    Escaped::Class(item) => {
                        items.push(item);
                        continue;
                    }
                    Escaped::Char(c) => c,
                },
                '[' => return Err(RegexError("a class in a class is not supported")),
                c => c,
            };
            if self.peek() == Some('-') && self.chars.get(self.at + 1).is_some_and(|n| *n != ']') {
                self.at += 1;
                let h = self.peek().ok_or(RegexError("a class is not closed"))?;
                self.at += 1;
                let high = if h == '\\' {
                    match self.escape(true)? {
                        Escaped::Char(c) => c,
                        Escaped::Class(_) => return Err(RegexError("a range ends with a class")),
                    }
                } else {
                    h
                };
                if high < low {
                    return Err(RegexError("a range of a class is reversed"));
                }
                items.push(ClassItem::Range(low, high));
            } else {
                items.push(ClassItem::Range(low, low));
            }
        }
        Ok(Ast::Class { items, negated })
    }
}

enum Escaped {
    Char(char),
    Class(ClassItem),
}

// ---- the glob of fnmatch ------------------------------------------------------------------------

fn glob_ast(text: &str) -> Ast {
    let chars: Vec<char> = text.chars().collect();
    let mut items: Vec<Ast> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        match c {
            '*' => {
                // A run of `*` is one `*`.
                while chars.get(i) == Some(&'*') {
                    i += 1;
                }
                items.push(Ast::Repeat { node: Box::new(Ast::AnyAll), min: 0, max: None });
            }
            '?' => items.push(Ast::AnyAll),
            '[' => {
                let mut j = i;
                if chars.get(j) == Some(&'!') {
                    j += 1;
                }
                if chars.get(j) == Some(&']') {
                    j += 1;
                }
                while j < chars.len() && chars[j] != ']' {
                    j += 1;
                }
                if j >= chars.len() {
                    items.push(Ast::Char('['));
                } else {
                    let mut body = &chars[i..j];
                    let mut negated = false;
                    if body.first() == Some(&'!') {
                        negated = true;
                        body = &body[1..];
                    }
                    let mut set = Vec::new();
                    let mut k = 0;
                    while k < body.len() {
                        let low = body[k];
                        if k + 2 < body.len() && body[k + 1] == '-' {
                            // A reversed range is empty, as in Python.
                            if low <= body[k + 2] {
                                set.push(ClassItem::Range(low, body[k + 2]));
                            }
                            k += 3;
                        } else {
                            set.push(ClassItem::Range(low, low));
                            k += 1;
                        }
                    }
                    items.push(Ast::Class { items: set, negated });
                    i = j + 1;
                }
            }
            c => items.push(Ast::Char(c)),
        }
    }
    Ast::Seq(items)
}

// ---- the compiler and the matcher ---------------------------------------------------------------

fn emit(ast: &Ast, program: &mut Vec<Inst>) -> Result<(), RegexError> {
    if program.len() > MAX_PROGRAM {
        return Err(RegexError("the pattern is too large"));
    }
    match ast {
        Ast::Empty => {}
        Ast::Char(c) => program.push(Inst::Char(*c)),
        Ast::Any => program.push(Inst::Any),
        Ast::AnyAll => program.push(Inst::AnyAll),
        Ast::Class { items, negated } => program.push(Inst::Class { items: items.clone(), negated: *negated }),
        Ast::Start => program.push(Inst::Start),
        Ast::End => program.push(Inst::End),
        Ast::Seq(items) => {
            for item in items {
                emit(item, program)?;
            }
        }
        Ast::Alt(branches) => {
            let mut jumps = Vec::new();
            for (n, branch) in branches.iter().enumerate() {
                if n + 1 < branches.len() {
                    let split = program.len();
                    program.push(Inst::Split(split + 1, 0));
                    emit(branch, program)?;
                    jumps.push(program.len());
                    program.push(Inst::Jump(0));
                    let next = program.len();
                    program[split] = Inst::Split(split + 1, next);
                } else {
                    emit(branch, program)?;
                }
            }
            let end = program.len();
            for j in jumps {
                program[j] = Inst::Jump(end);
            }
        }
        Ast::Repeat { node, min, max } => {
            for _ in 0..*min {
                emit(node, program)?;
            }
            match max {
                None => {
                    let split = program.len();
                    program.push(Inst::Split(split + 1, 0));
                    emit(node, program)?;
                    program.push(Inst::Jump(split));
                    let end = program.len();
                    program[split] = Inst::Split(split + 1, end);
                }
                Some(max) => {
                    let mut splits = Vec::new();
                    for _ in *min..*max {
                        splits.push(program.len());
                        program.push(Inst::Split(0, 0));
                        emit(node, program)?;
                    }
                    let end = program.len();
                    for s in splits {
                        program[s] = Inst::Split(s + 1, end);
                    }
                }
            }
        }
    }
    Ok(())
}

fn class_has(items: &[ClassItem], c: char) -> bool {
    items.iter().any(|item| match item {
        ClassItem::Range(a, b) => *a <= c && c <= *b,
        ClassItem::Digit(yes) => c.is_ascii_digit() == *yes,
        ClassItem::Word(yes) => (c.is_alphanumeric() || c == '_') == *yes,
        ClassItem::Space(yes) => c.is_whitespace() == *yes,
    })
}

impl Regex {
    fn build(ast: &Ast, full: bool) -> Result<Regex, RegexError> {
        let mut program = Vec::new();
        emit(ast, &mut program)?;
        program.push(Inst::Match);
        Ok(Regex { program, full })
    }

    /// Compile a regular expression of the subset above. It matches as `re.match`: at the start
    /// of the text, with any end.
    pub fn compile(source: &str) -> Result<Regex, RegexError> {
        let mut parser = Parser { chars: source.chars().collect(), at: 0, depth: 0 };
        let ast = parser.alternation()?;
        if parser.at != parser.chars.len() {
            return Err(RegexError("a closing bracket has no opening bracket"));
        }
        Regex::build(&ast, false)
    }

    /// Compile a glob of `fnmatch`. It matches the whole text.
    pub fn glob(source: &str) -> Result<Regex, RegexError> {
        let mut ast = glob_ast(source);
        if let Ast::Seq(items) = &mut ast {
            items.push(Ast::End);
        }
        Regex::build(&ast, true)
    }

    fn add(&self, set: &mut Vec<usize>, seen: &mut [bool], pc: usize, at_start: bool, at_end: bool) {
        let mut stack = vec![pc];
        while let Some(pc) = stack.pop() {
            if std::mem::replace(&mut seen[pc], true) {
                continue;
            }
            match &self.program[pc] {
                Inst::Jump(to) => stack.push(*to),
                Inst::Split(a, b) => {
                    stack.push(*b);
                    stack.push(*a);
                }
                Inst::Start => {
                    if at_start {
                        stack.push(pc + 1);
                    }
                }
                Inst::End => {
                    if at_end {
                        stack.push(pc + 1);
                    }
                }
                _ => set.push(pc),
            }
        }
    }

    /// True when the text matches.
    pub fn is_match(&self, text: &str) -> bool {
        let chars: Vec<char> = text.chars().collect();
        let n = self.program.len();
        let mut current: Vec<usize> = Vec::new();
        let mut seen = vec![false; n];
        self.add(&mut current, &mut seen, 0, true, chars.is_empty());
        let mut position = 0;
        loop {
            if current.iter().any(|pc| matches!(self.program[*pc], Inst::Match)) && !self.full {
                return true;
            }
            if position == chars.len() {
                return current.iter().any(|pc| matches!(self.program[*pc], Inst::Match));
            }
            let c = chars[position];
            let mut next: Vec<usize> = Vec::new();
            let mut seen_next = vec![false; n];
            let at_end = position + 1 == chars.len();
            for pc in &current {
                let ok = match &self.program[*pc] {
                    Inst::Char(x) => *x == c,
                    Inst::Any => c != '\n',
                    Inst::AnyAll => true,
                    Inst::Class { items, negated } => class_has(items, c) != *negated,
                    _ => false,
                };
                if ok {
                    self.add(&mut next, &mut seen_next, pc + 1, false, at_end);
                }
            }
            if next.is_empty() {
                return false;
            }
            current = next;
            position += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn re(text: &str, subject: &str) -> bool {
        Regex::compile(text).unwrap().is_match(subject)
    }

    fn glob(text: &str, subject: &str) -> bool {
        Regex::glob(text).unwrap().is_match(subject)
    }

    #[test]
    fn p10_10_a_regular_expression_matches_a_prefix_like_re_match() {
        assert!(re("web", "web-01"));
        assert!(!re("web$", "web-01"));
        assert!(re("web.*", "web-01"));
        assert!(re("web-[0-9]+", "web-01"));
        assert!(re("(web|db)-0[12]", "db-02"));
        assert!(!re("(web|db)-0[12]", "db-03"));
        assert!(re("^web", "web-01"));
        assert!(!re("db", "web-01"));
        assert!(re("a{2,3}b", "aaab"));
        assert!(!re("a{2,3}b", "ab"));
        assert!(re("\\d+\\.", "12.x"));
        assert!(re("(?:a|b)+c", "abac"));
        assert!(re("", "anything"));
    }

    #[test]
    fn p10_10_a_glob_matches_the_whole_name() {
        assert!(glob("web*", "web-01"));
        assert!(glob("web-0?", "web-01"));
        assert!(!glob("web", "web-01"));
        assert!(glob("web-0[12]", "web-02"));
        assert!(!glob("web-0[!12]", "web-02"));
        assert!(glob("web.example", "web.example"));
        assert!(!glob("web.example", "webXexample"));
        assert!(glob("*", "x"));
        assert!(glob("[", "["));
        assert!(glob("a[]]b", "a]b"));
    }

    #[test]
    fn p10_10_a_construct_outside_the_subset_is_an_error() {
        for bad in ["(?=a)", "(a)\\1", "\\bweb", "a**", "(a", "a)", "[a", "*a", "a{3,1}", "(?P<n>a)"] {
            assert!(Regex::compile(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn p10_24_a_hostile_expression_takes_a_bounded_time() {
        let text = "a".repeat(2000);
        // The classic exponential case. The NFA runs it in a pass.
        assert!(!re("(a*)*b", &text));
        assert!(Regex::compile("(a{1000}){1000}").is_err());
    }
}
