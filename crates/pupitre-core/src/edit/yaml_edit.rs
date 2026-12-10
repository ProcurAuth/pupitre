// SPDX-License-Identifier: MIT OR Apache-2.0
//! The splice of one value in a YAML file (2.13). The module finds the node of a key path with
//! the strict reader and the spans of `spans.rs`, makes one splice, and checks the result.

use crate::json::Json;
use crate::yaml::{self, Node, Value};

use super::render;
use super::spans::{self, Kind, Span, Style, Tree, column, line_start};
use super::values::{is_collection, is_empty_collection, json_to_node, same_tree, unsupported};
use super::{EditError, PathStep};

/// One replacement of the bytes `lo..hi` of a file by a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Splice {
    pub lo: usize,
    pub hi: usize,
    pub text: String,
}

impl Splice {
    /// The file after the splice.
    pub(super) fn apply(&self, before: &str) -> String {
        let mut out = String::with_capacity(before.len() + self.text.len());
        out.push_str(&before[..self.lo]);
        out.push_str(&self.text);
        out.push_str(&before[self.hi..]);
        out
    }

    /// Check rule 3 of the verification: the bytes before the span and after the span did not change.
    pub(super) fn keeps_outside(&self, before: &str, after: &str) -> bool {
        after.len() + self.hi == before.len() + self.lo + self.text.len()
            && after.as_bytes().get(..self.lo) == before.as_bytes().get(..self.lo)
            && after.as_bytes().get(self.lo + self.text.len()..) == before.as_bytes().get(self.hi..)
    }
}

/// What the new entry holds: a value, or nothing (`name:`).
#[derive(Clone, Copy)]
pub(super) enum Leaf<'a> {
    Value(&'a Json),
    Empty,
}

impl Leaf<'_> {
    fn node(self) -> Node {
        match self {
            Leaf::Value(v) => json_to_node(v),
            Leaf::Empty => Node { line: 0, column: 0, unsafe_tag: false, value: Value::Null },
        }
    }
}

/// A container on the way to a node, and the index of the child on the way.
pub(super) struct Link<'a> {
    pub span: &'a Span,
    pub index: usize,
}

/// The place of a key path in a file.
pub(super) enum Located<'a> {
    /// The path leads to a node.
    Found { span: &'a Span, node: &'a Node, chain: Vec<Link<'a>> },
    /// The step `depth` has no entry in its container. `span` is `None` for a file with no node.
    Missing { depth: usize, span: Option<&'a Span>, node: &'a Node, chain: Vec<Link<'a>> },
    /// The path cannot lead to a node, for a reason.
    Blocked(String),
}

/// A YAML file that the strict reader accepted, with its spans.
pub(super) struct Doc<'a> {
    text: &'a str,
    node: Node,
    tree: Tree,
}

impl<'a> Doc<'a> {
    pub(super) fn parse(text: &'a str, max_depth: usize) -> Result<Doc<'a>, EditError> {
        let node = yaml::read(text, max_depth).map_err(|e| {
            unsupported(format!("the file is not valid YAML: {} (line {}, {})", e.message, e.line, e.reason.code()))
        })?;
        let tree = spans::read(text).map_err(unsupported)?;
        Ok(Doc { text, node, tree })
    }

    pub(super) fn node(&self) -> &Node {
        &self.node
    }

    fn root(&self) -> Option<&Span> {
        self.tree.root.as_ref().filter(|s| !s.is_empty_scalar())
    }

    /// The node at a key path (2.13).
    pub(super) fn locate(&self, path: &[PathStep]) -> Located<'_> {
        let Some(mut span) = self.root() else {
            return Located::Missing { depth: 0, span: None, node: &self.node, chain: Vec::new() };
        };
        let mut node = &self.node;
        let mut chain: Vec<Link<'_>> = Vec::new();
        for (depth, step) in path.iter().enumerate() {
            match (step, &node.value, &span.kind) {
                (PathStep::Key(key), Value::Map(pairs), Kind::Map { pairs: span_pairs, .. }) => {
                    if pairs.len() != span_pairs.len() {
                        return Located::Blocked("the two readers give two shapes for the file".to_string());
                    }
                    match pairs.iter().position(|(k, _)| k.as_str() == Some(key.as_str())) {
                        Some(index) => {
                            chain.push(Link { span, index });
                            node = &pairs[index].1;
                            span = &span_pairs[index].1;
                        }
                        None => return Located::Missing { depth, span: Some(span), node, chain },
                    }
                }
                (PathStep::Key(_), Value::Null, _) => {
                    return Located::Missing { depth, span: Some(span), node, chain };
                }
                (PathStep::Index(n), Value::Seq(items), Kind::Seq { items: span_items, .. }) => {
                    let index = usize::try_from(*n).unwrap_or(usize::MAX);
                    if items.len() != span_items.len() {
                        return Located::Blocked("the two readers give two shapes for the file".to_string());
                    }
                    if index >= items.len() {
                        return Located::Blocked("the index is outside the list".to_string());
                    }
                    chain.push(Link { span, index });
                    node = &items[index];
                    span = &span_items[index];
                }
                (PathStep::Key(_), _, _) => {
                    return Located::Blocked("a key step on a value that is not a map".to_string());
                }
                (PathStep::Index(_), _, _) => {
                    return Located::Blocked("an index step on a value that is not a list".to_string());
                }
            }
        }
        Located::Found { span, node, chain }
    }

