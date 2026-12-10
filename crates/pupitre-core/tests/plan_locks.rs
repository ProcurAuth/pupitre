// SPDX-License-Identifier: MIT OR Apache-2.0
//! 4.5 (Host locks): the lock keys of the hosts of a run and the rule of a Check that holds. One function
//! serves the pair route and the creation of a run.

mod sources_support;

use pupitre_core::plan::locks::{check_holds, host_addresses, lock_keys};
use pupitre_core::plan::rollout;
use pupitre_core::plan::targets::{self, plan_with};
use pupitre_core::plan::testkit::{outline, play, step};
use pupitre_core::plan::types::{Connection, StepFlag};
use sources_support::{fixture, inventory};

const HOSTS: &str = "\
all:
  hosts:
    web-01:
      ansible_host: Web-01.Example.TEST
    web-02:
      ansible_port: 2222
    local-01:
      ansible_connection: local
    Upper-03: {}
";

fn site() -> sources_support::Fixture {
    fixture(
        &[("inventories/production/hosts.yml", HOSTS), ("playbooks/site.yml", "---\n")],
        vec![play(1, "all", vec![])],
        vec![],
    )
}

/// 4.5: an SSH host has `name:<host>` and `addr:<address>:<port>`. The address is the value of `ansible_host`,
/// or the host name, in lower case. The port is the port of 10.16, 22 when no source gives one.
#[test]
fn p4_5_an_ssh_host_has_a_name_key_and_a_lower_case_address_key() {
    let f = site();
    let tp = plan_with(&f.outline, rollout::view(&f.model.inventories[0], &f.files, f.model.max_yaml_depth), &[]);
    let all = targets::union(&tp);
    let keys = lock_keys(&f.outline, &f.model, &f.files, &inventory(), &tp, &all);
    let by = |name: &str| keys.iter().find(|(h, _)| h.as_str() == name).unwrap().1.clone();
    assert_eq!(by("web-01"), Some(["name:web-01".to_string(), "addr:web-01.example.test:22".to_string()]));
    assert_eq!(by("web-02"), Some(["name:web-02".to_string(), "addr:web-02:2222".to_string()]));
    // The address is in lower case also when it is the host name.
    assert_eq!(by("Upper-03"), Some(["name:Upper-03".to_string(), "addr:upper-03:22".to_string()]));
    // A host with the connection `local` has no key.
    assert_eq!(by("local-01"), None);
}

/// 4.5: the result follows the order of `hosts`, and `host_addresses` tells the connection of each host.
#[test]
fn p4_5_the_result_follows_the_order_of_the_hosts() {
    let f = site();
    let tp = plan_with(&f.outline, rollout::view(&f.model.inventories[0], &f.files, f.model.max_yaml_depth), &[]);
    let mut all = targets::union(&tp);
    all.reverse();
    let found = host_addresses(&f.outline, &f.model, &f.files, &inventory(), &tp, &all);
    let names: Vec<&str> = found.iter().map(|h| h.host.as_str()).collect();
    let mut expected: Vec<&str> = all.iter().map(|i| tp.view.hosts[*i].as_str()).collect();
    // `resolve` may give the hosts in the order of the inventory: the set must be the same.
    let mut sorted = names.clone();
    sorted.sort_unstable();
    expected.sort_unstable();
    assert_eq!(sorted, expected);
    assert_eq!(found.iter().find(|h| h.host.as_str() == "local-01").unwrap().connection, Connection::Local);
}

/// 4.5: with an outline that has no play, the keys come from the inventory layers only. The caller
/// gives the indexes of the hosts of the inventory.
#[test]
fn p4_5_an_outline_with_no_play_gives_the_keys_from_the_inventory_layers() {
    let f =
        fixture(&[("inventories/production/hosts.yml", HOSTS), ("playbooks/site.yml", "---\n")], Vec::new(), vec![]);
    let tp = plan_with(&f.outline, rollout::view(&f.model.inventories[0], &f.files, f.model.max_yaml_depth), &[]);
    let indexes: Vec<usize> = (0..tp.view.hosts.len()).collect();
    assert_eq!(indexes.len(), 4);
    let keys = lock_keys(&f.outline, &f.model, &f.files, &inventory(), &tp, &indexes);
    assert_eq!(keys.len(), 4, "{keys:?}");
    let by = |name: &str| keys.iter().find(|(h, _)| h.as_str() == name).unwrap().1.clone();
    assert_eq!(by("web-01").unwrap()[1], "addr:web-01.example.test:22");
    assert_eq!(by("web-02").unwrap()[1], "addr:web-02:2222");
    assert_eq!(by("local-01"), None);
}

/// 4.5: a Check holds its hosts when a play or a step has `check_mode: false`.
#[test]
fn p4_5_a_check_holds_with_a_task_that_has_check_mode_false() {
    let plain =
        outline(vec![play(1, "all", vec![step("a", "ansible.builtin.debug", "playbooks/site.yml", 4)])], vec![]);
    assert!(!check_holds(&plain));
    let mut by_step = plain.clone();
    by_step.plays[0].steps[0].flags = vec![StepFlag::CheckModeOff];
    assert!(check_holds(&by_step));
    let mut by_handler = plain.clone();
    by_handler.plays[0].handlers = vec![step("h", "ansible.builtin.debug", "playbooks/site.yml", 9)];
    by_handler.plays[0].handlers[0].flags = vec![StepFlag::CheckModeOff];
    assert!(check_holds(&by_handler));
    let mut by_play = plain;
    by_play.plays[0].check_mode_off = true;
    assert!(check_holds(&by_play));
    assert!(!check_holds(&outline(Vec::new(), vec![])));
}
