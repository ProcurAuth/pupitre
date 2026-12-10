// SPDX-License-Identifier: MIT OR Apache-2.0
//! The hosts files (2.2, 2.3): the YAML form and the INI form give the same model for the same
//! inventory, and each INI form that 2.2 and 2.7 do not name is accepted or refused as the
//! reader documents it.
//!
//! The big inventories come from a seeded generator (8.12).

mod folder_support;

use std::collections::BTreeMap;

use folder_support::{Rng, limits, names, texts};
use pupitre_core::folder::model::{InventoryModel, VarModel};
use pupitre_core::folder::{self};
use pupitre_core::yaml::Value;

/// A host of the generator: the name, the groups, and the variables of its first place.
type HostSpec = (String, Vec<usize>, Vec<(String, i64)>);

/// One inventory of the generator.
struct Spec {
    groups: Vec<String>,
    /// The children of each group: indexes above the index of the group, so there is no loop.
    children: Vec<Vec<usize>>,
    /// The hosts: name, the groups, and the variables of the first place of the host.
    hosts: Vec<HostSpec>,
    /// The variables of each group.
    group_vars: Vec<Vec<(String, i64)>>,
}

fn spec(seed: u64, hosts: usize, groups: usize) -> Spec {
    let mut rng = Rng::new(seed);
    let group_names: Vec<String> = (0..groups).map(|n| format!("g{n}_{}", rng.below(100))).collect();
    let mut children = vec![Vec::new(); groups];
    for (parent, list) in children.iter_mut().enumerate() {
        for child in parent + 1..groups {
            if rng.below(6) == 0 {
                list.push(child);
            }
        }
    }
    let mut host_list = Vec::new();
    for n in 0..hosts {
        let mut member = Vec::new();
        for _ in 0..rng.below(4) {
            let g = rng.below(groups);
            if !member.contains(&g) {
                member.push(g);
            }
        }
        let vars = (0..rng.below(3)).map(|k| (format!("v{k}"), i64::try_from(rng.below(10_000)).unwrap())).collect();
        host_list.push((format!("h{n}-{}", rng.below(100)), member, vars));
    }
    let group_vars = (0..groups)
        .map(|_| (0..rng.below(3)).map(|k| (format!("gv{k}"), i64::try_from(rng.below(10_000)).unwrap())).collect())
        .collect();
    Spec { groups: group_names, children, hosts: host_list, group_vars }
}

fn ini_of(spec: &Spec) -> String {
    let mut text = String::new();
    let line = |name: &str, vars: &[(String, i64)]| {
        let mut l = name.to_string();
        for (k, v) in vars {
            l.push_str(&format!(" {k}={v}"));
        }
        l.push('\n');
        l
    };
    for (name, member, vars) in &spec.hosts {
        if member.is_empty() {
            text.push_str(&line(name, vars));
        }
    }
    for (index, group) in spec.groups.iter().enumerate() {
        text.push_str(&format!("[{group}]\n"));
        for (name, member, vars) in &spec.hosts {
            if member.contains(&index) {
                // The variables stand at the first group of the host only.
                let first = member[0] == index;
                text.push_str(&line(name, if first { vars } else { &[] }));
            }
        }
        if !spec.children[index].is_empty() {
            text.push_str(&format!("[{group}:children]\n"));
            for child in &spec.children[index] {
                text.push_str(&format!("{}\n", spec.groups[*child]));
            }
        }
        if !spec.group_vars[index].is_empty() {
            text.push_str(&format!("[{group}:vars]\n"));
            for (k, v) in &spec.group_vars[index] {
                text.push_str(&format!("{k} = {v}\n"));
            }
        }
    }
    text
}

fn yaml_of(spec: &Spec) -> String {
    // Each group is a key of the top level. A group that has a parent is still not a child of `all`.
    let mut text = String::new();
    for index in 0..spec.groups.len() {
        group_yaml(spec, index, &mut text);
    }
    // The hosts with no group are in `ungrouped`.
    let ungrouped: Vec<_> = spec.hosts.iter().filter(|h| h.1.is_empty()).collect();
    if !ungrouped.is_empty() {
        text.push_str("ungrouped:\n  hosts:\n");
        for (name, _, vars) in ungrouped {
            text.push_str(&format!("    {name}:\n"));
            for (k, v) in vars {
                text.push_str(&format!("      {k}: {v}\n"));
            }
        }
    }
    text
}

