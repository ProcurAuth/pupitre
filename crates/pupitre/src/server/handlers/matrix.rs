// SPDX-License-Identifier: MIT OR Apache-2.0
//! The host variables (5.12).

use http::StatusCode;
use pupitre_core::json::Json;
use pupitre_core::plan::types::{Matrix, MatrixCell};

use super::plan::{check_selected, decide_pair, load_outline, pair_of_query, parse_host_list, query};
use super::{HandlerResult, Request};
use crate::server::error::ApiError;
use crate::server::response::json_response;
use crate::server::state::State;

fn cell_json(cell: &MatrixCell) -> Json {
    Json::object([
        ("value", cell.value.clone().unwrap_or(Json::Null)),
        ("layer", Json::str(cell.layer.name())),
        ("file", Json::str(cell.file.as_str())),
        ("line", Json::Int(i64::from(cell.line))),
        ("overrides", Json::Bool(cell.overrides)),
        ("play_wins", Json::Bool(cell.play_wins)),
    ])
}

/// The answer of 5.12.
fn matrix_json(matrix: &Matrix) -> Json {
    let sections = matrix
        .sections
        .iter()
        .map(|section| {
            let rows = section
                .rows
                .iter()
                .map(|row| {
                    let cells = row.cells.iter().map(|(host, cell)| (host.as_str().to_string(), cell_json(cell)));
                    Json::object([
                        ("name", Json::str(row.name.as_str())),
                        ("type", Json::str(row.var_type.name())),
                        ("description", row.description.as_deref().map_or(Json::Null, Json::str)),
                        ("hidden", Json::Bool(row.hidden)),
                        ("cells", Json::object(cells)),
                    ])
                })
                .collect();
            Json::object([
                ("kind", Json::str(section.kind.name())),
                ("label", Json::str(section.label.as_str())),
                ("path", Json::str(section.path.as_str())),
                ("rows", Json::Arr(rows)),
            ])
        })
        .collect();
    Json::object([
        ("hosts", Json::Arr(matrix.hosts.iter().map(|h| Json::str(h.as_str())).collect())),
        ("sections", Json::Arr(sections)),
    ])
}

/// GET /api/matrix: the host variables of the selected hosts.
pub async fn get(state: &State, request: Request) -> HandlerResult {
    // Step 6: the shape. `hosts` is necessary and has one host or more.
    let (inventory, playbook) = pair_of_query(&request)?;
    let hosts = parse_host_list(query(&request, "hosts").ok_or_else(ApiError::bad_request)?)?;
    // Steps 7 and 8.
    let snapshot = decide_pair(state, &request, &inventory, &playbook).await?;
    // Validation and limits, then the effect.
    check_selected(state, &snapshot, &inventory, &hosts)?;
    let outline = load_outline(state, &request, &snapshot, &inventory, &playbook).await?;
    let matrix = pupitre_core::plan::matrix(&outline, &snapshot.model, &snapshot.files, &inventory, &hosts);
    Ok(json_response(StatusCode::OK, &matrix_json(&matrix)))
}
