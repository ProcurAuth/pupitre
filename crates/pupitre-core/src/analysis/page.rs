// SPDX-License-Identifier: MIT OR Apache-2.0
//! The data of the Rules page (9.14, 5.18, 12.18): a pure function. The server calls it for
//! `GET /api/rules`. The page has no other source for these lists.

use std::collections::BTreeMap;

use super::AnalysisConfig;
use super::lists::{FORBIDDEN_KEYWORDS, PUPITRE_VARIABLES, REFUSED_VARIABLES};
use super::rule::Rule;
use crate::folder::model::Layout;
use crate::json::Json;
use crate::problem::Problem;

fn entry(path: String, meaning: &str) -> Json {
    Json::object([("path", Json::Str(path)), ("meaning", Json::str(meaning))])
}

/// The expected layout of the Ansible folder (2.2), with the places of the keys of 6.10.
fn layout_json(layout: &Layout) -> Json {
    let inventories = layout.inventories_dir.as_str();
    let playbooks = layout.playbooks_dir.as_str();
    let mut entries = vec![
        entry("ansible.cfg".to_string(), "The settings of the folder."),
        entry(
            format!("{inventories}/<inventory>/hosts.yml"),
            "The hosts file of an inventory: hosts.yml, hosts.yaml, hosts or hosts.ini.",
        ),
        entry(format!("{inventories}/<inventory>/group_vars/"), "A file or a folder of files for each group."),
        entry(format!("{inventories}/<inventory>/host_vars/"), "A file or a folder of files for each host."),
        entry(format!("{playbooks}/**"), "The playbooks, in any folder below."),
        entry("roles/<role>/**".to_string(), "The roles."),
        entry("templates/**".to_string(), "The templates."),
    ];
    for excluded in &layout.excluded_dirs {
        entries.push(entry(format!("{}/", excluded.as_str()), "Pupitre never lists, reads or copies this folder."));
    }
    Json::object([("entries", Json::Arr(entries))])
}

/// The data of `GET /api/rules` (5.18). `problems` are the problems of all the refused files at the time
/// of the request: the problems of `analyse`, of `folder::read` and of the scan of the folder.
/// `config` gives the two permitted lists, and `layout` gives the places of 2.2.
pub fn rules_page<'a>(
    problems: impl IntoIterator<Item = &'a Problem>,
    config: &AnalysisConfig,
    layout: &Layout,
) -> Json {
    let mut files_by_rule: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for problem in problems {
        files_by_rule.entry(problem.rule.as_str()).or_default().push(problem.file.as_str());
    }
    let rules = Rule::ALL
        .iter()
        .map(|rule| {
            let mut files: Vec<String> =
                files_by_rule.get(rule.id()).map(|v| v.iter().map(|f| (*f).to_string()).collect()).unwrap_or_default();
            files.sort();
            files.dedup();
            Json::object([
                ("id", Json::str(rule.id())),
                ("name", Json::str(rule.name())),
                ("why", Json::str(rule.why())),
                ("change", Json::str(rule.change())),
                ("files", Json::Arr(files.into_iter().map(Json::Str).collect())),
            ])
        })
        .collect();
    let keywords = FORBIDDEN_KEYWORDS
        .iter()
        .map(|k| {
            Json::object([
                ("keyword", Json::str(k.keyword)),
                ("rule", Json::str(k.rule.id())),
                ("why", Json::str(k.why)),
            ])
        })
        .collect();
    let variables = REFUSED_VARIABLES
        .iter()
        .map(|v| Json::object([("name", Json::str(v.name)), ("why", Json::str(v.why))]))
        .collect();
    let pupitre = PUPITRE_VARIABLES
        .iter()
        .map(|v| {
            Json::object([
                ("name", Json::str(v.name)),
                ("type", Json::str(v.kind)),
                ("meaning", Json::str(v.meaning)),
                ("read", Json::str(v.read)),
            ])
        })
        .collect();
    let strings = |list: &[String]| Json::Arr(list.iter().map(|s| Json::str(s.as_str())).collect());
    Json::object([
        ("rules", Json::Arr(rules)),
        ("modules", strings(&config.modules)),
        ("lookups", strings(&config.lookups)),
        ("forbidden_keywords", Json::Arr(keywords)),
        ("refused_variables", Json::Arr(variables)),
        ("pupitre_variables", Json::Arr(pupitre)),
        ("layout", layout_json(layout)),
    ])
}