/// Write a group as a key of the top level. A child is named under its parent with no body.
fn group_yaml(spec: &Spec, index: usize, text: &mut String) {
    text.push_str(&format!("{}:\n", spec.groups[index]));
    let inner = "  ";
    let members: Vec<_> = spec.hosts.iter().filter(|h| h.1.contains(&index)).collect();
    if !members.is_empty() {
        text.push_str(&format!("{inner}hosts:\n"));
        for (name, member, vars) in members {
            text.push_str(&format!("{inner}  {name}:\n"));
            if member[0] == index {
                for (k, v) in vars {
                    text.push_str(&format!("{inner}    {k}: {v}\n"));
                }
            }
        }
    }
    if !spec.group_vars[index].is_empty() {
        text.push_str(&format!("{inner}vars:\n"));
        for (k, v) in &spec.group_vars[index] {
            text.push_str(&format!("{inner}  {k}: {v}\n"));
        }
    }
    if !spec.children[index].is_empty() {
        text.push_str(&format!("{inner}children:\n"));
        for child in &spec.children[index] {
            // A child group appears here with its name only: its own block is a key of the top level.
            text.push_str(&format!("{inner}  {}:\n", spec.groups[*child]));
        }
    }
}

fn vars_of(vars: &[VarModel]) -> BTreeMap<String, Value> {
    vars.iter().map(|v| (v.name.clone(), v.value.value.clone())).collect()
}

/// The facts of an inventory that do not depend on the order of the file.
type Facts = (
    Vec<(String, Vec<String>, BTreeMap<String, Value>)>,
    Vec<(String, Vec<String>, Vec<String>, BTreeMap<String, Value>)>,
);

fn facts(inventory: &InventoryModel) -> Facts {
    let mut hosts: Vec<_> = inventory
        .hosts
        .iter()
        .map(|h| {
            let mut groups = names(&h.groups);
            groups.sort();
            (h.name.to_string(), groups, vars_of(&h.vars))
        })
        .collect();
    hosts.sort_by(|a, b| a.0.cmp(&b.0));
    let mut groups: Vec<_> = inventory
        .groups
        .iter()
        .map(|g| {
            let (mut hs, mut cs) = (names(&g.hosts), names(&g.children));
            hs.sort();
            cs.sort();
            (g.name.to_string(), hs, cs, vars_of(&g.vars))
        })
        .collect();
    groups.sort_by(|a, b| a.0.cmp(&b.0));
    (hosts, groups)
}

fn read_one(name: &str, text: &str) -> InventoryModel {
    let path = format!("inventories/p/{name}");
    let model = folder::read(&texts(&[(&path, text)]), &limits()).unwrap();
    assert!(model.refused.is_empty(), "{path}: {:?}\n{text}", model.refused);
    model.inventories.into_iter().next().unwrap()
}

#[test]
fn p2_2_the_yaml_form_and_the_ini_form_give_the_same_model_for_seeded_inventories() {
    for seed in 1..=40u64 {
        let spec = spec(seed, 25 + usize::try_from(seed).unwrap(), 4 + usize::try_from(seed % 7).unwrap());
        let ini = read_one("hosts.ini", &ini_of(&spec));
        let yaml = read_one("hosts.yml", &yaml_of(&spec));
        assert_eq!(facts(&ini), facts(&yaml), "seed {seed}");
        assert!(!ini.hosts.is_empty());
    }
}

#[test]
fn p2_2_a_large_seeded_inventory_has_each_host_one_time() {
    let spec = spec(99, 1000, 30);
    let ini = read_one("hosts.ini", &ini_of(&spec));
    assert_eq!(ini.hosts.len(), 1000);
    let yaml = read_one("hosts.yml", &yaml_of(&spec));
    assert_eq!(facts(&ini), facts(&yaml));
}

#[test]
fn p2_2_the_names_of_the_hosts_file_names_are_the_four_of_the_layout() {
    for (name, ok) in [("hosts.yml", true), ("hosts.yaml", true), ("hosts", true), ("hosts.ini", true)] {
        let text =
            if name.ends_with("yml") || name.ends_with("yaml") { "all:\n  hosts:\n    web-01:\n" } else { "web-01\n" };
        let inventory = read_one(name, text);
        assert_eq!(inventory.hosts.len(), usize::from(ok), "{name}");
    }
    // Another name is no hosts file: the inventory has no host.
    let model = folder::read(&texts(&[("inventories/p/hosts.json", "{}")]), &limits()).unwrap();
    assert!(model.inventories[0].hosts_file.is_none());
}

