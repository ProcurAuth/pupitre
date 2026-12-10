// SPDX-License-Identifier: MIT OR Apache-2.0
//! The line of the target of an edit (5.16): the line of the value, from 1, in the bytes of the
//! file. The route reads it in the bytes after the edit, or in the current bytes for an edit that
//! changed nothing. For the form `host`, it is the line of the new host.
//!
//! The function reads the file again with the readers that the edit uses. It writes nothing. It
//! gives `None` when the reader cannot place the target. A reader that places the target after a
//! good edit never gives `None`, so the route treats `None` as a defect.

use crate::folder::model::FolderLimits;

use super::digest::{FileKind, read_model};
use super::hosts::format_of;
use super::yaml_edit::{Doc, Located};
use super::{EditTarget, PathStep};

/// The line, from 1, of the byte offset `at`.
fn line_at(bytes: &[u8], at: usize) -> u32 {
    let end = at.min(bytes.len());
    let newlines = bytes[..end].iter().filter(|b| **b == b'\n').count();
    u32::try_from(newlines + 1).unwrap_or(u32::MAX)
}

/// The line of the value at a key path of a YAML file. A block collection starts on the line of its
/// first item, so its value has that line. A scalar or a flow collection has the line of its text.
fn yaml_line(text: &str, path: &[PathStep], limits: &FolderLimits) -> Option<u32> {
    let depth = usize::try_from(limits.max_yaml_depth).unwrap_or(usize::MAX);
    let doc = Doc::parse(text, depth).ok()?;
    match doc.locate(path) {
        Located::Found { span, .. } => Some(line_at(text.as_bytes(), span.start)),
        _ => None,
    }
}

/// The line of the target of an edit in the bytes `bytes` of the file.
pub fn target_line(target: &EditTarget, bytes: &[u8], limits: &FolderLimits) -> Option<u32> {
    match target {
        EditTarget::YamlPath(path) => yaml_line(std::str::from_utf8(bytes).ok()?, path, limits),
        EditTarget::IniHostVar { host, name } => {
            let model = read_model(FileKind::IniHosts, bytes, limits).ok()?;
            let inventory = model.inventories.first()?;
            let host = inventory.hosts.iter().find(|h| h.name == *host)?;
            host.vars.iter().find(|v| v.name == *name).map(|v| v.line)
        }
        EditTarget::IniGroupVar { group, name } => {
            let model = read_model(FileKind::IniHosts, bytes, limits).ok()?;
            let inventory = model.inventories.first()?;
            let group = inventory.groups.iter().find(|g| g.name == *group)?;
            group.vars.iter().find(|v| v.name == *name).map(|v| v.line)
        }
        EditTarget::CfgKey { section, key } => {
            let key = key.to_ascii_lowercase();
            let model = read_model(FileKind::Cfg, bytes, limits).ok()?;
            model.ansible_cfg.iter().find(|r| r.section == *section && r.key == key).map(|r| r.line)
        }
        EditTarget::NewHost { host, .. } => {
            let text = std::str::from_utf8(bytes).ok()?;
            let depth = usize::try_from(limits.max_yaml_depth).unwrap_or(usize::MAX);
            let kind = format_of(text, depth);
            let model = read_model(kind, bytes, limits).ok()?;
            let inventory = model.inventories.first()?;
            inventory.hosts.iter().find(|h| h.name == *host).map(|h| h.line)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::model::{GroupName, HostName};

    fn limits() -> FolderLimits {
        FolderLimits {
            max_volume_files: 10_000,
            max_volume_bytes: 1 << 30,
            max_file_bytes: 1 << 20,
            max_file_depth: 16,
            max_inventories: 100,
            max_hosts_per_inventory: 1000,
            max_playbooks: 1000,
            max_yaml_depth: 16,
        }
    }

    #[test]
    fn p5_16_the_line_of_a_yaml_scalar_is_the_line_of_its_text() {
        let bytes = b"---\nvars:\n  a: 1\n  release: v2\n";
        let target = EditTarget::YamlPath(vec![PathStep::Key("vars".into()), PathStep::Key("release".into())]);
        assert_eq!(target_line(&target, bytes, &limits()), Some(4));
    }

    #[test]
    fn p5_16_the_line_of_a_yaml_path_with_an_index_starts_at_the_play() {
        let bytes = b"- hosts: all\n  vars:\n    x: 1\n- hosts: web\n  vars:\n    y: 2\n";
        let target =
            EditTarget::YamlPath(vec![PathStep::Index(1), PathStep::Key("vars".into()), PathStep::Key("y".into())]);
        assert_eq!(target_line(&target, bytes, &limits()), Some(6));
    }

    #[test]
    fn p5_16_a_yaml_path_that_leads_nowhere_has_no_line() {
        let bytes = b"a: 1\n";
        let target = EditTarget::YamlPath(vec![PathStep::Key("b".into())]);
        assert_eq!(target_line(&target, bytes, &limits()), None);
    }

    #[test]
    fn p5_16_the_line_of_an_ini_host_variable() {
        let bytes = b"[web]\nweb-01 ansible_port=22\nweb-02\n";
        let target =
            EditTarget::IniHostVar { host: HostName::parse("web-01").unwrap(), name: "ansible_port".to_string() };
        assert_eq!(target_line(&target, bytes, &limits()), Some(2));
    }

    #[test]
    fn p5_16_the_line_of_a_cfg_option() {
        let bytes = b"[defaults]\nhost_key_checking = False\nforks = 5\n";
        let target = EditTarget::CfgKey { section: "defaults".into(), key: "forks".into() };
        assert_eq!(target_line(&target, bytes, &limits()), Some(3));
    }

    #[test]
    fn p5_16_the_line_of_a_new_host_in_an_ini_file() {
        let bytes = b"[web]\nweb-01\nweb-03\n";
        let target =
            EditTarget::NewHost { group: GroupName::parse("web").unwrap(), host: HostName::parse("web-03").unwrap() };
        assert_eq!(target_line(&target, bytes, &limits()), Some(3));
    }

    #[test]
    fn p5_16_the_line_of_a_new_host_in_a_yaml_file() {
        let bytes = b"all:\n  children:\n    web:\n      hosts:\n        web-01:\n        web-03:\n";
        let target =
            EditTarget::NewHost { group: GroupName::parse("web").unwrap(), host: HostName::parse("web-03").unwrap() };
        assert_eq!(target_line(&target, bytes, &limits()), Some(6));
    }
}
