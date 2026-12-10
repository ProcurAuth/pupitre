// SPDX-License-Identifier: MIT OR Apache-2.0
//! The handlers: one handler for each route of 5.7. The function `dispatch` maps a route to its
//! handler. The match has no wildcard arm, so a new route does not build until it has a handler.

#![allow(clippy::unimplemented, unused_variables)]

pub mod ansible_options;
pub mod cancel;
pub mod files;
pub mod keys;
pub mod matrix;
pub mod ops;
pub mod pages;
pub mod pair;
pub mod plan;
pub mod procurauth;
pub mod rules;
pub mod run_start;
pub mod runs;
pub mod seal_key;
pub mod session;
pub mod signer;
pub mod tree;

use bytes::Bytes;
use http::header::HeaderMap;
use pupitre_core::ids::RunId;
use pupitre_core::run::RunRecord;
use pupitre_store::RunStore;
use pupitre_store::StoreError;

use super::error::ApiError;
use super::response::Response;
use super::routes::{Params, RouteId};
use super::state::State;
use crate::access::{Granted, Subject};

/// The result of a handler: an answer, or an error of 5.4.
pub type HandlerResult = Result<Response, ApiError>;

/// The three bounds of the Run variables (4.4, 4.14, 6.14): the count, the bytes of one value in compact JSON, and the
/// bytes of the variables file. The route `POST /api/pair` and the route `POST /api/runs` call this function, so both
/// measure the same bytes. The order of the checks is the count, one value, then the file.
pub(super) fn check_var_bounds(state: &State, vars: &[pupitre_core::run::RunVarValue]) -> Result<(), ApiError> {
    let limits = &state.settings.limits;
    if vars.len() > usize::try_from(limits.max_run_vars).unwrap_or(usize::MAX) {
        return Err(ApiError::limit_exceeded("limits.max_run_vars"));
    }
    let too_big = vars.iter().any(|v| {
        u64::try_from(pupitre_core::json::to_compact(&v.value).len()).map_or(true, |n| n > limits.max_run_value_bytes)
    });
    if too_big {
        return Err(ApiError::limit_exceeded("limits.max_run_value_bytes"));
    }
    if let Some(bytes) = pupitre_core::cmdline::vars_file_bytes(vars)
        && u64::try_from(bytes.len()).map_or(true, |n| n > limits.max_run_vars_bytes)
    {
        return Err(ApiError::limit_exceeded("limits.max_run_vars_bytes"));
    }
    Ok(())
}

/// The events that one read of the event store gives while a handler reads the host results.
const EVENT_PAGE: u32 = 1_000;

/// The events that one request reads to find the state of the hosts of the runs that have no `stats` (7.10).
const MAX_REQUEST_EVENTS: u64 = 100_000;

/// The events that a request can still read (7.10). One request makes one budget, and each run of the request takes
/// from it. A run that comes after the budget is spent reads no event, so its hosts show `pending`.
#[derive(Debug)]
pub(super) struct EventBudget {
    left: u64,
}

impl EventBudget {
    /// The budget of one request: 100,000 events.
    pub(super) fn new() -> EventBudget {
        EventBudget { left: MAX_REQUEST_EVENTS }
    }
}

/// One host result of the events of a run: the host and its status (4.25).
pub(super) type HostResult = (String, String);

/// Read the events `host_result` of a run, in the order of the events (4.27). The read takes its events from the
/// budget of the request and stops when the budget is spent (7.10): the state of a host in a run with no `stats`
/// comes from these events. A run with no event store row gives an empty list.
pub(super) async fn host_results(
    state: &State,
    request: &Request,
    id: &RunId,
    budget: &mut EventBudget,
) -> Result<Vec<HostResult>, ApiError> {
    use pupitre_core::json::{self, Json, ReadLimits};
    let mut out = Vec::new();
    let mut after = 0;
    while budget.left > 0 {
        let page = u32::try_from(budget.left).map_or(EVENT_PAGE, |n| n.min(EVENT_PAGE));
        let lines = match state.runs.read_events(id, after, page).await {
            Ok(lines) => lines,
            Err(StoreError::NotFound) => break,
            Err(e) => return Err(super::ctx::store_error(state, request, "read_events", &e)),
        };
        for line in &lines {
            // A cheap test first: most lines are not host results.
            if !line.line.windows(13).any(|w| w == b"\"host_result\"") {
                continue;
            }
            let Ok(value) = json::parse(&line.line, ReadLimits::bytes(line.line.len().max(1))) else { continue };
            let Some(object) = value.as_object() else { continue };
            if object.get("kind").and_then(Json::as_str) != Some("host_result") {
                continue;
            }
            if let (Some(host), Some(status)) =
                (object.get("host").and_then(Json::as_str), object.get("status").and_then(Json::as_str))
            {
                out.push((host.to_string(), status.to_string()));
            }
        }
        budget.left = budget.left.saturating_sub(lines.len() as u64);
        match lines.last() {
            Some(last) if lines.len() >= page as usize => after = last.seq,
            _ => break,
        }
    }
    Ok(out)
}

