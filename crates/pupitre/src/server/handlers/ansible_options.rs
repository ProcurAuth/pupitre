// SPDX-License-Identifier: MIT OR Apache-2.0
//! The Ansible options (5.13).

use http::StatusCode;
use pupitre_core::folder::model::RelPath;
use pupitre_core::json::Json;
use pupitre_core::options::{ForcedInputs, OptionRow, catalog, effective};
use pupitre_core::plan::types::{Connection, Place};
use pupitre_runner::{PlanFailReason, PlanFailure};

use super::plan::{check_selected, decide_pair, failure_error, load_outline, pair_of_query, parse_host_list, query};
use super::{HandlerResult, Request};
use crate::server::response::json_response;
use crate::server::state::State;

/// The rows of the connection card (7.10).
pub const MAX_CONNECTION_ROWS: usize = 6;

/// The fixed text of `connection[].key` (5.13).
const KEY_TEXT: &str = "the key of the run";

fn place_json(place: Option<&Place>) -> Json {
    place.map_or(Json::Null, |p| {
        Json::object([("file", Json::str(p.file.as_str())), ("line", Json::Int(i64::from(p.line)))])
    })
}

fn option_json(row: &OptionRow) -> Json {
    let text_or_null = |t: Option<&str>| t.map_or(Json::Null, Json::str);
    Json::object([
        ("section", Json::str(row.def.section.as_str())),
        ("key", Json::str(row.def.key.as_str())),
        ("type", Json::str(row.def.type_name.as_str())),
        (
            "choices",
            row.def
                .choices
                .as_ref()
                .map_or(Json::Null, |c| Json::Arr(c.iter().map(|s| Json::str(s.as_str())).collect())),
        ),
        ("default", Json::str(row.def.default.as_str())),
        ("meaning", Json::str(row.def.meaning.as_str())),
        ("value", Json::str(row.value.as_str())),
        ("set", Json::Bool(row.set)),
        ("source", Json::str(row.source.name())),
        ("file", text_or_null(row.file.as_ref().map(RelPath::as_str))),
        ("line", row.line.map_or(Json::Null, |l| Json::Int(i64::from(l)))),
        ("forced", Json::Bool(row.forced)),
        ("why", text_or_null(row.why.as_deref())),
        ("permitted", Json::Bool(row.permitted)),
        ("in_effect", Json::Bool(row.in_effect)),
    ])
}

/// GET /api/options: the Ansible options of a pair.
pub async fn get(state: &State, request: Request) -> HandlerResult {
    // Step 6: the shape. `hosts` is optional.
    let (inventory, playbook) = pair_of_query(&request)?;
    let hosts = match query(&request, "hosts") {
        Some(text) => parse_host_list(text)?,
        None => Vec::new(),
    };
    // Steps 7 and 8.
    let snapshot = decide_pair(state, &request, &inventory, &playbook).await?;
    // Validation and limits, then the effect.
    check_selected(state, &snapshot, &inventory, &hosts)?;
    let outline = load_outline(state, &request, &snapshot, &inventory, &playbook).await?;
    // The version of ansible-core is the version of the outline. A version that the catalog does not
    // cover is the failure `unsupported_ansible` (10.5, 10.20).
    let Some(catalog) = catalog(&outline.ansible) else {
        let failure = PlanFailure { reason: PlanFailReason::UnsupportedAnsible, limit: None };
        return Err(failure_error(state, &request, &failure));
    };
    let forks = state.settings.runner_facts.as_ref().map_or(5, |r| r.forks);
    let cfg = RelPath::parse("ansible.cfg", 1).ok().and_then(|p| snapshot.files.get(&p));
    let rows = effective(catalog, cfg, &ForcedInputs { forks });
    // The connection card: the selected hosts that use SSH, in the order of the request.
    let targets = pupitre_core::plan::targets(&outline, &snapshot.model, &snapshot.files, &inventory, &[]);
    let connection: Vec<Json> = hosts
        .iter()
        .filter_map(|host| targets.hosts.iter().find(|t| t.host == *host))
        .filter(|t| t.connection == Connection::Ssh)
        .take(MAX_CONNECTION_ROWS)
        .map(|t| {
            Json::object([
                ("host", Json::str(t.host.as_str())),
                ("user", t.user.as_deref().map_or(Json::Null, Json::str)),
                ("user_source", place_json(t.user_source.as_ref())),
                ("key", Json::str(KEY_TEXT)),
            ])
        })
        .collect();
    let body = Json::object([
        ("options", Json::Arr(rows.iter().map(option_json).collect())),
        ("connection", Json::Arr(connection)),
    ]);
    Ok(json_response(StatusCode::OK, &body))
}
