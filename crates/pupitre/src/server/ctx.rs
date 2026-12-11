// SPDX-License-Identifier: MIT OR Apache-2.0
//! The helpers of a handler for the steps of 3.13: the decision of a use (steps 7 and 8), the
//! map of a store error to the error of 5.4, and the read of a JSON body (step 6). A handler
//! calls them in the order of 3.13, so a subject without the right never reaches the validation of a
//! file (3.13, 3.14).

use pupitre_core::action::Action;
use pupitre_core::error::FieldError;
use pupitre_core::json::{self, Json, ReadLimits};
use pupitre_store::StoreError;

use super::error::{ApiError, Code};
use super::handlers::Request;
use super::state::State;
use crate::access::{Access, AccessEvent, AnyAccess, CachePolicy, Granted, MatchMode, Node, Question, Refusal};
use pupitre_core::log_event::LogEvent;

/// The map of a refusal of the access layer to the error of 5.4 (3.21). The member `action` of
/// `forbidden` is the use action of the route. The access layer cannot change it. Thus a `403`
/// does not show if a node exists.
pub fn refusal_error_for(refusal: &Refusal, use_action: &str) -> ApiError {
    match refusal {
        Refusal::Forbidden { .. } => ApiError::forbidden(use_action),
        other => super::handlers::procurauth::refusal_error(other),
    }
}

/// A defect: the log has the detail, the answer has none (5.4).
pub fn internal(state: &State, request: &Request, detail: &str) -> ApiError {
    state.log.log(
        &LogEvent::ServerInternalError { route: request.route.to_string(), detail: detail.to_string() },
        Some(&request.request_id),
    );
    ApiError::new(Code::InternalError)
}

/// A list of one error with an empty path (5.4).
fn one_error(message: &str) -> Vec<FieldError> {
    vec![FieldError::new("", message)]
}

/// The map of a store error to the error of 5.4. A failure of the store is counted. A defect is
/// logged with its detail, and the answer has no detail. `method` is the name of the store method.
pub fn store_error(state: &State, request: &Request, method: &'static str, error: &StoreError) -> ApiError {
    use pupitre_core::edit::EditError;
    match error {
        StoreError::NotFound => ApiError::not_found(),
        StoreError::ReadOnly => ApiError::new(Code::ReadOnlyStore),
        StoreError::Conflict { current } => ApiError::conflict(current.as_ref()),
        StoreError::AlreadyExists => ApiError::new(Code::AlreadyExists),
        StoreError::LimitExceeded { limit, .. } => ApiError::limit_exceeded(limit),
        StoreError::StoreOverLimit => {
            ApiError::store_over_limit(state.volume.over_limit().unwrap_or("storage.sqlite.max_bytes"))
        }
        StoreError::InvalidFile(reason) => ApiError::with_errors(Code::InvalidFile, &one_error(reason)),
        StoreError::Edit(EditError::Conflict { current_value, current_etag }) => {
            let mut e = ApiError::new(Code::Conflict);
            if let Some(etag) = current_etag {
                e = e.with("etag", Json::str(etag.to_hex()));
            }
            match current_value {
                Some(v) => e.with("value", v.clone()),
                None => e.with("value", Json::Null),
            }
        }
        StoreError::Edit(EditError::AlreadyExists) => ApiError::new(Code::AlreadyExists),
        StoreError::Edit(EditError::Unsupported { reason }) => {
            ApiError::new(Code::EditUnsupported).with("reason", Json::str(reason.clone()))
        }
        StoreError::Edit(EditError::Invalid(reason)) => ApiError::with_errors(Code::InvalidFile, &one_error(reason)),
        StoreError::Unavailable(cause) => {
            state.metrics.store_error(method);
            state.log.log(
                &LogEvent::StoreUnavailable { method: method.to_string(), detail: cause.clone() },
                Some(&request.request_id),
            );
            ApiError::new(Code::StoreUnavailable)
        }
        other => {
            state.metrics.store_error(method);
            internal(state, request, &format!("store {method}: {other}"))
        }
    }
}

/// Read the body as one JSON value with the strict reader of 2.10 (3.13, step 6). The body has at
/// most `server.max_request_bytes` bytes. A body that the reader refuses gives `400`.
pub fn body_json(state: &State, request: &Request) -> Result<Json, ApiError> {
    let max = usize::try_from(state.settings.max_request_bytes).unwrap_or(usize::MAX);
    json::parse(&request.body, ReadLimits::bytes(max)).map_err(|_| ApiError::bad_request())
}

