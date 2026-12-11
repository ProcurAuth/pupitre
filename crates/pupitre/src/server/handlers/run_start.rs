// SPDX-License-Identifier: MIT OR Apache-2.0
//! Start a run (5.21, 4.4).
//!
//! The handler follows the order of 3.13 and then the eleven checks of 4.4. The instance that takes
//! the request reads the files of the store at that time (2.11), makes the record and inserts it with
//! the status `starting`. The runner node starts it later (4.7).

use std::collections::{BTreeMap, BTreeSet};

use http::StatusCode;
use http::header::{HeaderValue, LOCATION};
use pupitre_core::action::Action;
use pupitre_core::cmdline::{CommandInput, build as build_command};
use pupitre_core::error::FieldError;
use pupitre_core::etag::sha256_hex;
use pupitre_core::folder::model::{HostName, InventoryName, RelPath, VolumeId};
use pupitre_core::ids::RunId;
use pupitre_core::json::{self, Json};
use pupitre_core::log_event::LogEvent;
use pupitre_core::options::{ForcedInputs, catalog, effective};
use pupitre_core::plan::connection::{UserResult, resolve};
use pupitre_core::plan::locks;
use pupitre_core::plan::targets::{plan as plan_targets, union};
use pupitre_core::plan::types::{Connection, Outline, RunVar, VarType};
use pupitre_core::plan::used_files::used_files;
use pupitre_core::run::{ParseError, Place, RecordKey, RunMode, RunOption, RunRecord, RunRequest, RunStatus, Versions};
use pupitre_core::time::UtcMillis;
use pupitre_runner::broker::known_hosts::base64_decode;
use pupitre_store::RunStore;
use pupitre_store::types::{Holds, HostLocks, SealedInput, StoreError};

use super::keys::check_public_key;
use super::plan::load_outline;
use super::{HandlerResult, Request};
use crate::access::nodes::pair_node;
use crate::access::{CachePolicy, HostsRefusal, apply_disabled, check_hosts};
use crate::server::ctx::{authorize, internal, store_error};
use crate::server::error::{ApiError, Code};
use crate::server::response::json_response;
use crate::server::state::{RunEnv, State};
use crate::server::volume::Snapshot;

/// The first characters of a name that 9.10 reserves for Pupitre.
const RESERVED_PREFIX: &str = "pupitre_";

/// The sizes of the sealed members (5.21): the ephemeral key, the nonce, and the cipher text.
const EPK_BYTES: usize = 32;
const NONCE_BYTES: usize = 12;
const CIPHERTEXT_BYTES: std::ops::RangeInclusive<usize> = 16..=8148;

fn invalid(errors: Vec<FieldError>) -> ApiError {
    ApiError::with_errors(Code::InvalidRunRequest, &errors)
}