#[test]
fn p2_2_an_ini_value_has_the_type_that_ansible_gives_it() {
    let inventory =
        read_one("hosts.ini", "[web]\nweb-01 a=1 b=\"x y\" c=True d=None e=1.5 f=text g=\"5\" h=0644 i=10.0.0.1\n");
    let vars = vars_of(&inventory.hosts[0].vars);
    assert_eq!(vars["a"], Value::Int(1));
    // The token has no quote after the cut of shlex, so the text is 5 and literal_eval reads an integer.
    assert_eq!(vars["g"], Value::Int(5));
    assert_eq!(vars["b"], Value::Str("x y".into()));
    assert_eq!(vars["c"], Value::Bool(true));
    assert_eq!(vars["d"], Value::Null);
    assert_eq!(vars["e"], Value::Float(1.5));
    assert_eq!(vars["f"], Value::Str("text".into()));
    // Python refuses a decimal integer with a zero at the start, and an address with three points.
    assert_eq!(vars["h"], Value::Str("0644".into()));
    assert_eq!(vars["i"], Value::Str("10.0.0.1".into()));
    // In a group section no shlex cut happens, so a quoted number stays a string.
    let inventory = read_one("hosts.ini", "[web]\nweb-01\n[web:vars]\nport = \"22\"\nn = 22\n");
    let web = inventory.groups.iter().find(|g| g.name.as_str() == "web").unwrap();
    assert_eq!(vars_of(&web.vars)["port"], Value::Str("22".into()));
    assert_eq!(vars_of(&web.vars)["n"], Value::Int(22));
}

#[test]
fn p2_13_an_ini_value_that_python_reads_as_another_type_is_a_refused_file() {
    // `ast.literal_eval` reads a list, a map, a tuple, a prefixed text and a number with `_` or a
    // radix as another value. The reader refuses the file, so the page never shows a wrong type.
    let hosts = ["[1,2]", "\"{'k': 'v'}\"", "\"(1, 2)\"", "\"u'admin'\"", "1_0.5", "0x_1f", "0x10", "5j"];
    for value in hosts {
        let text = format!("[web]\nweb-01 a={value}\n");
        let model = folder::read(&texts(&[("inventories/p/hosts.ini", &text)]), &limits()).unwrap();
        assert_eq!(model.refused.len(), 1, "{text:?}");
        assert_eq!(model.refused[0].problems[0].rule, "F5", "{text:?}");
    }
    for value in ["[1, 2]", "{'k': 'v'}", "u'admin'", "1_0.5", "0x_1f"] {
        let text = format!("[web]\nweb-01\n[web:vars]\nk = {value}\n");
        let model = folder::read(&texts(&[("inventories/p/hosts.ini", &text)]), &limits()).unwrap();
        assert_eq!(model.refused.len(), 1, "{text:?}");
    }
    // The quoted form is a text for Python and for the reader.
    let inventory = read_one("hosts.ini", "[web]\nweb-01\n[web:vars]\nk = \"[1, 2]\"\nu = \"u'admin'\"\n");
    let web = inventory.groups.iter().find(|g| g.name.as_str() == "web").unwrap();
    assert_eq!(vars_of(&web.vars)["k"], Value::Str("[1, 2]".into()));
    assert_eq!(vars_of(&web.vars)["u"], Value::Str("u'admin'".into()));
}