    fn step(&self) -> usize {
        self.tree.step.unwrap_or(2)
    }

    fn bytes(&self) -> &[u8] {
        self.text.as_bytes()
    }

    /// The offset after the colon of a key.
    fn colon_after(&self, key: &Span) -> Result<usize, EditError> {
        let b = self.bytes();
        let mut at = key.end;
        while at < b.len() && matches!(b[at], b' ' | b'\t') {
            at += 1;
        }
        if b.get(at) == Some(&b':') { Ok(at + 1) } else { Err(unsupported("the key has no colon after it")) }
    }

    /// The key of the entry that leads to a node, when the parent is a block map.
    fn block_key<'s>(&self, link: Option<&'s Link<'s>>) -> Option<(&'s Span, usize)> {
        let link = link?;
        match &link.span.kind {
            Kind::Map { flow: false, pairs } => {
                let key = &pairs.get(link.index)?.0;
                Some((key, column(self.bytes(), key.start)))
            }
            _ => None,
        }
    }

    /// The splice that replaces the value at a found node (2.13, rows 1 and 2).
    pub(super) fn replace(
        &self,
        span: &Span,
        node: &Node,
        chain: &[Link<'_>],
        new: &Json,
    ) -> Result<Splice, EditError> {
        if matches!(node.value, Value::Vault(_)) {
            return Err(unsupported("the value is a vault value (2.6)"));
        }
        match &span.kind {
            Kind::Scalar { style, tagged } => {
                if *tagged {
                    return Err(unsupported("the scalar has a tag"));
                }
                if *style == Style::Block {
                    return Err(unsupported("the scalar is a block scalar"));
                }
                let is_null = matches!(node.value, Value::Null);
                if is_collection(new) && !is_empty_collection(new) {
                    if !is_null {
                        return Err(unsupported("a scalar cannot change to a list or a map"));
                    }
                    return self.fill_null(span, chain.last(), new);
                }
                if is_empty_collection(new) && !is_null {
                    return Err(unsupported("a scalar cannot change to a list or a map"));
                }
                let text =
                    render::scalar(new, Some(*style)).ok_or_else(|| unsupported("the value has no scalar form"))?;
                let text = if span.is_empty_scalar() { format!(" {text}") } else { text };
                Ok(Splice { lo: span.start, hi: span.end, text })
            }
            Kind::Seq { .. } | Kind::Map { .. } => self.replace_collection(span, chain, new),
        }
    }

    /// Replace a list or a map with a list or a map, in block style.
    fn replace_collection(&self, span: &Span, chain: &[Link<'_>], new: &Json) -> Result<Splice, EditError> {
        if !is_collection(new) {
            return Err(unsupported("a list or a map cannot change to a scalar"));
        }
        if chain.iter().any(|l| l.span.is_flow()) {
            return Err(unsupported("the target is inside a flow collection"));
        }
        let leaves = spans::leaves(span);
        if leaves.iter().any(|l| matches!(l.kind, Kind::Scalar { style: Style::Block, .. })) {
            return Err(unsupported("the value holds a block scalar"));
        }
        if leaves.iter().any(|l| matches!(l.kind, Kind::Scalar { tagged: true, .. })) {
            return Err(unsupported("the value holds a scalar with a tag"));
        }
        let b = self.bytes();
        let step = self.step();
        let empty = is_empty_collection(new);
        if let Some((key, key_col)) = self.block_key(chain.last()) {
            let lo = self.colon_after(key)?;
            let hi = span.end;
            if spans::has_comment(b, lo, hi, &leaves) {
                return Err(unsupported("a comment is inside the value"));
            }
            let text = if empty {
                format!(" {}", render::scalar(new, None).unwrap_or_default())
            } else {
                let next_line = line_start(b, span.start) != line_start(b, key.start);
                let at = column(b, span.start);
                let indent = if !span.is_flow() && next_line && (at > key_col || matches!(new, Json::Arr(_))) {
                    at
                } else {
                    key_col + step
                };
                let mut lines = Vec::new();
                render::block_lines(new, indent, step, &mut lines);
                format!("\n{}", lines.join("\n"))
            };
            return Ok(Splice { lo, hi, text });
        }
        // The parent is a block list, or the collection is the root.
        let (lo, hi) = (span.start, span.end);
        if spans::has_comment(b, lo, hi, &leaves) {
            return Err(unsupported("a comment is inside the value"));
        }
        let text = if empty {
            render::scalar(new, None).unwrap_or_default()
        } else {
            let indent = column(b, span.start);
            let mut lines = Vec::new();
            render::block_lines(new, indent, step, &mut lines);
            let joined = lines.join("\n");
            joined[indent.min(joined.len())..].to_string()
        };
        Ok(Splice { lo, hi, text })
    }

    /// Give a map or a list to a key whose value is null (`key:` or `key: null`).
    fn fill_null(&self, null: &Span, parent: Option<&Link<'_>>, new: &Json) -> Result<Splice, EditError> {
        let Some((key, key_col)) = self.block_key(parent) else {
            return Err(unsupported("the null value is not the value of a key of a block map"));
        };
        let colon = self.colon_after(key)?;
        let mut lines = Vec::new();
        render::block_lines(new, key_col + self.step(), self.step(), &mut lines);
        self.splice_after_key_line(null, colon, &lines.join("\n"))
    }

    /// Put the lines under a key that has a null value. An explicit `null` goes away.
    fn splice_after_key_line(&self, null: &Span, colon: usize, lines: &str) -> Result<Splice, EditError> {
        let b = self.bytes();
        let line_end = b[colon..].iter().position(|c| *c == b'\n').map_or(b.len(), |p| colon + p);
        if null.is_empty_scalar() {
            let rest = &self.text[colon..line_end];
            if !rest.trim().is_empty() && !rest.trim_start().starts_with('#') {
                return Err(unsupported("the key has text after the colon"));
            }
            return Ok(Splice { lo: line_end, hi: line_end, text: format!("\n{lines}") });
        }
        if null.end > line_end {
            return Err(unsupported("the null value has more than one line"));
        }
        let rest = &self.text[null.end..line_end];
        if !rest.trim().is_empty() && !rest.trim_start().starts_with('#') {
            return Err(unsupported("the null value has text after it"));
        }
        Ok(Splice { lo: null.start, hi: line_end, text: format!("{rest}\n{lines}") })
    }

    /// The splice that adds the entry for the missing part of a key path (2.13, rows 3 to 6).
    pub(super) fn insert(
        &self,
        depth: usize,
        span: Option<&Span>,
        node: &Node,
        chain: &[Link<'_>],
        path: &[PathStep],
        leaf: Leaf<'_>,
    ) -> Result<Splice, EditError> {
        let mut keys = Vec::new();
        for step in &path[depth..] {
            match step {
                PathStep::Key(k) => keys.push(k.clone()),
                PathStep::Index(_) => return Err(unsupported("the list has no item at this index")),
            }
        }
        let leaf_value = match leaf {
            Leaf::Value(v) => Some(v),
            Leaf::Empty => None,
        };
        let b = self.bytes();
        let step = self.step();
        let Some(span) = span else {
            // The file has no node: only `---`, comments and blank lines (2.13, row 5).
            if keys.len() != 1 {
                return Err(unsupported("a file with no node takes a target of one key"));
            }
            let mut text = String::new();
            if !b.is_empty() && !b.ends_with(b"\n") {
                text.push('\n');
            }
            text.push_str(&render::path_lines(&keys, leaf_value, 0, step).join("\n"));
            text.push('\n');
            return Ok(Splice { lo: b.len(), hi: b.len(), text });
        };
        match (&node.value, &span.kind) {
            (Value::Map(_), Kind::Map { flow: false, pairs }) => {
                let Some((first, _)) = pairs.first() else { return Err(unsupported("the map has no entry")) };
                let indent = column(b, first.start);
                let lines = render::path_lines(&keys, leaf_value, indent, step);
                let end = span.end;
                let (at, lead) = if end > 0 && b[end - 1] == b'\n' {
                    (end, "")
                } else {
                    match b[end..].iter().position(|c| *c == b'\n') {
                        Some(p) => (end + p + 1, ""),
                        None => (b.len(), "\n"),
                    }
                };
                Ok(Splice { lo: at, hi: at, text: format!("{lead}{}\n", lines.join("\n")) })
            }
            (Value::Map(_), Kind::Map { flow: true, pairs }) if pairs.is_empty() => {
                let Some((key, key_col)) = self.block_key(chain.last()) else {
                    return Err(unsupported("the empty flow map is not the value of a key of a block map"));
                };
                let lo = self.colon_after(key)?;
                if spans::has_comment(b, lo, span.end, &[]) {
                    return Err(unsupported("a comment is inside the value"));
                }
                let lines = render::path_lines(&keys, leaf_value, key_col + step, step);
                Ok(Splice { lo, hi: span.end, text: format!("\n{}", lines.join("\n")) })
            }
            (Value::Null, Kind::Scalar { tagged: false, style }) if *style != Style::Block => {
                let Some((key, key_col)) = self.block_key(chain.last()) else {
                    return Err(unsupported("the null value is not the value of a key of a block map"));
                };
                let colon = self.colon_after(key)?;
                let lines = render::path_lines(&keys, leaf_value, key_col + step, step);
                self.splice_after_key_line(span, colon, &lines.join("\n"))
            }
            (Value::Map(_), Kind::Map { flow: true, .. }) => Err(unsupported("the parent is a flow map")),
            _ => Err(unsupported("the parent is not a block map")),
        }
    }

    /// The tree that the file must have after the edit: the tree before, with the new leaf.
    pub(super) fn expected(&self, path: &[PathStep], leaf: Leaf<'_>) -> Option<Node> {
        let mut root = self.node.clone();
        let mut cur = &mut root;
        for step in path {
            match step {
                PathStep::Key(key) => {
                    if matches!(cur.value, Value::Null) {
                        cur.value = Value::Map(Vec::new());
                    }
                    let Value::Map(pairs) = &mut cur.value else { return None };
                    let at = match pairs.iter().position(|(k, _)| k.as_str() == Some(key.as_str())) {
                        Some(at) => at,
                        None => {
                            pairs.push((
                                json_to_node(&Json::Str(key.clone())),
                                Node { line: 0, column: 0, unsafe_tag: false, value: Value::Null },
                            ));
                            pairs.len() - 1
                        }
                    };
                    cur = &mut pairs[at].1;
                }
                PathStep::Index(n) => {
                    let Value::Seq(items) = &mut cur.value else { return None };
                    cur = items.get_mut(usize::try_from(*n).ok()?)?;
                }
            }
        }
        *cur = leaf.node();
        Some(root)
    }
}

/// Verify the result of a splice (2.13, "Verification"): it reads again, the tree is the
/// expected tree, and the bytes outside the span did not change.
pub(super) fn verify(
    before: &str,
    splice: &Splice,
    after: &str,
    expected: &Node,
    max_depth: usize,
) -> Result<(), EditError> {
    if !splice.keeps_outside(before, after) {
        return Err(unsupported("the splice changed a byte outside its span"));
    }
    let tree = yaml::read(after, max_depth)
        .map_err(|e| unsupported(format!("the result does not read again: {} (line {})", e.message, e.line)))?;
    if !same_tree(&tree, expected) {
        return Err(unsupported("the result has a tree that is not the expected tree"));
    }
    Ok(())
}

/// The path of the group in a YAML hosts file: the keys from the top of the file. The search goes
/// in the order of the text, and it looks in `children` at each depth.
pub(super) fn find_group(root: &Node, group: &str) -> Option<Vec<String>> {
    let Value::Map(top) = &root.value else { return None };
    type Level<'a> = (std::slice::Iter<'a, (Node, Node)>, Vec<String>);
    let mut stack: Vec<Level<'_>> = vec![(top.iter(), Vec::new())];
    loop {
        let top_frame = stack.last_mut()?;
        let Some((key, value)) = top_frame.0.next() else {
            stack.pop();
            continue;
        };
        let prefix = top_frame.1.clone();
        let Some(name) = key.as_str() else { continue };
        let mut path = prefix;
        path.push(name.to_string());
        if name == group {
            return Some(path);
        }
        if let Some(children) = value.get("children")
            && let Value::Map(pairs) = &children.value
        {
            path.push("children".to_string());
            stack.push((pairs.iter(), path));
        }
    }
}
