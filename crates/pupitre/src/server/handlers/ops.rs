// SPDX-License-Identifier: MIT OR Apache-2.0
//! The ops listener (5.27): `/livez`, `/readyz` and `/metrics`. The routes have no token and no
//! question. The edge never reaches this listener (7.2).

use std::time::Duration;

use http::StatusCode;
use http::header::{CACHE_CONTROL, CONTENT_TYPE, HeaderValue};
use pupitre_core::run::RunStatus;
use pupitre_store::RunStore;
use pupitre_store::types::RunFilter;

use super::pair::MAX_LIVE_RUNS;
use super::{HandlerResult, Request};
use crate::server::ctx::drain_store_notes;
use crate::server::metrics::Gauges;
use crate::server::response::bytes_response;
use crate::server::state::State;

/// The time that the count of the live runs waits for the store. A scrape that waits longer shows no live run.
const LIVE_RUNS_TIMEOUT: Duration = Duration::from_secs(2);

/// The count of the runs with the status `starting` or `running` (6.31). It makes one read for each status, with the
/// bound of the route of a pair (4.5), and it waits 2 s at most for both reads. The count is at most twice the bound.
/// It gives `None` when a read fails or runs out of time.
async fn count_live_runs(state: &State) -> Option<u64> {
    let reads = async {
        let mut live = 0u64;
        for status in [RunStatus::Starting, RunStatus::Running] {
            let filter = RunFilter { status: Some(status), limit: MAX_LIVE_RUNS, ..RunFilter::default() };
            live += state.runs.list_runs(&filter).await.ok()?.len() as u64;
        }
        Some(live)
    };
    tokio::time::timeout(LIVE_RUNS_TIMEOUT, reads).await.ok().flatten()
}

fn text(status: StatusCode, content_type: &'static str, body: String) -> HandlerResult {
    let mut response = bytes_response(status, content_type, bytes::Bytes::from(body));
    response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    Ok(response)
}

/// GET /livez: the process serves.
pub async fn livez(_state: &State, _request: Request) -> HandlerResult {
    text(StatusCode::OK, "text/plain; charset=utf-8", "ok".to_string())
}

/// The first check of 5.27 that fails, or `None`. The order is `store`, `volume`, `runner_lease`.
/// The check `volume` applies to both profiles. A PDP outage never changes the answer.
pub fn failing_check(state: &State) -> Option<&'static str> {
    if !state.store_ok() {
        return Some("store");
    }
    if !state.volume.is_ready() {
        return Some("volume");
    }
    if state.settings.runner_facts.as_ref().is_some_and(|r| r.execute) && !state.runner_started() {
        return Some("runner_lease");
    }
    None
}

/// GET /readyz: `200 ok`, or `503` with the name of the first check that fails.
pub async fn readyz(state: &State, _request: Request) -> HandlerResult {
    match failing_check(state) {
        None => text(StatusCode::OK, "text/plain; charset=utf-8", "ok".to_string()),
        Some(name) => text(StatusCode::SERVICE_UNAVAILABLE, "text/plain; charset=utf-8", name.to_string()),
    }
}

/// GET /metrics: the metrics of 6.31 in the Prometheus text format 0.0.4.
pub async fn metrics(state: &State, _request: Request) -> HandlerResult {
    let mut gauges = Gauges { spans_dropped: state.telemetry.dropped(), ..Gauges::default() };
    if let crate::access::AnyAccess::Authzen(access) = &state.access {
        let c = access.counters();
        gauges.pdp = [c.allow, c.deny, c.error, c.cache_hits];
    }
    gauges.volume_refused_files = u64::try_from(state.volume.current().model.refused.len()).unwrap_or(u64::MAX);
    if state.settings.runner_enabled() {
        if let Some(live) = count_live_runs(state).await {
            gauges.runs_live = live;
        }
        drain_store_notes(state, None);
    }
    text(StatusCode::OK, "text/plain; version=0.0.4; charset=utf-8", state.metrics.render(&gauges))
}
