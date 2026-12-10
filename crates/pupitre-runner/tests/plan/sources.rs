// SPDX-License-Identifier: MIT OR Apache-2.0
//! 10.10 to 10.16, 10.25: the logic of the plan against a real ansible-core.
//!
//! `sources_test.py` (run by `run.sh` in a container) runs the fixtures of `tests/fixtures/plan/<case>/`
//! with the helper and with ansible-core. It writes `<case>.outline.json` and `<case>.truth.json` for
//! each version. The tests here read the files of the case and these two results. They give the files
//! to the functions of `pupitre_core::plan` and compare the answers with what ansible-core said:
//!
//! - the hosts of each play, and their order, against `--list-hosts` and `ansible_play_hosts_all`;
//! - the winner of each probed variable on each host, against the value in the debug task;
//! - the matrix of the host variables, against the same values;
//! - the batches of each play, against `ansible_play_batch`;
//! - the connection, the user and the port of each host, against `ansible_connection`,
//!   `ansible_user` and `ansible_port` in the task.
//!
//! A version or a case that did not run is reported with a message. A case that ran has to match.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pupitre_core::folder::model::{FileEntry, FileMap, FolderLimits, HostName, InventoryName, Layout, RelPath};
use pupitre_core::folder::{self, FolderModel};
use pupitre_core::json::{self, Json, ReadLimits};
use pupitre_core::plan::connection::{self, UserResult};
use pupitre_core::plan::outline::{OutlineBounds, parse_outline};
use pupitre_core::plan::rollout;
use pupitre_core::plan::sources::{Def, Resolver};
use pupitre_core::plan::targets;
use pupitre_core::plan::types::{Connection, Layer, Outline};
use pupitre_core::plan::value::Val;

const VERSIONS: [&str; 3] = ["core-2.19", "core-2.20", "core-2.21"];

fn rel(text: &str) -> RelPath {
    RelPath::parse(text, 16).unwrap()
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/plan")
}

fn limits() -> FolderLimits {
    FolderLimits {
        max_volume_files: 20_000,
        max_volume_bytes: 268_435_456,
        max_file_bytes: 262_144,
        max_file_depth: 12,
        max_inventories: 64,
        max_hosts_per_inventory: 1000,
        max_playbooks: 256,
        max_yaml_depth: 32,
    }
}

fn bounds() -> OutlineBounds {
    OutlineBounds { max_bytes: 8_388_608, max_files: 2000, max_steps: 5000, max_uses_per_step: 256, max_file_depth: 16 }
}

/// A case: the files of the volume, the model of the folder, the outline and the truth.
struct Case {
    name: String,
    files: FileMap,
    model: FolderModel,
    outline: Outline,
    truth: Json,
    spec: Json,
    inventory: InventoryName,
}

fn read_json(path: &Path) -> Option<Json> {
    let bytes = std::fs::read(path).ok()?;
    Some(json::parse(&bytes, ReadLimits::bytes(1 << 24)).unwrap_or_else(|e| panic!("{}: {e:?}", path.display())))
}

fn load_volume(root: &Path) -> FileMap {
    let layout =
        Layout { inventories_dir: rel("inventories"), playbooks_dir: rel("playbooks"), excluded_dirs: Vec::new() };
    let mut map = FileMap::new(layout.clone());
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let mut entries: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let name = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
            let path = rel(&name);
            let bytes = std::fs::read(root.join(path.as_str())).unwrap();
            let class = folder::classify(&path, &bytes, &layout);
            map.insert(FileEntry::new(path, bytes, class));
        }
    }
    map
}

/// The cases that ran with the version, or an empty list with a message.
fn cases(version: &str) -> Vec<Case> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/plan/out").join(version);
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(fixtures()) else { return out };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.path().join("case.json").is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in names {
        let Some(truth) = read_json(&dir.join(format!("{name}.truth.json"))) else { continue };
        let bytes = std::fs::read(dir.join(format!("{name}.outline.json"))).unwrap();
        let outline = parse_outline(&bytes, &bounds()).unwrap_or_else(|e| panic!("{version} {name}: {e:?}"));
        let spec = read_json(&fixtures().join(&name).join("case.json")).unwrap();
        let files = load_volume(&fixtures().join(&name).join("volume"));
        let model = folder::read(&files, &limits()).unwrap();
        let inventory =
            InventoryName::parse(spec.as_object().unwrap()["inventory"].as_str().unwrap().split('/').nth(1).unwrap())
                .unwrap();
        out.push(Case { name, files, model, outline, truth, spec, inventory });
    }
    if out.is_empty() {
        eprintln!(
            "SKIPPED: no result of sources_test.py for {version}. Run crates/pupitre-runner/tests/plan/run.sh first (it needs Docker)."
        );
    }
    out
}

