// SPDX-License-Identifier: MIT OR Apache-2.0
//! 7.10, 6.14: the plan reads each YAML file with `limits.max_yaml_depth`, not with a fixed depth.
//! A file that is deeper than 32 levels and inside the key 64 must stay in the plan.

mod sources_support;

use pupitre_core::folder::model::{FileMap, FolderLimits};
use pupitre_core::folder::{self, FolderModel};
use pupitre_core::plan::testkit::{self, play};
use pupitre_core::plan::types::{Outline, RunVarKind};
use pupitre_core::plan::used_files::used_files;
use pupitre_core::plan::write_target::{Spot, write_target};
use pupitre_core::plan::{rollout, run_vars};
use pupitre_core::yaml;
use sources_support::{HOSTS, HOSTS_PATH, hosts, inventory, limits, map};

/// A list that nests `levels` lists: `[[[x]]]`.
fn nested(levels: usize) -> String {
    format!("{}x{}", "[".repeat(levels), "]".repeat(levels))
}

fn deep_limits() -> FolderLimits {
    FolderLimits { max_yaml_depth: 64, ..limits() }
}

fn model_of(files: &FileMap) -> FolderModel {
    folder::read(files, &deep_limits()).expect("the folder is inside the limits")
}

fn playbook() -> String {
    format!(
        "---\n- hosts: web\n  vars:\n    deep: {}\n    app_port: 8080\n  vars_prompt:\n    - name: release\n      prompt: Release\n      default: v1\n",
        nested(30)
    )
}

fn outline() -> Outline {
    testkit::outline(vec![play(1, "web", vec![])], vec![])
}

/// 7.10: the text of the tests is above the fixed depth 32 and inside the key 64.
#[test]
fn p7_10_the_test_files_are_deeper_than_32_and_inside_64() {
    let text = playbook();
    assert!(yaml::read(&text, 32).is_err());
    assert!(yaml::read(&text, 64).is_ok());
}

/// 7.10: the Run variables of a playbook that is deeper than 32 levels are in the plan (key 64).
#[test]
fn p7_10_run_vars_read_a_playbook_at_the_depth_of_the_key() {
    let files = map(&[(HOSTS_PATH, HOSTS), ("playbooks/site.yml", &playbook())]);
    let model = model_of(&files);
    assert!(model.refused.is_empty(), "{:?}", model.refused);
    let vars = run_vars(&outline(), &model, &files, &inventory(), &[]);
    let names: Vec<&str> = vars.iter().map(|v| v.name.as_str()).collect();
    assert!(names.contains(&"app_port"), "{names:?}");
    assert!(names.contains(&"release"), "{names:?}");
}

/// 7.10: the write target of a `prompt` variable reads the playbook at the depth of the key.
#[test]
fn p7_10_the_write_target_of_a_prompt_variable_reads_at_the_depth_of_the_key() {
    let files = map(&[(HOSTS_PATH, HOSTS), ("playbooks/site.yml", &playbook())]);
    let model = model_of(&files);
    let out = outline();
    let vars = run_vars(&out, &model, &files, &inventory(), &[]);
    let release = vars.iter().find(|v| v.kind == RunVarKind::Prompt).expect("the prompt variable");
    let target = write_target(&out, &model, &files, &inventory(), Spot::RunVar(release));
    assert!(target.is_ok(), "{target:?}");
}

/// 7.10: a `!vault` value in a vars file that is deeper than 32 levels needs a vault password (10.18).
#[test]
fn p7_10_the_vault_check_of_the_used_files_reads_at_the_depth_of_the_key() {
    let vars_file = format!("deep: {}\nsecret: !vault |\n  $ANSIBLE_VAULT;1.1;AES256\n  3630\n", nested(32));
    let files = map(&[
        (HOSTS_PATH, HOSTS),
        ("inventories/production/group_vars/web.yml", &vars_file),
        ("playbooks/site.yml", "---\n- hosts: web\n  tasks: []\n"),
    ]);
    assert!(yaml::read(&vars_file, 32).is_err());
    let model = model_of(&files);
    assert!(model.refused.is_empty(), "{:?}", model.refused);
    let used = used_files(&outline(), &model, &files, &inventory(), &hosts(&["web-01"]), 100).unwrap();
    assert!(used.vault_needed);
}

/// 7.10: the hosts that a YAML hosts file names under `all.hosts` are read at the depth of the key.
#[test]
fn p7_10_the_hosts_view_reads_the_hosts_file_at_the_depth_of_the_key() {
    // `web-01` is in `all.hosts` and in the group `app`. `web-02` is in `all.hosts` only.
    let text = format!(
        "all:\n  hosts:\n    web-01:\n      deep: {}\n    web-02: {{}}\n  children:\n    app:\n      hosts:\n        web-01: {{}}\n",
        nested(30)
    );
    let files = map(&[("inventories/production/hosts.yml", &text)]);
    assert!(yaml::read(&text, 32).is_err());
    let model = model_of(&files);
    assert!(model.refused.is_empty(), "{:?}", model.refused);
    let inv = &model.inventories[0];
    let view = rollout::view(inv, &files, model.max_yaml_depth);
    let (_, all) = view.groups.iter().find(|(name, _)| name == "all").expect("the group all");
    let names: Vec<&str> = all.iter().map(|i| view.hosts[*i].as_str()).collect();
    assert_eq!(names, ["web-01", "web-02"]);
}
