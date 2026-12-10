// SPDX-License-Identifier: MIT OR Apache-2.0
//! 10.15, 10.17, 10.25: the rollout of each play: the keys, the batches of the selected hosts for each form
//! of `serial` and each `order`, the effect of `--limit`, and the source of `forks`.

mod sources_support;

use pupitre_core::plan::rollout::plays_view;
use pupitre_core::plan::testkit::play;
use pupitre_core::plan::types::PlayView;
use pupitre_core::run::OptionSource;
use sources_support::{fixture, hosts};

const HOSTS: &str = "\
all:
  children:
    web:
      hosts:
        web-01: {}
        web-02: {}
        web-03: {}
        web-04: {}
        web-05: {}
";

fn views(playbook: &str, selected: &[&str], cfg: Option<&str>, forks: u32) -> Vec<PlayView> {
    let mut texts = vec![("inventories/production/hosts.yml", HOSTS), ("playbooks/site.yml", playbook)];
    if let Some(cfg) = cfg {
        texts.push(("ansible.cfg", cfg));
    }
    let count = playbook.matches("- hosts:").count();
    let plays = (1..=count).map(|i| play(u32::try_from(i).unwrap(), "web", vec![])).collect();
    let f = fixture(&texts, plays, vec![]);
    plays_view(&f.outline, &f.model, &f.files, &f.inventory, &hosts(selected), &[], forks)
}

fn batches(view: &PlayView) -> Vec<Vec<&str>> {
    view.batches.iter().map(|b| b.iter().map(|h| h.as_str()).collect()).collect()
}

const ALL: [&str; 5] = ["web-01", "web-02", "web-03", "web-04", "web-05"];

/// 10.15: with no `serial`, the batches are one batch of the selected hosts.
#[test]
fn p10_15_no_serial_gives_one_batch() {
    let v = views("---\n- hosts: web\n  tasks: []\n", &ALL, None, 5);
    assert_eq!(batches(&v[0]), [ALL.to_vec()]);
    assert_eq!(v[0].hosts_expr, "web");
}

/// 10.15: `serial` as a number, a percent and a list. The expected batches are the batches of ansible-core.
#[test]
fn p10_15_serial_as_a_number_a_percent_and_a_list() {
    let v = views(
        "---\n- hosts: web\n  serial: 2\n  tasks: []\n- hosts: web\n  serial: \"40%\"\n  tasks: []\n- hosts: web\n  serial: [1, \"50%\"]\n  tasks: []\n- hosts: web\n  serial: \"1%\"\n  tasks: []\n- hosts: web\n  serial: 0\n  tasks: []\n",
        &ALL,
        None,
        5,
    );
    assert_eq!(batches(&v[0]), [vec!["web-01", "web-02"], vec!["web-03", "web-04"], vec!["web-05"]]);
    assert_eq!(batches(&v[1]), [vec!["web-01", "web-02"], vec!["web-03", "web-04"], vec!["web-05"]]);
    assert_eq!(batches(&v[2]), [vec!["web-01"], vec!["web-02", "web-03"], vec!["web-04", "web-05"]]);
    assert_eq!(v[3].batches.len(), 5);
    assert_eq!(batches(&v[4]), [ALL.to_vec()]);
    assert_eq!(v[0].keys["serial"], "2");
    assert_eq!(v[1].keys["serial"], "40%");
}

/// 10.15: `order` sorts the hosts before the batches, and `shuffle` gives no batches.
#[test]
fn p10_15_order_changes_the_batches_and_shuffle_gives_none() {
    let v = views(
        "---\n- hosts: web\n  order: reverse_inventory\n  serial: 2\n  tasks: []\n- hosts: web\n  order: reverse_sorted\n  serial: 2\n  tasks: []\n- hosts: web\n  order: shuffle\n  serial: 2\n  tasks: []\n",
        &ALL,
        None,
        5,
    );
    assert_eq!(batches(&v[0]), [vec!["web-05", "web-04"], vec!["web-03", "web-02"], vec!["web-01"]]);
    assert_eq!(batches(&v[1]), [vec!["web-05", "web-04"], vec!["web-03", "web-02"], vec!["web-01"]]);
    assert!(v[2].batches.is_empty());
    assert_eq!(v[2].keys["order"], "shuffle");
}

/// 10.15: the `--limit` of the run applies before `serial`: a percent counts the selected hosts only.
#[test]
fn p10_15_the_selected_hosts_apply_before_serial() {
    let v = views("---\n- hosts: web\n  serial: \"50%\"\n  tasks: []\n", &["web-02", "web-04"], None, 5);
    assert_eq!(batches(&v[0]), [vec!["web-02"], vec!["web-04"]]);
}

/// 10.15: the other keys of the rollout are shown as text.
#[test]
fn p10_15_the_other_rollout_keys_are_shown() {
    let v = views(
        "---\n- hosts: web\n  strategy: free\n  throttle: 2\n  max_fail_percentage: 30\n  any_errors_fatal: true\n  tasks: []\n",
        &ALL,
        None,
        5,
    );
    let keys: Vec<(&str, &str)> = v[0].keys.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(
        keys,
        [("any_errors_fatal", "true"), ("max_fail_percentage", "30"), ("strategy", "free"), ("throttle", "2")]
    );
}

/// 10.17: `forks` comes from `ansible.cfg` when it has the key, else from the setting of the runner.
#[test]
fn p10_17_forks_come_from_the_file_or_from_the_runner() {
    let from_file = views("---\n- hosts: web\n  tasks: []\n", &ALL, Some("[defaults]\nforks = 12\n"), 5);
    assert_eq!(from_file[0].forks, 12);
    assert_eq!(from_file[0].forks_source.source, OptionSource::File);
    assert_eq!(from_file[0].forks_source.file.as_ref().unwrap().as_str(), "ansible.cfg");
    assert_eq!(from_file[0].forks_source.line, Some(2));
    let from_runner = views("---\n- hosts: web\n  tasks: []\n", &ALL, None, 7);
    assert_eq!(from_runner[0].forks, 7);
    assert_eq!(from_runner[0].forks_source.source, OptionSource::Pupitre);
    assert!(from_runner[0].forks_source.file.is_none());
}
