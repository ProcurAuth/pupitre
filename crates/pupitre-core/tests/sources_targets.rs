// SPDX-License-Identifier: MIT OR Apache-2.0
//! 10.10, 10.16, 4.13, 10.25 (Targeted hosts): each pattern form, a template that the plan reads, a template
//! that it cannot read, the connection, the SSH user and the port. The real ansible-core checks the same
//! facts in `crates/pupitre-runner/tests/plan/`.

mod sources_support;

use pupitre_core::json::Json;
use pupitre_core::plan::connection::UserResult;
use pupitre_core::plan::rollout;
use pupitre_core::plan::targets::{self, plan_with};
use pupitre_core::plan::testkit::play;
use pupitre_core::plan::types::Connection;
use sources_support::{Fixture, fixture, inventory, text};

const HOSTS: &str = "\
all:
  hosts:
    app.example: {}
  children:
    web:
      hosts:
        web-01: {}
        web-02: {}
        web-03: {}
    db:
      hosts:
        db-01: {}
        db-02: {}
    canary:
      hosts:
        web-02: {}
";

fn with_hosts(patterns: &[&str]) -> Fixture {
    let plays = patterns.iter().enumerate().map(|(i, p)| play(u32::try_from(i).unwrap() + 1, p, vec![])).collect();
    fixture(&[("inventories/production/hosts.yml", HOSTS), ("playbooks/site.yml", "---\n")], plays, vec![])
}

fn names(f: &Fixture, values: &[(String, Json)]) -> Option<Vec<String>> {
    let tp = plan_with(&f.outline, rollout::view(&f.model.inventories[0], &f.files, f.model.max_yaml_depth), values);
    let play = &tp.plays[0];
    if play.unreadable {
        return None;
    }
    Some(play.hosts.iter().map(|h| tp.view.hosts[*h].clone()).collect())
}

fn of(pattern: &str) -> Vec<String> {
    names(&with_hosts(&[pattern]), &[]).unwrap()
}

/// 10.10: the pattern forms of ansible-core. The expected lists come from `ansible-playbook --list-hosts`.
#[test]
fn p10_10_each_pattern_form_matches_the_hosts_of_ansible() {
    let web = ["web-01", "web-02", "web-03"];
    assert_eq!(of("web"), web);
    assert_eq!(of("web-02"), ["web-02"]);
    assert_eq!(of("all"), ["app.example", "web-01", "web-02", "web-03", "db-01", "db-02"]);
    assert_eq!(of("*"), ["app.example", "web-01", "web-02", "web-03", "db-01", "db-02"]);
    assert_eq!(of("web:db"), ["web-01", "web-02", "web-03", "db-01", "db-02"]);
    assert_eq!(of("web,db"), ["web-01", "web-02", "web-03", "db-01", "db-02"]);
    assert_eq!(of("db:web"), ["db-01", "db-02", "web-01", "web-02", "web-03"]);
    assert_eq!(of("web:&canary"), ["web-02"]);
    assert_eq!(of("web:!canary"), ["web-01", "web-03"]);
    assert_eq!(of("web[0]"), ["web-01"]);
    assert_eq!(of("web[-1]"), ["web-03"]);
    assert_eq!(of("web[0:1]"), ["web-01", "web-02"]);
    assert_eq!(of("web[1:]"), ["web-02", "web-03"]);
    assert_eq!(of("web-0*"), web);
    assert_eq!(of("~web-0[12]"), ["web-01", "web-02"]);
    assert_eq!(of("~(web|db)-01"), ["web-01", "db-01"]);
    assert_eq!(of("app.example"), ["app.example"]);
    assert_eq!(of("nothing"), Vec::<String>::new());
    assert_eq!(of("w*:!web-02"), ["web-01", "web-03"]);
}

/// 10.10: a pattern with a template reads the typed value of the Run variable.
#[test]
fn p10_10_a_template_pattern_uses_the_typed_value() {
    let f = with_hosts(&["{{ target_group }}"]);
    let values = vec![("target_group".to_string(), text("db"))];
    assert_eq!(names(&f, &values).unwrap(), ["db-01", "db-02"]);
    let tp = plan_with(&f.outline, rollout::view(&f.model.inventories[0], &f.files, f.model.max_yaml_depth), &values);
    assert_eq!(tp.hosts_vars, ["target_group"]);
}

