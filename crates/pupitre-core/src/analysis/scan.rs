// SPDX-License-Identifier: MIT OR Apache-2.0
//! The reader of the expressions of a template or of a bare expression (rules A6, A7 and A15 of
//! 9.3). It finds the calls of lookups and the names and filters that rule A7 refuses.
//!
//! The reader cuts each tag into tokens. It is a scanner, not a parser: Jinja has many forms, so the
//! reader checks the tokens that the rules name. The analysis is incomplete by design (9.1, 7.13). A text that the reader cannot cut into tokens is a problem of the rule A7, so the reader
//! fails closed: a text that Jinja reads in another way than the reader never passes in silence.

use std::collections::BTreeSet;

use super::lexer::{self, LexError, Piece, PieceKind, Tok, Token};
use super::rule::Rule;

/// The names that Jinja gives to a template, and that rule A7 refuses (9.3).
const A7_NAMES: [&str; 5] = ["self", "cycler", "joiner", "namespace", "lipsum"];

/// The statements of Jinja that read another template (rule A7). The analysis never reads that template.
const A7_STATEMENTS: [&str; 4] = ["include", "import", "from", "extends"];

/// The header that changes the delimiters of a template (rule A15).
pub(crate) const HEADER: &str = "#jinja2:";

/// One finding: the line and the rule.
pub(crate) type Finding = (u32, Rule);

/// The lookups that the configuration permits (6.13, 9.6). An item is a short name or the full form
/// `ansible.builtin.<name>`: the two forms name the same lookup.
pub(crate) struct Lookups<'a>(pub &'a BTreeSet<String>);

impl Lookups<'_> {
    /// True when the configuration permits the lookup `name`.
    pub(crate) fn permits(&self, name: &str) -> bool {
        if self.0.contains(name) {
            return true;
        }
        match name.strip_prefix("ansible.builtin.") {
            Some(short) => self.0.contains(short),
            None => !name.contains('.') && self.0.contains(&format!("ansible.builtin.{name}")),
        }
    }
}

fn lex_finding(e: LexError) -> Finding {
    (e.line, Rule::A7)
}

fn line_of(text: &str, offset: usize, base_line: u32) -> u32 {
    let newlines = text.as_bytes()[..offset.min(text.len())].iter().filter(|b| **b == b'\n').count();
    base_line.saturating_add(u32::try_from(newlines).unwrap_or(u32::MAX))
}

/// Scan a text that Ansible reads as a template: data with tags. `line` is the line of the first
/// character of the text, `column` its column.
pub(crate) fn scan_template(text: &str, line: u32, column: u32, lookups: &Lookups<'_>) -> Vec<Finding> {
    let mut out = Vec::new();
    let pieces = match lexer::split(text, line, column) {
        Ok(p) => p,
        Err(e) => return vec![lex_finding(e)],
    };
    for piece in &pieces {
        scan_piece(piece, lookups, &mut out);
    }
    out
}

fn scan_piece(piece: &Piece<'_>, lookups: &Lookups<'_>, out: &mut Vec<Finding>) {
    match piece.kind {
        PieceKind::Data | PieceKind::Raw => {}
        PieceKind::Expr | PieceKind::Stmt => {
            out.extend(scan_body(
                piece.body,
                piece.body_line,
                piece.body_column,
                piece.kind == PieceKind::Stmt,
                lookups,
            ));
        }
    }
}

/// Scan a bare expression: the text of `when`, `changed_when`, `failed_when`, `until`, `that` and
/// `var`. Ansible reads it as an expression with no tag.
pub(crate) fn scan_bare(text: &str, line: u32, column: u32, lookups: &Lookups<'_>) -> Vec<Finding> {
    scan_body(text, line, column, false, lookups)
}

