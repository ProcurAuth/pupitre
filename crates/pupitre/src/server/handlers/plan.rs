// SPDX-License-Identifier: MIT OR Apache-2.0
//! The plan (5.11) and the outline loader that the routes of 5.10 to 5.13 share (10.20).
//!
//! `load_outline` reads the outline cache first (2.26). On a miss, it runs the helper with no
//! selected host and no typed value, so one cache entry serves each request of a pair. The
//! failures of the helper follow 10.20.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use http::StatusCode;
use pupitre_core::action::Action;
use pupitre_core::etag::{parse_hex32, sha256_hex};
use pupitre_core::folder::model::{HostName, InventoryName, RelPath};
use pupitre_core::ids::RunId;
use pupitre_core::json::Json;
use pupitre_core::log_event::LogEvent;
use pupitre_core::plan::input::{COPY_PREFIX, HelperInput, InputLimits, cache_key};
use pupitre_core::plan::outline::{
    OutlineBounds, OutlineError, StoredPlan, outline_bytes, outline_json, parse_outline, parse_stored_plan,
};
use pupitre_core::plan::problems;
use pupitre_core::plan::types::Outline;
use pupitre_runner::PlanFailure;
use pupitre_runner::settings::PlanLimits;
use pupitre_store::{RunStore, StoreError};

use super::files::problem_json;
use super::{HandlerResult, Request};
use crate::access::CachePolicy;
use crate::access::nodes::view_nodes;
use crate::server::ctx::{authorize, authorize_nodes, internal, store_error};
use crate::server::error::ApiError;
use crate::server::response::json_response;
use crate::server::state::{PlanHelper, State};
use crate::server::volume::Snapshot;

/// The fixed cap of the plays of a pair answer (5.10, 7.10).
pub const MAX_PLAYS: usize = 64;

/// The name that `limit_exceeded` gives for the fixed cap of the plays (7.10).
pub const MAX_PLAYS_LIMIT: &str = "plays in a pair answer";

// ----------------------------------------------------------------------------------------------
// The shared steps of the four routes

/// The value of a query parameter.
pub(super) fn query<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request.query.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

/// The inventory and the playbook of a request: the shape of 5.3 (`400 bad_request`).
pub(super) fn parse_pair(inventory: &str, playbook: &str) -> Result<(InventoryName, RelPath), ApiError> {
    let inventory = InventoryName::parse(inventory).map_err(|_| ApiError::bad_request())?;
    let playbook = RelPath::parse(playbook, usize::MAX).map_err(|_| ApiError::bad_request())?;
    Ok((inventory, playbook))
}

/// The inventory and the playbook of the query of a `GET` route. Both are necessary.
pub(super) fn pair_of_query(request: &Request) -> Result<(InventoryName, RelPath), ApiError> {
    let inventory = query(request, "inventory").ok_or_else(ApiError::bad_request)?;
    let playbook = query(request, "playbook").ok_or_else(ApiError::bad_request)?;
    parse_pair(inventory, playbook)
}

/// A list of host names with commas (5.12, 5.13). Each name follows 2.1, and no name comes two times.
pub(super) fn parse_host_list(text: &str) -> Result<Vec<HostName>, ApiError> {
    let mut out: Vec<HostName> = Vec::new();
    for part in text.split(',') {
        let host = HostName::parse(part).map_err(|_| ApiError::bad_request())?;
        if out.contains(&host) {
            return Err(ApiError::bad_request());
        }
        out.push(host);
    }
    Ok(out)
}

/// The decision of a pair route (3.10, 3.13 steps 7 and 8, 3.14). It asks `file.read` on the volume
/// node and on the inventory node. A pair that the volume does not hold gets the question of 3.14,
/// and a `true` answer gives `404 not_found`. The result is the snapshot of the model that the route
/// reads from now.
pub(super) async fn decide_pair(
    state: &State,
    request: &Request,
    inventory: &InventoryName,
    playbook: &RelPath,
) -> Result<Arc<Snapshot>, ApiError> {
    let snapshot = state.volume.current();
    let known = snapshot.model.inventories.iter().any(|i| i.name == *inventory)
        && snapshot.model.playbooks.iter().any(|p| p.path == *playbook);
    if known {
        authorize_nodes(
            state,
            request,
            Action::FileRead,
            view_nodes(&state.volume_id, inventory.as_str()).to_vec(),
            CachePolicy::MayUseKept,
        )
        .await?;
        Ok(snapshot)
    } else {
        authorize(state, request, Action::FileRead, None, CachePolicy::Fresh).await?;
        Err(ApiError::not_found())
    }
}

