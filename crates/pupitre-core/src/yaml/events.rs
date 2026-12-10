// SPDX-License-Identifier: MIT OR Apache-2.0
//! The YAML path of the reader (2.5): the events of libyaml and the strict layer.

use libyaml_safer::{EventData, MappingStyle, Mark, Parser, ScalarStyle, Scanner, SequenceStyle, TokenData};

use super::build::Builder;
use super::scalar::{Typed, resolve, resolves_to_non_string};
use super::{Node, Reason, Value, YamlError};

fn place(mark: Mark) -> (u32, u32) {
    (
        u32::try_from(mark.line.saturating_add(1)).unwrap_or(u32::MAX),
        u32::try_from(mark.column.saturating_add(1)).unwrap_or(u32::MAX),
    )
}

fn syntax(error: &libyaml_safer::Error) -> YamlError {
    let (line, column) = error.problem_mark().map_or((1, 1), place);
    // The text of the crate names a problem of the syntax, never a value of the file.
    let message = format!("the text is not valid YAML: {}", error.problem());
    YamlError::new(line, column, Reason::Syntax, message)
}

/// The tag `!unsafe` marks a scalar that ansible-core does not trust for templates (2.5).
const UNSAFE: &str = "!unsafe";

/// The tag `!vault` marks a vault value (2.5, 2.6). Only a scalar can have it.
const VAULT: &str = "!vault";

fn refuse_tag(tag: &str, line: u32, column: u32, what: &str) -> YamlError {
    // The tag is a name of the syntax, not a value. Cut a long tag, so that a message stays short.
    let shown: String = tag.chars().take(40).collect();
    YamlError::new(
        line,
        column,
        Reason::Tag,
        format!("the tag {shown} is not valid on {what}: only !unsafe and !vault on a scalar"),
    )
}

fn scalar_node(value: String, style: ScalarStyle, tag: Option<&str>, mark: Mark) -> Result<Node, YamlError> {
    let (line, column) = place(mark);
    let (unsafe_tag, vault_tag) = match tag {
        None => (false, false),
        Some(UNSAFE) => (true, false),
        Some(VAULT) => (false, true),
        Some(other) => return Err(refuse_tag(other, line, column, "a scalar")),
    };
    if let Some(c) = value.chars().find(|c| crate::yaml::text::reason_of(*c).is_some()) {
        return Err(YamlError::new(
            line,
            column,
            Reason::Scalar,
            format!("a scalar has the character U+{:04X}, which 2.4 refuses", u32::from(c)),
        ));
    }
    let plain = style == ScalarStyle::Plain;
    if vault_tag {
        // ansible-core resolves the type of a scalar under `!vault` with the rules of a plain scalar, also
        // when the scalar has quotes. It refuses a value that is not a string: `!vault 5`, `!vault "5"`
        // and `!vault` give an error.
        if resolves_to_non_string(&value) {
            return Err(YamlError::new(line, column, Reason::Tag, "a scalar with !vault is not a string"));
        }
        return Ok(Node { line, column, unsafe_tag: false, value: Value::Vault(value) });
    }
    let typed = if plain {
        resolve(&value)
    } else if unsafe_tag && resolves_to_non_string(&value) {
        // PyYAML resolves the type of a scalar under `!unsafe` with the rules of a plain scalar, also
        // when the scalar has quotes. So `!unsafe "5"` is an integer for Ansible. The reader refuses it.
        return Err(YamlError::new(
            line,
            column,
            Reason::Tag,
            "a quoted or block scalar with !unsafe reads as a number, a boolean, a null or a date in ansible-core",
        ));
    } else {
        Typed::Value(Value::Str(value))
    };
    let value = match typed {
        Typed::Value(v) => v,
        Typed::Merge => return Err(YamlError::new(line, column, Reason::Merge, "a merge key << is not valid")),
        Typed::Equals => {
            return Err(YamlError::new(line, column, Reason::Equals, "the value = of YAML 1.1 is not valid"));
        }
        Typed::Invalid(why) => return Err(YamlError::new(line, column, Reason::Scalar, format!("a scalar is {why}"))),
    };
    Ok(Node { line, column, unsafe_tag, value })
}

/// The crate libyaml-safer panics in some cases where libyaml gives an error or a value. The
/// release build aborts on a panic, so the reader must never give such a text to the crate. The
/// fuzz test `mutated_texts_never_panic` found these cases. Each guard refuses a little more than
/// the crate needs, and says so.
///
/// 1. A text that does not end with U+000A. The crate panics at the end of the text in some cases:
///    a block scalar or a tag before the end, and an escape in a quoted scalar. So a YAML file
///    ends with a line end (2.4: a line ends with U+000A).
/// 2. A tag that a comma follows in a flow collection (`[!a, b]`): the code of the crate has
///    `panic!("TODO")` where libyaml accepts the text. The guard needs a `[` or a `{` in the text.
///    A `!` and its characters up to a separator, then a comma, give the refusal. The guard also
///    refuses a text of a quoted scalar like `"Done!, ok"`, which is a loss that the safety pays for:
///    a tag is refused anyway (2.5).
fn guard_crate_panics(text: &str) -> Result<(), YamlError> {
    if !text.is_empty() && !text.ends_with('\n') {
        let line = u32::try_from(text.matches('\n').count() + 1).unwrap_or(u32::MAX);
        return Err(YamlError::new(line, 1, Reason::Syntax, "a YAML file must end with a line end U+000A"));
    }
    if !text.contains(['[', '{']) {
        return Ok(());
    }
    let mut line = 1u32;
    let mut column = 0u32;
    let mut in_tag = false;
    let mut start = (1u32, 1u32);
    for c in text.chars() {
        column = column.saturating_add(1);
        if in_tag {
            match c {
                ',' => {
                    return Err(YamlError::new(
                        start.0,
                        start.1,
                        Reason::Syntax,
                        "a tag that a comma follows is not valid",
                    ));
                }
                ' ' | '\t' | '\n' | '[' | ']' | '{' | '}' => in_tag = false,
                _ => {}
            }
        } else if c == '!' {
            in_tag = true;
            start = (line, column);
        }
        if c == '\n' {
            line = line.saturating_add(1);
            column = 0;
        }
    }
    Ok(())
}

