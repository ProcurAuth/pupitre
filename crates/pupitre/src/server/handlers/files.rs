// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read, write, edit and create files (5.14 to 5.17).
//!
//! Each handler follows the order of 3.13 from step 6: the shape of the request, the node of the
//! path, the decision, the validation, the effect. The decision comes before any read of a file, so
//! an unknown path and a forbidden path give the same answer (3.14).

use http::StatusCode;
use http::header::ETAG;
use pupitre_core::action::Action;
use pupitre_core::edit::{EditRequest, EditTarget, PathStep, target_line};
use pupitre_core::error::FieldError;
use pupitre_core::etag::Etag;
use pupitre_core::folder::model::{GroupName, HostName, InventoryName, RelPath};
use pupitre_core::json::{Json, Members};
use pupitre_core::log_event::{LogEvent, WriteKind};
use pupitre_core::problem::Problem;
use pupitre_store::types::{EditResult, NewFileBytes, Precondition};
use pupitre_store::{FileStore, StoreError};

use super::{HandlerResult, Request};
use crate::access::nodes::{file_node, files_nodes, view_nodes};
use crate::access::{Access, CachePolicy, MatchMode, Node, Question};
use crate::server::ctx::{authorize, authorize_nodes, body_json, internal, refusal_error_for, store_error};
use crate::server::error::{ApiError, Code};
use crate::server::headers::{PutPrecondition, etag_value, no_precondition, put_precondition};
use crate::server::response::json_response;
use crate::server::state::State;
use crate::server::vars_view::vars_view;

/// The fixed cap of the files of one create request (5.17, 7.10).
pub const MAX_CREATE_FILES: usize = 256;

