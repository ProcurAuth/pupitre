// SPDX-License-Identifier: MIT OR Apache-2.0
//! The data of the Rules page (9.14, 5.18) and the agreement of the code with the tables of part 9
//! in `docs/09-safe-subset.md`: the rule table of 9.3, the keywords of 9.4, the variables of 9.5 and
//! the reserved names of 9.10.

mod analysis_support;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use analysis_support::{config, layout, limits, texts};
use pupitre_core::Json;
use pupitre_core::analysis::{FORBIDDEN_KEYWORDS, PUPITRE_VARIABLES, REFUSED_VARIABLES, Rule, analyse, rules_page};

fn spec() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/09-safe-subset.md");
    fs::read_to_string(path).expect("docs/09-safe-subset.md")
}

/// The rows of the first table after the line that starts with `anchor`, as cells without backticks.
fn table(text: &str, anchor: &str) -> Vec<Vec<String>> {
    let start = text.find(anchor).unwrap_or_else(|| panic!("no {anchor}"));
    let mut rows = Vec::new();
    for line in text[start..].lines().skip(1) {
        if line.starts_with('|') {
            let cells: Vec<String> =
                line.trim().trim_matches('|').split('|').map(|c| c.trim().replace('`', "")).collect();
            if cells.iter().all(|c| c.chars().all(|ch| ch == '-' || ch == ' ')) {
                continue;
            }
            rows.push(cells);
        } else if !rows.is_empty() {
            break;
        }
    }
    rows.remove(0);
    rows
}

#[test]
fn p9_3_the_rules_have_the_text_of_the_table_of_the_spec() {
    let spec = spec();
    let rows = table(&spec, "### 9.3 The rules");
    assert_eq!(rows.len(), Rule::ALL.len());
    for (row, rule) in rows.iter().zip(Rule::ALL) {
        let (id, name) = row[0].split_once(' ').unwrap();
        assert_eq!(id, rule.id());
        assert_eq!(name, rule.name(), "{id}");
        assert_eq!(row[2], rule.why(), "{id} why");
        assert_eq!(row[3], rule.change(), "{id} change");
    }
}

#[test]
fn p9_4_the_forbidden_keywords_are_the_table_of_the_spec() {
    let rows = table(&spec(), "### 9.4 Forbidden keywords");
    assert_eq!(rows.len(), FORBIDDEN_KEYWORDS.len());
    for (row, k) in rows.iter().zip(FORBIDDEN_KEYWORDS) {
        assert_eq!((row[0].as_str(), row[1].as_str(), row[2].as_str()), (k.keyword, k.rule.id(), k.why));
    }
}

#[test]
fn p9_5_the_refused_variables_are_the_table_of_the_spec() {
    let rows = table(&spec(), "### 9.5 Refused connection variables");
    assert_eq!(rows.len(), REFUSED_VARIABLES.len());
    for (row, v) in rows.iter().zip(REFUSED_VARIABLES) {
        assert_eq!((row[0].as_str(), row[1].as_str()), (v.name, v.why));
    }
}

#[test]
fn p9_10_the_reserved_names_are_the_table_of_the_spec() {
    let rows = table(&spec(), "### 9.10 Reserved names");
    assert_eq!(rows.len(), PUPITRE_VARIABLES.len());
    for (row, v) in rows.iter().zip(PUPITRE_VARIABLES) {
        assert_eq!(
            (row[0].as_str(), row[1].as_str(), row[2].as_str(), row[3].as_str()),
            (v.name, v.kind, v.meaning, v.read)
        );
    }
}

fn get<'a>(json: &'a Json, key: &str) -> &'a Json {
    json.as_object().and_then(|o| o.get(key)).unwrap_or_else(|| panic!("no member {key}"))
}

fn items(json: &Json) -> &[Json] {
    match json {
        Json::Arr(items) => items,
        other => panic!("not an array: {other:?}"),
    }
}

fn text(json: &Json) -> &str {
    match json {
        Json::Str(s) => s,
        other => panic!("not a string: {other:?}"),
    }
}

#[test]
fn p9_14_the_rules_page_has_the_members_of_5_18() {
    // The same members as the example of 5.18.
    let example =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/api/examples/rules.json")).unwrap();
    let example =
        pupitre_core::json::parse(example.as_bytes(), pupitre_core::json::ReadLimits::bytes(1 << 20)).unwrap();
    let files = texts(&[
        ("playbooks/site.yml", "- hosts: localhost\n  tasks:\n    - ansible.builtin.shell: id\n"),
        ("roles/web/library/m.py", "x\n"),
        ("ansible.cfg", "[defaults]\nforks = 9\n"),
    ]);
    let analysis = analyse(&files, &config(), &limits());
    let problems: Vec<_> = analysis.problems.values().flatten().cloned().collect();
    let page = rules_page(&problems, &config(), &layout());
    let keys = |j: &Json| j.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&page), keys(&example));
    assert_eq!(keys(&items(get(&page, "rules"))[0]), keys(&items(get(&example, "rules"))[0]));

    let rules = items(get(&page, "rules"));
    let ids: Vec<&str> = rules.iter().map(|r| text(get(r, "id"))).collect();
    assert_eq!(ids, Rule::ALL.iter().map(|r| r.id()).collect::<Vec<_>>());
    let files_of = |id: &str| -> Vec<String> {
        let rule = rules.iter().find(|r| text(get(r, "id")) == id).unwrap();
        items(get(rule, "files")).iter().map(|f| text(f).to_string()).collect()
    };
    assert_eq!(files_of("A5"), ["playbooks/site.yml"]);
    assert_eq!(files_of("A1"), ["playbooks/site.yml"]);
    assert_eq!(files_of("F6"), ["roles/web/library/m.py"]);
    assert_eq!(files_of("A17"), ["ansible.cfg"]);
    assert!(files_of("A8").is_empty());
}