/// True when the inventory of the snapshot has the host.
pub(super) fn has_host(snapshot: &Snapshot, inventory: &InventoryName, host: &HostName) -> bool {
    snapshot
        .model
        .inventories
        .iter()
        .find(|i| i.name == *inventory)
        .is_some_and(|i| i.hosts.iter().any(|h| h.name == *host))
}

/// The limits of the helper: the block `runner.plan` of the instance. A test that puts a function in
/// place of the real helper has the defaults of 10.24. `None` with no helper (`runner.enabled = false`).
pub(super) fn plan_limits(state: &State) -> Option<PlanLimits> {
    match state.plan_helper.as_ref()? {
        PlanHelper::Runner(settings) => Some(settings.plan),
        PlanHelper::Func(_) => Some(PlanLimits::default()),
    }
}

/// The bounds that the reader of the outline applies (10.4, 10.23).
fn bounds_of(state: &State, limits: &PlanLimits) -> OutlineBounds {
    OutlineBounds {
        max_bytes: limits.max_bytes,
        max_files: limits.max_files,
        max_steps: limits.max_steps,
        max_uses_per_step: limits.max_uses_per_step,
        max_file_depth: usize::try_from(state.settings.folder_limits.max_file_depth).unwrap_or(usize::MAX),
    }
}

/// The error of a failed plan (10.20). A plan above a limit is `422 limit_exceeded` with the key of the limit.
/// A plan that fails for another reason is `422 plan_failed` with the reason of the closed list. The reason is
/// never a line of `helper.log`, because the helper can hold a line of the code. A `limit` with no key is a
/// defect: it gives `500 internal_error`. The log event `plan.failed` has no run id for a plan on demand.
pub(super) fn failure_error(state: &State, request: &Request, failure: &PlanFailure) -> ApiError {
    failed_plan_error(state, request, failure.reason.name(), failure.limit)
}

/// The error of a failed plan with the reason and the key as text. The function writes the event `plan.failed`: the
/// failure happens now.
fn failed_plan_error(state: &State, request: &Request, reason: &str, limit: Option<&str>) -> ApiError {
    state.log.log(
        &LogEvent::PlanFailed { run: None, reason: reason.to_string(), limit: limit.map(str::to_string) },
        Some(&request.request_id),
    );
    plan_failure_answer(state, request, reason, limit)
}

/// The answer for a failure of a plan, with no log line. A read of a stored failure of a run uses it: the event
/// `plan.failed` was written when the plan failed, and a read does not write it again (6.30).
fn plan_failure_answer(state: &State, request: &Request, reason: &str, limit: Option<&str>) -> ApiError {
    match (reason, limit) {
        ("limit", Some(key)) => ApiError::limit_exceeded(key),
        ("limit", None) => internal(state, request, "the plan failed with the reason limit and no key"),
        (reason, _) => ApiError::plan_failed(reason),
    }
}

/// The input of the helper for a pair with no selected host and no typed value (10.4). It is
/// the input that `pupitre_runner::child::plan::helper_input` makes, with no host.
fn helper_input(limits: &PlanLimits, hosts_file: &RelPath, playbook: &RelPath) -> HelperInput {
    HelperInput {
        hosts: Vec::new(),
        inventory: format!("{COPY_PREFIX}{hosts_file}"),
        limits: InputLimits {
            max_bytes: limits.max_bytes,
            max_files: u64::from(limits.max_files),
            max_memory: limits.max_memory,
            max_steps: u64::from(limits.max_steps),
            max_uses_per_step: u64::from(limits.max_uses_per_step),
        },
        playbook: format!("{COPY_PREFIX}{playbook}"),
        values: BTreeMap::new(),
    }
}

