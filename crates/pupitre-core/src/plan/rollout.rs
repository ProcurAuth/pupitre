// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rollout of each play (10.15): the keys that shape it, the batches of the selected hosts, and
//! `forks` with its source (10.17).
//!
//! The batches follow `_get_serialized_batches` of ansible-core: the hosts of the play in the
//! order of the play (`order` applies), the `--limit` of the run first, then `serial` (a number, a
//! percent or a list). With `order: shuffle`, or with a `serial` that is a template or is not a
//! number, the plan has no batches: it never guesses.

use std::collections::{BTreeMap, BTreeSet};

use super::pattern::InvView;
use super::playbook::{self, scalar_text};
use super::targets;
use super::types::{ForksSource, Outline, PlayView};
use crate::folder::model::{FileMap, FolderModel, HostName, InventoryName, RelPath};
use crate::json::Json;
use crate::run::OptionSource;
use crate::yaml::{Node, Value};

/// The keys of a play that shape the rollout (10.15).
const KEYS: &[&str] = &["serial", "strategy", "throttle", "order", "max_fail_percentage", "any_errors_fatal"];

/// A key as text: a scalar as it is, a list as `[a, b]`.
fn key_text(node: &Node) -> Option<String> {
    match &node.value {
        Value::Bool(b) => Some(b.to_string()),
        Value::Seq(items) => {
            let parts: Option<Vec<String>> = items.iter().map(key_text).collect();
            parts.map(|p| format!("[{}]", p.join(", ")))
        }
        Value::Null => Some("null".to_string()),
        _ => scalar_text(node),
    }
}

/// `pct_to_int` of ansible-core. `None` when Ansible raises an error.
fn pct_to_int(item: &str, count: usize) -> Option<i64> {
    if item.ends_with('%') {
        let pct: i64 = item.replace('%', "").trim().parse().ok()?;
        let value = ((pct as f64 / 100.0) * count as f64) as i64;
        Some(if value == 0 { 1 } else { value })
    } else {
        item.trim().parse().ok()
    }
}

/// The items of the `serial` of a play: a scalar is a list of one item.
fn serial_items(node: Option<&Node>) -> Option<Vec<String>> {
    let Some(node) = node else { return Some(Vec::new()) };
    match &node.value {
        Value::Seq(items) => items.iter().map(scalar_text).collect(),
        Value::Null => Some(Vec::new()),
        _ => scalar_text(node).map(|t| vec![t]),
    }
}

/// The batches of a play: `hosts` is the list of the hosts of the play in inventory order (the
/// result of the pattern), `selected` the hosts of the run. `None` when the plan cannot tell.
pub fn batches(
    hosts: &[String],
    selected: &BTreeSet<&str>,
    order: Option<&str>,
    serial: Option<&Node>,
) -> Option<Vec<Vec<String>>> {
    let mut list: Vec<String> = hosts.iter().filter(|h| selected.contains(h.as_str())).cloned().collect();
    match order {
        None | Some("inventory") => {}
        Some("reverse_inventory") => list.reverse(),
        Some("sorted") => list.sort(),
        Some("reverse_sorted") => {
            list.sort();
            list.reverse();
        }
        // `shuffle` is random, and another value is an error of Ansible.
        Some(_) => return None,
    }
    let mut items = serial_items(serial)?;
    if items.is_empty() {
        items.push("-1".to_string());
    }
    let total = list.len();
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut at = 0;
    while !list.is_empty() {
        let size = pct_to_int(&items[at], total)?;
        if size <= 0 {
            out.push(std::mem::take(&mut list));
            break;
        }
        let take = usize::try_from(size).unwrap_or(usize::MAX).min(list.len());
        out.push(list.drain(..take).collect());
        at = (at + 1).min(items.len() - 1);
    }
    Some(out)
}

/// The view of an inventory for the patterns, in the order of the hosts of a play (10.10).
pub fn view(inv: &crate::folder::model::InventoryModel, files: &FileMap, max_depth: usize) -> InvView {
    InvView::with_all(inv, &explicit_all(inv, files, max_depth))
}

/// The hosts that a YAML hosts file names directly under `all.hosts`, in the order of the file.
/// Ansible lists them first for the pattern `all`.
fn explicit_all(inv: &crate::folder::model::InventoryModel, files: &FileMap, max_depth: usize) -> Vec<String> {
    use crate::folder::model::HostsFormat;
    if inv.format != Some(HostsFormat::Yaml) {
        return Vec::new();
    }
    let Some(entry) = inv.hosts_file.as_ref().and_then(|p| files.get(p)) else { return Vec::new() };
    let Ok(text) = std::str::from_utf8(&entry.bytes) else { return Vec::new() };
    let Ok(root) = crate::yaml::read(text, max_depth) else { return Vec::new() };
    let hosts = root.get("all").and_then(|a| a.get("hosts")).and_then(Node::as_map);
    hosts.unwrap_or(&[]).iter().filter_map(|(k, _)| k.as_str().map(str::to_string)).collect()
}

