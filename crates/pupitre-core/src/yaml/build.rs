// SPDX-License-Identifier: MIT OR Apache-2.0
//! The tree builder. The YAML path and the JSON path both use it, so a mapping has the same
//! rules of keys in both. The tree builder has an explicit stack, so a deep text uses no deep call stack.

use std::collections::HashSet;

use super::{Node, Reason, Value, YamlError};

/// The identity of a key as Python compares it: `1`, `1.0` and `true` are one key in a `dict`.
#[derive(Debug, PartialEq, Eq, Hash)]
enum KeyIdentity {
    Null,
    Number(i128),
    FloatBits(u64),
    Text(String),
}

fn identity(key: &Node) -> Result<KeyIdentity, YamlError> {
    let refuse = |message: &str| YamlError::new(key.line, key.column, Reason::KeyType, message);
    Ok(match &key.value {
        Value::Null => KeyIdentity::Null,
        Value::Bool(b) => KeyIdentity::Number(i128::from(*b)),
        Value::Int(i) => KeyIdentity::Number(*i),
        Value::Float(f) => {
            if f.is_nan() {
                return Err(refuse("a key that is NaN is not valid"));
            }
            if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e30 {
                // The cast is exact: the value is an integer below 1e30.
                #[allow(clippy::cast_possible_truncation)]
                KeyIdentity::Number(*f as i128)
            } else {
                KeyIdentity::FloatBits(f.to_bits())
            }
        }
        Value::Timestamp(_) => return Err(refuse("a key that is a date or a time is not valid")),
        Value::Str(s) => KeyIdentity::Text(s.clone()),
        Value::Vault(_) => return Err(refuse("a key that is a vault value is not valid")),
        Value::Seq(_) | Value::Map(_) => {
            return Err(YamlError::new(key.line, key.column, Reason::ComplexKey, "a key that is not a scalar"));
        }
    })
}

enum Frame {
    Seq { line: u32, column: u32, items: Vec<Node> },
    Map { line: u32, column: u32, pairs: Vec<(Node, Node)>, pending: Option<Node>, seen: HashSet<KeyIdentity> },
}

/// The tree builder.
pub(crate) struct Builder {
    stack: Vec<Frame>,
    root: Option<Node>,
    max_depth: usize,
}

impl Builder {
    pub(crate) fn new(max_depth: usize) -> Builder {
        Builder { stack: Vec::new(), root: None, max_depth }
    }

    /// True when the next node is the key of a mapping.
    pub(crate) fn in_key_position(&self) -> bool {
        matches!(self.stack.last(), Some(Frame::Map { pending: None, .. }))
    }

    fn check_open(&self, line: u32, column: u32) -> Result<(), YamlError> {
        if self.in_key_position() {
            return Err(YamlError::new(line, column, Reason::ComplexKey, "a key that is not a scalar"));
        }
        if self.stack.len() >= self.max_depth {
            return Err(YamlError::new(
                line,
                column,
                Reason::Depth,
                format!("the depth is above limits.max_yaml_depth ({})", self.max_depth),
            ));
        }
        Ok(())
    }

    pub(crate) fn open_seq(&mut self, line: u32, column: u32) -> Result<(), YamlError> {
        self.check_open(line, column)?;
        self.stack.push(Frame::Seq { line, column, items: Vec::new() });
        Ok(())
    }

    pub(crate) fn open_map(&mut self, line: u32, column: u32) -> Result<(), YamlError> {
        self.check_open(line, column)?;
        self.stack.push(Frame::Map { line, column, pairs: Vec::new(), pending: None, seen: HashSet::new() });
        Ok(())
    }

    /// Close the collection on the top of the stack and give it to its parent.
    pub(crate) fn close(&mut self) -> Result<(), YamlError> {
        let node = match self.stack.pop() {
            Some(Frame::Seq { line, column, items }) => {
                Node { line, column, unsafe_tag: false, value: Value::Seq(items) }
            }
            Some(Frame::Map { line, column, pairs, .. }) => {
                Node { line, column, unsafe_tag: false, value: Value::Map(pairs) }
            }
            None => return Err(YamlError::new(1, 1, Reason::Syntax, "the end of a collection that is not open")),
        };
        self.add(node)
    }

    /// Add a scalar.
    pub(crate) fn scalar(&mut self, node: Node) -> Result<(), YamlError> {
        self.add(node)
    }

    fn add(&mut self, node: Node) -> Result<(), YamlError> {
        match self.stack.last_mut() {
            None => {
                self.root = Some(node);
                Ok(())
            }
            Some(Frame::Seq { items, .. }) => {
                items.push(node);
                Ok(())
            }
            Some(Frame::Map { pairs, pending, seen, .. }) => match pending.take() {
                None => {
                    let id = identity(&node)?;
                    if !seen.insert(id) {
                        return Err(YamlError::new(
                            node.line,
                            node.column,
                            Reason::DuplicateKey,
                            "a key occurs two times in one mapping",
                        ));
                    }
                    *pending = Some(node);
                    Ok(())
                }
                Some(key) => {
                    pairs.push((key, node));
                    Ok(())
                }
            },
        }
    }

    /// The root, when the tree holds a complete tree.
    pub(crate) fn finish(self) -> Option<Node> {
        if self.stack.is_empty() { self.root } else { None }
    }
}
