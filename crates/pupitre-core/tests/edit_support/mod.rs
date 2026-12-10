// SPDX-License-Identifier: MIT OR Apache-2.0
//! Helpers of the tests of the edit (2.13, 2.14): the limits, a short call of `edit_value`, and a
//! seeded generator.
#![allow(dead_code)]

use pupitre_core::edit::{EditError, EditOutcome, EditRequest, EditTarget, PathStep, edit_value_at};
use pupitre_core::etag::Etag;
use pupitre_core::folder::model::{FileClass, FolderLimits, GroupName, HostName, Layout, RelPath};
use pupitre_core::json::Json;
use pupitre_core::yaml::{Node, Value};

/// The default limits of 6.14.
pub fn limits() -> FolderLimits {
    FolderLimits {
        max_volume_files: 20_000,
        max_volume_bytes: 268_435_456,
        max_file_bytes: 262_144,
        max_file_depth: 12,
        max_inventories: 64,
        max_hosts_per_inventory: 1000,
        max_playbooks: 256,
        max_yaml_depth: 32,
    }
}

/// The layout of the test volumes.
pub fn layout() -> Layout {
    Layout {
        inventories_dir: RelPath::parse("inventories", 16).unwrap(),
        playbooks_dir: RelPath::parse("playbooks", 16).unwrap(),
        excluded_dirs: vec![RelPath::parse("secrets", 16).unwrap()],
    }
}

/// A key path from a list of names. A name that is a number is an index.
pub fn path(steps: &[&str]) -> Vec<PathStep> {
    steps
        .iter()
        .map(|s| match s.parse::<u32>() {
            Ok(n) => PathStep::Index(n),
            Err(_) => PathStep::Key((*s).to_string()),
        })
        .collect()
}

pub fn s(text: &str) -> Json {
    Json::Str(text.to_string())
}

pub fn host(name: &str) -> HostName {
    HostName::parse(name).unwrap()
}

pub fn group(name: &str) -> GroupName {
    GroupName::parse(name).unwrap()
}

/// A request with no etag and no expected value.
pub fn request(target: EditTarget, new: Json) -> EditRequest {
    EditRequest { target, new, expected: None, etag: None }
}

/// A request that carries the etag of the text that the page read.
pub fn with_etag(text: &str, mut request: EditRequest) -> EditRequest {
    request.etag = Some(Etag::of(text.as_bytes()));
    request
}

/// Edit a text with a request. The class is the class of the file. The path has no name of a hosts file, so
/// the text of an inventory file gives its format.
pub fn run(text: Option<&str>, class: FileClass, request: &EditRequest) -> Result<EditOutcome, EditError> {
    run_named("file.yml", text, class, request)
}

/// Edit a text of the file with a name. The name gives the format of a hosts file (2.2).
pub fn run_named(
    name: &str,
    text: Option<&str>,
    class: FileClass,
    request: &EditRequest,
) -> Result<EditOutcome, EditError> {
    let etag = text.map(|t| Etag::of(t.as_bytes()));
    let path = RelPath::parse(name, 16).expect("a path");
    edit_value_at(&path, text.map(str::as_bytes), etag.as_ref(), class, request, &limits())
}

/// The text after a good edit. A refusal or `unchanged` panics.
pub fn written(result: Result<EditOutcome, EditError>) -> String {
    match result {
        Ok(EditOutcome::Written { bytes, .. }) => String::from_utf8(bytes).expect("a text"),
        other => panic!("expected a written edit, got {other:?}"),
    }
}

/// The reason of an `Unsupported` refusal. Any other result panics.
pub fn unsupported_reason(result: Result<EditOutcome, EditError>) -> String {
    match result {
        Err(EditError::Unsupported { reason }) => reason,
        other => panic!("expected edit_unsupported, got {other:?}"),
    }
}

/// A small generator with a fixed seed (xorshift).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n as u64)).unwrap_or(0)
    }

    pub fn chance(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

/// The tree as a text with no place: the check of "nothing else changed".
pub fn dump(node: &Node) -> String {
    match &node.value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => format!("bool:{b}"),
        Value::Int(i) => format!("int:{i}"),
        Value::Float(f) => format!("float:{}", f.to_bits()),
        Value::Timestamp(t) => format!("ts:{t}"),
        Value::Str(s) => format!("str:{s:?}"),
        Value::Vault(s) => format!("vault:{s:?}"),
        Value::Seq(items) => format!("[{}]", items.iter().map(dump).collect::<Vec<_>>().join(",")),
        Value::Map(pairs) => {
            format!(
                "{{{}}}",
                pairs.iter().map(|(k, v)| format!("{}=>{}", dump(k), dump(v))).collect::<Vec<_>>().join(",")
            )
        }
    }
}

pub fn json_dump(value: &Json) -> String {
    match value {
        Json::Null => "null".to_string(),
        Json::Bool(b) => format!("bool:{b}"),
        Json::Int(i) => format!("int:{i}"),
        Json::Str(s) => format!("str:{s:?}"),
        Json::Arr(items) => format!("[{}]", items.iter().map(json_dump).collect::<Vec<_>>().join(",")),
        Json::Obj(members) => {
            format!(
                "{{{}}}",
                members.iter().map(|(k, v)| format!("str:{k:?}=>{}", json_dump(v))).collect::<Vec<_>>().join(",")
            )
        }
    }
}

pub fn node_at<'a>(root: &'a Node, path: &[PathStep]) -> Option<&'a Node> {
    let mut cur = root;
    for step in path {
        cur = match (step, &cur.value) {
            (PathStep::Key(k), Value::Map(_)) => cur.get(k)?,
            (PathStep::Index(i), Value::Seq(items)) => items.get(usize::try_from(*i).ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

/// The tree with the node at `path` replaced by the dump of `new`, as a text.
pub fn dump_with(root: &Node, path: &[PathStep], replacement: &str) -> String {
    fn walk(node: &Node, path: &[PathStep], replacement: &str) -> String {
        let Some((step, rest)) = path.split_first() else { return replacement.to_string() };
        match (step, &node.value) {
            (PathStep::Key(k), Value::Map(pairs)) => format!(
                "{{{}}}",
                pairs
                    .iter()
                    .map(|(key, value)| {
                        let v =
                            if key.as_str() == Some(k.as_str()) { walk(value, rest, replacement) } else { dump(value) };
                        format!("{}=>{}", dump(key), v)
                    })
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            (PathStep::Index(i), Value::Seq(items)) => format!(
                "[{}]",
                items
                    .iter()
                    .enumerate()
                    .map(|(n, item)| if n == usize::try_from(*i).unwrap() {
                        walk(item, rest, replacement)
                    } else {
                        dump(item)
                    })
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            _ => panic!("the path does not lead to a node"),
        }
    }
    walk(root, path, replacement)
}
