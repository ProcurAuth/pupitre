// SPDX-License-Identifier: MIT OR Apache-2.0
//! 10.13, 10.25 (Layers): the order of the layers, the group depth, `ansible_group_priority`, the marks,
//! and the sources of a name that no layer defines. The real ansible-core checks the same order in
//! `crates/pupitre-runner/tests/plan/`. These tests keep the expected values in the code.

mod sources_support;

use pupitre_core::plan::sources::{Def, Resolver};
use pupitre_core::plan::testkit::{play, step};
use pupitre_core::plan::types::{DefineHow, Layer, SetSource, Source};
use sources_support::{HOSTS, HOSTS_PATH, fixture, host, set, text};

const SITE: &str = "---\n- hosts: web\n  vars:\n    v: play\n  tasks:\n    - ansible.builtin.debug:\n        msg: x\n";

/// 10.13: the layers are in the order of the table. A stronger layer wins over each weaker one.
#[test]
fn p10_13_each_layer_wins_over_the_weaker_layers() {
    let hosts = "\
all:
  hosts:
    web-01:
      v: inline-host
  children:
    web:
      hosts:
        web-01: {}
      vars:
        v: inline-group
";
    let f = fixture(
        &[
            (HOSTS_PATH, hosts),
            ("inventories/production/group_vars/all.yml", "v: gv-all\n"),
            ("inventories/production/group_vars/web.yml", "v: gv-web\n"),
            ("inventories/production/host_vars/web-01.yml", "v: hv\n"),
            ("playbooks/site.yml", SITE),
            ("playbooks/vars.yml", "v: vf\n"),
            ("roles/app/defaults/main.yml", "v: rd\n"),
            ("roles/app/vars/main.yml", "v: rv\n"),
            ("playbooks/more.yml", "v: iv\n"),
        ],
        vec![play(1, "web", vec![step("t", "ansible.builtin.debug", "playbooks/site.yml", 6)])],
        vec![
            set(1, SetSource::RoleDefault, "roles/app/defaults/main.yml", &[("v", 1, "rd")]),
            set(2, SetSource::PlayVars, "playbooks/site.yml", &[("v", 5, "play")]),
            set(3, SetSource::VarsFile, "playbooks/vars.yml", &[("v", 1, "vf")]),
            set(4, SetSource::RoleVars, "roles/app/vars/main.yml", &[("v", 1, "rv")]),
            set(5, SetSource::TaskVars, "playbooks/site.yml", &[("v", 6, "tv")]),
            set(6, SetSource::IncludeVars, "playbooks/more.yml", &[("v", 1, "iv")]),
            set(7, SetSource::RoleParam, "playbooks/site.yml", &[("v", 4, "rp")]),
            set(8, SetSource::IncludeParam, "playbooks/site.yml", &[("v", 6, "ip")]),
        ],
    );
    let r = Resolver::new(&f.outline, &f.model, &f.files, &f.inventory).unwrap();
    let chain = r.chain(&host("web-01"), &[1, 2, 3, 4, 5, 6, 7, 8], "v", None);
    let layers: Vec<Layer> = chain.iter().map(|c| c.layer).collect();
    assert_eq!(
        layers,
        [
            Layer::IncludeParams,
            Layer::RoleParams,
            Layer::IncludeVars,
            Layer::BlockTaskVars,
            Layer::RoleVars,
            Layer::PlayVarsFiles,
            Layer::PlayVars,
            Layer::HostVars,
            Layer::InventoryHostVars,
            Layer::GroupVars,
            Layer::GroupVarsAll,
            Layer::InventoryGroupVars,
            Layer::RoleDefaults,
        ]
    );
    // Each layer wins when the stronger layers are absent: the chain without the first n sets.
    for dropped in 0..8usize {
        let keep: Vec<u32> = [8, 7, 6, 5, 4, 3, 2, 1].into_iter().skip(dropped).collect();
        let mut keep = keep;
        keep.reverse();
        let chain = r.chain(&host("web-01"), &keep, "v", None);
        let top = [
            Layer::IncludeParams,
            Layer::RoleParams,
            Layer::IncludeVars,
            Layer::BlockTaskVars,
            Layer::RoleVars,
            Layer::PlayVarsFiles,
            Layer::PlayVars,
            Layer::HostVars,
        ][dropped];
        assert_eq!(chain[0].layer, top, "after {dropped} sets");
    }
    // The values come from the files.
    assert_eq!(chain[7].value, Some(text("hv")));
    assert_eq!(chain[8].value, Some(text("inline-host")));
    assert_eq!(chain[9].value, Some(text("gv-web")));
    assert_eq!(chain[10].value, Some(text("gv-all")));
    assert_eq!(chain[11].value, Some(text("inline-group")));
    assert_eq!(chain[12].value, Some(text("rd")));
}

