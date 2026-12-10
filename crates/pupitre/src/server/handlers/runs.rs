// SPDX-License-Identifier: MIT OR Apache-2.0
//! The runs, their events and their output (5.19, 5.20).
//!
//! The run reads ask `file.read` on the inventory node of the run (3.10). A run that does not exist
//! follows 3.14.

use bytes::Bytes;
use http::StatusCode;
use pupitre_core::action::Action;
use pupitre_core::folder::model::{InventoryName, RelPath};
use pupitre_core::ids::RunId;
use pupitre_core::json::{self, Json, ReadLimits};
use pupitre_core::run::{HostStats, RunRecord};
use pupitre_core::time::UtcMillis;
use pupitre_runner::relay::ATTACHED_WITHIN;
use pupitre_store::RunStore;
use pupitre_store::types::RunFilter;

use super::{EventBudget, HandlerResult, HostResult, Request, host_results};
use crate::access::CachePolicy;
use crate::access::nodes::run_node;
use crate::server::ctx::{authorize, internal, store_error};
use crate::server::error::ApiError;
use crate::server::headers::{X_OUTPUT_LENGTH, X_OUTPUT_TRUNCATED, X_RUN_COMPLETE};
use crate::server::limits::MAX_OUTPUT_READ;
use crate::server::query::{self, Cursor, CursorScope};
use crate::server::response::{bytes_response, json_response, set_header};
use crate::server::state::State;

/// The name of the list in the cursor (5.6).
const LIST: &str = "runs";

fn int(n: u64) -> Json {
    Json::Int(i64::try_from(n).unwrap_or(json::MAX_SAFE_INTEGER).min(json::MAX_SAFE_INTEGER))
}

/// The id of the run of the path. A text that is no run id names no run (3.14).
fn run_id(request: &Request) -> Option<RunId> {
    request.params.get("r").and_then(|text| RunId::parse(text).ok())
}

/// Read the record of the run of the route, then ask `file.read` on the inventory node of the run
/// (3.10). A run that does not exist gets the question of 3.14.
pub(super) async fn read_authorized(state: &State, request: &Request) -> Result<RunRecord, ApiError> {
    let record = match run_id(request) {
        None => None,
        Some(id) => match super::run_of_volume(state, &id).await {
            Ok(record) => Some(record),
            Err(pupitre_store::StoreError::NotFound) => None,
            Err(e) => return Err(store_error(state, request, "get_run", &e)),
        },
    };
    match record {
        Some(record) => {
            let node = run_node(&state.volume_id, record.inventory.as_str());
            authorize(state, request, Action::FileRead, Some(node), CachePolicy::MayUseKept).await?;
            Ok(record)
        }
        None => {
            authorize(state, request, Action::FileRead, None, CachePolicy::MayUseKept).await?;
            Err(ApiError::not_found())
        }
    }
}

/// The state of a host from its counts of the event `stats` (4.27).
fn state_of_stats(stats: &HostStats) -> &'static str {
    if stats.failed > 0 {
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
}

/// The state of a host (4.27): the event `stats` gives the final state. A final run with no `stats`
/// shows the status of the last result, else `pending`. A live run shows `pending` for a host with no
/// result, and `running` for a host with results.
fn host_state(record: &RunRecord, host: &str, results: &[HostResult]) -> &'static str {
    if let Some(stats) = record.stats.as_ref().and_then(|s| s.get(host)) {
        return state_of_stats(stats);
    }
    let last = results.iter().rev().find(|(h, _)| h == host).map(|(_, status)| status.as_str());
    if record.status.is_final() {
        return match last {
            Some("ok") => "ok",
            Some("changed") => "changed",
            Some("failed") => "failed",
            Some("unreachable") => "unreachable",
            Some("skipped") => "skipped",
            _ => "pending",
        };
    }
    if last.is_some() { "running" } else { "pending" }
}

/// True when the states of the hosts need no event: the record has `stats` for each host.
fn has_stats(record: &RunRecord) -> bool {
    record.stats.as_ref().is_some_and(|s| record.hosts.iter().all(|h| s.contains_key(h.as_str())))
}

/// The counts of the host (5.19). With the event `stats`, they are those of `stats`. Before it, `ok` counts
/// the results `ok` and `changed`, and each other status counts in its own member. `rescued` and `ignored` are
/// then 0.
fn counts_of(record: &RunRecord, host: &str, results: &[HostResult]) -> HostStats {
    if let Some(stats) = record.stats.as_ref().and_then(|s| s.get(host)) {
        return *stats;
    }
    let mut counts = HostStats::default();
    for (_, status) in results.iter().filter(|(h, _)| h == host) {
        match status.as_str() {
            "ok" => counts.ok += 1,
            "changed" => {
                counts.ok += 1;
                counts.changed += 1;
            }
            "failed" => counts.failed += 1,
            "skipped" => counts.skipped += 1,
            "unreachable" => counts.unreachable += 1,
            _ => {}
        }
    }
    counts
}

