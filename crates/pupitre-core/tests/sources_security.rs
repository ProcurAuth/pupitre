// SPDX-License-Identifier: MIT OR Apache-2.0
//! 10.24, 2.6, 10.25: the refusals of the plan logic. A refused file never feeds a value. A vault value
//! is never decoded and never shown. A template is never evaluated. A hostile pattern costs a bounded time.

mod sources_support;

use std::time::{Duration, Instant};

use pupitre_core::json::Json;
use pupitre_core::plan::pattern::{self, InvView};
use pupitre_core::plan::regex::Regex;
use pupitre_core::plan::run_vars::run_vars;
use pupitre_core::plan::sources::Resolver;
use pupitre_core::plan::targets::plan_with;
use pupitre_core::plan::testkit::{play, step};
use pupitre_core::plan::types::RunVarKind;
use pupitre_core::plan::{matrix, rollout};
use sources_support::{HOSTS, HOSTS_PATH, fixture, host, hosts, text};

const SITE: &str = "---\n- hosts: web\n  vars:\n    token: !vault |\n      $ANSIBLE_VAULT;1.1;AES256\n      3630\n    plain: \"{{ lookup('pipe', 'id') }}\"\n  tasks: []\n";

/// 10.24, 2.7: a refused file is in no chain, no cell and no Run variable. The plan reads the model, and the
/// model has no value of a refused file.
#[test]
fn p10_24_a_refused_file_gives_no_value() {
    let f = fixture(
        &[
            (HOSTS_PATH, HOSTS),
            ("inventories/production/group_vars/web.yml", "secret_name: &x leaked\n"),
            ("inventories/production/group_vars/all.yml", "visible: yes-text\n"),
            ("playbooks/site.yml", SITE),
        ],
        vec![play(1, "web", vec![step("t", "ansible.builtin.debug", "playbooks/site.yml", 8)])],
        vec![],
    );
    assert!(f.model.refused.iter().any(|r| r.path == "inventories/production/group_vars/web.yml"));
    let r = Resolver::new(&f.outline, &f.model, &f.files, &f.inventory).unwrap();
    assert!(r.chain(&host("web-01"), &[], "secret_name", None).is_empty());
    assert_eq!(r.chain(&host("web-01"), &[], "visible", None).len(), 1);
    let m = matrix(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["web-01"]));
    assert!(!format!("{m:?}").contains("leaked"));
}

/// 2.6, 10.24, 10.12: a vault value is hidden in each answer of the plan: the chain, the Run variable and the
/// matrix. The text of the vault is in no answer.
#[test]
fn p2_6_a_vault_value_is_never_shown() {
    let hosts_file =
        "all:\n  hosts:\n    web-01:\n      pw: !vault |\n        $ANSIBLE_VAULT;1.1;AES256\n        6161\n";
    let f = fixture(
        &[(HOSTS_PATH, hosts_file), ("playbooks/site.yml", SITE)],
        vec![play(1, "web-01", vec![step("t", "ansible.builtin.debug", "playbooks/site.yml", 8)])],
        vec![],
    );
    let r = Resolver::new(&f.outline, &f.model, &f.files, &f.inventory).unwrap();
    let chain = r.chain(&host("web-01"), &[], "pw", None);
    assert_eq!(chain.len(), 1);
    assert_eq!(chain[0].value, None);
    let vars = run_vars(&f.outline, &f.model, &f.files, &f.inventory, &hosts(&["web-01"]));
    let token = vars.iter().find(|v| v.name == "token").unwrap();
    assert!(token.hidden && token.read_only);
    assert_eq!(token.value, None);
    for shown in [format!("{vars:?}"), format!("{chain:?}")] {
        assert!(!shown.contains("ANSIBLE_VAULT") && !shown.contains("3630") && !shown.contains("6161"), "{shown}");
    }
}

/// 10.24, 10.5: the plan never evaluates a template. A value with a marker stays text and is read only. A
/// pattern with a lookup is unreadable and never runs.
#[test]
fn p10_24_a_template_is_never_evaluated() {
    let f = fixture(
        &[(HOSTS_PATH, HOSTS), ("playbooks/site.yml", SITE)],
        vec![play(1, "{{ lookup('pipe', 'id') }}", vec![])],
        vec![],
    );
    let vars = run_vars(&f.outline, &f.model, &f.files, &f.inventory, &[]);
    let plain = vars.iter().find(|v| v.name == "plain").unwrap();
    assert_eq!(plain.kind, RunVarKind::Play);
    assert_eq!(plain.value, Some(text("{{ lookup('pipe', 'id') }}")));
    assert!(plain.read_only);
    let tp = plan_with(
        &f.outline,
        rollout::view(&f.model.inventories[0], &f.files, f.model.max_yaml_depth),
        &[("lookup".to_string(), text("x"))],
    );
    assert!(tp.unreadable);
    assert!(tp.plays[0].hosts.is_empty());
}

/// 10.24: a typed value never makes a template of a pattern. A value with a marker does not give hosts.
#[test]
fn p10_24_a_value_with_a_marker_is_no_host_pattern() {
    let f = fixture(&[(HOSTS_PATH, HOSTS), ("playbooks/site.yml", SITE)], vec![play(1, "{{ group }}", vec![])], vec![]);
    let values = [("group".to_string(), Json::Str("{{ other }}".to_string()))];
    let tp = plan_with(&f.outline, rollout::view(&f.model.inventories[0], &f.files, f.model.max_yaml_depth), &values);
    assert!(tp.plays[0].hosts.is_empty());
}

/// 10.24: a hostile expression costs a bounded time and a bounded size. The regular expressions of the
/// `~` patterns have no backtracking, and a program above the bound is refused.
#[test]
fn p10_24_a_hostile_pattern_has_a_bounded_cost() {
    let start = Instant::now();
    let re = Regex::compile("(a*)*b").unwrap();
    assert!(!re.is_match(&"a".repeat(50_000)));
    let re = Regex::compile("(a|aa)+$").unwrap();
    assert!(!re.is_match(&format!("{}b", "a".repeat(50_000))));
    assert!(Regex::compile("(a{1000}){1000}").is_err());
    assert!(Regex::compile("(?=a)b").is_err());
    assert!(Regex::compile(r"(a)\1").is_err());
    assert!(Regex::compile(r"\bword").is_err());
    assert!(Regex::compile(&"(".repeat(200)).is_err());
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
    // The same expression in a host pattern gives no host and no hang.
    let f = fixture(&[(HOSTS_PATH, HOSTS), ("playbooks/site.yml", SITE)], vec![], vec![]);
    let view = InvView::of(&f.model.inventories[0]);
    assert_eq!(pattern::evaluate(&view, "~(a*)*b").unwrap(), Vec::<usize>::new());
    assert!(pattern::evaluate(&view, "~(a{1000}){1000}").is_err());
}