/// 10.13: `-e` is the strongest layer.
#[test]
fn p10_13_the_extra_vars_win_over_each_layer() {
    let f = fixture(
        &[(HOSTS_PATH, HOSTS), ("playbooks/site.yml", SITE)],
        vec![play(1, "web", vec![step("t", "ansible.builtin.debug", "playbooks/site.yml", 6)])],
        vec![set(1, SetSource::IncludeParam, "playbooks/site.yml", &[("v", 6, "ip")])],
    );
    let r = Resolver::new(&f.outline, &f.model, &f.files, &f.inventory).unwrap();
    let extra = Def {
        layer: Layer::ExtraVars,
        file: f.outline.playbook.clone(),
        line: 4,
        val: pupitre_core::plan::value::Val {
            json: Some(text("run")),
            var_type: pupitre_core::plan::types::VarType::Text,
            hidden: false,
            template: false,
            nested: false,
        },
        group: None,
        role: None,
    };
    let chain = r.chain(&host("web-01"), &[1], "v", Some(&extra));
    assert_eq!(chain[0].layer, Layer::ExtraVars);
    assert_eq!(chain[0].value, Some(text("run")));
    assert_eq!(chain[1].layer, Layer::IncludeParams);
}

/// 10.13, 10.25: the deeper group wins, and `ansible_group_priority` wins over the name at the same depth.
#[test]
fn p10_13_the_group_depth_and_the_group_priority_order_the_groups() {
    let hosts = "\
all:
  children:
    shallow:
      hosts:
        h1: {}
      vars:
        v: shallow
    outer:
      children:
        deep:
          hosts:
            h1: {}
          vars:
            v: deep
    aaa:
      hosts:
        h2: {}
      vars:
        v: aaa
        ansible_group_priority: 1
    zzz:
      hosts:
        h2: {}
      vars:
        v: zzz
        ansible_group_priority: 1
    top:
      hosts:
        h2: {}
      vars:
        v: top
        ansible_group_priority: 5
";
    let f = fixture(
        &[(HOSTS_PATH, hosts), ("playbooks/site.yml", SITE)],
        vec![play(1, "all", vec![step("t", "ansible.builtin.debug", "playbooks/site.yml", 6)])],
        vec![],
    );
    let r = Resolver::new(&f.outline, &f.model, &f.files, &f.inventory).unwrap();
    // `deep` is at depth 2, `shallow` at depth 1: the deeper group wins.
    assert_eq!(r.chain(&host("h1"), &[], "v", None)[0].value, Some(text("deep")));
    // The same depth and the same priority: the name order decides, and the last wins.
    let names: Vec<&str> = r.host_groups(&host("h2")).iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["aaa", "zzz", "top"]);
    assert_eq!(r.chain(&host("h2"), &[], "v", None)[0].value, Some(text("top")));
}

/// 10.13: a file of the folder `group_vars/<group>/` is read in order of the names, the last wins.
#[test]
fn p10_13_the_files_of_a_vars_folder_are_read_in_the_order_of_the_names() {
    let f = fixture(
        &[
            (HOSTS_PATH, HOSTS),
            ("inventories/production/group_vars/web/a.yml", "v: a\nonly_a: 1\n"),
            ("inventories/production/group_vars/web/b.yml", "v: b\n"),
            ("playbooks/site.yml", SITE),
        ],
        vec![play(1, "web", vec![step("t", "ansible.builtin.debug", "playbooks/site.yml", 6)])],
        vec![],
    );
    let r = Resolver::new(&f.outline, &f.model, &f.files, &f.inventory).unwrap();
    let chain = r.chain(&host("web-01"), &[], "v", None);
    assert_eq!(chain.len(), 2);
    assert_eq!(chain[0].value, Some(text("b")));
    assert_eq!(chain[0].file.as_str(), "inventories/production/group_vars/web/b.yml");
}

/// 10.13: a name that no layer defines has a source of the code, or it is undefined.
#[test]
fn p10_13_a_name_without_a_layer_is_a_fact_a_register_a_loop_or_undefined() {
    let mut registering = step("reg", "ansible.builtin.command", "playbooks/site.yml", 5);
    registering.defines = vec![pupitre_core::plan::types::Define { how: DefineHow::Register, name: "out".to_string() }];
    let mut fact = step("fact", "ansible.builtin.set_fact", "playbooks/site.yml", 6);
    fact.defines = vec![pupitre_core::plan::types::Define { how: DefineHow::SetFact, name: "made".to_string() }];
    let mut looping = step("loop", "ansible.builtin.debug", "playbooks/site.yml", 7);
    looping.defines = vec![pupitre_core::plan::types::Define { how: DefineHow::LoopVar, name: "item".to_string() }];
    let f = fixture(
        &[(HOSTS_PATH, HOSTS), ("playbooks/site.yml", SITE)],
        vec![play(
            1,
            "web",
            vec![registering, fact, looping, step("use", "ansible.builtin.debug", "playbooks/site.yml", 8)],
        )],
        vec![],
    );
    let r = Resolver::new(&f.outline, &f.model, &f.files, &f.inventory).unwrap();
    let web = host("web-01");
    assert_eq!(r.source_of(0, 3, &web, "out", None), Source::Registered);
    assert_eq!(r.source_of(0, 3, &web, "made", None), Source::Fact);
    assert_eq!(r.source_of(0, 2, &web, "item", None), Source::Loop);
    assert_eq!(r.source_of(0, 3, &web, "nothing", None), Source::Undefined);
    // The name of the first step is not yet registered.
    assert_eq!(r.source_of(0, 0, &web, "out", None), Source::Undefined);
}