/// 10.10: while a value is absent, or with another template form, the pattern is unreadable.
#[test]
fn p10_10_a_template_without_a_value_or_with_another_form_is_unreadable() {
    let f = with_hosts(&["{{ target_group }}"]);
    assert!(names(&f, &[]).is_none());
    let g = with_hosts(&["{{ target_group | default('web') }}"]);
    assert!(names(&g, &[("target_group".to_string(), text("db"))]).is_none());
    let h = with_hosts(&["{% if x %}web{% endif %}"]);
    assert!(names(&h, &[]).is_none());
    let unreadable = pupitre_core::plan::targets(&f.outline, &f.model, &f.files, &inventory(), &[]);
    assert!(unreadable.unreadable);
}

/// 10.10: the targeted hosts are the union of the plays, in the order of the inventory.
#[test]
fn p10_10_the_targeted_hosts_are_the_union_of_the_plays_in_the_inventory_order() {
    let f = with_hosts(&["db", "web:&canary", "db-01"]);
    let t = pupitre_core::plan::targets(&f.outline, &f.model, &f.files, &inventory(), &[]);
    let names: Vec<&str> = t.hosts.iter().map(|h| h.host.as_str()).collect();
    assert_eq!(names, ["web-02", "db-01", "db-02"]);
    assert_eq!(t.hosts[1].groups.iter().map(|g| g.as_str()).collect::<Vec<_>>(), ["db"]);
}

fn connection_fixture(hosts_file: &str, plays_text: &str, cfg: Option<&str>, plays: &[&str]) -> Fixture {
    let mut texts = vec![("inventories/production/hosts.yml", hosts_file), ("playbooks/site.yml", plays_text)];
    if let Some(cfg) = cfg {
        texts.push(("ansible.cfg", cfg));
    }
    let plays = plays.iter().enumerate().map(|(i, p)| play(u32::try_from(i).unwrap() + 1, p, vec![])).collect();
    fixture(&texts, plays, vec![])
}

fn targets_of(f: &Fixture) -> pupitre_core::plan::Targets {
    pupitre_core::plan::targets(&f.outline, &f.model, &f.files, &inventory(), &[])
}

/// 10.16, 4.13: the user is the `ansible_user` of a layer, else the `remote_user` of the play, else the
/// `remote_user` of `ansible.cfg`. A local host has no user.
#[test]
fn p10_16_the_user_the_connection_and_the_local_host() {
    let hosts = "\
all:
  children:
    ssh:
      hosts:
        h-var:
          ansible_user: var-user
        h-play: {}
        h-cfg: {}
    here:
      hosts:
        h-local:
          ansible_connection: local
        h-play-local: {}
";
    let playbook = "\
---
- name: one
  hosts: h-var:h-play
  remote_user: play-user
  tasks: []
- name: two
  hosts: h-local
  tasks: []
- name: three
  hosts: h-play-local
  connection: local
  tasks: []
- name: four
  hosts: h-cfg
  tasks: []
";
    let f = connection_fixture(
        hosts,
        playbook,
        Some("[defaults]\nremote_user = cfg-user\n"),
        &["h-var:h-play", "h-local", "h-play-local", "h-cfg"],
    );
    let t = targets_of(&f);
    let by = |name: &str| t.hosts.iter().find(|h| h.host.as_str() == name).unwrap();
    assert_eq!(by("h-var").connection, Connection::Ssh);
    assert_eq!(by("h-var").user.as_deref(), Some("var-user"));
    assert_eq!(by("h-var").user_source.as_ref().unwrap().file.as_str(), "inventories/production/hosts.yml");
    assert_eq!(by("h-play").user.as_deref(), Some("play-user"));
    assert_eq!(by("h-play").user_source.as_ref().unwrap().file.as_str(), "playbooks/site.yml");
    assert_eq!(by("h-play").user_source.as_ref().unwrap().line, 4);
    assert_eq!(by("h-cfg").user.as_deref(), Some("cfg-user"));
    assert_eq!(by("h-cfg").user_source.as_ref().unwrap().file.as_str(), "ansible.cfg");
    for local in ["h-local", "h-play-local"] {
        assert_eq!(by(local).connection, Connection::Local, "{local}");
        assert!(by(local).user.is_none());
        assert!(by(local).user_source.is_none());
    }
}

