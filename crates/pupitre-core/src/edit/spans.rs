// SPDX-License-Identifier: MIT OR Apache-2.0
//! The byte spans of the nodes of a YAML text (2.13).
//!
//! The strict reader of 2.5 gives the line and the column of a node. A splice needs the byte
//! span of the node. This module reads the events of the same YAML crate again and keeps the
//! start and the end of each node. It reads a text that the strict reader accepted. The tree of
//! spans has the same shape as the tree of the reader.

use libyaml_safer::{EventData, Parser, ScalarStyle, SequenceStyle};

/// The style of a scalar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Style {
    Plain,
    Single,
    Double,
    /// A literal or folded block scalar.
    Block,
}

/// The kind of a node, with its children.
#[derive(Debug, Clone)]
pub(super) enum Kind {
    /// A scalar. `tagged` is true for a scalar under `!vault` or `!unsafe`.
    Scalar { style: Style, tagged: bool },
    /// A sequence.
    Seq { flow: bool, items: Vec<Span> },
    /// A mapping.
    Map { flow: bool, pairs: Vec<(Span, Span)> },
}

/// A node with its byte span: `start..end`. The end of a block collection is the end of its
/// last scalar. The end of a flow collection is after its closing bracket.
#[derive(Debug, Clone)]
pub(super) struct Span {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
}

impl Span {
    /// True for a collection in flow style.
    pub(super) fn is_flow(&self) -> bool {
        matches!(self.kind, Kind::Seq { flow: true, .. } | Kind::Map { flow: true, .. })
    }

    /// True for a scalar with no text: the value of `key:` and the item of `-`.
    pub(super) fn is_empty_scalar(&self) -> bool {
        matches!(self.kind, Kind::Scalar { .. }) && self.start == self.end
    }
}

/// The tree of spans of a text.
pub(super) struct Tree {
    /// The root, or `None` when the text has no node.
    pub root: Option<Span>,
    /// The indent step of the text: the difference between the column of a key and the column
    /// of the first key of its block value. `None` when the text shows none.
    pub step: Option<usize>,
}

enum Frame {
    Seq { start: usize, flow: bool, items: Vec<Span> },
    Map { start: usize, flow: bool, pairs: Vec<(Span, Span)>, pending: Option<Span> },
}

/// The column of a byte offset: the bytes from the start of its line.
pub(super) fn column(bytes: &[u8], at: usize) -> usize {
    at - line_start(bytes, at)
}

/// The offset of the start of the line of `at`.
pub(super) fn line_start(bytes: &[u8], at: usize) -> usize {
    bytes[..at.min(bytes.len())].iter().rposition(|b| *b == b'\n').map_or(0, |p| p + 1)
}

fn index(mark: libyaml_safer::Mark) -> usize {
    usize::try_from(mark.index).unwrap_or(usize::MAX)
}

fn attach(stack: &mut [Frame], root: &mut Option<Span>, node: Span) {
    match stack.last_mut() {
        None => *root = Some(node),
        Some(Frame::Seq { items, .. }) => items.push(node),
        Some(Frame::Map { pairs, pending, .. }) => match pending.take() {
            None => *pending = Some(node),
            Some(key) => pairs.push((key, node)),
        },
    }
}

