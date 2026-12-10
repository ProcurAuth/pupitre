// SPDX-License-Identifier: MIT OR Apache-2.0
//! A new host in a group of a hosts file (2.13, the last form).

use crate::folder::model::{FolderLimits, GroupName, HostName, RelPath};
use crate::json::Json;
use crate::yaml::{self, Value};

use super::digest::{Digest, FileKind, read_model};
use super::ini_edit;
use super::values::unsupported;
use super::yaml_edit::{Doc, Leaf, Located, find_group, verify};
use super::{EditError, EditOutcome, PathStep};

/// The format of a hosts file that the edit knows only by its text. A file with a mapping, or
/// with a `---` line and no node, is YAML. Another text is INI.
pub(super) fn format_of(text: &str, depth: usize) -> FileKind {
    match yaml::read(text, depth) {
        Ok(node) => match node.value {
            Value::Map(_) => FileKind::YamlHosts,
            Value::Null if text.lines().any(|l| l.trim_end() == "---") => FileKind::YamlHosts,
            _ => FileKind::IniHosts,
        },
        Err(_) => FileKind::IniHosts,
    }
}

/// The format of a hosts file from its name (2.2): `hosts.yml` and `hosts.yaml` are YAML, `hosts` and
/// `hosts.ini` are INI. Another name gives `None`.
pub(super) fn format_of_name(path: &RelPath) -> Option<FileKind> {
    match path.segments().last()? {
        "hosts.yml" | "hosts.yaml" => Some(FileKind::YamlHosts),
        "hosts" | "hosts.ini" => Some(FileKind::IniHosts),
        _ => None,
    }
}

/// True when the bytes of an inventory file are an INI hosts file: the folder reader accepts them as
/// INI and refuses them as YAML, and the text has a line that is not a blank line or a comment. The
/// sniffing of `format_of` is not enough here, because an INI line such as `web-01 note="a: b"` is a
/// YAML mapping. An empty file, or a file with comments only, has no format, so a YAML edit can start it.
pub(super) fn is_ini_hosts(bytes: &[u8], limits: &FolderLimits) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else { return false };
    text.lines().any(|l| !ini_edit::is_skipped(l.trim()))
        && read_model(FileKind::IniHosts, bytes, limits).is_ok()
        && read_model(FileKind::YamlHosts, bytes, limits).is_err()
}

/// Add a host to a group (2.13). `current` is the hosts file. `named` is the format that the name of
/// the file gives, or `None` when the caller has no name: the text then decides.
pub(super) fn add_host(
    current: Option<&[u8]>,
    named: Option<FileKind>,
    group: &GroupName,
    host: &HostName,
    depth: usize,
    limits: &FolderLimits,
) -> Result<EditOutcome, EditError> {
    let bytes = current.ok_or_else(|| unsupported("the hosts file does not exist"))?;
    let text = std::str::from_utf8(bytes).map_err(|_| unsupported("the file is not a UTF-8 text"))?;
    let name = Json::Str(host.as_str().to_string());
    match named.unwrap_or_else(|| format_of(text, depth)) {
        FileKind::IniHosts => {
            let done = ini_edit::add_host(bytes, group, host, limits)?;
            Ok(EditOutcome::Written { bytes: done.bytes, value: done.value })
        }
        FileKind::YamlHosts => {
            let model = read_model(FileKind::YamlHosts, bytes, limits)?;
            let before = Digest::of(&model);
            let Some(expected_digest) = before.with_host(group.as_str(), host.as_str()) else {
                return Err(EditError::AlreadyExists);
            };
            let doc = Doc::parse(text, depth)?;
            let mut keys: Vec<String> = match find_group(doc.node(), group.as_str()) {
                Some(path) => path,
                None if group.as_str() == "all" => vec!["all".to_string()],
                None => vec!["all".to_string(), "children".to_string(), group.as_str().to_string()],
            };
            keys.push("hosts".to_string());
            keys.push(host.as_str().to_string());
            let path: Vec<PathStep> = keys.into_iter().map(PathStep::Key).collect();
            let splice = match doc.locate(&path) {
                Located::Found { .. } => return Err(EditError::AlreadyExists),
                Located::Missing { depth: at, span, node, chain } => {
                    doc.insert(at, span, node, &chain, &path, Leaf::Empty)?
                }
                Located::Blocked(reason) => return Err(unsupported(reason)),
            };
            let expected = doc
                .expected(&path, Leaf::Empty)
                .ok_or_else(|| unsupported("the target cannot be placed in the tree"))?;
            let after = splice.apply(text);
            verify(text, &splice, &after, &expected, depth)?;
            let after_model = read_model(FileKind::YamlHosts, after.as_bytes(), limits)?;
            if Digest::of(&after_model) != expected_digest {
                return Err(unsupported("the result has a tree that is not the expected tree"));
            }
            Ok(EditOutcome::Written { bytes: after.into_bytes(), value: name })
        }
        FileKind::Cfg => Err(unsupported("a hosts file is not ansible.cfg")),
    }
}
