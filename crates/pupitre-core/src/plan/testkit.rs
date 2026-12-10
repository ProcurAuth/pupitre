// SPDX-License-Identifier: MIT OR Apache-2.0
//! Builders of outlines for tests (10.8). A test of the plan, of the targets or of the Run
//! variables makes an outline here, with no helper and no ansible-core.
//!
//! The builders make a well-formed outline: the keys are distinct, the ids of the sets follow the
//! order, and the status follows the members `unknown`. A test that needs a fault changes the
//! value after the call.

use std::collections::BTreeMap;

use super::types::{
    Define, DefineHow, FactsMode, Include, Outline, OutlineStatus, PathSeg, Play, SetSource, SetValue, SetVar, Step,
    StepFlag, StepKey, Unknown, UnknownReason, Use, ValueKind, VarSet,
};
use crate::etag::sha256_hex;
use crate::folder::model::{FileClass, FileEntry, FileMap, Layout, RelPath};

/// A step key that depends on a seed: the SHA-256 of the seed, as hexadecimal characters.
pub fn key(seed: &str) -> StepKey {
    // `sha256_hex` always gives a valid key.
    StepKey::parse(&sha256_hex(seed.as_bytes())).expect("sha256_hex gives a step key")
}

/// A use of a variable with no path, read by the field `args`.
pub fn use_of(name: &str) -> Use {
    Use {
        name: name.to_string(),
        path: Vec::new(),
        fields: vec!["args".to_string()],
        open: false,
        guarded: false,
        host: None,
    }
}

/// A use of a variable with a path of names, read by the field `args`.
pub fn use_with_path(name: &str, path: &[&str]) -> Use {
    Use { path: path.iter().map(|s| PathSeg::Name((*s).to_string())).collect(), ..use_of(name) }
}

/// An entry `unknown` with the reason and no other member.
pub fn unknown(reason: UnknownReason) -> Unknown {
    Unknown { reason, class: None, file: None, line: None, plugin: None }
}

/// A step. The key is the key of the seed `<file>:<line>`.
pub fn step(name: &str, action: &str, file: &str, line: u32) -> Step {
    Step {
        key: key(&format!("{file}:{line}")),
        name: name.to_string(),
        action: action.to_string(),
        file: file.to_string(),
        line,
        role: None,
        flags: Vec::new(),
        sets: Vec::new(),
        uses: Some(Vec::new()),
        defines: Vec::new(),
        include: None,
        unknown: Vec::new(),
    }
}

/// A step with its uses.
pub fn step_with_uses(name: &str, file: &str, line: u32, uses: Vec<Use>) -> Step {
    Step { uses: Some(uses), ..step(name, "ansible.builtin.debug", file, line) }
}

/// A step that defines a name.
pub fn step_defining(name: &str, file: &str, line: u32, how: DefineHow, defined: &str) -> Step {
    Step {
        defines: vec![Define { how, name: defined.to_string() }],
        ..step(name, "ansible.builtin.set_fact", file, line)
    }
}

/// A step that imports a file.
pub fn step_including(name: &str, file: &str, line: u32, kind: &str, target: &str) -> Step {
    Step {
        include: Some(Include { kind: kind.to_string(), target: target.to_string() }),
        ..step(name, &format!("ansible.builtin.{kind}"), file, line)
    }
}

/// A play with the number, the hosts pattern and the steps. It gathers no facts, and it is no
/// controller play.
pub fn play(number: u32, hosts: &str, steps: Vec<Step>) -> Play {
    Play {
        play: number,
        name: format!("Play {number}"),
        hosts: hosts.to_string(),
        facts: FactsMode::No,
        sets: Vec::new(),
        steps,
        handlers: Vec::new(),
        unknown: Vec::new(),
        controller: false,
        check_mode_off: false,
    }
}

/// A scalar value of a text.
pub fn text_value(text: &str) -> SetValue {
    SetValue { kind: ValueKind::Text, text: Some(text.to_string()), uses: Vec::new(), paths: Vec::new() }
}

/// A set of variables with the id, the source, the file and the variables `(name, line, value)`.
pub fn set(id: u32, source: SetSource, file: &str, variables: Vec<(&str, u32, SetValue)>) -> VarSet {
    VarSet {
        id,
        source,
        file: file.to_string(),
        role: None,
        variables: variables.into_iter().map(|(n, line, value)| SetVar { name: n.to_string(), line, value }).collect(),
    }
}

