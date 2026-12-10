// SPDX-License-Identifier: MIT OR Apache-2.0
//! The pair (5.10).
//!
//! The route reads only. It asks `file.read` on the volume node and on the inventory node (3.10),
//! checks the request, takes the outline (10.20) and builds the view of the pair with the functions of
//! `pupitre-core`. The state of the hosts comes from the run store (4.27, 4.5).

use std::collections::{BTreeMap, BTreeSet};

use http::StatusCode;
use pupitre_core::folder::model::{FileMap, FolderModel, HostName, InventoryName, RelPath};
use pupitre_core::ids::RunId;
use pupitre_core::json::{Json, Members};
use pupitre_core::plan::locks;
use pupitre_core::plan::rollout;
use pupitre_core::plan::targets as target_plan;
use pupitre_core::plan::types::{Outline, PlayView, RunVar, TargetedHost, UsedFile};
use pupitre_core::plan::used_files::used_files;
use pupitre_core::run::{RunRecord, RunStatus, RunVarValue};
use pupitre_store::types::RunFilter;
use pupitre_store::{RunStore, StoreError};

use super::plan::{MAX_PLAYS, MAX_PLAYS_LIMIT, decide_pair, has_host, load_outline, plan_limits};
use super::{EventBudget, HandlerResult, Request, check_var_bounds, host_results};
use crate::server::ctx::{body_json, store_error};
use crate::server::error::ApiError;
use crate::server::response::json_response;
use crate::server::state::State;

/// The most live runs that a route reads for each live status: to find the holder of a host (4.6, 4.5), and to count
/// the live runs for the metrics (6.31).
pub(super) const MAX_LIVE_RUNS: u32 = 1024;