fn int(n: usize) -> Json {
    Json::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

fn query<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request.query.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

/// The path of the request (5.3). A path that breaks 2.1 gives `400 bad_request`. The depth limit
/// is a later check: a write above it gives `422 limit_exceeded`.
fn path_param(request: &Request) -> Result<RelPath, ApiError> {
    let text = query(request, "path").ok_or_else(ApiError::bad_request)?;
    RelPath::parse(text, usize::MAX).map_err(|_| ApiError::bad_request())
}

fn is_excluded(state: &State, path: &RelPath) -> bool {
    state.volume.layout().excluded_dirs.iter().any(|d| path.is_under(d))
}

fn too_deep(state: &State, path: &RelPath) -> bool {
    path.depth() as u64 > u64::from(state.settings.folder_limits.max_file_depth)
}

/// One problem in the form of 9.12.
pub fn problem_json(p: &Problem) -> Json {
    Json::object([
        ("file", Json::str(p.file.clone())),
        ("line", Json::Int(i64::from(p.line))),
        ("rule", Json::str(p.rule.clone())),
        ("title", Json::str(p.title.clone())),
        ("change", Json::str(p.change.clone())),
    ])
}

/// The state of a file in the model: whether it is refused and its problems (2.7).
fn refusal_of(state: &State, path: &RelPath) -> (bool, Vec<Json>) {
    let snapshot = state.volume.current();
    match snapshot.model.refused.iter().find(|r| r.path == path.as_str()) {
        Some(r) => (true, r.problems.iter().map(problem_json).collect()),
        None => (false, Vec::new()),
    }
}

/// Bring the model up to date after a write, so that the answer has the verdict of the new text.
async fn refresh(state: &State) {
    if let Err(e) = state.volume.refresh(&state.files, &state.log).await {
        state.log.log(&LogEvent::StoreUnavailable { method: "refresh".to_string(), detail: e.to_string() }, None);
    }
}

/// Step 8 of a route that writes a file, with `storage.read_only = true` (3.13, the rule of the read-only store).
/// The action `file.write` does not exist, so the route never asks it. In the mode `open` it asks no question. In the
/// mode `authzen` it asks `file.read` on each node, with no kept answer. A refusal has the member `action` of the
/// route, `file.write`, byte for byte. When each answer is `true`, the answer is `403 read_only_store`. The result
/// is always an error: the validation and the effect never run.
async fn refuse_read_only(state: &State, request: &Request, nodes: Vec<Node>) -> ApiError {
    if state.settings.is_open() {
        return ApiError::new(Code::ReadOnlyStore);
    }
    for node in nodes {
        let span = request.trace.as_ref().map(|t| t.child("access.decide").attr("action", Action::FileRead.name()));
        let question = Question { action: Action::FileRead, node, match_mode: MatchMode::Node };
        let result = state.access.decide(&request.subject, &question, CachePolicy::Fresh).await;
        if let Some(span) = span {
            span.end(matches!(result, Err(crate::access::Refusal::PdpUnavailable)));
        }
        if let Err(refusal) = result {
            return refusal_error_for(&refusal, Action::FileWrite.name());
        }
    }
    ApiError::new(Code::ReadOnlyStore)
}

/// The decision of a route that names one path (3.13 steps 7 and 8). A read of a path under an
/// inventory that the volume does not hold follows 3.14 rule 1. A write asks on the node of its
/// path, because it can create the inventory.
async fn decide_path(state: &State, request: &Request, action: Action, path: &RelPath) -> Result<(), ApiError> {
    let node = file_node(&state.volume_id, &state.volume.layout().inventories_dir, path);
    let known = match &node {
        Node::Inventory { inventory, .. } => {
            action == Action::FileWrite
                || state.volume.current().model.inventories.iter().any(|i| i.name.as_str() == inventory)
        }
        _ => true,
    };
    if action == Action::FileWrite && state.settings.read_only {
        return Err(refuse_read_only(state, request, vec![node]).await);
    }
    let policy = if action == Action::FileWrite { CachePolicy::Fresh } else { CachePolicy::MayUseKept };
    authorize(state, request, action, known.then_some(node), policy).await.map(|_| ())
}

fn parse_etag_member(value: &Json) -> Result<Etag, ApiError> {
    value.as_str().and_then(|s| Etag::parse_hex(s).ok()).ok_or_else(ApiError::bad_request)
}

/// GET /api/files: read one file (5.14).
pub async fn get(state: &State, request: Request) -> HandlerResult {
    // Step 6: the shape.
    let path = path_param(&request)?;
    let given = ["inventory", "playbook", "host"].map(|n| query(&request, n));
    let view = match given {
        [None, None, None] => None,
        [Some(i), Some(p), Some(h)] => Some((
            InventoryName::parse(i).map_err(|_| ApiError::bad_request())?,
            RelPath::parse(p, usize::MAX).map_err(|_| ApiError::bad_request())?,
            HostName::parse(h).map_err(|_| ApiError::bad_request())?,
        )),
        _ => return Err(ApiError::bad_request()),
    };
    // Steps 7 and 8.
    decide_path(state, &request, Action::FileRead, &path).await?;
    if let Some((inventory, playbook, _)) = &view {
        let model = state.volume.current();
        let known = model.model.inventories.iter().any(|i| i.name == *inventory)
            && model.model.playbooks.iter().any(|p| p.path == *playbook);
        if known {
            for node in view_nodes(&state.volume_id, inventory.as_str()) {
                authorize(state, &request, Action::FileRead, Some(node), CachePolicy::MayUseKept).await?;
            }
        } else {
            authorize(state, &request, Action::FileRead, None, CachePolicy::Fresh).await?;
        }
    }
    // Step 10: the lookup.
    if is_excluded(state, &path) {
        return Err(ApiError::not_found());
    }
    let stored = match state.files.get(&path).await {
        Ok(f) => f,
        Err(e) => return Err(store_error(state, &request, "get", &e)),
    };
    let text = String::from_utf8_lossy(&stored.bytes).into_owned();
    let class = pupitre_core::folder::classify(&path, &stored.bytes, state.volume.layout());
    let (refused, problems) = refusal_of(state, &path);
    let mut pairs = vec![
        ("path", Json::str(path.as_str())),
        ("class", Json::str(class.name())),
        ("text", Json::Str(text)),
        ("etag", Json::str(stored.etag.to_hex())),
        ("refused", Json::Bool(refused)),
        ("problems", Json::Arr(problems)),
    ];
    if let Some((inventory, _, host)) = &view {
        let model = state.volume.current();
        // The host is searched in the named inventory only: a host of another inventory, that the subject may
        // not see, gives the same `404` as an unknown host (3.14).
        let found =
            model.model.inventories.iter().any(|i| i.name == *inventory && i.hosts.iter().any(|h| h.name == *host));
        if !found {
            return Err(ApiError::not_found());
        }
        if let Some(v) = vars_view(&model.model, inventory, host, &path) {
            pairs.push(("vars_view", v));
        }
    }
    let mut response = json_response(StatusCode::OK, &Json::object(pairs));
    response.headers_mut().insert(ETAG, etag_value(&stored.etag));
    Ok(response)
}

/// The text of a body `{"text": "<text>"}` (5.15).
fn text_member(body: &Json) -> Result<String, ApiError> {
    let mut members = Members::of(body).map_err(|_| ApiError::bad_request())?;
    let text = members.take("text").ok_or_else(ApiError::bad_request)?;
    if !members.finish().is_empty() {
        return Err(ApiError::bad_request());
    }
    text.as_str().map(str::to_string).ok_or_else(ApiError::bad_request)
}

/// PUT /api/files: write the whole text of one file (5.15).
pub async fn put(state: &State, request: Request) -> HandlerResult {
    // Step 6: the shape, with the precondition header of 5.5.
    let path = path_param(&request)?;
    let precondition = put_precondition(&request.headers)?;
    let body = body_json(state, &request)?;
    let text = text_member(&body)?;
    // Steps 7 and 8.
    decide_path(state, &request, Action::FileWrite, &path).await?;
    // Step 10.
    if is_excluded(state, &path) {
        return Err(ApiError::not_found());
    }
    if too_deep(state, &path) {
        return Err(ApiError::limit_exceeded("limits.max_file_depth"));
    }
    if text.len() as u64 > state.settings.limits.max_file_bytes {
        return Err(ApiError::limit_exceeded("limits.max_file_bytes"));
    }
    if state.volume.over_limit().is_some() {
        return Err(ApiError::store_over_limit(state.volume.over_limit().unwrap_or("limits.max_volume_files")));
    }
    let store_precondition = match &precondition {
        PutPrecondition::Create => Precondition::Create,
        PutPrecondition::Match(e) => Precondition::Etag(*e),
    };
    // Step 11.
    let span = request.trace.as_ref().map(|t| t.child("store.put"));
    let result = state.files.put(&path, text.as_bytes(), &store_precondition).await;
    if let Some(span) = span {
        span.end(result.is_err());
    }
    let written = match result {
        Ok(w) => w,
        // An `If-Match` for a file that does not exist gives `404` (5.5).
        Err(StoreError::Conflict { current: None }) if matches!(precondition, PutPrecondition::Match(_)) => {
            return Err(ApiError::not_found());
        }
        Err(e) => return Err(store_error(state, &request, "put", &e)),
    };
    let created = matches!(precondition, PutPrecondition::Create);
    state.log.log(
        &LogEvent::FileWritten {
            volume: state.volume_id.clone(),
            path: path.as_str().to_string(),
            kind: if created { WriteKind::Create } else { WriteKind::Save },
            version: written.version,
            etag_before: match &precondition {
                PutPrecondition::Match(e) => Some(*e),
                PutPrecondition::Create => None,
            },
            etag_after: written.etag,
        },
        Some(&request.request_id),
    );
    refresh(state).await;
    let (refused, problems) = refusal_of(state, &path);
    let body = Json::object([
        ("etag", Json::str(written.etag.to_hex())),
        ("refused", Json::Bool(refused)),
        ("problems", Json::Arr(problems)),
    ]);
    Ok(json_response(if created { StatusCode::CREATED } else { StatusCode::OK }, &body))
}

fn name_member(members: &mut Members, name: &str) -> Result<String, ApiError> {
    members.take(name).and_then(|v| v.as_str().map(str::to_string)).ok_or_else(ApiError::bad_request)
}

fn closed(members: Members) -> Result<(), ApiError> {
    if members.finish().is_empty() { Ok(()) } else { Err(ApiError::bad_request()) }
}

/// The target of a body of PATCH: exactly one closed form (5.16).
fn parse_target(value: &Json) -> Result<EditTarget, ApiError> {
    let obj = value.as_object().ok_or_else(ApiError::bad_request)?;
    if obj.len() != 1 {
        return Err(ApiError::bad_request());
    }
    let (form, inner) = obj.iter().next().ok_or_else(ApiError::bad_request)?;
    match form.as_str() {
        "yaml" => {
            let steps = inner.as_array().ok_or_else(ApiError::bad_request)?;
            if steps.is_empty() {
                return Err(ApiError::bad_request());
            }
            let mut path = Vec::with_capacity(steps.len());
            for step in steps {
                match step {
                    Json::Str(s) => path.push(PathStep::Key(s.clone())),
                    Json::Int(n) => {
                        path.push(PathStep::Index(u32::try_from(*n).map_err(|_| ApiError::bad_request())?));
                    }
                    _ => return Err(ApiError::bad_request()),
                }
            }
            Ok(EditTarget::YamlPath(path))
        }
        "ini_host" => {
            let mut m = Members::of(inner).map_err(|_| ApiError::bad_request())?;
            let host = HostName::parse(&name_member(&mut m, "host")?).map_err(|_| ApiError::bad_request())?;
            let name = name_member(&mut m, "key")?;
            closed(m)?;
            Ok(EditTarget::IniHostVar { host, name })
        }
        "ini_group" => {
            let mut m = Members::of(inner).map_err(|_| ApiError::bad_request())?;
            let group = GroupName::parse(&name_member(&mut m, "group")?).map_err(|_| ApiError::bad_request())?;
            let name = name_member(&mut m, "key")?;
            closed(m)?;
            Ok(EditTarget::IniGroupVar { group, name })
        }
        "cfg" => {
            let mut m = Members::of(inner).map_err(|_| ApiError::bad_request())?;
            let section = name_member(&mut m, "section")?;
            let key = name_member(&mut m, "key")?;
            closed(m)?;
            Ok(EditTarget::CfgKey { section, key })
        }
        "host" => {
            let mut m = Members::of(inner).map_err(|_| ApiError::bad_request())?;
            let group = GroupName::parse(&name_member(&mut m, "group")?).map_err(|_| ApiError::bad_request())?;
            let host = HostName::parse(&name_member(&mut m, "name")?).map_err(|_| ApiError::bad_request())?;
            closed(m)?;
            Ok(EditTarget::NewHost { group, host })
        }
        _ => Err(ApiError::bad_request()),
    }
}

/// The text of a target for the line `file.edit` (6.30): the target of 5.16 as compact JSON. The
/// members have the byte order of their names (the map of `Json` keeps it). It never holds a value.
fn target_text(target: &EditTarget) -> String {
    let named = |form: &str, members: [(&str, &str); 2]| {
        Json::object([(form, Json::object(members.map(|(name, value)| (name, Json::str(value)))))])
    };
    let json = match target {
        EditTarget::YamlPath(path) => Json::object([(
            "yaml",
            Json::Arr(
                path.iter()
                    .map(|s| match s {
                        PathStep::Key(k) => Json::str(k.clone()),
                        PathStep::Index(i) => Json::Int(i64::from(*i)),
                    })
                    .collect(),
            ),
        )]),
        EditTarget::IniHostVar { host, name } => named("ini_host", [("host", host.as_str()), ("key", name)]),
        EditTarget::IniGroupVar { group, name } => named("ini_group", [("group", group.as_str()), ("key", name)]),
        EditTarget::CfgKey { section, key } => named("cfg", [("section", section), ("key", key)]),
        EditTarget::NewHost { group, host } => named("host", [("group", group.as_str()), ("name", host.as_str())]),
    };
    String::from_utf8_lossy(&pupitre_core::json::to_compact(&json)).into_owned()
}

/// PATCH /api/files: change one value of a file (5.16).
pub async fn patch(state: &State, request: Request) -> HandlerResult {
    // Step 6: the shape. This route takes no precondition header (5.5).
    let path = path_param(&request)?;
    no_precondition(&request.headers)?;
    let body = body_json(state, &request)?;
    let mut members = Members::of(&body).map_err(|_| ApiError::bad_request())?;
    let target = parse_target(&members.take("target").ok_or_else(ApiError::bad_request)?)?;
    let value = members.take("value");
    let expected = members.take("expected");
    let if_match = members.take("if_match").map(|v| parse_etag_member(&v)).transpose()?;
    if !members.finish().is_empty() {
        return Err(ApiError::bad_request());
    }
    let new = match (&target, value) {
        (EditTarget::NewHost { .. }, None) if expected.is_none() => Json::Null,
        (EditTarget::NewHost { .. }, _) => return Err(ApiError::bad_request()),
        (_, Some(v)) => v,
        (_, None) => return Err(ApiError::bad_request()),
    };
    // Steps 7 and 8.
    decide_path(state, &request, Action::FileWrite, &path).await?;
    // Step 10.
    if is_excluded(state, &path) {
        return Err(ApiError::not_found());
    }
    // An absent file is not an error here: the edit makes it (2.13, the row of the absent file).
    let before = match state.files.get(&path).await {
        Ok(f) => Some(f),
        Err(StoreError::NotFound) => None,
        Err(e) => return Err(store_error(state, &request, "get", &e)),
    };
    let edit = EditRequest { target: target.clone(), new, expected, etag: if_match };
    // Step 11.
    let span = request.trace.as_ref().map(|t| t.child("store.edit"));
    let result = state.files.edit(&path, &edit).await;
    if let Some(span) = span {
        span.end(result.is_err());
    }
    let limits = state.settings.folder_limits;
    let (etag, line, unchanged) = match result {
        Ok(EditResult::Unchanged { etag }) => {
            let line = target_line(&target, before.as_ref().map_or(&[][..], |b| b.bytes.as_slice()), &limits);
            (etag, line, true)
        }
        Ok(EditResult::Written { written, .. }) => {
            state.log.log(
                &LogEvent::FileEdit {
                    volume: state.volume_id.clone(),
                    path: path.as_str().to_string(),
                    target: target_text(&target),
                    version: written.version,
                    etag_before: before.as_ref().map(|b| b.etag),
                    etag_after: written.etag,
                },
                Some(&request.request_id),
            );
            let after = match state.files.get(&path).await {
                Ok(f) => f,
                Err(e) => return Err(store_error(state, &request, "get", &e)),
            };
            refresh(state).await;
            (written.etag, target_line(&target, &after.bytes, &limits), false)
        }
        Err(e) => return Err(store_error(state, &request, "edit", &e)),
    };
    let Some(line) = line else {
        return Err(internal(state, &request, "the reader gave no line for the target of an edit"));
    };
    let body = Json::object([
        ("etag", Json::str(etag.to_hex())),
        ("line", Json::Int(i64::from(line))),
        ("unchanged", Json::Bool(unchanged)),
    ]);
    Ok(json_response(StatusCode::OK, &body))
}

/// One file of a create request, as the shape check reads it.
struct NewFileRequest {
    index: usize,
    path: Result<RelPath, String>,
    text: String,
}

fn parse_create_body(state: &State, body: &Json) -> Result<Vec<NewFileRequest>, ApiError> {
    let mut members = Members::of(body).map_err(|_| ApiError::bad_request())?;
    let files = members.take("files").ok_or_else(ApiError::bad_request)?;
    if !members.finish().is_empty() {
        return Err(ApiError::bad_request());
    }
    let items = files.as_array().ok_or_else(ApiError::bad_request)?;
    if items.is_empty() {
        return Err(ApiError::bad_request());
    }
    // The server counts the files before it reads a path (5.17).
    if items.len() > MAX_CREATE_FILES {
        return Err(ApiError::limit_exceeded("files in one create request"));
    }
    let mut out = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let mut m = Members::of(item).map_err(|_| ApiError::bad_request())?;
        let path_text = name_member(&mut m, "path")?;
        let text = name_member(&mut m, "text")?;
        closed(m)?;
        let _ = state;
        let path = RelPath::parse(&path_text, usize::MAX).map_err(|e| e.to_string());
        out.push(NewFileRequest { index, path, text });
    }
    Ok(out)
}