/// Read the spans of a text that the strict reader accepted. The text ends with U+000A, or it is
/// empty: the caller checks it, because the crate can panic on another text. A failure gives a
/// short reason.
pub(super) fn read(text: &str) -> Result<Tree, String> {
    if !text.is_empty() && !text.ends_with('\n') {
        return Err("the YAML text does not end with a line end".to_string());
    }
    let bytes = text.as_bytes();
    let mut input = bytes;
    let mut parser = Parser::new();
    parser.set_encoding(libyaml_safer::Encoding::Utf8);
    parser.set_input_string(&mut input);
    let mut stack: Vec<Frame> = Vec::new();
    let mut root: Option<Span> = None;
    let mut step: Option<usize> = None;
    loop {
        let event = parser.parse().map_err(|e| format!("the YAML text does not read again: {}", e.problem()))?;
        let start = index(event.start_mark);
        let end = index(event.end_mark);
        if start > bytes.len() || end > bytes.len() {
            return Err("a span is outside the text".to_string());
        }
        match event.data {
            EventData::StreamStart { .. } | EventData::DocumentStart { .. } | EventData::DocumentEnd { .. } => {}
            EventData::StreamEnd => break,
            EventData::Alias { .. } => return Err("the YAML text has an alias".to_string()),
            EventData::Scalar { tag, style, .. } => {
                let style = match style {
                    ScalarStyle::SingleQuoted => Style::Single,
                    ScalarStyle::DoubleQuoted => Style::Double,
                    ScalarStyle::Literal | ScalarStyle::Folded => Style::Block,
                    ScalarStyle::Any | ScalarStyle::Plain => Style::Plain,
                    _ => return Err("the YAML text has a scalar style that the edit does not know".to_string()),
                };
                let node = Span { start, end, kind: Kind::Scalar { style, tagged: tag.is_some() } };
                attach(&mut stack, &mut root, node);
            }
            EventData::SequenceStart { style, .. } => {
                let flow = style == SequenceStyle::Flow;
                note_step(&stack, bytes, start, flow, &mut step);
                stack.push(Frame::Seq { start, flow, items: Vec::new() });
            }
            EventData::MappingStart { style, .. } => {
                let flow = style == libyaml_safer::MappingStyle::Flow;
                note_step(&stack, bytes, start, flow, &mut step);
                stack.push(Frame::Map { start, flow, pairs: Vec::new(), pending: None });
            }
            EventData::SequenceEnd => {
                let Some(Frame::Seq { start: s, flow, items }) = stack.pop() else {
                    return Err("the end of a sequence that is not open".to_string());
                };
                let node_end = if flow { end } else { items.last().map_or(s, |i| i.end) };
                attach(&mut stack, &mut root, Span { start: s, end: node_end, kind: Kind::Seq { flow, items } });
            }
            EventData::MappingEnd => {
                let Some(Frame::Map { start: s, flow, pairs, .. }) = stack.pop() else {
                    return Err("the end of a mapping that is not open".to_string());
                };
                let node_end = if flow { end } else { pairs.last().map_or(s, |(_, v)| v.end) };
                attach(&mut stack, &mut root, Span { start: s, end: node_end, kind: Kind::Map { flow, pairs } });
            }
        }
    }
    if !stack.is_empty() {
        return Err("a collection is not closed".to_string());
    }
    Ok(Tree { root, step })
}

fn note_step(stack: &[Frame], bytes: &[u8], start: usize, flow: bool, step: &mut Option<usize>) {
    if flow || step.is_some() {
        return;
    }
    if let Some(Frame::Map { pending: Some(key), flow: false, .. }) = stack.last() {
        let key_col = column(bytes, key.start);
        let node_col = column(bytes, start);
        if node_col > key_col {
            *step = Some(node_col - key_col);
        }
    }
}

/// The scalars of a subtree, in the order of the text: keys and values.
pub(super) fn leaves(node: &Span) -> Vec<&Span> {
    let mut out = Vec::new();
    let mut stack: Vec<&Span> = vec![node];
    while let Some(n) = stack.pop() {
        match &n.kind {
            Kind::Scalar { .. } => out.push(n),
            Kind::Seq { items, .. } => stack.extend(items.iter().rev()),
            Kind::Map { pairs, .. } => {
                for (k, v) in pairs.iter().rev() {
                    stack.push(v);
                    stack.push(k);
                }
            }
        }
    }
    out
}

/// True when the bytes `lo..hi` hold a comment: a `#` outside each scalar of `leaves`.
pub(super) fn has_comment(bytes: &[u8], lo: usize, hi: usize, leaves: &[&Span]) -> bool {
    let mut at = lo;
    for leaf in leaves {
        if leaf.end <= lo || leaf.start >= hi {
            continue;
        }
        if leaf.start > at && bytes[at..leaf.start.min(hi)].contains(&b'#') {
            return true;
        }
        at = at.max(leaf.end);
    }
    at < hi && bytes[at..hi].contains(&b'#')
}