fn int(n: usize) -> Json {
    Json::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

fn text_or_null(text: Option<&str>) -> Json {
    text.map_or(Json::Null, Json::str)
}

// ----------------------------------------------------------------------------------------------
// The request

/// The body of 5.10.
struct PairRequest {
    inventory: InventoryName,
    playbook: RelPath,
    /// `None` for all targeted hosts. An empty list means no host.
    hosts: Option<Vec<HostName>>,
    vars: Vec<(String, Json)>,
}

/// Read the body with the shape of 5.10 (`400 bad_request`).
fn parse_request(state: &State, request: &Request) -> Result<PairRequest, ApiError> {
    let body = body_json(state, request)?;
    let mut members = Members::of(&body).map_err(|_| ApiError::bad_request())?;
    let text = |m: Option<Json>| -> Result<String, ApiError> {
        m.and_then(|j| j.as_str().map(str::to_string)).ok_or_else(ApiError::bad_request)
    };
    let inventory = InventoryName::parse(&text(members.take("inventory"))?).map_err(|_| ApiError::bad_request())?;
    let playbook = RelPath::parse(&text(members.take("playbook"))?, usize::MAX).map_err(|_| ApiError::bad_request())?;
    let hosts = match members.take("hosts") {
        None => None,
        Some(list) => {
            let items = list.as_array().ok_or_else(ApiError::bad_request)?;
            let mut out: Vec<HostName> = Vec::with_capacity(items.len());
            for item in items {
                let host = item.as_str().and_then(|s| HostName::parse(s).ok()).ok_or_else(ApiError::bad_request)?;
                if out.contains(&host) {
                    return Err(ApiError::bad_request());
                }
                out.push(host);
            }
            Some(out)
        }
    };
    let vars = match members.take("vars") {
        None => Vec::new(),
        Some(list) => {
            let items = list.as_array().ok_or_else(ApiError::bad_request)?;
            let mut out: Vec<(String, Json)> = Vec::with_capacity(items.len());
            for item in items {
                let mut m = Members::of(item).map_err(|_| ApiError::bad_request())?;
                let name = text(m.take("name"))?;
                let value = m.take("value").ok_or_else(ApiError::bad_request)?;
                if !m.finish().is_empty() || name.is_empty() || out.iter().any(|(n, _)| *n == name) {
                    return Err(ApiError::bad_request());
                }
                out.push((name, value));
            }
            out
        }
    };
    if !members.finish().is_empty() {
        return Err(ApiError::bad_request());
    }
    Ok(PairRequest { inventory, playbook, hosts, vars })
}

// ----------------------------------------------------------------------------------------------
// The runs: state of a pair, state of a host, holder of a host

/// The state of a host in a run (4.27): `pending`, `running`, `ok`, `changed`, `failed`,
/// `unreachable` or `skipped`.
struct Scans {
    /// The last `host_result` of each host, by run.
    by_run: BTreeMap<RunId, BTreeMap<String, String>>,
    /// The events that the request can still read (7.10). The runs of the request share it.
    budget: EventBudget,
}

impl Scans {
    /// The last status of each host of a run, read from the events. The read stops after a bound.
    async fn of_run(
        &mut self,
        state: &State,
        request: &Request,
        id: &RunId,
    ) -> Result<&BTreeMap<String, String>, ApiError> {
        if !self.by_run.contains_key(id) {
            let mut last: BTreeMap<String, String> = BTreeMap::new();
            for (host, status) in host_results(state, request, id, &mut self.budget).await? {
                last.insert(host, status);
            }
            self.by_run.insert(*id, last);
        }
        Ok(&self.by_run[id])
    }
}

/// The state of a host in a run (4.27).
async fn host_state(
    state: &State,
    request: &Request,
    scans: &mut Scans,
    record: &RunRecord,
    host: &HostName,
) -> Result<String, ApiError> {
    if !record.status.is_live()
        && let Some(stats) = record.stats.as_ref().and_then(|s| s.get(host.as_str()))
    {
        return Ok(if stats.failed > 0 {
            "failed"
        } else if stats.unreachable > 0 {
            "unreachable"
        } else if stats.changed > 0 {
            "changed"
        } else if stats.ok > 0 {
            "ok"
        } else {
            "skipped"
        }
        .to_string());
    }
    let last = scans.of_run(state, request, &record.id).await?.get(host.as_str()).cloned();
    Ok(match (record.status.is_live(), last) {
        (true, Some(_)) => "running".to_string(),
        (_, Some(status)) => status,
        (_, None) => "pending".to_string(),
    })
}

/// The lock keys of each targeted SSH host, in the order of `hosts` (4.5). A local host has none. The core
/// function resolves them, as it does for the creation of a run.
fn keys_of_hosts(
    outline: &Outline,
    model: &FolderModel,
    files: &FileMap,
    inventory: &InventoryName,
    tp: &target_plan::TargetPlan,
    hosts: &[TargetedHost],
) -> Vec<Option<[String; 2]>> {
    let indexes = target_plan::union(tp);
    let found: BTreeMap<HostName, Option<[String; 2]>> =
        locks::lock_keys(outline, model, files, inventory, tp, &indexes).into_iter().collect();
    hosts.iter().map(|h| found.get(&h.host).cloned().flatten()).collect()
}

/// The runs of the pair that decide `state`, `targeted[].state`, `held_by` and `last_failed`. `keys_of`
/// are the lock keys of the hosts. The resolver that makes them is not `Send`, so the caller makes them
/// before this function awaits.
async fn fill_runs(
    state: &State,
    request: &Request,
    inventory: &InventoryName,
    keys_of: Vec<Option<[String; 2]>>,
    hosts: &mut [TargetedHost],
) -> Result<(), ApiError> {
    let scope = format!("{}/{}", state.volume_id, inventory);
    // The live runs that hold their hosts and their lock keys: an Apply, or a Check with a task that has
    // `check_mode: false` (4.5). The store column `holds` tells it.
    let mut holders: Vec<(RunId, BTreeSet<String>)> = Vec::new();
    for status in [RunStatus::Starting, RunStatus::Running] {
        let filter =
            RunFilter { status: Some(status), holds: Some(true), limit: MAX_LIVE_RUNS, ..RunFilter::default() };
        let runs = state.runs.list_runs(&filter).await.map_err(|e| store_error(state, request, "list_runs", &e))?;
        for run in &runs {
            let locks = match state.runs.list_run_hosts(&run.id).await {
                Ok(l) => l,
                Err(StoreError::NotFound) => continue,
                Err(e) => return Err(store_error(state, request, "list_run_hosts", &e)),
            };
            let keys = locks.into_iter().flat_map(|l| [l.name_key, l.addr_key]).flatten().collect();
            holders.push((run.id, keys));
        }
    }
    holders.sort_by_key(|a| a.0);
    let mut scans = Scans { by_run: BTreeMap::new(), budget: EventBudget::new() };
    for (host, keys) in hosts.iter_mut().zip(keys_of) {
        let filter =
            RunFilter { scope: Some(scope.clone()), host: Some(host.host.clone()), limit: 1, ..RunFilter::default() };
        let newest = state.runs.list_runs(&filter).await.map_err(|e| store_error(state, request, "list_runs", &e))?;
        if let Some(record) = newest.first() {
            let s = host_state(state, request, &mut scans, record, &host.host).await?;
            host.last_failed = s == "failed" || s == "unreachable";
            host.state = Some(s);
        }
        if let Some(keys) = keys {
            host.held_by =
                holders.iter().find(|(_, held)| keys.iter().any(|k| held.contains(k))).map(|(id, _)| id.to_string());
        }
    }
    Ok(())
}

/// The state of the pair: `idle`, or the status of its newest run (4.36).
async fn pair_state(
    state: &State,
    request: &Request,
    inventory: &InventoryName,
    playbook: &RelPath,
) -> Result<&'static str, ApiError> {
    let filter = RunFilter {
        scope: Some(format!("{}/{}", state.volume_id, inventory)),
        playbook: Some(playbook.clone()),
        limit: 1,
        ..RunFilter::default()
    };
    let runs = state.runs.list_runs(&filter).await.map_err(|e| store_error(state, request, "list_runs", &e))?;
    Ok(runs.first().map_or("idle", |r| r.status.name()))
}

