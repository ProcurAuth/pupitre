// SPDX-License-Identifier: MIT OR Apache-2.0
//! The reader of a YAML hosts file: `hosts.yml` and `hosts.yaml` (2.2, 2.3).
//!
//! The file is a mapping. Each key is a group name. The value of a group is a mapping or null.
//! A group has the keys `hosts`, `vars` and `children`, and each value is a mapping or null:
//!
//! - `hosts` maps a host name to null or to a mapping of variables;
//! - `vars` maps a name to a value;
//! - `children` maps a group name to a group.
//!
//! `ansible-core` skips an unknown key, a section that is a string, and a key that is not a text
//! with a warning. This reader refuses them (2.7). It refuses a null file too: `ansible-core`
//! says "Parsed empty YAML file".

use crate::yaml::{Node, Value};

use super::builder::{Builder, Parsed};
use super::model::VarModel;
use super::refuse::Refusal;

fn key_text(key: &Node, what: &str) -> Result<String, Refusal> {
    match &key.value {
        Value::Str(text) => Ok(text.clone()),
        _ => Err(Refusal::new(key.line, format!("A {what} name is not a text. Write it as a text."))),
    }
}

/// Read a mapping of variables into the variables of a group or a host.
fn vars_of(node: &Node, what: &str) -> Result<Vec<VarModel>, Refusal> {
    match &node.value {
        Value::Null => Ok(Vec::new()),
        Value::Map(pairs) => {
            let mut out = Vec::with_capacity(pairs.len());
            for (key, value) in pairs {
                let name = key_text(key, what)?;
                out.push(VarModel { name, line: key.line, value: value.clone() });
            }
            Ok(out)
        }
        _ => Err(Refusal::new(node.line, format!("The variables of a {what} are not a mapping."))),
    }
}

fn group_data(builder: &mut Builder, name: &Node, data: &Node) -> Result<usize, Refusal> {
    let text = key_text(name, "group")?;
    let group = builder.group(&text, name.line)?;
    builder.declare(group, name.line);
    match &data.value {
        Value::Null => return Ok(group),
        Value::Map(_) => {}
        _ => return Err(Refusal::new(name.line, "A group is not a mapping or null.")),
    }
    let Some(sections) = data.as_map() else { return Ok(group) };
    for (key, value) in sections {
        let section = key_text(key, "group key")?;
        if !matches!(section.as_str(), "hosts" | "vars" | "children") {
            return Err(Refusal::new(key.line, "A group has a key other than hosts, vars and children."));
        }
        match &value.value {
            Value::Null => continue,
            Value::Map(_) => {}
            _ => return Err(Refusal::new(key.line, "The value of hosts, vars or children is not a mapping.")),
        }
        let pairs = value.as_map().unwrap_or(&[]);
        match section.as_str() {
            "vars" => {
                for var in vars_of(value, "group")? {
                    builder.set_group_var(group, var);
                }
            }
            "hosts" => {
                for (host_key, host_data) in pairs {
                    let host_name = key_text(host_key, "host")?;
                    if host_name.contains(['[', ']', ':']) {
                        return Err(Refusal::new(
                            host_key.line,
                            "A host range, a port or an address with a colon is not valid. Use one host name of 2.1.",
                        ));
                    }
                    let host = builder.host(&host_name, host_key.line)?;
                    builder.add_host_to_group(host, group);
                    for var in vars_of(host_data, "host")? {
                        builder.set_host_var(host, var);
                    }
                }
            }
            _ => {
                for (child_key, child_data) in pairs {
                    let child = group_data(builder, child_key, child_data)?;
                    builder.add_child(group, child, child_key.line)?;
                }
            }
        }
    }
    Ok(group)
}