fn int(n: usize) -> Json {
    Json::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

fn use_action(mode: RunMode) -> Action {
    match mode {
        RunMode::Check => Action::RunCheck,
        RunMode::Apply => Action::RunApply,
    }
}

/// The members of a body that the closed reader refused, as far as they are readable: the mode, the inventory and
/// the playbook. They give the node and the action of the question of 3.13 step 8. A body with no valid `mode`
/// asks `run.check`.
fn raw_members(body: &[u8]) -> (RunMode, Option<String>, Option<String>) {
    let value = json::parse(body, json::ReadLimits::bytes(body.len().max(1))).ok();
    let member =
        |name: &str| value.as_ref().and_then(|v| v.as_object()).and_then(|o| o.get(name)).and_then(Json::as_str);
    let mode = member("mode").and_then(RunMode::from_name).unwrap_or(RunMode::Check);
    (mode, member("inventory").map(str::to_string), member("playbook").map(str::to_string))
}

// ----------------------------------------------------------------------------------------------
// The checks of 4.4

/// The type of a typed value (2.10): a request holds no `null` and no float.
fn type_of(value: &Json) -> Option<VarType> {
    match value {
        Json::Str(_) => Some(VarType::Text),
        Json::Int(_) => Some(VarType::Integer),
        Json::Bool(_) => Some(VarType::Boolean),
        Json::Arr(_) => Some(VarType::List),
        Json::Obj(_) => Some(VarType::Object),
        Json::Null => None,
    }
}

/// True when a value or a text in it has a template marker (4.4 step 3, 4.14). The check covers a text in a list
/// or an object, and a key of an object.
fn has_marker(value: &Json) -> bool {
    match value {
        Json::Str(text) => pupitre_core::plan::value::has_marker(text),
        Json::Arr(items) => items.iter().any(has_marker),
        Json::Obj(members) => {
            members.iter().any(|(key, item)| pupitre_core::plan::value::has_marker(key) || has_marker(item))
        }
        Json::Null | Json::Bool(_) | Json::Int(_) => false,
    }
}

/// True for a value that is empty: a request omits a variable with no value (4.4 step 1).
fn is_empty_value(value: &Json) -> bool {
    match value {
        Json::Str(text) => text.is_empty(),
        Json::Arr(items) => items.is_empty(),
        Json::Obj(members) => members.is_empty(),
        Json::Null => true,
        Json::Bool(_) | Json::Int(_) => false,
    }
}

/// Step 1: the members and their types, the empty values, and the three limits of 6.14. The members and
/// the types were read by the closed reader.
fn check_sizes(state: &State, request: &RunRequest) -> Result<(), ApiError> {
    let mut errors = Vec::new();
    for (i, var) in request.vars.iter().enumerate() {
        if is_empty_value(&var.value) {
            errors.push(FieldError::new(
                format!("vars[{i}].value"),
                "expected a value that is not empty, found an empty value",
            ));
        }
    }
    if let Some(sealed) = &request.sealed {
        let size = |name: &str, text: &str, ok: &dyn Fn(usize) -> bool, expected: &str| -> Option<FieldError> {
            match base64_decode(text.as_bytes()) {
                Some(bytes) if ok(bytes.len()) => None,
                Some(bytes) => Some(FieldError::new(
                    format!("sealed.{name}"),
                    format!("expected {expected}, found {} bytes", bytes.len()),
                )),
                None => Some(FieldError::new(
                    format!("sealed.{name}"),
                    format!("expected base64 text with padding that gives {expected}, found another text"),
                )),
            }
        };
        errors.extend(size("epk", &sealed.epk, &|n| n == EPK_BYTES, "32 bytes"));
        errors.extend(size("nonce", &sealed.nonce, &|n| n == NONCE_BYTES, "12 bytes"));
        errors.extend(size("ciphertext", &sealed.ciphertext, &|n| CIPHERTEXT_BYTES.contains(&n), "16 to 8148 bytes"));
    }
    if !errors.is_empty() {
        return Err(invalid(errors));
    }
    super::check_var_bounds(state, &request.vars)?;
    Ok(())
}

/// Steps 2 and 3: the names and the types against the Run variables of the pair (10.12), the reserved names
/// (9.10), and the template markers (4.14).
fn check_values(request: &RunRequest, outline: &Outline, known: &[RunVar]) -> Result<(), ApiError> {
    let mut errors = Vec::new();
    let mut seen = BTreeSet::new();
    for (i, var) in request.vars.iter().enumerate() {
        let path = format!("vars[{i}]");
        if !seen.insert(var.name.as_str()) {
            errors.push(FieldError::new(
                format!("{path}.name"),
                format!("expected a name that comes one time, found {}", var.name),
            ));
            continue;
        }
        if var.name.starts_with(RESERVED_PREFIX) || outline.reserved.contains(&var.name) {
            errors.push(FieldError::new(
                format!("{path}.name"),
                format!("expected a name that 9.10 does not reserve, found {}", var.name),
            ));
            continue;
        }
        let Some(found) = known.iter().find(|k| k.name == var.name) else {
            errors.push(FieldError::new(
                format!("{path}.name"),
                format!("expected the name of a Run variable of the pair, found {}", var.name),
            ));
            continue;
        };
        if found.read_only {
            errors.push(FieldError::new(
                format!("{path}.name"),
                format!("expected a Run variable that is not read only, found {}", var.name),
            ));
            continue;
        }
        match type_of(&var.value) {
            Some(kind) if kind == found.var_type => {}
            other => errors.push(FieldError::new(
                format!("{path}.value"),
                format!(
                    "expected the type {} of the Run variable {}, found the type {}",
                    found.var_type.name(),
                    var.name,
                    other.map_or("null", VarType::name)
                ),
            )),
        }
        if has_marker(&var.value) {
            errors.push(FieldError::new(
                format!("{path}.value"),
                "expected a value with no template marker ({{, {% or {#)",
            ));
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(invalid(errors)) }
}

/// One selected host with its connection, user, address and port (10.16, 4.5, 4.13).
struct Selected {
    host: HostName,
    ssh: bool,
    user: Option<String>,
    address: String,
    port: u16,
}

/// Steps 4, 6 and 7 together need the plan of the targets: the hosts of the pair, the connection and
/// the user of each, and the address and the port.
struct Hosts {
    selected: Vec<Selected>,
    /// The lock keys of the hosts (4.5), in the order of the request.
    locks: Vec<HostLocks>,
}

/// The targeted hosts, with the resolution of each selected host. Step 4 (the list of hosts) and step 6 and 7 (users and
/// ports) read this one result; the functions that follow check one rule each.
fn resolve_hosts(
    snapshot: &Snapshot,
    outline: &Outline,
    inventory: &InventoryName,
    request: &RunRequest,
) -> Result<Hosts, ApiError> {
    let Some(model) = snapshot.model.inventories.iter().find(|i| i.name == *inventory) else {
        return Err(invalid(vec![FieldError::new(
            "inventory",
            format!("expected an inventory of the volume, found {inventory}"),
        )]));
    };
    let values: Vec<(String, Json)> = request.vars.iter().map(|v| (v.name.clone(), v.value.clone())).collect();
    let tp = plan_targets(outline, model, &values);
    if request.hosts.is_empty() {
        return Err(invalid(vec![FieldError::new("hosts", "expected 1 or more hosts, found none")]));
    }
    let targeted: BTreeSet<usize> = union(&tp).into_iter().collect();
    let mut errors = Vec::new();
    let mut indexes = Vec::new();
    for (i, host) in request.hosts.iter().enumerate() {
        if request.hosts[..i].contains(host) {
            errors.push(FieldError::new(
                format!("hosts[{i}]"),
                format!("expected a host that comes one time, found {host}"),
            ));
            continue;
        }
        match tp.view.hosts.iter().position(|h| h == host.as_str()) {
            Some(at) if targeted.contains(&at) => indexes.push(at),
            _ => {
                let why = if tp.unreadable {
                    "the hosts pattern of a play cannot be read"
                } else {
                    "it is not a targeted host of the pair"
                };
                errors.push(FieldError::new(
                    format!("hosts[{i}]"),
                    format!("expected a targeted host of the pair, found {host}: {why}"),
                ));
            }
        }
    }
    if !errors.is_empty() {
        return Err(invalid(errors));
    }
    let resolved = resolve(outline, &snapshot.model, &snapshot.files, inventory, &tp, &indexes);
    // The address and the port of each host come from the function that the route of the pair also uses (4.5).
    let addresses = locks::host_addresses(outline, &snapshot.model, &snapshot.files, inventory, &tp, &indexes);
    let mut selected = Vec::new();
    for (found, address) in resolved.iter().zip(&addresses) {
        let ssh = found.connection == Connection::Ssh;
        let user = match &found.user {
            UserResult::One { user, .. } => Some(user.clone()),
            _ => None,
        };
        selected.push(Selected {
            host: found.host.clone(),
            ssh,
            user,
            address: address.address.clone(),
            port: found.port,
        });
    }
    let mut errors = Vec::new();
    for (i, (found, entry)) in resolved.iter().zip(&selected).enumerate() {
        if entry.ssh && entry.user.is_none() {
            let why = match &found.user {
                UserResult::Missing => "no source gives a user (4.13)".to_string(),
                UserResult::Template(_) => "the user is a template (4.13)".to_string(),
                UserResult::Conflict(users) => {
                    format!(
                        "two plays give two users: {}",
                        users.iter().map(|(u, _)| u.as_str()).collect::<Vec<_>>().join(", ")
                    )
                }
                UserResult::One { .. } => String::new(),
            };
            errors.push(FieldError::new(
                format!("hosts[{i}]"),
                format!("expected one SSH user for the host {}, found: {why}", entry.host),
            ));
        }
    }
    if !errors.is_empty() {
        return Err(invalid(errors));
    }
    let locks = locks::lock_keys(outline, &snapshot.model, &snapshot.files, inventory, &tp, &indexes)
        .into_iter()
        .map(|(host, keys)| {
            let [name_key, addr_key] = keys.map_or([None, None], |[n, a]| [Some(n), Some(a)]);
            HostLocks { host_name: host.as_str().to_string(), name_key, addr_key }
        })
        .collect();
    Ok(Hosts { selected, locks })
}

/// Step 7: the port of each SSH host is in `runner.ssh_ports`, and no two SSH hosts have the same address, port and
/// user (4.12).
fn check_ports(env: &RunEnv, hosts: &Hosts) -> Result<(), ApiError> {
    let mut errors = Vec::new();
    let mut seen: Vec<(&str, u16, &str, &HostName)> = Vec::new();
    for (i, entry) in hosts.selected.iter().enumerate().filter(|(_, e)| e.ssh) {
        if !env.runner.ssh_ports.contains(&entry.port) {
            let allowed: Vec<String> = env.runner.ssh_ports.iter().map(ToString::to_string).collect();
            errors.push(FieldError::new(
                format!("hosts[{i}]"),
                format!(
                    "expected a port of runner.ssh_ports ({}), found {} for the host {}",
                    allowed.join(", "),
                    entry.port,
                    entry.host
                ),
            ));
        }
        let user = entry.user.as_deref().unwrap_or("");
        if let Some((_, _, _, other)) =
            seen.iter().find(|(a, p, u, _)| *a == entry.address && *p == entry.port && *u == user)
        {
            errors.push(FieldError::new(
                format!("hosts[{i}]"),
                format!(
                    "expected hosts with different addresses, ports or users, found {} and {} with the address {}, the port {} and the user {user}",
                    other, entry.host, entry.address, entry.port
                ),
            ));
        }
        seen.push((&entry.address, entry.port, user, &entry.host));
    }
    if errors.is_empty() { Ok(()) } else { Err(invalid(errors)) }
}

/// Step 8: the key and the channel hash exist exactly when a selected host uses SSH. The public key follows the type and
/// the size rules of 5.25.
fn check_key(state: &State, request: &RunRequest, hosts: &Hosts) -> Result<Option<RecordKey>, ApiError> {
    let uses_ssh = hosts.selected.iter().any(|h| h.ssh);
    let facts = state.settings.runner_facts.as_ref().ok_or_else(|| ApiError::new(Code::RunnerUnavailable))?;
    let mut errors = Vec::new();
    match (&request.key, uses_ssh) {
        (None, true) => errors.push(FieldError::new(
            "key",
            "expected the public key of the page when a selected host uses SSH, found no key",
        )),
        (Some(_), false) => {
            errors.push(FieldError::new("key", "expected no key when no selected host uses SSH, found a key"))
        }
        _ => {}
    }
    match (&request.channel_hash, uses_ssh) {
        (None, true) => errors.push(FieldError::new(
            "channel_hash",
            "expected the hash of the channel when a selected host uses SSH, found no hash",
        )),
        (Some(_), false) => errors
            .push(FieldError::new("channel_hash", "expected no hash when no selected host uses SSH, found a hash")),
        _ => {}
    }
    let mut record_key = None;
    if let Some(key) = &request.key
        && uses_ssh
    {
        match check_public_key(facts, "key", key.key_type, &key.public_key) {
            Ok(parsed) => {
                if key.place == Place::Server && !facts.server_key_store {
                    errors.push(FieldError::new(
                        "key.place",
                        "expected a place that the instance offers (runner.server_key_store is false), found server",
                    ));
                }
                record_key = Some(RecordKey {
                    key_type: key.key_type,
                    public_key: key.public_key.clone(),
                    fingerprint: parsed.fingerprint(),
                    place: key.place,
                });
            }
            Err(more) => errors.extend(more),
        }
    }
    if errors.is_empty() { Ok(record_key) } else { Err(invalid(errors)) }
}

/// The ansible options in effect for the record (4.35, 10.17): the rows that the file or Pupitre set.
fn record_options(env: &RunEnv, ansible: &str, snapshot: &Snapshot) -> Vec<RunOption> {
    let Some(catalog) = catalog(ansible) else { return Vec::new() };
    let cfg = RelPath::parse("ansible.cfg", 1).ok().and_then(|p| snapshot.files.get(&p));
    effective(catalog, cfg, &ForcedInputs { forks: env.runner.forks })
        .into_iter()
        .filter(|row| row.in_effect)
        .map(|row| RunOption { section: row.def.section, key: row.def.key, value: row.value, source: row.source })
        .collect()
}

/// POST /api/runs: start a run.
pub async fn post(state: &State, request: Request) -> HandlerResult {
    // Step 6: the shape. A body that is not valid JSON gives `400`. A member that is not valid gives
    // `422 invalid_run_request` after the decision of the use (3.13, 4.4 step 1).
    let max = usize::try_from(state.settings.max_request_bytes).unwrap_or(usize::MAX);
    let run_request = match RunRequest::parse(&request.body, max) {
        Ok(r) => r,
        Err(ParseError::Json(_)) => return Err(ApiError::bad_request()),
        Err(ParseError::Fields(errors)) => {
            // The decision of the use comes first (3.13). It asks the node of the pair when the body names a
            // pair that exists, and the question of 3.14 when it does not.
            let (mode, inventory, playbook) = raw_members(&request.body);
            let snapshot = state.volume.current();
            let pair = inventory.zip(playbook).filter(|(i, p)| {
                snapshot.model.inventories.iter().any(|m| m.name.as_str() == i)
                    && snapshot.model.playbooks.iter().any(|m| m.path.as_str() == p)
            });
            let node = pair.map(|(i, p)| pair_node(&state.volume_id, &i, &p));
            authorize(state, &request, use_action(mode), node, CachePolicy::Fresh).await?;
            return Err(invalid(errors));
        }
    };
    let action = use_action(run_request.mode);
    // Steps 7 and 8: the pair node, or the question of 3.14.
    let snapshot = state.volume.current();
    let known = snapshot.model.inventories.iter().any(|i| i.name == run_request.inventory)
        && snapshot.model.playbooks.iter().any(|p| p.path == run_request.playbook);
    if !known {
        authorize(state, &request, action, None, CachePolicy::Fresh).await?;
        return Err(ApiError::not_found());
    }
    let node = pair_node(&state.volume_id, run_request.inventory.as_str(), run_request.playbook.as_str());
    let granted = authorize(state, &request, action, Some(node), CachePolicy::Fresh).await?;
    let (Some(env), Some(facts)) = (state.run_env(), state.settings.runner_facts.as_ref()) else {
        return Err(ApiError::new(Code::RunnerUnavailable));
    };
    // The version that the start checks found (6.15). A route with no version has no runner.
    let Some(ansible) = state.ansible_version.as_deref() else {
        return Err(ApiError::new(Code::RunnerUnavailable));
    };
    let outline = load_outline(state, &request, &snapshot, &run_request.inventory, &run_request.playbook).await?;
    // Step 9: the process rule (3.22).
    let check_holds = locks::check_holds(&outline);
    let is_apply = run_request.mode == RunMode::Apply;
    if apply_disabled(state.settings.is_open(), is_apply, !is_apply && check_holds, facts.allow_apply_in_open_mode) {
        return Err(ApiError::new(Code::ApplyDisabled));
    }
    // Step 10: the checks of 4.4.
    check_sizes(state, &run_request)?;
    let model = &snapshot.model;
    let known_vars =
        pupitre_core::plan::run_vars(&outline, model, &snapshot.files, &run_request.inventory, &run_request.hosts);
    check_values(&run_request, &outline, &known_vars)?;
    // Step 4 (the count of hosts) needs the list of hosts. A request with no host or a host that the pair does
    // not target is `invalid_run_request`.
    let hosts = resolve_hosts(&snapshot, &outline, &run_request.inventory, &run_request)?;
    match check_hosts(&granted, run_request.hosts.len(), u64::from(facts.max_hosts)) {
        Ok(()) => {}
        Err(HostsRefusal::CeilingExceeded { limit }) => {
            return Err(ApiError::ceiling_exceeded("max_hosts", u32::try_from(limit).unwrap_or(u32::MAX)));
        }
        Err(HostsRefusal::LimitExceeded { .. }) => return Err(ApiError::limit_exceeded("runner.max_hosts")),
    }
    // Step 5: the refused files.
    let max_files = usize::try_from(env.runner.plan.max_files).unwrap_or(usize::MAX);
    let used = match used_files(&outline, model, &snapshot.files, &run_request.inventory, &run_request.hosts, max_files)
    {
        Ok(used) => used,
        Err(_) => return Err(ApiError::limit_exceeded("runner.plan.max_files")),
    };
    if !used.refused.is_empty() {
        let files: Vec<Json> = used
            .refused
            .iter()
            .map(|r| {
                Json::object([
                    ("path", Json::str(r.path.clone())),
                    ("rules", Json::Arr(r.rules.iter().map(|id| Json::str(id.clone())).collect())),
                ])
            })
            .collect();
        return Err(ApiError::new(Code::FileRefused).with("files", Json::Arr(files)));
    }
    // Steps 6 and 7.
    check_ports(env, &hosts)?;
    // Step 8.
    let record_key = check_key(state, &run_request, &hosts)?;
    // Steps 9 and 10: the seal key and the vault password.
    let sealed_input = check_sealed(state, &request, &run_request, used.vault_needed).await?;
    // Step 11: the record, the holds and the cap.
    let now = UtcMillis::now();
    let id = new_run_id(state, &request, now)?;
    let inventory_path = snapshot
        .model
        .inventories
        .iter()
        .find(|i| i.name == run_request.inventory)
        .and_then(|i| i.hosts_file.clone())
        .ok_or_else(|| internal(state, &request, "the inventory has no hosts file after the checks"))?;
    let volume =
        VolumeId::parse(&state.volume_id).map_err(|_| internal(state, &request, "the volume id is not valid"))?;
    let command = build_command(&CommandInput {
        mode: run_request.mode,
        inventory_path: &inventory_path,
        hosts: &run_request.hosts,
        vars: &run_request.vars,
        playbook: &run_request.playbook,
        private_dir: "",
    });
    let users: BTreeMap<String, String> = hosts
        .selected
        .iter()
        .filter(|h| h.ssh)
        .filter_map(|h| h.user.clone().map(|u| (h.host.as_str().to_string(), u)))
        .collect();
    let record = RunRecord {
        id,
        mode: run_request.mode,
        volume,
        inventory: run_request.inventory.clone(),
        playbook: run_request.playbook.clone(),
        inventory_path,
        hosts: run_request.hosts.clone(),
        users: users.clone(),
        vars: run_request.vars.clone(),
        command: command.display.clone(),
        options: record_options(env, ansible, &snapshot),
        key: record_key,
        channel_hash: run_request.channel_hash.clone(),
        vault: sealed_input.is_some(),
        created_at: now,
        versions: Versions {
            ansible: ansible.to_string(),
            pupitre: state.settings.version.to_string(),
            callback: sha256_hex(pupitre_runner::plan::EVENTS_PLUGIN.as_bytes()),
            sandbox: env.runner.sandbox.name().to_string(),
        },
        status: RunStatus::Starting,
        reason: None,
        run_hash: None,
        exit_code: None,
        stats: None,
        kex: None,
        started_at: None,
        finished_at: None,
        node: None,
        output_truncated: None,
        events_truncated: None,
        mac: None,
    };
    let holds = Holds { hold: is_apply || check_holds, hosts: hosts.locks, max_parallel: env.runner.max_parallel };
    match state.runs.create_run(&record, &holds, sealed_input.as_ref()).await {
        Ok(()) => {}
        Err(StoreError::HostBusy { hosts: busy }) => {
            state.log.log(
                &LogEvent::RunRefused {
                    mode: record.mode,
                    inventory: record.inventory.as_str().to_string(),
                    playbook: record.playbook.as_str().to_string(),
                    code: "host_busy".to_string(),
                    hosts: Some(busy.iter().map(|b| b.host.clone()).collect()),
                },
                Some(&request.request_id),
            );
            state.metrics.run_refused("host_busy");
            let items: Vec<Json> = busy
                .iter()
                .map(|b| Json::object([("host", Json::str(b.host.clone())), ("run", Json::str(b.run.to_string()))]))
                .collect();
            return Err(ApiError::new(Code::HostBusy).with("hosts", Json::Arr(items)));
        }
        Err(StoreError::RunnerBusy { limit }) => {
            state.log.log(
                &LogEvent::RunRefused {
                    mode: record.mode,
                    inventory: record.inventory.as_str().to_string(),
                    playbook: record.playbook.as_str().to_string(),
                    code: "runner_busy".to_string(),
                    hosts: None,
                },
                Some(&request.request_id),
            );
            state.metrics.run_refused("runner_busy");
            return Err(ApiError::new(Code::RunnerBusy).with("limit", Json::Int(i64::from(limit))));
        }
        Err(e) => return Err(store_error(state, &request, "create_run", &e)),
    }
    state.log.log(
        &LogEvent::RunCreated {
            run: id,
            mode: record.mode,
            volume: state.volume_id.clone(),
            inventory: record.inventory.as_str().to_string(),
            playbook: record.playbook.as_str().to_string(),
            hosts: u64::try_from(record.hosts.len()).unwrap_or(u64::MAX),
        },
        Some(&request.request_id),
    );
    // The runner node starts the run at once when it is this instance (4.7).
    state.wake.wake();
    let ssh_count = hosts.selected.iter().filter(|h| h.ssh).count();
    let max_signatures =
        ssh_count.saturating_mul(usize::try_from(state.settings.limits.max_signatures_per_host).unwrap_or(usize::MAX));
    let body = Json::object([
        ("id", Json::str(id.to_string())),
        (
            "users",
            Json::Arr(
                hosts
                    .selected
                    .iter()
                    .filter(|h| h.ssh)
                    .map(|h| {
                        Json::object([
                            ("host", Json::str(h.host.as_str())),
                            ("user", Json::str(h.user.clone().unwrap_or_default())),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("hosts", Json::Arr(record.hosts.iter().map(|h| Json::str(h.as_str())).collect())),
        ("max_signatures", int(max_signatures)),
        ("command", Json::str(command.display)),
    ]);
    let mut response = json_response(StatusCode::CREATED, &body);
    // A reference relative to the request `POST .../api/runs`: it names `.../api/runs/<id>` under any prefix
    // that a proxy removes (5.2, RFC 9110 10.2.2).
    let location = format!("runs/{id}");
    if let Ok(value) = HeaderValue::from_str(&location) {
        response.headers_mut().insert(LOCATION, value);
    }
    Ok(response)
}

/// A new run id: a UUID version 7 from the time and the random source of the system (2.1).
fn new_run_id(state: &State, request: &Request, now: UtcMillis) -> Result<RunId, ApiError> {
    let mut random = [0u8; 10];
    getrandom::fill(&mut random)
        .map_err(|e| internal(state, request, &format!("no random bytes for a run id: {e}")))?;
    Ok(RunId::from_parts(now.0, random))
}

/// Steps 9 and 10 of 4.4: the id of the seal key, and the agreement between the sealed inputs and the need for a vault
/// password (10.18). The answer is the bytes to store: the ephemeral key, the nonce and the cipher text.
async fn check_sealed(
    state: &State,
    request: &Request,
    run_request: &RunRequest,
    vault_needed: bool,
) -> Result<Option<SealedInput>, ApiError> {
    match (&run_request.sealed, vault_needed) {
        (None, false) => Ok(None),
        (None, true) => Err(invalid(vec![FieldError::new(
            "sealed",
            "expected the sealed inputs because the pair needs a vault password, found none",
        )])),
        (Some(_), false) => Err(invalid(vec![FieldError::new(
            "sealed",
            "expected no sealed inputs because the pair needs no vault password, found sealed inputs",
        )])),
        (Some(sealed), true) => {
            let current = match state.runs.read_seal_key().await {
                Ok(Some(key)) => key,
                Ok(None) => return Err(ApiError::new(Code::RunnerUnavailable)),
                Err(e) => return Err(store_error(state, request, "read_seal_key", &e)),
            };
            if sealed.key_id != current.key_id {
                return Err(ApiError::new(Code::SealKeyChanged));
            }
            // The sizes were checked at step 1.
            let mut blob = Vec::new();
            for text in [&sealed.epk, &sealed.nonce, &sealed.ciphertext] {
                blob.extend(base64_decode(text.as_bytes()).unwrap_or_default());
            }
            Ok(Some(SealedInput { key_id: sealed.key_id.clone(), sealed: blob }))
        }
    }
}