/// The rollout of each play of the pair. `selected` are the hosts of the run, `values` the typed
/// values of the names that feed a `hosts:` pattern, and `runner_forks` is `runner.forks` (6.12).
pub fn plays_view(
    outline: &Outline,
    model: &FolderModel,
    files: &FileMap,
    inventory: &InventoryName,
    selected: &[HostName],
    values: &[(String, Json)],
    runner_forks: u32,
) -> Vec<PlayView> {
    let Some(inv) = model.inventories.iter().find(|i| &i.name == inventory) else { return Vec::new() };
    let tp = targets::plan_with(outline, view(inv, files, model.max_yaml_depth), values);
    let docs = playbook::plays(outline, files, model.max_yaml_depth);
    let wanted: BTreeSet<&str> = selected.iter().map(HostName::as_str).collect();
    let forks_row = model.ansible_cfg.iter().rev().find(|r| r.section == "defaults" && r.key == "forks");
    let cfg = RelPath::parse("ansible.cfg", 4).ok();
    let (forks, forks_source) =
        match (forks_row.and_then(|r| r.value.trim().parse::<u32>().ok().map(|v| (v, r.line))), &cfg) {
            (Some((value, line)), Some(file)) => {
                (value, ForksSource { source: OptionSource::File, file: Some(file.clone()), line: Some(line) })
            }
            _ => (runner_forks, ForksSource { source: OptionSource::Pupitre, file: None, line: None }),
        };
    outline
        .plays
        .iter()
        .enumerate()
        .map(|(index, play)| {
            let doc = docs.get(index);
            let mut keys = BTreeMap::new();
            if let Some(doc) = doc {
                for key in KEYS {
                    if let Some(text) = playbook::key(doc, key).and_then(|(n, _)| key_text(n)) {
                        keys.insert((*key).to_string(), text);
                    }
                }
            }
            let target = &tp.plays[index];
            let play_hosts: Vec<String> = target.hosts.iter().map(|i| tp.view.hosts[*i].clone()).collect();
            let order = doc.and_then(|d| playbook::key(d, "order")).and_then(|(n, _)| n.as_str());
            let serial = doc.and_then(|d| playbook::key(d, "serial")).map(|(n, _)| n);
            let batches = if target.unreadable { None } else { batches(&play_hosts, &wanted, order, serial) };
            let batches = batches
                .map(|b| b.into_iter().map(|g| g.iter().filter_map(|h| HostName::parse(h).ok()).collect()).collect())
                .unwrap_or_default();
            PlayView {
                name: play.name.clone(),
                file: outline.playbook.clone(),
                line: doc.map_or(1, |d| d.line),
                keys,
                hosts_expr: play.hosts.clone(),
                batches,
                forks,
                forks_source: forks_source.clone(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yaml;

    fn hosts(n: usize) -> Vec<String> {
        (1..=n).map(|i| format!("h{i}")).collect()
    }

    fn run(n: usize, serial: &str, order: Option<&str>) -> Option<Vec<Vec<String>>> {
        let h = hosts(n);
        let wanted: BTreeSet<&str> = h.iter().map(String::as_str).collect();
        let node = yaml::read(&format!("{serial}\n"), 8).unwrap();
        batches(&h, &wanted, order, if serial.is_empty() { None } else { Some(&node) })
    }

    #[test]
    fn p10_15_no_serial_is_one_batch() {
        assert_eq!(run(3, "", None).unwrap(), [["h1", "h2", "h3"]]);
        assert_eq!(run(3, "0", None).unwrap(), [["h1", "h2", "h3"]]);
    }

    #[test]
    fn p10_15_a_number_a_percent_and_a_list_make_the_batches() {
        assert_eq!(run(5, "2", None).unwrap(), vec![vec!["h1", "h2"], vec!["h3", "h4"], vec!["h5"]]);
        assert_eq!(run(5, "40%", None).unwrap(), vec![vec!["h1", "h2"], vec!["h3", "h4"], vec!["h5"]]);
        assert_eq!(run(5, "1%", None).unwrap().len(), 5);
        assert_eq!(run(6, "[1, 2]", None).unwrap(), vec![vec!["h1"], vec!["h2", "h3"], vec!["h4", "h5"], vec!["h6"]]);
        assert_eq!(run(5, "[1, \"50%\"]", None).unwrap(), vec![vec!["h1"], vec!["h2", "h3"], vec!["h4", "h5"]]);
    }

    #[test]
    fn p10_15_the_order_changes_the_batches_and_shuffle_gives_none() {
        assert_eq!(run(3, "2", Some("reverse_inventory")).unwrap(), vec![vec!["h3", "h2"], vec!["h1"]]);
        assert_eq!(run(3, "2", Some("reverse_sorted")).unwrap(), vec![vec!["h3", "h2"], vec!["h1"]]);
        assert_eq!(run(3, "2", Some("sorted")).unwrap(), vec![vec!["h1", "h2"], vec!["h3"]]);
        assert_eq!(run(3, "2", Some("shuffle")), None);
        assert_eq!(run(3, "\"{{ n }}\"", None), None);
    }

    #[test]
    fn p10_15_the_limit_applies_before_serial() {
        let h = hosts(5);
        let wanted: BTreeSet<&str> = ["h2", "h4", "h5"].into_iter().collect();
        let node = yaml::read("2\n", 8).unwrap();
        assert_eq!(batches(&h, &wanted, None, Some(&node)).unwrap(), vec![vec!["h2", "h4"], vec!["h5"]]);
        assert_eq!(batches(&h, &BTreeSet::new(), None, Some(&node)).unwrap(), Vec::<Vec<String>>::new());
    }
}