fn member<'a>(value: &'a Json, name: &str) -> Option<&'a Json> {
    value.as_object().and_then(|o| o.get(name))
}

fn strings(value: &Json) -> Vec<String> {
    value.as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
}

fn values_of(spec: &Json) -> Vec<(String, Json)> {
    member(spec, "values")
        .and_then(Json::as_object)
        .map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}

fn selected_of(spec: &Json) -> Vec<HostName> {
    strings(member(spec, "selected").unwrap()).iter().map(|h| HostName::parse(h).unwrap()).collect()
}

fn inventory_of(case: &Case) -> &pupitre_core::folder::model::InventoryModel {
    case.model.inventories.iter().find(|i| i.name == case.inventory).unwrap()
}

/// 10.10: the hosts of each play are the hosts of `ansible-playbook --list-hosts`, and in the order of
/// `ansible_play_hosts_all`.
#[test]
fn p10_10_the_targets_equal_the_hosts_of_ansible() {
    let mut compared = 0;
    for version in VERSIONS {
        for case in cases(version) {
            let inv = inventory_of(&case);
            let tp = targets::plan_with(
                &case.outline,
                rollout::view(inv, &case.files, case.model.max_yaml_depth),
                &values_of(&case.spec),
            );
            let listed = member(&case.truth, "hosts").unwrap().as_array().unwrap();
            assert_eq!(listed.len(), case.outline.plays.len(), "{version} {}", case.name);
            let orders = member(&case.truth, "orders").and_then(Json::as_object);
            for (i, play) in tp.plays.iter().enumerate() {
                let mut mine: Vec<String> = play.hosts.iter().map(|h| tp.view.hosts[*h].clone()).collect();
                // `--limit` keeps the selected hosts of the plan (the run takes the selected hosts, 10.15).
                if member(&case.spec, "args").is_some() {
                    let wanted = selected_of(&case.spec);
                    mine.retain(|h| wanted.iter().any(|w| w.as_str() == h));
                }
                let mut mine_sorted = mine.clone();
                mine_sorted.sort();
                let mut real = strings(&listed[i]);
                real.sort();
                let pattern = &case.outline.plays[i].hosts;
                assert_eq!(mine_sorted, real, "{version} {} play {i} pattern {pattern:?}", case.name);
                if let Some(order) = orders.and_then(|o| o.get(&format!("order {}", case.outline.plays[i].name))) {
                    let real_order = strings(order);
                    assert_eq!(mine, real_order, "{version} {} play {i} pattern {pattern:?}: order", case.name);
                }
                compared += 1;
            }
        }
    }
    eprintln!("p10_10: {compared} plays compared");
}

fn parse_probe(text: &str) -> Option<Json> {
    let inner = json::parse(text.as_bytes(), ReadLimits::bytes(1 << 16)).unwrap();
    // The probe gives the JSON text of the value: the debug task shows it as a string or as a value.
    match inner {
        Json::Str(s) if s == "__UNDEF__" => None,
        other => Some(other),
    }
}

fn extra_def(spec: &Json, name: &str) -> Option<Def> {
    let extra = member(spec, "extra")?.as_object()?;
    let value = extra.get(name)?;
    Some(Def {
        layer: Layer::ExtraVars,
        file: rel("playbooks/site.yml"),
        line: 0,
        val: Val {
            json: Some(value.clone()),
            var_type: pupitre_core::plan::types::VarType::Text,
            hidden: false,
            template: false,
            nested: false,
        },
        group: None,
        role: None,
    })
}

/// The step of the outline that a probe task names.
fn probe_step<'a>(case: &'a Case, task: &str) -> Option<&'a pupitre_core::plan::types::Step> {
    let wanted = member(&case.spec, "probe_steps")
        .and_then(Json::as_object)
        .and_then(|o| o.get(task))
        .and_then(Json::as_str)
        .unwrap_or(task);
    case.outline.plays.iter().flat_map(|p| p.steps.iter()).find(|s| s.name == wanted)
}