/// Scan the inside of one tag.
fn scan_body(body: &str, line: u32, column: u32, statement: bool, lookups: &Lookups<'_>) -> Vec<Finding> {
    let mut out = Vec::new();
    // Rule A7: the text `__` in an expression, also inside a string.
    if let Some(at) = body.find("__") {
        out.push((line_of(body, at, line), Rule::A7));
    }
    let tokens = match lexer::tokens(body, line, column) {
        Ok(t) => t,
        Err(e) => {
            out.push(lex_finding(e));
            return out;
        }
    };
    // Rule A7: a statement that reads another template.
    if statement && let Some(first) = tokens.first().filter(|t| A7_STATEMENTS.iter().any(|s| t.is_name(s))) {
        out.push((first.line, Rule::A7));
    }
    let mut depth: usize = 0;
    for (i, tok) in tokens.iter().enumerate() {
        if tok.kind == Tok::Op {
            match tok.text {
                "(" | "[" | "{" => {
                    depth += 1;
                    if depth > lexer::MAX_BRACKET_DEPTH {
                        out.push((tok.line, Rule::A7));
                        return out;
                    }
                }
                ")" | "]" | "}" => depth = depth.saturating_sub(1),
                _ => {}
            }
            continue;
        }
        if tok.kind != Tok::Name {
            continue;
        }
        let previous = i.checked_sub(1).map(|p| &tokens[p]);
        if previous.is_some_and(|p| p.is_op(".")) {
            // An attribute, not a global name.
            continue;
        }
        let after_pipe = previous.is_some_and(|p| p.is_op("|")) || (statement && i == 1 && tokens[0].is_name("filter"));
        let name = tok.text;
        if A7_NAMES.contains(&name) || (name == "attr" && after_pipe) {
            out.push((tok.line, Rule::A7));
        } else if matches!(name, "lookup" | "query" | "q")
            && let Some(finding) = check_lookup(&tokens, i, lookups)
        {
            out.push(finding);
        }
    }
    out
}