pub(super) fn read(text: &str, max_depth: usize) -> Result<Node, YamlError> {
    guard_crate_panics(text)?;
    let mut bytes = text.as_bytes();
    let mut parser = Parser::new();
    parser.set_encoding(libyaml_safer::Encoding::Utf8);
    parser.set_input_string(&mut bytes);
    let mut tree = Builder::new(max_depth);
    let mut documents = 0u32;
    loop {
        let event = parser.parse().map_err(|e| syntax(&e))?;
        let (line, column) = place(event.start_mark);
        match event.data {
            EventData::StreamStart { .. } => {}
            EventData::StreamEnd => break,
            EventData::DocumentStart { version_directive, tag_directives, .. } => {
                if version_directive.is_some() || !tag_directives.is_empty() {
                    return Err(YamlError::new(
                        line,
                        column,
                        Reason::Directive,
                        "a directive %YAML or %TAG is not valid",
                    ));
                }
                documents += 1;
                if documents > 1 {
                    return Err(YamlError::new(
                        line,
                        column,
                        Reason::MultipleDocuments,
                        "more than one document is not valid",
                    ));
                }
            }
            EventData::DocumentEnd { implicit } => {
                if !implicit {
                    return Err(YamlError::new(
                        line,
                        column,
                        Reason::DocumentEnd,
                        "a document end marker ... is not valid",
                    ));
                }
            }
            EventData::Alias { .. } => {
                return Err(YamlError::new(line, column, Reason::Alias, "an alias * is not valid"));
            }
            EventData::Scalar { anchor, tag, value, style, .. } => {
                if anchor.is_some() {
                    return Err(YamlError::new(line, column, Reason::Anchor, "an anchor & is not valid"));
                }
                let node = scalar_node(value, style, tag.as_deref(), event.start_mark)?;
                tree.scalar(node)?;
            }
            EventData::SequenceStart { anchor, tag, style, .. } => {
                let _: SequenceStyle = style;
                if anchor.is_some() {
                    return Err(YamlError::new(line, column, Reason::Anchor, "an anchor & is not valid"));
                }
                if let Some(tag) = tag {
                    return Err(refuse_tag(&tag, line, column, "a sequence"));
                }
                tree.open_seq(line, column)?;
            }
            EventData::MappingStart { anchor, tag, style, .. } => {
                let _: MappingStyle = style;
                if anchor.is_some() {
                    return Err(YamlError::new(line, column, Reason::Anchor, "an anchor & is not valid"));
                }
                if let Some(tag) = tag {
                    return Err(refuse_tag(&tag, line, column, "a mapping"));
                }
                tree.open_map(line, column)?;
            }
            EventData::SequenceEnd | EventData::MappingEnd => tree.close()?,
        }
    }
    check_complex_keys(text)?;
    Ok(tree.finish().unwrap_or(Node { line: 1, column: 1, unsafe_tag: false, value: Value::Null }))
}

/// The explicit key `?` gives the same events as a simple key when the key is a scalar. So the
/// events do not show it. The tokens show it: a KEY token that starts at a `?` followed by a blank
/// or a line end is the indicator, not the start of a plain scalar (2.5).
fn check_complex_keys(text: &str) -> Result<(), YamlError> {
    if !text.contains('?') {
        return Ok(());
    }
    let all = text.as_bytes();
    let mut bytes = all;
    let mut scanner = Scanner::new();
    scanner.set_encoding(libyaml_safer::Encoding::Utf8);
    scanner.set_input_string(&mut bytes);
    loop {
        let token = Scanner::scan(&mut scanner).map_err(|e| syntax(&e))?;
        match token.data {
            TokenData::StreamEnd => return Ok(()),
            TokenData::Key => {
                let at = usize::try_from(token.start_mark.index).unwrap_or(usize::MAX);
                let indicator =
                    all.get(at) == Some(&b'?') && all.get(at + 1).is_none_or(|c| matches!(c, b' ' | b'\t' | b'\n'));
                if indicator {
                    let (line, column) = place(token.start_mark);
                    return Err(YamlError::new(line, column, Reason::ComplexKey, "a complex key ? is not valid"));
                }
            }
            _ => {}
        }
    }
}