/// 10.16: the variable `ansible_connection` wins over the `connection:` of the play, and a host is `local`
/// only when each play that targets it says `local`.
#[test]
fn p10_16_the_variable_wins_over_the_keyword_and_every_play_must_say_local() {
    let hosts = "\
all:
  hosts:
    h-ssh:
      ansible_connection: ssh
    h-mixed: {}
";
    let playbook = "\
---
- hosts: h-ssh
  connection: local
  tasks: []
- hosts: h-mixed
  connection: local
  tasks: []
- hosts: h-mixed
  tasks: []
";
    let f = connection_fixture(hosts, playbook, None, &["h-ssh", "h-mixed", "h-mixed"]);
    let t = targets_of(&f);
    let by = |name: &str| t.hosts.iter().find(|h| h.host.as_str() == name).unwrap();
    assert_eq!(by("h-ssh").connection, Connection::Ssh);
    assert_eq!(by("h-mixed").connection, Connection::Ssh);
}

/// 4.13: two plays that give two users to one host are a conflict, and a user that is a template has no value.
#[test]
fn p4_13_two_users_are_a_conflict_and_a_template_user_has_no_value() {
    let hosts = "\
all:
  hosts:
    h-two: {}
    h-template:
      ansible_user: \"{{ deploy_user }}\"
    h-none: {}
";
    let playbook = "\
---
- hosts: h-two
  remote_user: user-a
  tasks: []
- hosts: h-two
  remote_user: user-b
  tasks: []
- hosts: h-template:h-none
  tasks: []
";
    let f = connection_fixture(hosts, playbook, None, &["h-two", "h-two", "h-template:h-none"]);
    let tp = plan_with(&f.outline, rollout::view(&f.model.inventories[0], &f.files, f.model.max_yaml_depth), &[]);
    let all = targets::union(&tp);
    let found = pupitre_core::plan::connection::resolve(&f.outline, &f.model, &f.files, &inventory(), &tp, &all);
    let by = |name: &str| found.iter().find(|h| h.host.as_str() == name).unwrap();
    match &by("h-two").user {
        UserResult::Conflict(items) => {
            let mut users: Vec<&str> = items.iter().map(|(u, _)| u.as_str()).collect();
            users.sort();
            assert_eq!(users, ["user-a", "user-b"]);
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(by("h-template").user, UserResult::Template(_)));
    assert_eq!(by("h-none").user, UserResult::Missing);
    // The targeted host with no value has no user.
    let t = targets_of(&f);
    assert!(t.hosts.iter().find(|h| h.host.as_str() == "h-template").unwrap().user.is_none());
}

/// 10.16: the port is `ansible_port`, else `remote_port` of `ansible.cfg`, else 22.
#[test]
fn p10_16_the_port_is_the_variable_then_the_cfg_then_22() {
    let hosts = "\
all:
  hosts:
    h-var:
      ansible_port: 2222
    h-cfg: {}
";
    let f = connection_fixture(
        hosts,
        "---\n- hosts: all\n  tasks: []\n",
        Some("[defaults]\nremote_port = 2200\n"),
        &["all"],
    );
    let tp = plan_with(&f.outline, rollout::view(&f.model.inventories[0], &f.files, f.model.max_yaml_depth), &[]);
    let all = targets::union(&tp);
    let found = pupitre_core::plan::connection::resolve(&f.outline, &f.model, &f.files, &inventory(), &tp, &all);
    let port = |name: &str| found.iter().find(|h| h.host.as_str() == name).unwrap().port;
    assert_eq!(port("h-var"), 2222);
    assert_eq!(port("h-cfg"), 2200);
    let g = connection_fixture(hosts, "---\n- hosts: all\n  tasks: []\n", None, &["all"]);
    let tp = plan_with(&g.outline, rollout::view(&g.model.inventories[0], &g.files, g.model.max_yaml_depth), &[]);
    let found = pupitre_core::plan::connection::resolve(
        &g.outline,
        &g.model,
        &g.files,
        &inventory(),
        &tp,
        &targets::union(&tp),
    );
    assert_eq!(found.iter().find(|h| h.host.as_str() == "h-cfg").unwrap().port, 22);
}
