// SPDX-License-Identifier: MIT OR Apache-2.0
//! The strict YAML reader (2.5): a pinned YAML event crate and a strict layer, with
//! the line of each node (8.9).
//!
//! The crate `libyaml-safer` is a port of libyaml, the parser that
//! PyYAML and ansible-core use. So the two readers split a text into the same events. This module
//! then does three things.
//!
//! 1. It refuses each text that breaks 2.4, and each construct that 2.5 lists.
//! 2. It gives the type of a plain scalar with the rules of YAML 1.1, as Ansible does.
//! 3. It reads a text that is valid JSON as JSON. `from_yaml` of ansible-core tries JSON first,
//!    so a text like `1e3` is a float for Ansible and a string for a pure YAML parser.
//!
//! The reader gives a tree of [`Node`]. It never repairs a text, and it never reads a file, the
//! network or the environment. A deep text gives an error, never a stack overflow: the code has
//! no recursion on the depth of the text.

mod build;
mod events;
mod float;
mod json;
mod scalar;
pub mod text;

pub use float::float_text;

#[cfg(test)]
mod parity;

use std::fmt;

/// One node of the tree, with its place in the text.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// The line of the start of the node, from 1.
    pub line: u32,
    /// The column of the start of the node, from 1. It counts characters.
    pub column: u32,
    /// True when ansible-core does not trust the text of the node for templates: the node has the
    /// tag `!unsafe`, or it is a name of a JSON object. It matters for a string only.
    pub unsafe_tag: bool,
    /// The value.
    pub value: Value,
}

/// The value of a node. The scalars have the types of YAML 1.1.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `null`, `~` or an empty value.
    Null,
    /// `true`, `yes`, `on`, `false`, `no`, `off` and their cases (YAML 1.1).
    Bool(bool),
    /// An integer: decimal, `0b`, `0x`, an octal with a leading zero, or sexagesimal. A JSON text
    /// gives the decimal form only.
    Int(i128),
    /// A float. NaN has one value for each bit pattern, so a test compares the bits.
    Float(f64),
    /// A timestamp. A date with no time keeps its text. A value with a time keeps no text.
    Timestamp(String),
    /// A string.
    Str(String),
    /// A vault value: a scalar with the tag `!vault` (2.6). The text is cipher text. The reader never
    /// decrypts it, and a log never holds it.
    Vault(String),
    /// A sequence.
    Seq(Vec<Node>),
    /// A mapping, in the order of the text. A key is a scalar, and it occurs one time.
    Map(Vec<(Node, Node)>),
}

impl Node {
    /// The text, when the value is a string.
    pub fn as_str(&self) -> Option<&str> {
        match &self.value {
            Value::Str(text) => Some(text),
            _ => None,
        }
    }

    /// The items, when the value is a sequence.
    pub fn as_seq(&self) -> Option<&[Node]> {
        match &self.value {
            Value::Seq(items) => Some(items),
            _ => None,
        }
    }

    /// The pairs, when the value is a mapping.
    pub fn as_map(&self) -> Option<&[(Node, Node)]> {
        match &self.value {
            Value::Map(pairs) => Some(pairs),
            _ => None,
        }
    }

    /// The value of a key of a mapping. The key is a string.
    pub fn get(&self, key: &str) -> Option<&Node> {
        self.as_map()?.iter().find(|(k, _)| k.as_str() == Some(key)).map(|(_, v)| v)
    }
}

/// The closed list of the reasons of a refusal. Each reason has a code that a test and a log
/// line can name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reason {
    /// The text breaks 2.4.
    Text,
    /// The text is not valid YAML.
    Syntax,
    /// A directive: `%YAML` or `%TAG`.
    Directive,
    /// More than one document.
    MultipleDocuments,
    /// A document end marker `...`.
    DocumentEnd,
    /// An anchor `&`.
    Anchor,
    /// An alias `*`.
    Alias,
    /// A merge key `<<`.
    Merge,
    /// The value `=` of YAML 1.1.
    Equals,
    /// A tag other than `!unsafe` and `!vault` on a scalar, a tag on a sequence or a mapping, or `!vault` on a
    /// scalar that is not a string.
    Tag,
    /// A complex key: `?`, or a key that is not a scalar.
    ComplexKey,
    /// A key that occurs two times in one mapping.
    DuplicateKey,
    /// A key that the reader cannot compare as Python does: a timestamp or a NaN.
    KeyType,
    /// The depth is above the limit.
    Depth,
    /// A scalar that PyYAML types and cannot build, or a scalar with a character that 2.4 refuses.
    Scalar,
    /// A text that ansible-core reads as JSON, and that the reader refuses.
    Json,
}

impl Reason {
    /// The code of the reason.
    pub fn code(self) -> &'static str {
        match self {
            Reason::Text => "text",
            Reason::Syntax => "syntax",
            Reason::Directive => "directive",
            Reason::MultipleDocuments => "multiple_documents",
            Reason::DocumentEnd => "document_end",
            Reason::Anchor => "anchor",
            Reason::Alias => "alias",
            Reason::Merge => "merge_key",
            Reason::Equals => "equals_value",
            Reason::Tag => "tag",
            Reason::ComplexKey => "complex_key",
            Reason::DuplicateKey => "duplicate_key",
            Reason::KeyType => "key_type",
            Reason::Depth => "depth",
            Reason::Scalar => "scalar",
            Reason::Json => "json",
        }
    }
}

/// A refusal of the reader: the line, the column and the reason (2.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlError {
    /// The line, from 1.
    pub line: u32,
    /// The column, from 1.
    pub column: u32,
    /// The reason.
    pub reason: Reason,
    /// The message, a fixed English text. It never holds a value of the file.
    pub message: String,
}

impl YamlError {
    pub(crate) fn new(line: u32, column: u32, reason: Reason, message: impl Into<String>) -> YamlError {
        YamlError { line, column, reason, message: message.into() }
    }
}

impl fmt::Display for YamlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({}, column {})", self.message, self.reason.code(), self.column)
    }
}

impl std::error::Error for YamlError {}

/// The depth bound of 6.14 (`limits.max_yaml_depth`).
pub const DEFAULT_MAX_DEPTH: usize = 32;

/// Read the text of one YAML file with the rules of 2.5.
///
/// `max_depth` is `limits.max_yaml_depth`: the most levels of sequences and mappings inside each
/// other. The reader checks the depth while it reads, so a deep text gives the reason `Depth` and
/// never uses a deep stack. An empty text, or a text with only comments, is the document `null`,
/// as in PyYAML.
pub fn read(text: &str, max_depth: usize) -> Result<Node, YamlError> {
    if let Err(problem) = text::check(text) {
        return Err(YamlError::new(problem.line, problem.column, Reason::Text, problem.reason.message()));
    }
    // ansible-core tries JSON first (`from_yaml`). A text that Python reads as JSON has the tree of
    // JSON, so the reader gives that tree. It refuses the JSON that it cannot hold with the same
    // strictness: NaN, a repeated name, a name of the form `__ansible_*`, and the other cases of
    // `json.rs`.
    match json::read(text, max_depth) {
        json::Outcome::Tree(node) => return Ok(node),
        json::Outcome::Refused(error) => return Err(error),
        json::Outcome::NotJson => {}
    }
    events::read(text, max_depth)
}

#[cfg(test)]
mod tests;
