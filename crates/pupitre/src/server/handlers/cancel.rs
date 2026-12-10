// SPDX-License-Identifier: MIT OR Apache-2.0
//! Stop a run (5.23, 4.29).

use http::StatusCode;
use pupitre_core::action::Action;
use pupitre_core::ids::RunId;
use pupitre_core::log_event::LogEvent;
use pupitre_core::run::{RunMode, RunRecord, RunStatus};
use pupitre_core::time::UtcMillis;
use pupitre_store::{RunStore, StoreError};

use super::runs::record_json;
use super::{HandlerResult, Request};
use crate::access::CachePolicy;
use crate::access::nodes::pair_node;
use crate::server::ctx::{authorize, store_error};
use crate::server::error::{ApiError, Code};
use crate::server::response::json_response;
use crate::server::state::State;

/// The reads of the run that one request makes when another write changes the status at the same
/// time (5.23).
const MAX_READS: usize = 3;

/// The use action of a run mode (3.9).
fn action_of(mode: RunMode) -> Action {
    match mode {
        RunMode::Check => Action::RunCheck,
        RunMode::Apply => Action::RunApply,
    }
}

/// POST /api/runs/{r}/cancel: stop a run.
///
/// The route asks the action of the run mode on the pair node of the run, with no kept answer (3.10,
/// 3.17). A run that does not exist gets the question of 3.14.
pub async fn post(state: &State, request: Request) -> HandlerResult {
    let id = request.params.get("r").and_then(|text| RunId::parse(text).ok());
    let mut reads = 0;
    let mut decided = false;
    loop {
        reads += 1;
        let record = match &id {
            Some(id) => match super::run_of_volume(state, id).await {
                Ok(record) => Some(record),
                Err(StoreError::NotFound) => None,
                Err(e) => return Err(store_error(state, &request, "get_run", &e)),
            },
            None => None,
        };
        let Some(record) = record else {
            authorize(state, &request, Action::RunCheck, None, CachePolicy::Fresh).await?;
            return Err(ApiError::not_found());
        };
        if !decided {
            let node = pair_node(&state.volume_id, record.inventory.as_str(), record.playbook.as_str());
            authorize(state, &request, action_of(record.mode), Some(node), CachePolicy::Fresh).await?;
            decided = true;
        }
        if record.status.is_final() {
            return Err(ApiError::new(Code::RunFinished));
        }
        match stop(state, &request, &record).await {
            Ok(()) => {}
            // Another write changed the run: read it again (5.23).
            Err(StopError::Changed) => {
                if reads >= MAX_READS {
                    return Err(ApiError::conflict(None));
                }
                continue;
            }
            Err(StopError::Finished) => return Err(ApiError::new(Code::RunFinished)),
            Err(StopError::Api(e)) => return Err(e),
        }
        let Some(id) = &id else { return Err(ApiError::not_found()) };
        let current = super::run_of_volume(state, id).await.map_err(|e| store_error(state, &request, "get_run", &e))?;
        let body = record_json(state, &request, &current).await?;
        return Ok(json_response(StatusCode::OK, &body));
    }
}

enum StopError {
    /// The status changed between the read and the write.
    Changed,
    /// The run is final now.
    Finished,
    Api(ApiError),
}

/// The effect of 4.29: a run `starting` with no node becomes `canceled` at once, and another live run
/// gets a Stop request.
async fn stop(state: &State, request: &Request, record: &RunRecord) -> Result<(), StopError> {
    if record.status == RunStatus::Starting && record.node.is_none() {
        let mut next = record.clone();
        next.status = RunStatus::Canceled;
        next.finished_at = Some(UtcMillis::now());
        match state.runs.update_run(RunStatus::Starting, &next, None).await {
            Ok(saved) => {
                log_cancel(state, request, record);
                log_finished(state, request, &saved);
                return Ok(());
            }
            Err(StoreError::Conflict { .. } | StoreError::BadTransition { .. }) => return Err(StopError::Changed),
            Err(e) => return Err(StopError::Api(store_error(state, request, "update_run", &e))),
        }
    }
    match state.runs.request_stop(&record.id).await {
        Ok(new_mark) => {
            if new_mark {
                log_cancel(state, request, record);
            }
            // The runner node reads the Stop request at its next step (4.29).
            state.wake.wake();
            Ok(())
        }
        Err(StoreError::Conflict { .. }) => Err(StopError::Finished),
        Err(e) => Err(StopError::Api(store_error(state, request, "request_stop", &e))),
    }
}

/// The end of a run that no runner node claimed (6.30, 6.31): the line `run.finished` has no `node`,
/// and the run counts in `pupitre_runs_total`. The runner node writes both for each other run.
fn log_finished(state: &State, request: &Request, saved: &RunRecord) {
    state.log.log(
        &LogEvent::RunFinished {
            run: saved.id,
            mode: saved.mode,
            node: None,
            hosts: u64::try_from(saved.hosts.len()).unwrap_or(u64::MAX),
            status: saved.status,
            reason: saved.reason,
            run_hash: saved.run_hash.clone(),
        },
        Some(&request.request_id),
    );
    state.metrics.run_status(saved.mode.name(), saved.status.name());
}

fn log_cancel(state: &State, request: &Request, record: &RunRecord) {
    state.log.log(&LogEvent::RunCancel { run: record.id }, Some(&request.request_id));
}