// ----------------------------------------------------------------------------------------------
// The answer

fn place_json(place: Option<&pupitre_core::plan::types::Place>) -> Json {
    place.map_or(Json::Null, |p| {
        Json::object([("file", Json::str(p.file.as_str())), ("line", Json::Int(i64::from(p.line)))])
    })
}

fn targeted_json(t: &TargetedHost) -> Json {
    Json::object([
        ("host", Json::str(t.host.as_str())),
        ("groups", Json::Arr(t.groups.iter().map(|g| Json::str(g.as_str())).collect())),
        ("connection", Json::str(t.connection.name())),
        ("user", text_or_null(t.user.as_deref())),
        ("user_source", place_json(t.user_source.as_ref())),
        ("state", text_or_null(t.state.as_deref())),
        ("held_by", text_or_null(t.held_by.as_deref())),
        ("last_failed", Json::Bool(t.last_failed)),
    ])
}

fn variable_json(v: &RunVar) -> Json {
    use pupitre_core::edit::PathStep;
    let path = v.path.as_ref().map_or(Json::Null, |p| {
        Json::Arr(
            p.iter()
                .map(|s| match s {
                    PathStep::Key(k) => Json::str(k.as_str()),
                    PathStep::Index(i) => Json::Int(i64::from(*i)),
                })
                .collect(),
        )
    });
    let mark = v.host_mark.as_ref().map_or(Json::Null, |m| {
        Json::object([
            ("host", Json::str(m.host.as_str())),
            ("file", Json::str(m.file.as_str())),
            ("line", Json::Int(i64::from(m.line))),
        ])
    });
    Json::object([
        ("name", Json::str(v.name.as_str())),
        ("type", Json::str(v.var_type.name())),
        ("value", if v.hidden { Json::Null } else { v.value.clone().unwrap_or(Json::Null) }),
        ("default", v.default.clone().unwrap_or(Json::Null)),
        ("required", Json::Bool(v.required)),
        ("read_only", Json::Bool(v.read_only)),
        ("hidden", Json::Bool(v.hidden)),
        ("kind", Json::str(v.kind.name())),
        ("role", text_or_null(v.role.as_deref())),
        ("description", text_or_null(v.description.as_deref())),
        ("file", text_or_null(v.file.as_ref().map(RelPath::as_str))),
        ("line", v.line.map_or(Json::Null, |l| Json::Int(i64::from(l)))),
        ("path", path),
        ("host_mark", mark),
    ])
}

fn play_json(p: &PlayView) -> Json {
    let keys = p.keys.iter().map(|(k, v)| (k.clone(), Json::str(v.as_str())));
    let batches = p.batches.iter().map(|b| Json::Arr(b.iter().map(|h| Json::str(h.as_str())).collect())).collect();
    Json::object([
        ("name", Json::str(p.name.as_str())),
        ("file", Json::str(p.file.as_str())),
        ("line", Json::Int(i64::from(p.line))),
        ("keys", Json::object(keys)),
        ("hosts_expr", Json::str(p.hosts_expr.as_str())),
        ("batches", Json::Arr(batches)),
        ("forks", Json::Int(i64::from(p.forks))),
        (
            "forks_source",
            Json::object([
                ("source", Json::str(p.forks_source.source.name())),
                ("file", text_or_null(p.forks_source.file.as_ref().map(RelPath::as_str))),
                ("line", p.forks_source.line.map_or(Json::Null, |l| Json::Int(i64::from(l)))),
            ]),
        ),
    ])
}