/// Read a run by its id. A run of another volume is `NotFound`, as a run that does not exist (3.14). Each
/// handler that reads a run by id calls this function and never `get_run` itself: a database can hold a
/// record of another volume (2.19), and the node of a run comes from the volume of this instance.
pub(super) async fn run_of_volume(state: &State, id: &RunId) -> Result<RunRecord, StoreError> {
    let record = state.runs.get_run(id).await?;
    if record.volume.as_str() == state.volume_id { Ok(record) } else { Err(StoreError::NotFound) }
}

/// What a handler gets after the checks of 3.13, steps 1 to 9.
#[derive(Debug)]
pub struct Request {
    /// The variables of the path.
    pub params: Params,
    /// The query parameters, each one decoded one time (5.3). A name comes at most once.
    pub query: Vec<(String, String)>,
    /// The headers.
    pub headers: HeaderMap,
    /// The body, within its limit (7.10). Empty for a route with no body.
    pub body: Bytes,
    /// The subject (3.4). The subject `-` in the mode `open`.
    pub subject: Subject,
    /// The ceilings of the answer to the use (3.11).
    pub granted: Granted,
    /// The id of the request (5.3).
    pub request_id: String,
    /// The label of the route, `<method> <pattern>` (5.7). The log lines of a defect name it (6.30).
    pub route: &'static str,
    /// The query string as the client sent it: the bytes after the first `?` of the request
    /// target, not decoded, with no `?`. The options route reads it (3.16). It is empty when the
    /// target has no `?`.
    pub raw_query: String,
    /// The spans of the request (6.32). `None` in a test that has no trace.
    pub trace: Option<std::sync::Arc<super::telemetry::Trace>>,
}

/// Call the handler of a route.
pub async fn dispatch(state: &State, id: RouteId, request: Request) -> HandlerResult {
    match id {
        RouteId::Session => session::get(state, request).await,
        RouteId::Tree => tree::get(state, request).await,
        RouteId::Pair => pair::post(state, request).await,
        RouteId::Plan => plan::get(state, request).await,
        RouteId::Matrix => matrix::get(state, request).await,
        RouteId::Options => ansible_options::get(state, request).await,
        RouteId::FileGet => files::get(state, request).await,
        RouteId::FilePut => files::put(state, request).await,
        RouteId::FilePatch => files::patch(state, request).await,
        RouteId::FilesCreate => files::create(state, request).await,
        RouteId::Rules => rules::get(state, request).await,
        RouteId::RunList => runs::list(state, request).await,
        RouteId::RunGet => runs::get(state, request).await,
        RouteId::RunEvents => runs::events(state, request).await,
        RouteId::RunOutput => runs::output(state, request).await,
        RouteId::RunStart => run_start::post(state, request).await,
        RouteId::RunSigner => signer::post(state, request).await,
        RouteId::RunCancel => cancel::post(state, request).await,
        RouteId::SealKey => seal_key::get(state, request).await,
        RouteId::KeyList => keys::list(state, request).await,
        RouteId::KeyGet => keys::get(state, request).await,
        RouteId::KeyPut => keys::put(state, request).await,
        RouteId::KeyDelete => keys::delete(state, request).await,
        RouteId::WellKnownActions => procurauth::actions(state, request).await,
        RouteId::WellKnownResources => procurauth::resources(state, request).await,
        RouteId::Page => pages::shell(state, request).await,
        RouteId::Static => pages::file(state, request).await,
        RouteId::Livez => ops::livez(state, request).await,
        RouteId::Readyz => ops::readyz(state, request).await,
        RouteId::Metrics => ops::metrics(state, request).await,
    }
}
