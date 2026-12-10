// SPDX-License-Identifier: MIT OR Apache-2.0
//! The arguments of a module (9.3: "The analysis reads the arguments of a module in the form `k=v`
//! as ansible-core reads them").
//!
//! A task gives the arguments as a mapping, or as one text in the form `key=value key=value`, with
//! a free text (`_raw_params`) for the words that are not a pair. The text is cut as `split_args` of
//! ansible-core cuts it: a space ends a word unless it is inside quotes or inside a tag of Jinja.

use crate::yaml::{Node, Value};

/// One value of an argument: a node of the tree, or a text that the form `k=v` gave.
#[derive(Debug, Clone)]
pub(crate) enum Val<'n> {
    /// A node.
    Node(&'n Node),
    /// A text and its line.
    Text(String, u32),
}

impl Val<'_> {
    /// The line of the value.
    pub(crate) fn line(&self) -> u32 {
        match self {
            Val::Node(n) => n.line,
            Val::Text(_, l) => *l,
        }
    }

    /// The text of a string value.
    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Val::Node(n) => n.as_str(),
            Val::Text(t, _) => Some(t),
        }
    }

    /// A boolean that the text gives with no template: a YAML boolean, or one of the texts that
    /// ansible-core reads as a boolean.
    pub(crate) fn bool_literal(&self) -> Option<bool> {
        match self {
            Val::Node(Node { value: Value::Bool(b), .. }) => Some(*b),
            _ => match self.text()?.to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" | "1" => Some(true),
                "false" | "no" | "off" | "0" => Some(false),
                _ => None,
            },
        }
    }
}

/// The arguments of one module call, in the order of the text.
#[derive(Debug, Default)]
pub(crate) struct Args<'n> {
    /// The pairs: the name, the value and the line of the name.
    pub entries: Vec<(String, Val<'n>, u32)>,
    /// The line of a text `k=v` that the analysis cannot cut as ansible-core cuts it, or `None`. The text holds a
    /// backslash (ansible-core decodes the escapes before it looks for `=`), a key two times (ansible-core keeps
    /// the last value), a tag `{%`, `%}`, `{#` or `#}`, a quote between `{{` and `}}`, or a white space other
    /// than the space and the line end (ansible-core cuts the words with its own rules). This is rule A2.
    pub escape_line: Option<u32>,
}

impl<'n> Args<'n> {
    /// The value of an argument.
    pub(crate) fn get(&self, key: &str) -> Option<&Val<'n>> {
        self.entries.iter().find(|(k, _, _)| k == key).map(|(_, v, _)| v)
    }

    /// Add the pairs of a mapping.
    pub(crate) fn add_map(&mut self, map: &'n Node) {
        if let Some(pairs) = map.as_map() {
            for (k, v) in pairs {
                if let Some(name) = k.as_str() {
                    self.entries.push((name.to_string(), Val::Node(v), k.line));
                }
            }
        }
    }

    /// Add the pairs of a text in the form `k=v`. The words that are not a pair give `_raw_params`. A text
    /// that the analysis cannot cut as ansible-core cuts it sets `escape_line` (rule A2).
    pub(crate) fn add_text(&mut self, text: &str, line: u32) {
        let mut raw: Vec<String> = Vec::new();
        let mut keys: Vec<String> = Vec::new();
        let mut twice = false;
        for word in split_args(text) {
            match pair(&word) {
                Some((key, value)) => {
                    twice |= keys.contains(&key);
                    keys.push(key.clone());
                    self.entries.push((key, Val::Text(value, line), line));
                }
                None => raw.push(word),
            }
        }
        if (twice || is_unreadable_text(text)) && self.escape_line.is_none() {
            self.escape_line = Some(line);
        }
        if !raw.is_empty() {
            self.entries.push(("_raw_params".to_string(), Val::Text(raw.join(" "), line), line));
        }
    }
}

/// Build the arguments of a call from the value of the module key and the keyword `args`.
pub(crate) fn build<'n>(module: Option<&'n Node>, keyword_args: Option<&'n Node>) -> Args<'n> {
    let mut args = Args::default();
    if let Some(m) = module {
        match &m.value {
            Value::Map(_) => args.add_map(m),
            Value::Str(t) => args.add_text(t, m.line),
            _ => {}
        }
    }
    if let Some(a) = keyword_args {
        args.add_map(a);
    }
    args
}

/// True when the text `k=v` has a form that the cut of `split_args` of ansible-core reads in another way than
/// [`split_args`] does: a backslash, a tag of Jinja that is not `{{ }}`, a quote between `{{` and `}}`, or a white
/// space other than the space and the line end (rule A2). The check is stricter than ansible-core: it fails closed.
fn is_unreadable_text(text: &str) -> bool {
    if text.contains(['\\', '\u{1c}', '\u{1d}', '\u{1e}', '\u{1f}']) {
        return true;
    }
    if text.chars().any(|c| c.is_whitespace() && c != ' ' && c != '\n') {
        return true;
    }
    if ["{%", "%}", "{#", "#}"].iter().any(|tag| text.contains(tag)) {
        return true;
    }
    // A quote between `{{` and `}}`. A tag with no end reaches the end of the text.
    let mut rest = text;
    while let Some(open) = rest.find("{{") {
        let inside = &rest[open + 2..];
        let (body, after) = match inside.find("}}") {
            Some(close) => (&inside[..close], &inside[close + 2..]),
            None => (inside, ""),
        };
        if body.contains(['"', '\'']) {
            return true;
        }
        rest = after;
    }
    false
}

