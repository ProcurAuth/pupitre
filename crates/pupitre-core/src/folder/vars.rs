// SPDX-License-Identifier: MIT OR Apache-2.0
//! The files of `group_vars` and `host_vars` (2.2, 2.3).

use crate::yaml::{Node, Value};

use super::classify::extension;
use super::model::VarModel;
use super::refuse::Refusal;

/// The group or the host that a vars file names, or `None` when Ansible does not load the file.
///
/// `rest` holds the segments of the path below `group_vars` or `host_vars`. A file directly below the
/// folder names its group or host with its name without the extension `.yml`, `.yaml` or `.json`. A
/// name with another extension, or none, is the full name: `web-01.example.test` is a host name, not a
/// file with the extension `.test` (2.2). A file in a folder names its group or host with the name of the
/// first folder. Its name has the extension `.yml`, `.yaml` or `.json`, or none. A file below a folder with an extension
/// that is not the first one has no owner: ansible-core does not enter such a folder. ansible-core reads a folder
/// `web.yml` for the name `web`, so the owner of such a folder is the name without the extension. Each part of
/// Pupitre that needs the owner of a vars file calls this function.
pub(crate) fn owner<S: AsRef<str>>(rest: &[S]) -> Option<String> {
    let name = rest.last()?.as_ref();
    // ansible-core enters a folder below the first one only when its name has no extension.
    if rest.len() >= 3 && rest[1..rest.len() - 1].iter().any(|folder| !extension(folder.as_ref()).is_empty()) {
        return None;
    }
    let ext = extension(name);
    let known = matches!(ext, "" | ".yml" | ".yaml" | ".json");
    if rest.len() == 1 {
        let stem = if known { &name[..name.len() - ext.len()] } else { name };
        Some(stem.to_string())
    } else if known {
        let folder = rest[0].as_ref();
        Some(folder[..folder.len() - folder_extension(folder).len()].to_string())
    } else {
        None
    }
}

/// The extension `.yml`, `.yaml` or `.json` of the name of a folder, or `""`. ansible-core strips it from
/// the name of a folder of `group_vars` and `host_vars` (2.7).
pub(crate) fn folder_extension(folder: &str) -> &str {
    let ext = extension(folder);
    if matches!(ext, ".yml" | ".yaml" | ".json") { ext } else { "" }
}

/// Read the variables of a vars file from its tree. The tree is a mapping with text keys, or null
/// for an empty file.
pub(crate) fn read(root: &Node) -> Result<Vec<VarModel>, Refusal> {
    match &root.value {
        Value::Null => Ok(Vec::new()),
        Value::Map(pairs) => {
            let mut vars = Vec::with_capacity(pairs.len());
            for (key, value) in pairs {
                let Value::Str(name) = &key.value else {
                    return Err(Refusal::new(key.line, "The name of a variable is not a text."));
                };
                vars.push(VarModel { name: name.clone(), line: key.line, value: value.clone() });
            }
            Ok(vars)
        }
        _ => Err(Refusal::new(root.line, "A vars file is not a mapping.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yaml;

    fn rest(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn p2_2_the_name_of_the_file_or_the_first_folder_gives_the_owner() {
        assert_eq!(owner(&rest(&["web.yml"])).as_deref(), Some("web"));
        assert_eq!(owner(&rest(&["web.yaml"])).as_deref(), Some("web"));
        assert_eq!(owner(&rest(&["web.json"])).as_deref(), Some("web"));
        assert_eq!(owner(&rest(&["web"])).as_deref(), Some("web"));
        assert_eq!(owner(&rest(&["web-01.example.test.yml"])).as_deref(), Some("web-01.example.test"));
        assert_eq!(owner(&rest(&["web", "main.yml"])).as_deref(), Some("web"));
        assert_eq!(owner(&rest(&["web", "deep", "x"])).as_deref(), Some("web"));
    }

    #[test]
    fn p2_7_a_folder_with_a_yaml_extension_names_the_group_without_it() {
        assert_eq!(owner(&rest(&["web.yml", "x.yml"])).as_deref(), Some("web"));
        assert_eq!(owner(&rest(&["web.yaml", "a", "x"])).as_deref(), Some("web"));
        assert_eq!(owner(&rest(&["web.json", "x.json"])).as_deref(), Some("web"));
        // Another extension is part of the name.
        assert_eq!(owner(&rest(&["web.test", "x.yml"])).as_deref(), Some("web.test"));
        assert_eq!(owner(&rest(&["web.yml", "x.txt"])), None);
    }

    #[test]
    fn p2_2_a_folder_with_an_extension_below_the_owner_folder_gives_no_owner() {
        // ansible-core enters a folder with no extension only (`_get_dir_vars_files`).
        assert_eq!(owner(&rest(&["web", "sub.d", "x.yml"])), None);
        assert_eq!(owner(&rest(&["web", "a", "sub.test", "x"])), None);
        assert_eq!(owner(&rest(&["web.yml", "sub.d", "x.yml"])), None);
        assert_eq!(owner(&rest(&["web", "a", "b", "x.yml"])).as_deref(), Some("web"));
        // The owner folder itself keeps the rule of 2.2: another extension is part of the name.
        assert_eq!(owner(&rest(&["web.test", "x.yml"])).as_deref(), Some("web.test"));
    }

    #[test]
    fn p2_2_a_name_that_does_not_end_in_a_yaml_extension_is_the_full_name() {
        // A file directly below the folder: the name is the full name of the group or the host (2.2).
        assert_eq!(owner(&rest(&["web.txt"])).as_deref(), Some("web.txt"));
        assert_eq!(owner(&rest(&["web-01.example.test"])).as_deref(), Some("web-01.example.test"));
        assert_eq!(owner(&rest(&["db.prod"])).as_deref(), Some("db.prod"));
        // A file in a folder needs one of the extensions of 2.2, or none.
        assert_eq!(owner(&rest(&["web", "notes.md"])), None);
        assert_eq!(owner(&rest(&["web-01.example.test", "main.txt"])), None);
        assert_eq!(owner(&rest(&["web-01.example.test", "main.yml"])).as_deref(), Some("web-01.example.test"));
    }

    #[test]
    fn p2_2_a_vars_file_gives_its_variables_with_their_lines() {
        let root = yaml::read("---\nntp: pool\n# note\nports: [80, 443]\n", 32).unwrap();
        let vars = read(&root).unwrap();
        assert_eq!(vars.iter().map(|v| (v.name.as_str(), v.line)).collect::<Vec<_>>(), [("ntp", 2), ("ports", 4)]);
        assert_eq!(read(&yaml::read("", 32).unwrap()).unwrap(), vec![]);
        assert_eq!(read(&yaml::read("---\n# nothing\n", 32).unwrap()).unwrap(), vec![]);
    }

    #[test]
    fn p2_7_a_vars_file_that_is_no_mapping_with_text_keys_is_refused() {
        for (text, line) in [("- a\n", 1), ("just text\n", 1), ("1: x\n", 1), ("a: 1\ntrue: 2\n", 2)] {
            let error = read(&yaml::read(text, 32).unwrap()).unwrap_err();
            assert_eq!(error.line, line, "{text:?}");
        }
    }
}