/// Rule A6 for the name at `tokens[i]`, which is `lookup`, `query` or `q`.
fn check_lookup(tokens: &[Token<'_>], i: usize, lookups: &Lookups<'_>) -> Option<Finding> {
    let tok = &tokens[i];
    let finding = Some((tok.line, Rule::A6));
    if tokens.get(i + 1).is_some_and(|t| t.is_op("(")) {
        let literal = tokens.get(i + 2).and_then(Token::string_value);
        let closed = tokens.get(i + 3).is_some_and(|t| t.is_op(",") || t.is_op(")"));
        return match literal {
            Some(name) if closed && lookups.permits(&name) => None,
            _ => finding,
        };
    }
    // A name of `lookup`, `query` or `q` with no call is an alias of the function: `(q)('pipe', 'id')` calls
    // the lookup (9.4, A6). So a variable cannot have the name `q`.
    finding
}

/// Rule A15 for a template file or a text that Ansible reads as a template: the text holds the
/// header. Give the line of the first header.
pub(crate) fn header_line(text: &str, base_line: u32) -> Option<u32> {
    text.find(HEADER).map(|at| line_of(text, at, base_line))
}

/// The name of a lookup in `with_<name>` (9.3, rule A6): `with_items` calls the lookup `items`.
pub(crate) fn with_lookup_ok(key: &str, lookups: &Lookups<'_>) -> bool {
    key.strip_prefix("with_").is_some_and(|name| !name.is_empty() && lookups.permits(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookups(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|s| (*s).to_string()).collect()
    }

    fn rules(text: &str, names: &[&str]) -> Vec<(u32, &'static str)> {
        let set = lookups(names);
        scan_template(text, 1, 1, &Lookups(&set)).into_iter().map(|(l, r)| (l, r.id())).collect()
    }

    #[test]
    fn a_literal_lookup_of_the_list_passes() {
        assert!(rules("{{ lookup('file', 'x') }}", &["file"]).is_empty());
        assert!(rules("{{ query(\"file\") }}", &["file"]).is_empty());
        assert!(rules("{{ q('file', 'a', wantlist=true) }}", &["file"]).is_empty());
    }

    #[test]
    fn a6_a_lookup_outside_the_list_or_not_literal() {
        assert_eq!(rules("{{ lookup('pipe', 'id') }}", &["file"]), vec![(1, "A6")]);
        assert_eq!(rules("{{ lookup('file' ~ 'x') }}", &["file"]), vec![(1, "A6")]);
        assert_eq!(rules("{{ lookup(name) }}", &["file"]), vec![(1, "A6")]);
        assert_eq!(rules("{{ lookup('fi' 'le') }}", &["file"]), vec![(1, "A6")]);
        assert_eq!(rules("{{ lookup('file'|lower) }}", &["file"]), vec![(1, "A6")]);
        assert_eq!(rules("{{ lookup() }}", &["file"]), vec![(1, "A6")]);
        assert_eq!(rules("a\nb {% if q('env', 'X') %}x{% endif %}", &["file"]), vec![(2, "A6")]);
        assert_eq!(rules("{{ query('pipe') }}", &[]), vec![(1, "A6")]);
        // The escape of Python gives the same name as the text.
        assert_eq!(rules(r"{{ lookup('\x70ipe', 'id') }}", &["file"]), vec![(1, "A6")]);
        assert!(rules(r"{{ lookup('fi\x6ce') }}", &["file"]).is_empty());
    }

    #[test]
    fn a6_an_alias_of_the_function() {
        assert_eq!(rules("{% set f = lookup %}{{ f('pipe', 'id') }}", &["pipe"]), vec![(1, "A6")]);
        assert_eq!(rules("{{ (lookup)('file', 'x') }}", &["file"]), vec![(1, "A6")]);
        // An attribute of a value is not the global function.
        assert!(rules("{{ x.lookup('pipe') }}", &[]).is_empty());
        // The name `q` is the short name of `lookup`: `(q)(...)` calls it, so a name `q` with no call is a
        // problem too (9.4, A6). A variable cannot have the name `q`.
        assert_eq!(rules("{{ (q)('pipe', 'id') }}", &["file"]), vec![(1, "A6")]);
        assert_eq!(rules("{% set f = q %}{{ f('pipe', 'id') }}", &["pipe"]), vec![(1, "A6")]);
        assert_eq!(rules("{% for q in queues %}{{ q.name }}{% endfor %}", &[]), vec![(1, "A6"), (1, "A6")]);
        // An attribute named `q` is not the global function.
        assert!(rules("{{ x.q }}", &[]).is_empty());
    }

    #[test]
    fn a7_double_underscore_attr_and_the_names_of_jinja() {
        assert_eq!(rules("{{ x.__class__ }}", &[]), vec![(1, "A7")]);
        assert_eq!(rules("{{ x['__class__'] }}", &[]), vec![(1, "A7")]);
        assert_eq!(rules("{{ x | attr('a') }}", &[]), vec![(1, "A7")]);
        assert_eq!(rules("{% filter attr('a') %}x{% endfilter %}", &[]), vec![(1, "A7")]);
        for name in ["self", "cycler", "joiner", "namespace", "lipsum"] {
            assert_eq!(rules(&format!("{{{{ {name} }}}}"), &[]), vec![(1, "A7")], "{name}");
        }
        // A variable with the name `attr` is not the filter. An attribute with a name of Jinja is data.
        assert!(rules("{{ attr }} {{ x.namespace }}", &[]).is_empty());
    }

    #[test]
    fn a7_a_text_that_the_reader_cannot_cut() {
        assert_eq!(rules("x\n{{ a @ b }}", &[]), vec![(2, "A7")]);
        assert_eq!(rules("{{ a ", &[]), vec![(1, "A7")]);
        assert_eq!(rules("{# a", &[]), vec![(1, "A7")]);
    }

    #[test]
    fn a7_the_expression_reader_stops_at_the_depth_32() {
        let deep = format!("{{{{ {}1{} }}}}", "(".repeat(33), ")".repeat(33));
        assert_eq!(rules(&deep, &[]), vec![(1, "A7")]);
        let fine = format!("{{{{ {}1{} }}}}", "(".repeat(32), ")".repeat(32));
        assert!(rules(&fine, &[]).is_empty());
        let huge = format!("{{{{ {}", "(".repeat(100_000));
        assert_eq!(rules(&huge, &[]).len(), 1);
        let brackets = format!("{{{{ {} }}}}", "[".repeat(100_000));
        assert_eq!(rules(&brackets, &[]), vec![(1, "A7")]);
        let blocks = "{% if a %}".repeat(100_000);
        assert!(rules(&blocks, &[]).is_empty());
    }

    #[test]
    fn a_raw_block_and_a_comment_are_not_read() {
        assert!(rules("{% raw %}{{ lookup('pipe', 'id') }}{% endraw %}", &[]).is_empty());
        assert!(rules("{# {{ lookup('pipe', 'id') }} #}", &[]).is_empty());
    }

    #[test]
    fn a_bare_expression_is_read_with_no_tag() {
        let set = lookups(&["file"]);
        let found = scan_bare("lookup('pipe', 'id') == 'x'", 4, 1, &Lookups(&set));
        assert_eq!(found, vec![(4, Rule::A6)]);
        assert!(scan_bare("x is defined and y == 'a'", 4, 1, &Lookups(&set)).is_empty());
    }

    #[test]
    fn the_header_and_the_with_form() {
        assert_eq!(header_line("a\n#jinja2:trim_blocks:False\n", 1), Some(2));
        assert_eq!(header_line("a", 1), None);
        let set = lookups(&["items"]);
        assert!(with_lookup_ok("with_items", &Lookups(&set)));
        assert!(!with_lookup_ok("with_dict", &Lookups(&set)));
        assert!(!with_lookup_ok("with_", &Lookups(&set)));
    }
}