/// The key of the outline cache of a pair (2.26, 10.20), or `None` when the inventory has no hosts file.
pub fn outline_cache_key(
    limits: &PlanLimits,
    snapshot: &Snapshot,
    inventory: &InventoryName,
    playbook: &RelPath,
) -> Option<String> {
    let hosts_file =
        snapshot.model.inventories.iter().find(|i| i.name == *inventory).and_then(|i| i.hosts_file.clone())?;
    let input = helper_input(limits, &hosts_file, playbook);
    Some(cache_key(&input, &sha256_hex(pupitre_runner::plan::HELPER.as_bytes()), &snapshot.files))
}

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Run the helper for the pair: the function that a test put in place, or the helper of the runner crate.
fn run_helper<'a>(
    helper: &'a PlanHelper,
    snapshot: &'a Snapshot,
    inventory: &'a InventoryName,
    playbook: &'a RelPath,
) -> Boxed<'a, Result<Outline, PlanFailure>> {
    Box::pin(async move {
        match helper {
            PlanHelper::Func(f) => f(&snapshot.files, inventory, playbook),
            PlanHelper::Runner(settings) => {
                pupitre_runner::plan_outline(settings, &snapshot.files, inventory, playbook).await
            }
        }
    })
}

/// The outline of a pair, from the cache or from the helper (10.20, 2.26). The helper has no
/// selected host and no typed value, so the key depends on the pair and on the files only. A cached outline
/// of another version of ansible-core is a miss. With no known version (a test function), each cached
/// outline is a hit.
///
/// With no helper (`runner.enabled = false`), the answer is `503 runner_unavailable`. An instance with
/// `runner.execute = false` has the helper (6.12).
pub(crate) async fn load_outline(
    state: &State,
    request: &Request,
    snapshot: &Snapshot,
    inventory: &InventoryName,
    playbook: &RelPath,
) -> Result<Outline, ApiError> {
    let unavailable = || ApiError::new(crate::server::error::Code::RunnerUnavailable);
    let (Some(helper), Some(limits)) = (state.plan_helper.as_ref(), plan_limits(state)) else {
        return Err(unavailable());
    };
    let bounds = bounds_of(state, &limits);
    let key = outline_cache_key(&limits, snapshot, inventory, playbook).ok_or_else(unavailable)?;
    let hash =
        parse_hex32(&key).ok_or_else(|| internal(state, request, "the key of the outline cache is not a hash"))?;
    // The cache first. A stored outline that the reader refuses, or that another ansible-core made,
    // is a miss: the helper runs again (2.26).
    match state.runs.get_outline(&hash).await {
        Ok(Some(bytes)) => match parse_outline(&bytes, &bounds) {
            Ok(outline) => {
                if state.ansible_version.as_deref().is_none_or(|v| v == outline.ansible) {
                    return Ok(outline);
                }
            }
            Err(OutlineError::Limit(limit)) => return Err(ApiError::limit_exceeded(limit.key())),
            Err(_) => {}
        },
        Ok(None) => {}
        Err(e) => return Err(store_error(state, request, "get_outline", &e)),
    }
    match run_helper(helper, snapshot, inventory, playbook).await {
        Ok(outline) => {
            if let Err(e) = state.runs.put_outline(&hash, &outline_bytes(&outline)).await {
                state.log.log(
                    &LogEvent::StoreUnavailable { method: "put_outline".to_string(), detail: e.to_string() },
                    Some(&request.request_id),
                );
            }
            Ok(outline)
        }
        Err(failure) => Err(failure_error(state, request, &failure)),
    }
}

// ----------------------------------------------------------------------------------------------
// GET /api/plan

/// Remove the member `uses` of each step: an answer with no `host` has none (5.11).
fn drop_uses(outline: &mut Json) {
    let Json::Obj(map) = outline else { return };
    let Some(Json::Arr(plays)) = map.get_mut("plays") else { return };
    for play in plays {
        let Json::Obj(play) = play else { continue };
        for list in ["steps", "handlers"] {
            let Some(Json::Arr(steps)) = play.get_mut(list) else { continue };
            for step in steps {
                if let Json::Obj(step) = step {
                    step.remove("uses");
                }
            }
        }
    }
}