/// 10.13: the winner of the chain of a variable is the value that the task sees in ansible-core. A
/// variable that no layer defines is undefined for ansible-core too.
#[test]
fn p10_13_the_winner_of_each_chain_is_the_value_of_ansible() {
    let mut compared = 0;
    for version in VERSIONS {
        for case in cases(version) {
            let Some(probes) = member(&case.truth, "probes").and_then(Json::as_object) else { continue };
            let Some(resolver) = Resolver::new(&case.outline, &case.model, &case.files, &case.inventory) else {
                panic!("no inventory")
            };
            for (task, hosts) in probes {
                let Some(step) = probe_step(&case, task) else {
                    panic!("{version} {}: no step for the probe {task:?}", case.name)
                };
                let name = task.strip_prefix("probe ").unwrap().split(' ').next().unwrap();
                for (host, text) in hosts.as_object().unwrap() {
                    let host = HostName::parse(host).unwrap();
                    let extra = extra_def(&case.spec, name);
                    let chain = resolver.chain(&host, &step.sets, name, extra.as_ref());
                    let real = parse_probe(text.as_str().unwrap());
                    match real {
                        None => assert!(
                            chain.is_empty(),
                            "{version} {} {task} on {host}: ansible has no value, the plan has {chain:?}",
                            case.name
                        ),
                        Some(value) => {
                            let winner = chain.first().unwrap_or_else(|| {
                                panic!(
                                    "{version} {} {task} on {host}: the plan has no value, ansible has {value:?}",
                                    case.name
                                )
                            });
                            assert_eq!(
                                winner.value.as_ref(),
                                Some(&value),
                                "{version} {} {task} on {host}: chain {chain:?}",
                                case.name
                            );
                        }
                    }
                    compared += 1;
                }
            }
        }
    }
    eprintln!("p10_13: {compared} values compared");
}

/// 5.12, 10.13: a cell of the matrix has the value that ansible-core gives, for each probed name.
#[test]
fn p5_12_the_cells_of_the_matrix_equal_the_values_of_ansible() {
    let mut compared = 0;
    let mut overridden = 0;
    for version in VERSIONS {
        for case in cases(version) {
            let Some(probes) = member(&case.truth, "probes").and_then(Json::as_object) else { continue };
            let selected = selected_of(&case.spec);
            let resolver = Resolver::new(&case.outline, &case.model, &case.files, &case.inventory).unwrap();
            let matrix =
                pupitre_core::plan::matrix(&case.outline, &case.model, &case.files, &case.inventory, &selected);
            for section in &matrix.sections {
                for row in &section.rows {
                    let Some((_, hosts)) = probes.iter().find(|(task, _)| {
                        task.strip_prefix("probe ").is_some_and(|n| n.split(' ').next() == Some(row.name.as_str()))
                    }) else {
                        continue;
                    };
                    for (host, cell) in &row.cells {
                        let Some(text) = member(hosts, host.as_str()).and_then(Json::as_str) else { continue };
                        let real = parse_probe(text);
                        // The matrix shows the winner of the layers of the folder. A name that `-e` sets is
                        // a Run input: `-e` wins in ansible-core, and the matrix keeps the layer of the file.
                        if extra_def(&case.spec, &row.name).is_some() {
                            assert_ne!(cell.value, real, "{version} {} {}: -e must win", case.name, row.name);
                            continue;
                        }
                        // A layer above the host layers (play vars, role vars, ...) wins in ansible-core. The
                        // cell shows the host layer value, and the winner of the chain is that stronger layer.
                        let task = probes
                            .keys()
                            .find(|t| {
                                t.strip_prefix("probe ").is_some_and(|n| n.split(' ').next() == Some(row.name.as_str()))
                            })
                            .unwrap();
                        let step = probe_step(&case, task).unwrap();
                        let chain = resolver.chain(host, &step.sets, &row.name, None);
                        if chain.first().is_some_and(|w| w.layer > Layer::HostVars) {
                            assert!(cell.layer <= Layer::HostVars, "{version} {} {}", case.name, row.name);
                            assert_eq!(chain[0].value, real, "{version} {} {} on {host}", case.name, row.name);
                            overridden += 1;
                            continue;
                        }
                        assert_eq!(cell.value, real, "{version} {} {} on {host}", case.name, row.name);
                        compared += 1;
                    }
                }
            }
        }
    }
    eprintln!("p5_12: {compared} cells compared, {overridden} under a stronger layer");
}