fn pair(word: &str) -> Option<(String, String)> {
    let (key, value) = word.split_once('=')?;
    let mut chars = key.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_') || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some((key.to_string(), unquote(value)))
}

fn unquote(value: &str) -> String {
    let b = value.as_bytes();
    if b.len() >= 2 && (b[0] == b'"' || b[0] == b'\'') && b[b.len() - 1] == b[0] {
        value[1..value.len() - 1].to_string()
    } else {
        value.to_string()
    }
}

/// Cut a text into words, as `split_args` of ansible-core does: a space ends a word unless it is
/// inside quotes or inside a tag of Jinja. A backslash keeps the next character in the word.
pub(crate) fn split_args(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut tags: usize = 0;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            word.push(c);
            if let Some(n) = chars.next() {
                word.push(n);
            }
            continue;
        }
        if c == '{' && matches!(chars.peek(), Some('{' | '%' | '#')) {
            tags = tags.saturating_add(1);
            word.push(c);
            if let Some(n) = chars.next() {
                word.push(n);
            }
            continue;
        }
        if tags > 0 && matches!(c, '}' | '%' | '#') && chars.peek() == Some(&'}') {
            tags -= 1;
            word.push(c);
            if let Some(n) = chars.next() {
                word.push(n);
            }
            continue;
        }
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
                word.push(c);
            }
            None if tags == 0 && (c == '"' || c == '\'') => {
                quote = Some(c);
                word.push(c);
            }
            None if tags == 0 && c.is_whitespace() => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            None => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_gives_pairs_and_raw_words() {
        let mut a = Args::default();
        a.add_text("src=a.conf dest=\"/etc/a b\" remote_src=no", 3);
        assert_eq!(a.get("src").and_then(Val::text), Some("a.conf"));
        assert_eq!(a.get("dest").and_then(Val::text), Some("/etc/a b"));
        assert_eq!(a.get("remote_src").and_then(Val::bool_literal), Some(false));
        let mut b = Args::default();
        b.add_text("tasks/x.yml apply=none", 7);
        assert_eq!(b.get("_raw_params").and_then(Val::text), Some("tasks/x.yml"));
        assert_eq!(b.get("apply").map(Val::line), Some(7));
    }

    #[test]
    fn p9_3_a2_a_text_with_a_backslash_sets_the_escape_line() {
        let mut a = Args::default();
        a.add_text("src\\x3d/etc/hostname dest=/tmp/x", 4);
        assert_eq!(a.escape_line, Some(4));
        let mut b = Args::default();
        b.add_text("src=/etc/hostname dest=/tmp/x", 4);
        assert_eq!(b.escape_line, None);
    }

    #[test]
    fn p9_3_a2_a_text_that_ansible_core_cuts_in_another_way_sets_the_escape_line() {
        for text in [
            "file=a.yml file=b.yml",
            "mode={{ \"%}\" }} src=/etc/hostname",
            "a={% if x %}b{% endif %}",
            "a={# c #}",
            "a=b%}",
            "a=b#}",
            "a={{ 'x' }}",
            "a={{ 'x",
            "a=1\tb=2",
        ] {
            let mut a = Args::default();
            a.add_text(text, 6);
            assert_eq!(a.escape_line, Some(6), "{text:?}");
        }
        for text in
            ["src=a.conf dest=/tmp/x", "a={{ x | y }} b=2\nc=3", "msg='a b' other=\"c d\"", "tasks/x.yml apply=none"]
        {
            let mut a = Args::default();
            a.add_text(text, 6);
            assert_eq!(a.escape_line, None, "{text:?}");
        }
    }

    #[test]
    fn a_tag_of_jinja_stays_in_one_word() {
        let words = split_args("src={{ a | b }}/x dest=y");
        assert_eq!(words, vec!["src={{ a | b }}/x".to_string(), "dest=y".to_string()]);
        assert_eq!(split_args("a 'b c' d\\ e"), vec!["a".to_string(), "'b c'".to_string(), "d\\ e".to_string()]);
        assert!(split_args("   ").is_empty());
    }

    #[test]
    fn a_word_with_a_bad_key_is_raw() {
        let mut a = Args::default();
        a.add_text("1a=b -x=y", 1);
        assert!(a.get("1a").is_none());
        assert_eq!(a.get("_raw_params").and_then(Val::text), Some("1a=b -x=y"));
    }
}
