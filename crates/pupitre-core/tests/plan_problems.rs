// SPDX-License-Identifier: MIT OR Apache-2.0
//! 10.19 (Problems): the codes `undefined`, `replaced` and `unknown`, the hosts that a problem names,
//! the layer `-e` and the guard of a use.

mod sources_support;

use pupitre_core::json::Json;
use pupitre_core::plan::problems::{self, REPLACED, UNDEFINED, UNKNOWN};
use pupitre_core::plan::testkit::{play, step, step_with_uses, unknown, use_of, use_with_path};
use pupitre_core::plan::types::{Play, UnknownReason};
use pupitre_core::problem::Problem;
use sources_support::{HOSTS, HOSTS_PATH, fixture};

const SITE: &str = "---\n- hosts: web\n  tasks:\n    - ansible.builtin.debug:\n        msg: x\n";
const FILE: &str = "playbooks/site.yml";

fn run(plays: Vec<Play>, texts: &[(&str, &str)], extra: &[(String, Json)]) -> Vec<Problem> {
    let mut all = vec![(HOSTS_PATH, HOSTS), (FILE, SITE)];
    all.extend_from_slice(texts);
    let f = fixture(&all, plays, Vec::new());
    problems::problems(&f.outline, &f.model, &f.files, &f.inventory, &[], extra)
}

#[test]
fn p10_19_a_name_that_no_layer_defines_is_undefined_on_each_host_of_the_play() {
    let plays = vec![play(1, "web", vec![step_with_uses("read it", FILE, 4, vec![use_of("nowhere")])])];
    let found = run(plays, &[], &[]);
    assert_eq!(found.len(), 1, "{found:?}");
    let p = &found[0];
    assert_eq!((p.rule.as_str(), p.file.as_str(), p.line), (UNDEFINED, FILE, 4));
    assert!(p.title.contains("web-01") && p.title.contains("web-02") && !p.title.contains("db-01"), "{}", p.title);
    assert!(p.title.contains("read it") && p.title.contains("nowhere"), "{}", p.title);
    assert_eq!(problems::level(&p.rule), Some("error"));
}

#[test]
fn p10_19_a_guarded_use_and_a_defined_name_are_no_problem() {
    let mut guarded = use_of("nowhere");
    guarded.guarded = true;
    let plays = vec![play(
        1,
        "web",
        vec![step_with_uses("a", FILE, 4, vec![guarded]), step_with_uses("b", FILE, 5, vec![use_of("release")])],
    )];
    let found = run(plays, &[("inventories/production/group_vars/all.yml", "release: v1\n")], &[]);
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn p10_19_a_name_in_the_layer_of_the_run_is_defined() {
    let plays = vec![play(1, "web", vec![step_with_uses("read it", FILE, 4, vec![use_of("nowhere")])])];
    let extra = [("nowhere".to_string(), Json::Str("x".to_string()))];
    assert!(run(plays.clone(), &[], &extra).is_empty());
    // With no `-e` layer the same plan has the problem.
    assert_eq!(run(plays, &[], &[]).len(), 1);
}

#[test]
fn p10_19_a_play_that_targets_no_host_gives_no_undefined() {
    let plays = vec![play(1, "db", vec![step_with_uses("read it", FILE, 4, vec![use_of("nowhere")])])];
    let found = run(plays, &[], &[]);
    // The group `db` has one host: the title names it.
    assert_eq!(found.len(), 1);
    assert!(found[0].title.contains("db-01") && !found[0].title.contains("web-01"), "{}", found[0].title);
    let none = vec![play(1, "nothing", vec![step_with_uses("read it", FILE, 4, vec![use_of("nowhere")])])];
    assert!(run(none, &[], &[]).is_empty());
}

#[test]
fn p10_19_a_winner_with_no_entry_at_the_path_replaces_a_lower_layer() {
    // `group_vars/all` has `app.limits.max`. The host layer of web-01 sets `app` with no `limits`.
    let texts = [
        ("inventories/production/group_vars/all.yml", "app:\n  limits:\n    max: 3\n"),
        ("inventories/production/host_vars/web-01.yml", "app:\n  other: 1\n"),
    ];
    let plays = vec![play(
        1,
        "web",
        vec![step_with_uses("read the limit", FILE, 4, vec![use_with_path("app", &["limits", "max"])])],
    )];
    let found = run(plays, &texts, &[]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].rule.as_str(), found[0].line), (REPLACED, 4));
    assert!(found[0].title.contains("web-01") && !found[0].title.contains("web-02"), "{}", found[0].title);
    assert_eq!(problems::level(REPLACED), Some("error"));
}

#[test]
fn p10_19_a_value_in_two_layers_is_no_problem_when_the_winner_has_the_path() {
    let texts = [
        ("inventories/production/group_vars/all.yml", "app:\n  limits:\n    max: 3\n"),
        ("inventories/production/host_vars/web-01.yml", "app:\n  limits:\n    max: 9\n"),
    ];
    let plays = vec![play(
        1,
        "web",
        vec![step_with_uses("read the limit", FILE, 4, vec![use_with_path("app", &["limits", "max"])])],
    )];
    assert!(run(plays, &texts, &[]).is_empty());
}

#[test]
fn p10_19_a_reason_of_10_7_gives_an_unknown_problem_with_the_level_info() {
    let mut s = step("a lookup", "ansible.builtin.debug", FILE, 6);
    s.unknown = vec![unknown(UnknownReason::Lookup)];
    let found = run(vec![play(1, "web", vec![s])], &[], &[]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].rule.as_str(), found[0].file.as_str(), found[0].line), (UNKNOWN, FILE, 6));
    assert!(found[0].title.contains("lookup"), "{}", found[0].title);
    assert_eq!(problems::level(UNKNOWN), Some("info"));
}

#[test]
fn p10_19_a_use_of_hostvars_reads_the_other_host() {
    let mut other = use_of("only_web_01");
    other.host = Some("db-01".to_string());
    let plays = vec![play(1, "web", vec![step_with_uses("read another host", FILE, 4, vec![other])])];
    let found = run(plays, &[("inventories/production/host_vars/web-01.yml", "only_web_01: 1\n")], &[]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].title.contains("db-01") && !found[0].title.contains("web-01"), "{}", found[0].title);
}

#[test]
fn p10_19_a_title_names_five_hosts_and_counts_the_others() {
    let mut hosts = String::from("all:\n  children:\n    web:\n      hosts:\n");
    for n in 1..=8 {
        hosts.push_str(&format!("        web-{n:02}: {{}}\n"));
    }
    let plays = vec![play(1, "web", vec![step_with_uses("read it", FILE, 4, vec![use_of("nowhere")])])];
    let f = fixture(&[(HOSTS_PATH, &hosts), (FILE, SITE)], plays, Vec::new());
    let found = problems::problems(&f.outline, &f.model, &f.files, &f.inventory, &[], &[]);
    assert_eq!(found.len(), 1);
    assert!(found[0].title.contains("web-05 and 3 more"), "{}", found[0].title);
    assert!(!found[0].title.contains("web-06"), "{}", found[0].title);
}

#[test]
fn p10_19_an_unknown_inventory_gives_no_problem() {
    let plays = vec![play(1, "web", vec![step_with_uses("read it", FILE, 4, vec![use_of("nowhere")])])];
    let f = fixture(&[(HOSTS_PATH, HOSTS), (FILE, SITE)], plays, Vec::new());
    let other = pupitre_core::folder::model::InventoryName::parse("staging").unwrap();
    assert!(problems::problems(&f.outline, &f.model, &f.files, &other, &[], &[]).is_empty());
}