/// 10.15: the batches of each play are the batches of ansible-core, with and without `--limit`.
#[test]
fn p10_15_the_batches_equal_the_batches_of_ansible() {
    let mut compared = 0;
    for version in VERSIONS {
        for case in cases(version) {
            let Some(real) = member(&case.truth, "batches").and_then(Json::as_object) else { continue };
            if real.is_empty() {
                continue;
            }
            let views = rollout::plays_view(
                &case.outline,
                &case.model,
                &case.files,
                &case.inventory,
                &selected_of(&case.spec),
                &values_of(&case.spec),
                5,
            );
            for view in views {
                let Some(batches) = real.get(&format!("batch {}", view.name)) else { continue };
                let expected: Vec<Vec<String>> = batches.as_array().unwrap().iter().map(strings).collect();
                let mine: Vec<Vec<String>> =
                    view.batches.iter().map(|b| b.iter().map(|h| h.as_str().to_string()).collect()).collect();
                assert_eq!(mine, expected, "{version} {} play {:?}", case.name, view.name);
                compared += 1;
            }
        }
    }
    eprintln!("p10_15: {compared} plays compared");
}

/// 10.16, 4.13: the connection, the SSH user and the port of each host are the values that ansible-core
/// puts in the variables of the task. A host with two users is a conflict.
#[test]
fn p10_16_the_connection_the_user_and_the_port_equal_the_values_of_ansible() {
    let mut compared = 0;
    for version in VERSIONS {
        for case in cases(version) {
            let Some(real) = member(&case.truth, "connection").and_then(Json::as_object) else { continue };
            if real.is_empty() {
                continue;
            }
            let inv = inventory_of(&case);
            let tp = targets::plan_with(
                &case.outline,
                rollout::view(inv, &case.files, case.model.max_yaml_depth),
                &values_of(&case.spec),
            );
            let all = targets::union(&tp);
            let found = connection::resolve(&case.outline, &case.model, &case.files, &case.inventory, &tp, &all);
            let mut seen: BTreeMap<String, ()> = BTreeMap::new();
            for host in found {
                let Some(rows) = real.get(host.host.as_str()) else { continue };
                let rows: Vec<(String, String, String)> = rows
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| {
                        let text = r.as_str().unwrap();
                        let mut parts = text.splitn(3, '|');
                        (
                            parts.next().unwrap().to_string(),
                            parts.next().unwrap().to_string(),
                            parts.next().unwrap().to_string(),
                        )
                    })
                    .collect();
                let ssh: Vec<&(String, String, String)> = rows.iter().filter(|r| r.0 != "local").collect();
                let at = format!("{version} {} {}", case.name, host.host);
                if ssh.is_empty() {
                    assert_eq!(host.connection, Connection::Local, "{at}");
                } else {
                    assert_eq!(host.connection, Connection::Ssh, "{at}");
                    let mut users: Vec<&str> = ssh.iter().map(|r| r.1.as_str()).collect();
                    users.sort();
                    users.dedup();
                    match &host.user {
                        UserResult::One { user, .. } => assert_eq!(vec![user.as_str()], users, "{at}"),
                        UserResult::Conflict(items) => {
                            let mut got: Vec<&str> = items.iter().map(|(u, _)| u.as_str()).collect();
                            got.sort();
                            assert_eq!(got, users, "{at}");
                        }
                        other => panic!("{at}: {other:?} for {users:?}"),
                    }
                    let mut ports: Vec<&str> = ssh.iter().map(|r| r.2.as_str()).collect();
                    ports.sort();
                    ports.dedup();
                    assert_eq!(ports, vec![host.port.to_string().as_str()], "{at}");
                }
                seen.insert(host.host.as_str().to_string(), ());
                compared += 1;
            }
            assert_eq!(seen.len(), real.len(), "{version} {}: a host of ansible is not in the plan", case.name);
        }
    }
    eprintln!("p10_16: {compared} hosts compared");
}