fn used_json(u: &UsedFile) -> Json {
    Json::object([
        ("path", Json::str(u.path.as_str())),
        ("dynamic", Json::Bool(u.dynamic)),
        ("refused", Json::Bool(u.refused)),
    ])
}

/// POST /api/pair: the view of one pair. It reads only.
pub async fn post(state: &State, request: Request) -> HandlerResult {
    // Step 6: the shape.
    let PairRequest { inventory, playbook, hosts, vars } = parse_request(state, &request)?;
    // Steps 7 and 8.
    let snapshot = decide_pair(state, &request, &inventory, &playbook).await?;
    // Step 9: the validation and the limits.
    if let Some(list) = &hosts
        && list.iter().any(|h| !has_host(&snapshot, &inventory, h))
    {
        return Err(ApiError::bad_request());
    }
    let values: Vec<RunVarValue> =
        vars.iter().map(|(name, value)| RunVarValue { name: name.clone(), value: value.clone() }).collect();
    check_var_bounds(state, &values)?;
    // The effect: the outline, then the view.
    let outline = load_outline(state, &request, &snapshot, &inventory, &playbook).await?;
    let (model, files) = (&snapshot.model, &snapshot.files);
    let targets = pupitre_core::plan::targets(&outline, model, files, &inventory, &vars);
    if vars.iter().any(|(name, _)| !targets.hosts_vars.contains(name)) {
        return Err(ApiError::bad_request());
    }
    let max_hosts = u64::from(state.settings.folder_limits.max_hosts_per_inventory);
    if targets.hosts.len() as u64 > max_hosts {
        return Err(ApiError::limit_exceeded("limits.max_hosts_per_inventory"));
    }
    if outline.plays.len() > MAX_PLAYS {
        return Err(ApiError::limit_exceeded(MAX_PLAYS_LIMIT));
    }
    let selected: Vec<HostName> = match hosts {
        Some(list) => list,
        None => targets.hosts.iter().map(|t| t.host.clone()).collect(),
    };
    let variables = pupitre_core::plan::run_vars(&outline, model, files, &inventory, &selected);
    if variables.len() as u64 > u64::from(state.settings.limits.max_run_vars) {
        return Err(ApiError::limit_exceeded("limits.max_run_vars"));
    }
    let limits = plan_limits(state).unwrap_or_default();
    let forks = state.settings.runner_facts.as_ref().map_or(5, |r| r.forks);
    let plays = rollout::plays_view(&outline, model, files, &inventory, &selected, &vars, forks);
    let used = used_files(&outline, model, files, &inventory, &selected, limits.max_files as usize)
        .map_err(|_| ApiError::limit_exceeded("runner.plan.max_files"))?;
    // The runs: the state of the pair and of each targeted host.
    let mut targeted = targets.hosts.clone();
    if let Some(inv) = model.inventories.iter().find(|i| i.name == inventory) {
        let tp = target_plan::plan_with(&outline, rollout::view(inv, files, model.max_yaml_depth), &vars);
        let keys = keys_of_hosts(&outline, model, files, &inventory, &tp, &targeted);
        fill_runs(state, &request, &inventory, keys, &mut targeted).await?;
    }
    let pair_state = pair_state(state, &request, &inventory, &playbook).await?;
    let refused = used
        .refused
        .iter()
        .map(|r| {
            Json::object([
                ("path", Json::str(r.path.as_str())),
                ("rules", Json::Arr(r.rules.iter().map(|id| Json::str(id.as_str())).collect())),
            ])
        })
        .collect();
    let body = Json::object([
        ("state", Json::str(pair_state)),
        ("targeted", Json::Arr(targeted.iter().map(targeted_json).collect())),
        ("hosts_vars", Json::Arr(targets.hosts_vars.iter().map(|n| Json::str(n.as_str())).collect())),
        ("hosts_unreadable", Json::Bool(targets.unreadable)),
        ("vault_needed", Json::Bool(used.vault_needed)),
        ("holds_hosts", Json::Bool(locks::check_holds(&outline))),
        ("variables", Json::Arr(variables.iter().map(variable_json).collect())),
        ("plays", Json::Arr(plays.iter().map(play_json).collect())),
        ("used_files", Json::Arr(used.files.iter().map(used_json).collect())),
        ("refused_files", Json::Arr(refused)),
        ("problems_count", int(used.problems_count as usize)),
    ]);
    Ok(json_response(StatusCode::OK, &body))
}