fn counts_json(counts: &HostStats) -> Json {
    Json::object([
        ("ok", int(counts.ok)),
        ("changed", int(counts.changed)),
        ("unreachable", int(counts.unreachable)),
        ("failed", int(counts.failed)),
        ("skipped", int(counts.skipped)),
        ("rescued", int(counts.rescued)),
        ("ignored", int(counts.ignored)),
    ])
}

/// The item of the list (5.19).
fn item_json(record: &RunRecord, results: &[HostResult]) -> Json {
    let mut pairs = vec![
        ("id", Json::str(record.id.to_string())),
        ("mode", Json::str(record.mode.name())),
        ("inventory", Json::str(record.inventory.as_str())),
        ("playbook", Json::str(record.playbook.as_str())),
        ("status", Json::str(record.status.name())),
        ("created_at", Json::str(record.created_at.to_string())),
        (
            "hosts",
            Json::Arr(
                record
                    .hosts
                    .iter()
                    .map(|h| {
                        Json::object([
                            ("host", Json::str(h.as_str())),
                            ("state", Json::str(host_state(record, h.as_str(), results))),
                        ])
                    })
                    .collect(),
            ),
        ),
    ];
    if let Some(reason) = record.reason {
        pairs.push(("reason", Json::str(reason.name())));
    }
    if let Some(t) = record.started_at {
        pairs.push(("started_at", Json::str(t.to_string())));
    }
    if let Some(t) = record.finished_at {
        pairs.push(("finished_at", Json::str(t.to_string())));
    }
    Json::object(pairs)
}

/// GET /api/runs: the runs of a pair, newest first (5.19, 5.6).
pub async fn list(state: &State, request: Request) -> HandlerResult {
    // Step 6: the shape.
    let inventory = query::get(&request.query, "inventory").ok_or_else(ApiError::bad_request)?;
    let playbook = query::get(&request.query, "playbook").ok_or_else(ApiError::bad_request)?;
    let inventory = InventoryName::parse(inventory).map_err(|_| ApiError::bad_request())?;
    let playbook = RelPath::parse(playbook, usize::MAX).map_err(|_| ApiError::bad_request())?;
    let limit = query::page_limit(&request.query, state.settings.max_page_items)?;
    let filter_text = format!("{inventory}\n{playbook}");
    let scope = CursorScope { key: &state.cursor_key, identity: request.subject.as_str(), filter: &filter_text };
    let before = match query::get(&request.query, "after") {
        Some(text) => {
            let cursor = Cursor::decode(LIST, &scope, text)?;
            Some(RunId::parse(&cursor.id).map_err(|_| ApiError::bad_request())?)
        }
        None => None,
    };
    // Steps 7 and 8: the inventory node of the request. An inventory that the volume does not hold gets
    // the question of 3.14.
    let known = state.volume.current().model.inventories.iter().any(|i| i.name == inventory);
    if known {
        let node = run_node(&state.volume_id, inventory.as_str());
        authorize(state, &request, Action::FileRead, Some(node), CachePolicy::MayUseKept).await?;
    } else {
        authorize(state, &request, Action::FileRead, None, CachePolicy::MayUseKept).await?;
        return Err(ApiError::not_found());
    }
    let filter = RunFilter {
        scope: Some(format!("{}/{inventory}", state.volume_id)),
        playbook: Some(playbook),
        before,
        limit: limit.saturating_add(1),
        ..RunFilter::default()
    };
    let mut records = state.runs.list_runs(&filter).await.map_err(|e| store_error(state, &request, "list_runs", &e))?;
    let more = records.len() > limit as usize;
    records.truncate(limit as usize);
    let mut items = Vec::new();
    // One budget of events for the whole request: the runs of the page share it (7.10).
    let mut budget = EventBudget::new();
    for record in &records {
        let results =
            if has_stats(record) { Vec::new() } else { host_results(state, &request, &record.id, &mut budget).await? };
        items.push(item_json(record, &results));
    }
    let mut pairs = vec![("items", Json::Arr(items)), ("now", Json::str(UtcMillis::now().to_string()))];
    if more && let Some(last) = records.last() {
        let cursor = Cursor { created_at: last.created_at.to_string(), id: last.id.to_string() };
        pairs.push(("next", Json::str(cursor.encode(LIST, &scope))));
    }
    Ok(json_response(StatusCode::OK, &Json::object(pairs)))
}