/// The decision of the use (3.13, steps 7 and 8) for one node. `node` is `None` when the request
/// names an item that the volume or the store does not hold. The question of 3.14 then asks the
/// use action on the service, and the answer is `404 not_found` after a `true` answer. A node
/// that exists gets the question of the use. A read route can use a kept answer. A write route and
/// a run route never use one (3.17).
pub async fn authorize(
    state: &State,
    request: &Request,
    action: Action,
    node: Option<Node>,
    policy: CachePolicy,
) -> Result<Granted, ApiError> {
    let span = request.trace.as_ref().map(|t| t.child("access.decide").attr("action", action.name()));
    let result = match node {
        None => Err(state.access.decide_unknown(&request.subject, action).await),
        Some(node) => {
            let question = Question { action, node, match_mode: MatchMode::Node };
            state.access.decide(&request.subject, &question, policy).await
        }
    };
    if let Some(span) = span {
        span.end(matches!(result, Err(Refusal::PdpUnavailable)));
    }
    result.map_err(|refusal| refusal_error_for(&refusal, action.name()))
}

/// One question for each node of a request, in the order of the nodes. Each answer MUST be `true`
/// (3.10). The ceilings are those of the first node.
pub async fn authorize_nodes(
    state: &State,
    request: &Request,
    action: Action,
    nodes: Vec<Node>,
    policy: CachePolicy,
) -> Result<Granted, ApiError> {
    let mut granted = Granted::default();
    for (i, node) in nodes.into_iter().enumerate() {
        let g = authorize(state, request, action, Some(node), policy).await?;
        if i == 0 {
            granted = g;
        }
    }
    Ok(granted)
}

/// The question `access` of a route with no action (3.20).
pub async fn authorize_access(state: &State, request: &Request) -> Result<(), ApiError> {
    let span = request.trace.as_ref().map(|t| t.child("access.decide").attr("action", crate::access::ACCESS_ACTION));
    let result = state.access.decide_access(&request.subject).await;
    if let Some(span) = span {
        span.end(matches!(result, Err(Refusal::PdpUnavailable)));
    }
    result.map_err(|refusal| refusal_error_for(&refusal, crate::access::ACCESS_ACTION))
}

/// Write the events for the notes that the stores kept (2.12, 2.22, 2.25, 6.30): `store.mac_invalid` with
/// the result `columns` for a run whose columns are not its record, in the profile `postgres`,
/// `relay.mac_refused` and `lease.seal_key_refused` for a row with a wrong MAC, and in the profile `volume`
/// `volume.cleanup_cut` for the folder where the removal of leftover temporary files stopped at the open. This is the
/// one place that takes these notes: the server calls it after each request, next to [`drain_access_events`], at
/// each poll and at the start, so each note gives one line and the notes of the runner node reach the log with no
/// request.
pub fn drain_store_notes(state: &State, request_id: Option<&str>) {
    use pupitre_store::postgres::RejectedRow;
    use pupitre_store::store::{AnyFileStore, AnyRunStore};
    if let AnyFileStore::Volume(store) = state.files.as_ref()
        && let Some(path) = store.take_cleanup_cut()
    {
        state.log.log(&LogEvent::VolumeCleanupCut { volume: state.volume_id.clone(), path }, request_id);
    }
    let skipped = match state.runs.as_ref() {
        AnyRunStore::Sqlite(store) => store.take_skipped_runs(),
        AnyRunStore::Postgres(store) => {
            for row in store.take_rejected_rows() {
                let event = match row {
                    RejectedRow::SignRequest { run, n } => LogEvent::RelayMacRefused { run, n },
                    // The store gives the notes of all its rows with one call. The generation is not known here.
                    RejectedRow::LeaseSealKey { generation } => LogEvent::LeaseSealKeyRefused { generation },
                };
                state.log.log(&event, request_id);
            }
            store.take_skipped_runs()
        }
    };
    for run in skipped {
        state.log.log(&LogEvent::StoreMacInvalid { run: run.to_string(), result: "columns".to_string() }, request_id);
    }
}

/// Write the events that the access layer kept (6.30) and give the counters of its questions. The
/// server calls it after each request. The mode `open` has no event.
pub fn drain_access_events(state: &State, request_id: Option<&str>) {
    let AnyAccess::Authzen(access) = &state.access else { return };
    for event in access.take_events() {
        let line = match event {
            AccessEvent::Decision { subject, action, resource, match_mode, decision, cached } => {
                LogEvent::AccessDecision {
                    subject,
                    action,
                    resource,
                    match_: match_mode.to_string(),
                    decision: if decision { "allow" } else { "deny" }.to_string(),
                    cached,
                }
            }
            AccessEvent::PdpFailed { action, resource, error } => LogEvent::AccessPdpFailed { action, resource, error },
            AccessEvent::PdpInvalidAnswer { action, resource, error } => {
                LogEvent::AccessPdpInvalidAnswer { action, resource, error }
            }
            AccessEvent::CeilingUnenforceable { action, resource, error } => {
                LogEvent::AccessCeilingUnenforceable { action, resource, error }
            }
        };
        state.log.log(&line, request_id);
    }
}