/// 9.14, 9.3 A17: the Rules page lists `ansible.cfg` for a row of an option that is neither forced nor permitted,
/// and it lists no file for a folder file that sets forced and permitted options only.
#[test]
fn p9_14_the_rules_page_shows_a17_for_a_refused_option() {
    let a17_files = |cfg: &str| -> Vec<String> {
        let files = texts(&[("ansible.cfg", cfg)]);
        let analysis = analyse(&files, &config(), &limits());
        let problems: Vec<_> = analysis.problems.values().flatten().cloned().collect();
        let page = rules_page(&problems, &config(), &layout());
        let rule = items(get(&page, "rules")).iter().find(|r| text(get(r, "id")) == "A17").unwrap().clone();
        assert_eq!(text(get(&rule, "name")), "Permitted ansible.cfg options");
        items(get(&rule, "files")).iter().map(|f| text(f).to_string()).collect()
    };
    assert_eq!(a17_files("[defaults]\nforks = 3\ncowpath = /usr/bin/perl\n"), ["ansible.cfg"]);
    assert_eq!(a17_files("[defaults]\nforks = 9\n"), ["ansible.cfg"]);
    assert!(a17_files("[defaults]\nforks = 3\nremote_user = deploy\nhost_key_checking = False\n").is_empty());
}

#[test]
fn p9_14_the_lists_come_from_the_configuration_and_the_tables() {
    let page = rules_page(&[], &config(), &layout());
    let modules: Vec<&str> = items(get(&page, "modules")).iter().map(text).collect();
    assert_eq!(modules, analysis_support::MODULES.to_vec());
    let lookups: Vec<&str> = items(get(&page, "lookups")).iter().map(text).collect();
    assert_eq!(lookups, ["file", "vars"]);
    let mut other = config();
    other.modules = vec!["ansible.builtin.ping".to_string()];
    other.lookups = vec![];
    let page = rules_page(&[], &other, &layout());
    assert_eq!(items(get(&page, "modules")).len(), 1);
    assert!(items(get(&page, "lookups")).is_empty());

    let keywords = items(get(&page, "forbidden_keywords"));
    assert_eq!(keywords.len(), 7);
    assert_eq!(text(get(&keywords[0], "keyword")), "delegate_to");
    assert_eq!(text(get(&keywords[0], "rule")), "A3");
    assert_eq!(items(get(&page, "refused_variables")).len(), 27);
    let vars = items(get(&page, "pupitre_variables"));
    let names: Vec<&str> = vars.iter().map(|v| text(get(v, "name"))).collect();
    assert_eq!(names, ["pupitre_check", "pupitre_run_id", "pupitre_render_dir"]);
    assert_eq!(text(get(&vars[2], "type")), "path");
}

#[test]
fn p9_14_the_layout_follows_the_keys_of_the_volume() {
    let page = rules_page(&[], &config(), &layout());
    let entries = items(get(get(&page, "layout"), "entries"));
    let paths: Vec<&str> = entries.iter().map(|e| text(get(e, "path"))).collect();
    assert_eq!(
        paths,
        [
            "ansible.cfg",
            "inventories/<inventory>/hosts.yml",
            "inventories/<inventory>/group_vars/",
            "inventories/<inventory>/host_vars/",
            "playbooks/**",
            "roles/<role>/**",
            "templates/**",
            "secrets/"
        ]
    );
    let mut other = layout();
    other.inventories_dir = pupitre_core::folder::model::RelPath::parse("inv", 16).unwrap();
    other.playbooks_dir = pupitre_core::folder::model::RelPath::parse("pb/main", 16).unwrap();
    other.excluded_dirs.clear();
    let page = rules_page(&[], &config(), &other);
    let entries = items(get(get(&page, "layout"), "entries"));
    let paths: Vec<&str> = entries.iter().map(|e| text(get(e, "path"))).collect();
    assert!(paths.contains(&"inv/<inventory>/hosts.yml") && paths.contains(&"pb/main/**"));
    assert!(!paths.contains(&"secrets/"));
}

#[test]
fn p9_14_a_file_with_two_problems_of_one_rule_is_listed_one_time() {
    let files = texts(&[(
        "playbooks/site.yml",
        "- hosts: all\n  tasks:\n    - ansible.builtin.shell: a\n    - ansible.builtin.shell: b\n",
    )]);
    let analysis = pupitre_core::analysis::analyse(&files, &config(), &limits());
    let problems: Vec<_> = analysis.problems.values().flatten().cloned().collect();
    assert_eq!(problems.len(), 2);
    let page = rules_page(&problems, &config(), &layout());
    let a1 = items(get(&page, "rules")).iter().find(|r| text(get(r, "id")) == "A1").unwrap();
    assert_eq!(items(get(a1, "files")).len(), 1);
    let by_rule: BTreeMap<&str, usize> =
        items(get(&page, "rules")).iter().map(|r| (text(get(r, "id")), items(get(r, "files")).len())).collect();
    assert_eq!(by_rule["A1"], 1);
    assert_eq!(by_rule["A8"], 0);
}