/// The member `relay` of a live run with a page key (5.19, 4.24).
async fn relay_json(state: &State, request: &Request, record: &RunRecord) -> Result<Option<Json>, ApiError> {
    let page_key = record.key.as_ref().is_some_and(|k| k.place != pupitre_core::run::Place::Server);
    if !record.status.is_live() || !page_key {
        return Ok(None);
    }
    let age =
        state.runs.read_relay_poll(&record.id).await.map_err(|e| store_error(state, request, "read_relay_poll", &e))?;
    if age.is_some_and(|a| a < ATTACHED_WITHIN) {
        return Ok(Some(Json::object([("state", Json::str("attached"))])));
    }
    // The last poll, or the start of the run when no poll came.
    let grace = state.settings.runner_facts.as_ref().map_or(0, |r| r.signer_lost_grace_s);
    let last = match age {
        Some(a) => UtcMillis::now().0.saturating_sub(u64::try_from(a.as_millis()).unwrap_or(u64::MAX)),
        None => record.started_at.unwrap_or(record.created_at).0,
    };
    let stop = UtcMillis(last.saturating_add((ATTACHED_WITHIN.as_secs() + grace).saturating_mul(1000)));
    Ok(Some(Json::object([("state", Json::str("detached")), ("stop_at", Json::str(stop.to_string()))])))
}

/// GET /api/runs/{r}: the run record with the counts of each host (5.19).
pub async fn get(state: &State, request: Request) -> HandlerResult {
    let record = read_authorized(state, &request).await?;
    Ok(json_response(StatusCode::OK, &record_json(state, &request, &record).await?))
}

/// The record of a run as the answer of 5.19: the members of 4.35, `counts` and, for a live run
/// with a page key, `relay`.
pub(super) async fn record_json(state: &State, request: &Request, record: &RunRecord) -> Result<Json, ApiError> {
    let results = if has_stats(record) {
        Vec::new()
    } else {
        host_results(state, request, &record.id, &mut EventBudget::new()).await?
    };
    let Json::Obj(mut map) = record.to_json() else {
        return Err(internal(state, request, "the record is not an object"));
    };
    let counts: Vec<Json> = record
        .hosts
        .iter()
        .map(|h| {
            Json::object([
                ("host", Json::str(h.as_str())),
                ("state", Json::str(host_state(record, h.as_str(), &results))),
                ("counts", counts_json(&counts_of(record, h.as_str(), &results))),
            ])
        })
        .collect();
    map.insert("counts".to_string(), Json::Arr(counts));
    if let Some(relay) = relay_json(state, request, record).await? {
        map.insert("relay".to_string(), relay);
    }
    Ok(Json::Obj(map))
}

/// GET /api/runs/{r}/events: the event lines of a run (5.20).
pub async fn events(state: &State, request: Request) -> HandlerResult {
    let after = query::integer(&request.query, "after", 0, json::MAX_SAFE_INTEGER.unsigned_abs())?.unwrap_or(0);
    let limit = query::page_limit(&request.query, state.settings.max_page_items)?;
    let record = read_authorized(state, &request).await?;
    let lines = state
        .runs
        .read_events(&record.id, after, limit)
        .await
        .map_err(|e| store_error(state, &request, "read_events", &e))?;
    let mut items = Vec::new();
    for line in &lines {
        match json::parse(&line.line, ReadLimits::bytes(line.line.len().max(1))) {
            Ok(value) => items.push(value),
            Err(_) => items.push(Json::object([
                ("kind", Json::str("invalid")),
                ("length", int(line.line.len() as u64)),
                ("seq", int(line.seq)),
            ])),
        }
    }
    let last_seq = lines.last().map_or(after, |l| l.seq);
    let complete = record.status.is_final() && lines.len() < limit as usize;
    let body = Json::object([
        ("items", Json::Arr(items)),
        ("last_seq", int(last_seq)),
        ("complete", Json::Bool(complete)),
        ("truncated", Json::Bool(record.events_truncated == Some(true))),
    ]);
    Ok(json_response(StatusCode::OK, &body))
}

/// GET /api/runs/{r}/output: the output bytes of a run (5.20).
pub async fn output(state: &State, request: Request) -> HandlerResult {
    let offset = query::integer(&request.query, "offset", 0, json::MAX_SAFE_INTEGER.unsigned_abs())?.unwrap_or(0);
    let limit =
        query::integer(&request.query, "limit", 1, u64::from(MAX_OUTPUT_READ))?.unwrap_or(u64::from(MAX_OUTPUT_READ));
    let record = read_authorized(state, &request).await?;
    let max = u32::try_from(limit).unwrap_or(MAX_OUTPUT_READ);
    let chunk = state
        .runs
        .read_output(&record.id, offset, max)
        .await
        .map_err(|e| store_error(state, &request, "read_output", &e))?;
    let mut response = bytes_response(StatusCode::OK, "application/octet-stream", Bytes::from(chunk.bytes));
    set_header(&mut response, X_OUTPUT_LENGTH, &chunk.length.to_string());
    let flag = |b: bool| if b { "true" } else { "false" };
    set_header(&mut response, X_RUN_COMPLETE, flag(record.status.is_final()));
    set_header(&mut response, X_OUTPUT_TRUNCATED, flag(record.output_truncated == Some(true)));
    response.headers_mut().insert(http::header::CACHE_CONTROL, http::HeaderValue::from_static("no-store"));
    Ok(response)
}