/// Read a YAML hosts file (2.2). `root` is the tree of the file.
pub(crate) fn parse(root: &Node) -> Result<Parsed, Refusal> {
    let pairs = match &root.value {
        Value::Map(pairs) => pairs,
        Value::Null => return Err(Refusal::new(1, "The hosts file is empty.")),
        _ => return Err(Refusal::new(root.line, "The hosts file is not a mapping of groups.")),
    };
    let mut builder = Builder::new();
    for (name, data) in pairs {
        group_data(&mut builder, name, data)?;
    }
    Ok(builder.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yaml;

    fn names<T: std::fmt::Display>(items: &[T]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    fn read(text: &str) -> Result<Parsed, Refusal> {
        parse(&yaml::read(text, 32).unwrap())
    }

    #[test]
    fn p2_2_a_yaml_hosts_file_gives_hosts_groups_children_and_variables() {
        let text = "\
all:
  hosts:
    h-all:
  vars:
    region: eu
  children:
    web:
      hosts:
        web-01:
          ansible_port: 2222
        h-all:
    app:
      children:
        web:
ungrouped:
  hosts:
    u1:
other:
  hosts:
    o1:
";
        let parsed = read(text).unwrap();
        assert_eq!(
            names(&parsed.hosts.iter().map(|h| h.name.clone()).collect::<Vec<_>>()),
            ["h-all", "web-01", "u1", "o1"]
        );
        assert_eq!(names(&parsed.hosts[0].groups), ["web"]);
        assert_eq!(names(&parsed.hosts[2].groups), ["ungrouped"]);
        let groups: Vec<String> = parsed.groups.iter().map(|g| g.name.to_string()).collect();
        assert_eq!(groups, ["all", "ungrouped", "web", "app", "other"]);
        assert_eq!(parsed.groups[0].line, 1);
        assert_eq!(parsed.groups[0].vars[0].name, "region");
        assert_eq!(parsed.groups[0].vars[0].line, 5);
        assert_eq!(names(&parsed.groups[0].children), ["ungrouped", "web", "app", "other"]);
        let web = &parsed.groups[2];
        assert_eq!(web.line, 7);
        assert_eq!(names(&web.hosts), ["web-01", "h-all"]);
        let web01 = &parsed.hosts[1];
        assert_eq!(web01.line, 9);
        assert_eq!(web01.vars[0].name, "ansible_port");
        assert_eq!(web01.vars[0].line, 10);
        assert_eq!(web01.vars[0].value.value, Value::Int(2222));
    }

    #[test]
    fn p2_2_a_host_that_only_all_names_is_in_ungrouped() {
        let parsed = read("all:\n  hosts:\n    only-all:\n").unwrap();
        assert_eq!(names(&parsed.hosts[0].groups), ["ungrouped"]);
        assert_eq!(names(&parsed.groups[1].hosts), ["only-all"]);
        assert_eq!(names(&parsed.groups[0].children), ["ungrouped"]);
    }

    #[test]
    fn p2_7_each_form_that_the_reader_does_not_accept_gives_a_line() {
        let cases: [(&str, u32); 13] = [
            ("", 1),
            ("- a\n", 1),
            ("all:\n  hosts: web\n", 2),
            ("all:\n  hosts:\n    web[01:03]:\n", 3),
            ("all:\n  hosts:\n    web-01:\n      - x\n", 4),
            ("all:\n  hosts:\n    1:\n", 3),
            ("all:\n  extra:\n    a: 1\n", 2),
            ("all: 5\n", 1),
            ("all:\n  vars:\n    1: x\n", 3),
            ("a:\n  children:\n    a:\n", 3),
            ("a:\n  children:\n    b:\n      children:\n        a:\n", 3),
            ("bad name:\n  hosts: {}\n", 1),
            ("all:\n  hosts:\n    _bad:\n", 3),
        ];
        for (text, line) in cases {
            let root = yaml::read(text, 32).unwrap();
            let error = match parse(&root) {
                Err(error) => error,
                Ok(_) => panic!("the reader accepts {text:?}"),
            };
            assert_eq!(error.line, line, "{text:?}: {}", error.title);
        }
    }
}
