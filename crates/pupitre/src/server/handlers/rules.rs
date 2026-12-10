// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rules (5.18): the data of the Rules page.

use http::StatusCode;
use pupitre_core::action::Action;
use pupitre_core::analysis::rules_page;

use super::{HandlerResult, Request};
use crate::access::{CachePolicy, Node};
use crate::server::ctx::authorize;
use crate::server::response::json_response;
use crate::server::state::State;

/// GET /api/rules: the rules with the files that have a problem of each rule. It needs `file.read`
/// on the volume node (5.1).
pub async fn get(state: &State, request: Request) -> HandlerResult {
    authorize(state, &request, Action::FileRead, Some(Node::Volume(state.volume_id.clone())), CachePolicy::MayUseKept)
        .await?;
    let snapshot = state.volume.current();
    let problems = snapshot.model.refused.iter().flat_map(|r| r.problems.iter());
    let body = rules_page(problems, &state.settings.analysis, &state.settings.layout);
    Ok(json_response(StatusCode::OK, &body))
}