#[test]
fn p2_2_each_ini_form_that_part_two_does_not_name_is_accepted_or_refused_as_the_reader_documents() {
    let accepted = [
        "# comment\n; comment\n\nweb-01\n",
        "[web]  # comment after the header\nweb-01\n",
        "[web]\nweb-01 # comment\n",
        "[web]\nweb-01 a=1\t b=2\n",
        "  [web]\n  web-01\n",
        "[web]\nweb-01\n[web]\nweb-02\n",
        "[web:children] # c\nweb_a\n[web_a]\n",
        "[web:hosts]\nweb-01\n",
        "[all]\nweb-01\n",
        "[ungrouped]\nweb-01\n",
    ];
    for text in accepted {
        let path = "inventories/p/hosts.ini";
        let model = folder::read(&texts(&[(path, text)]), &limits()).unwrap();
        assert!(model.refused.is_empty(), "{text:?}: {:?}", model.refused);
    }
    let refused = [
        "[web]\nweb[01:03]\n",
        "[web]\nweb-01:22\n",
        "[web]\n::1\n",
        "[web]\nweb-01 a\n",
        "[web]\n_web\n",
        "[we b]\n",
        "[web:other]\nx\n",
        "[web:children]\nnobody\n",
        "[ghost:vars]\na=1\n",
        "[web:children]\nweb\n",
        "[web]\n\"unterminated\n",
        "[web]\nweb-01 a=\"unterminated\n",
        "[web:vars]\nnoequal\n",
        "[web:children]\na b\n[a]\n",
    ];
    for text in refused {
        let path = "inventories/p/hosts.ini";
        let model = folder::read(&texts(&[(path, text)]), &limits()).unwrap();
        assert_eq!(model.refused.len(), 1, "{text:?}");
        assert_eq!(model.refused[0].problems[0].rule, "F5");
    }
}

#[test]
fn p2_2_a_host_that_two_sections_name_has_the_last_value_of_a_variable() {
    let inventory = read_one("hosts.ini", "[a]\nh1 x=1 y=1\n[b]\nh1 x=2\n");
    let host = &inventory.hosts[0];
    assert_eq!(names(&host.groups), ["a", "b"]);
    let vars: Vec<(&str, &Value, u32)> = host.vars.iter().map(|v| (v.name.as_str(), &v.value.value, v.line)).collect();
    assert_eq!(vars, [("x", &Value::Int(2), 4), ("y", &Value::Int(1), 2)]);
}

#[test]
fn p2_2_each_group_with_no_parent_is_a_child_of_all_and_ungrouped_comes_first() {
    let inventory = read_one("hosts.ini", "[a:children]\nb\n[b]\nh\n[c]\nk\n");
    let all = &inventory.groups[0];
    assert_eq!(all.name.as_str(), "all");
    assert_eq!(names(&all.children), ["ungrouped", "a", "c"]);
    assert_eq!(names(&all.hosts), ["h", "k"]);
}

#[test]
fn p2_2_the_line_of_an_implicit_group_is_zero_and_the_line_of_a_named_group_is_its_header() {
    let inventory = read_one("hosts.ini", "[all:vars]\nk=1\n[web]\nh\n");
    let by_name = |n: &str| inventory.groups.iter().find(|g| g.name.as_str() == n).unwrap();
    assert_eq!(by_name("all").line, 1);
    assert_eq!(by_name("ungrouped").line, 0);
    assert_eq!(by_name("web").line, 3);
}

#[test]
fn p2_2_a_yaml_hosts_file_refuses_each_form_that_ansible_only_warns_about() {
    for text in [
        "all:\n  hosts: web-01\n",
        "all:\n  extra: {a: 1}\n",
        "all:\n  hosts:\n    web[01:02]:\n",
        "- all\n",
        "",
        "all:\n  hosts:\n    web-01:\n      - a\n",
        "all:\n  children:\n    a:\n      children:\n        all:\n",
    ] {
        let model = folder::read(&texts(&[("inventories/p/hosts.yml", text)]), &limits()).unwrap();
        assert_eq!(model.refused.len(), 1, "{text:?}");
    }
}

#[test]
fn p2_2_the_values_of_a_yaml_hosts_file_keep_their_yaml_types_and_their_lines() {
    let text = "all:\n  hosts:\n    web-01:\n      a: yes\n      b: [1, 2]\n      c: {d: e}\n      f: ~\n";
    let inventory = read_one("hosts.yml", text);
    let vars = &inventory.hosts[0].vars;
    assert_eq!(vars.iter().map(|v| v.line).collect::<Vec<_>>(), [4, 5, 6, 7]);
    assert_eq!(vars[0].value.value, Value::Bool(true));
    assert!(vars[1].value.value.as_seq_len() == Some(2));
    assert_eq!(vars[3].value.value, Value::Null);
}

trait SeqLen {
    fn as_seq_len(&self) -> Option<usize>;
}

impl SeqLen for Value {
    fn as_seq_len(&self) -> Option<usize> {
        match self {
            Value::Seq(items) => Some(items.len()),
            _ => None,
        }
    }
}