/// GET /api/plan: the outline of a pair (5.11).
pub async fn get(state: &State, request: Request) -> HandlerResult {
    // Step 6: the shape.
    let (inventory, playbook) = pair_of_query(&request)?;
    let host = query(&request, "host").map(|h| HostName::parse(h).map_err(|_| ApiError::bad_request())).transpose()?;
    let run = query(&request, "run").map(|r| RunId::parse(r).map_err(|_| ApiError::bad_request())).transpose()?;
    // Steps 7 and 8.
    let snapshot = decide_pair(state, &request, &inventory, &playbook).await?;
    // Step 9 and 10: the validation, then the effect.
    if let Some(host) = &host
        && !has_host(&snapshot, &inventory, host)
    {
        return Err(ApiError::bad_request());
    }
    // With `run`, the Run variables of the run are the layer `-e` of the problems (5.11, 10.13).
    let (outline, extra) = match run {
        Some(id) => stored_outline(state, &request, &inventory, &playbook, &id).await?,
        None => (load_outline(state, &request, &snapshot, &inventory, &playbook).await?, Vec::new()),
    };
    let found = problems::problems(&outline, &snapshot.model, &snapshot.files, &inventory, &[], &extra);
    let mut body = outline_json(&outline);
    if host.is_none() {
        drop_uses(&mut body);
    }
    if let Json::Obj(map) = &mut body {
        map.insert("problems".to_string(), Json::Arr(found.iter().map(problem_json).collect()));
    }
    Ok(json_response(StatusCode::OK, &body))
}

/// The outline that Pupitre stored for a run of the pair (2.26, 5.11), and the Run variables of the run. A run
/// that does not belong to the pair, a run that the store does not hold and a run with no stored plan give
/// `404 not_found`. A stored failure gives the answers of 10.20.
async fn stored_outline(
    state: &State,
    request: &Request,
    inventory: &InventoryName,
    playbook: &RelPath,
    id: &RunId,
) -> Result<(Outline, Vec<(String, Json)>), ApiError> {
    let record = match super::run_of_volume(state, id).await {
        Ok(r) => r,
        Err(StoreError::NotFound) => return Err(ApiError::not_found()),
        Err(e) => return Err(store_error(state, request, "get_run", &e)),
    };
    if record.inventory != *inventory || record.playbook != *playbook || record.volume.as_str() != state.volume_id {
        return Err(ApiError::not_found());
    }
    let bytes = match state.runs.get_plan(id).await {
        Ok(b) => b,
        Err(StoreError::NotFound) => return Err(ApiError::not_found()),
        Err(e) => return Err(store_error(state, request, "get_plan", &e)),
    };
    let limits = plan_limits(state).unwrap_or_default();
    // The run plan was made under the limits of its time. A bound that the instance lowered since
    // then must not hide it, so the reader gets the largest bounds.
    let bounds = OutlineBounds {
        max_bytes: limits.max_bytes.max(u64::try_from(bytes.len()).unwrap_or(u64::MAX)),
        max_files: u32::MAX,
        max_steps: u32::MAX,
        max_uses_per_step: u32::MAX,
        max_file_depth: usize::try_from(state.settings.folder_limits.max_file_depth).unwrap_or(usize::MAX),
    };
    match parse_stored_plan(&bytes, &bounds) {
        Ok(StoredPlan::Outline(outline)) => {
            let extra = record.vars.iter().map(|v| (v.name.clone(), v.value.clone())).collect();
            Ok((*outline, extra))
        }
        Ok(StoredPlan::Failed(failed)) => Err(plan_failure_answer(
            state,
            request,
            failed.reason,
            failed.limit.map(pupitre_core::plan::outline::Limit::key),
        )),
        Err(e) => Err(internal(state, request, &format!("the stored plan of a run is not a plan: {e:?}"))),
    }
}

// ----------------------------------------------------------------------------------------------
// The selected hosts of the routes of 5.12 and 5.13

/// The hosts of a request after the decision: each name is a host of the inventory (`400 bad_request`),
/// and the count is within the bound (`422 limit_exceeded`). The bound is `runner.max_hosts`, or
/// `limits.max_hosts_per_inventory` with `runner.enabled = false` (5.12).
pub(super) fn check_selected(
    state: &State,
    snapshot: &Snapshot,
    inventory: &InventoryName,
    hosts: &[HostName],
) -> Result<(), ApiError> {
    if hosts.iter().any(|h| !has_host(snapshot, inventory, h)) {
        return Err(ApiError::bad_request());
    }
    let (bound, key) = match &state.settings.runner_facts {
        Some(r) => (u64::from(r.max_hosts), "runner.max_hosts"),
        None => (u64::from(state.settings.folder_limits.max_hosts_per_inventory), "limits.max_hosts_per_inventory"),
    };
    if hosts.len() as u64 > bound {
        return Err(ApiError::limit_exceeded(key));
    }
    Ok(())
}