/// The status that 10.8 gives: `partial` when a play or a step has an entry `unknown`.
pub fn status_of(plays: &[Play]) -> OutlineStatus {
    let any =
        plays.iter().any(|p| !p.unknown.is_empty() || p.steps.iter().chain(&p.handlers).any(|s| !s.unknown.is_empty()));
    if any { OutlineStatus::Partial } else { OutlineStatus::Complete }
}

/// An outline of `plays` and `sets`, for the playbook `playbooks/site.yml`. The member `files` holds
/// the playbook and each file that a step or a set names, with the hash of `file_text(path)`. The
/// status follows the members `unknown`.
pub fn outline(plays: Vec<Play>, sets: Vec<VarSet>) -> Outline {
    let playbook = rel("playbooks/site.yml");
    let mut files = BTreeMap::new();
    files.insert(playbook.clone(), sha256_hex(file_text("playbooks/site.yml").as_bytes()));
    let named = plays
        .iter()
        .flat_map(|p| p.steps.iter().chain(&p.handlers).map(|s| s.file.clone()))
        .chain(sets.iter().map(|s| s.file.clone()));
    for path in named {
        let hash = sha256_hex(file_text(&path).as_bytes());
        files.insert(rel(&path), hash);
    }
    let status = status_of(&plays);
    Outline {
        ansible: "2.19.4".to_string(),
        files,
        playbook,
        plays,
        reserved: ["group_names", "groups", "hostvars", "inventory_hostname", "omit"].map(str::to_string).to_vec(),
        sets,
        status,
    }
}

/// A path that the tests write. The depth bound is generous, as the limits of 6.14.
pub fn rel(path: &str) -> RelPath {
    RelPath::parse(path, 16).expect("a path of a test")
}

/// The text of the file `path` in the copy of a test: a line with the path.
pub fn file_text(path: &str) -> String {
    format!("# {path}\n")
}

/// The layout of 2.2 with the default folders.
pub fn layout() -> Layout {
    Layout { inventories_dir: rel("inventories"), playbooks_dir: rel("playbooks"), excluded_dirs: Vec::new() }
}

/// The copy that matches [`outline`]: each file of the member `files`, with the text of
/// [`file_text`].
pub fn copy_of(outline: &Outline) -> FileMap {
    let mut map = FileMap::new(layout());
    for path in outline.files.keys() {
        map.insert(FileEntry::new(path.clone(), file_text(path.as_str()).into_bytes(), FileClass::Other));
    }
    map
}

/// An outline with two plays, two sets, a role, an include, a use with a path and one handler. The
/// outline of the examples of the tests of the reader and of the writer.
pub fn sample_outline() -> Outline {
    let mut role_step = step_with_uses(
        "Write the config",
        "roles/app/tasks/main.yml",
        3,
        vec![use_with_path("app_config", &["limits", "max_clients"])],
    );
    role_step.role = Some("app".to_string());
    role_step.flags = vec![StepFlag::Notify, StepFlag::When];
    role_step.sets = vec![1, 2];
    let mut handler = step("Restart app", "ansible.builtin.service", "roles/app/handlers/main.yml", 2);
    handler.flags = vec![StepFlag::Handler];
    handler.role = Some("app".to_string());
    let mut first = play(
        1,
        "web",
        vec![role_step, step_defining("Set a fact", "playbooks/site.yml", 9, DefineHow::SetFact, "app_mode")],
    );
    first.handlers = vec![handler];
    first.sets = vec![1];
    let mut second = play(
        2,
        "{{ target_group }}",
        vec![step_including("Load more", "playbooks/site.yml", 20, "include_tasks", "more.yml")],
    );
    second.controller = true;
    let mut lookup = unknown(UnknownReason::Lookup);
    lookup.plugin = Some("pipe".to_string());
    second.steps[0].unknown = vec![lookup];
    let sets = vec![
        set(1, SetSource::RoleDefault, "roles/app/defaults/main.yml", vec![("app_port", 3, text_value("7443"))]),
        set(2, SetSource::PlayVars, "playbooks/site.yml", vec![("mode", 5, text_value("fast"))]),
    ];
    outline(vec![first, second], sets)
}