/// POST /api/files: create files, all or none (5.17).
pub async fn create(state: &State, request: Request) -> HandlerResult {
    // Step 6.
    let body = body_json(state, &request)?;
    let files = parse_create_body(state, &body)?;
    // Steps 7 and 8: one question for each node (3.10). A path that breaks 2.1 asks the volume
    // node, and the validation refuses it later.
    let mut nodes = files_nodes(
        &state.volume_id,
        &state.volume.layout().inventories_dir,
        files.iter().filter_map(|f| f.path.as_ref().ok()),
    );
    if files.iter().any(|f| f.path.is_err()) {
        nodes.push(Node::Volume(state.volume_id.clone()));
        nodes.sort();
        nodes.dedup();
    }
    if state.settings.read_only {
        return Err(refuse_read_only(state, &request, nodes).await);
    }
    authorize_nodes(state, &request, Action::FileWrite, nodes, CachePolicy::Fresh).await?;
    // Step 10.
    let mut errors: Vec<FieldError> = Vec::new();
    let mut seen: Vec<&RelPath> = Vec::new();
    for f in &files {
        match &f.path {
            Err(reason) => errors.push(FieldError::new(format!("files[{}].path", f.index), reason.clone())),
            Ok(path) => {
                if is_excluded(state, path) {
                    return Err(ApiError::not_found());
                }
                if too_deep(state, path) {
                    return Err(ApiError::limit_exceeded("limits.max_file_depth"));
                }
                if seen.contains(&path) {
                    errors.push(FieldError::new(
                        format!("files[{}].path", f.index),
                        format!("the path {} comes two times in the request", path.as_str()),
                    ));
                }
                seen.push(path);
            }
        }
    }
    if !errors.is_empty() {
        return Err(ApiError::with_errors(Code::InvalidFile, &errors));
    }
    let new_files: Vec<NewFileBytes> = files
        .iter()
        .filter_map(|f| {
            f.path.as_ref().ok().map(|p| NewFileBytes { path: p.clone(), bytes: f.text.clone().into_bytes() })
        })
        .collect();
    if state.volume.over_limit().is_some() {
        return Err(ApiError::store_over_limit(state.volume.over_limit().unwrap_or("limits.max_volume_files")));
    }
    // Step 11.
    let span = request.trace.as_ref().map(|t| t.child("store.create_files"));
    let result = state.files.create_files(&new_files).await;
    if let Some(span) = span {
        span.end(result.is_err());
    }
    let written = result.map_err(|e| store_error(state, &request, "create_files", &e))?;
    for w in &written {
        state.log.log(
            &LogEvent::FileWritten {
                volume: state.volume_id.clone(),
                path: w.path.as_str().to_string(),
                kind: WriteKind::Create,
                version: w.version,
                etag_before: None,
                etag_after: w.etag,
            },
            Some(&request.request_id),
        );
    }
    refresh(state).await;
    let created: Vec<Json> = written
        .iter()
        .map(|w| {
            let (refused, _) = refusal_of(state, &w.path);
            Json::object([
                ("path", Json::str(w.path.as_str())),
                ("etag", Json::str(w.etag.to_hex())),
                ("refused", Json::Bool(refused)),
            ])
        })
        .collect();
    let _ = (int(0), refusal_error_for);
    Ok(json_response(StatusCode::CREATED, &Json::object([("created", Json::Arr(created))])))
}
