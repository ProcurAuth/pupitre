// SPDX-License-Identifier: MIT OR Apache-2.0
//! The ProcurAuth routes (3.12, 3.16, 5.26): the action document and the options route.
//!
//! Both routes give `404 not_found` in the mode `open`. The action document needs no token and
//! asks no question. The options route needs a valid token (3.13 step 3) and asks the display
//! questions of 3.15 itself.
//!
//! The functions `actions_answer` and `resources_answer` hold the logic. They read no `State`, so a
//! test can call them with an access layer and a tree. `actions` and `resources` are the handlers
//! of the router: they take the inputs from `State`.

use http::StatusCode;
use http::header::{CACHE_CONTROL, HeaderValue};
use pupitre_core::folder::model::FolderModel;
use pupitre_store::mac::DerivedKey;

use super::{HandlerResult, Request};
use crate::access::options::{OptionsError, OptionsSettings, OptionsTree, options_route};
use crate::access::{Access, AnyAccess, Refusal, Subject};
use crate::server::error::{ApiError, Code};
use crate::server::response::{bytes_response, json_response};
use crate::server::state::{ModeSettings, State};

/// The tree of the options route (3.7): the volume id, the inventories and the playbooks of the
/// folder model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeTree {
    volume: String,
    inventories: Vec<String>,
    playbooks: Vec<String>,
}

impl VolumeTree {
    /// The tree of a volume with its folder model (2.2). A refused file is not an item.
    pub fn from_model(volume: &str, model: &FolderModel) -> VolumeTree {
        VolumeTree {
            volume: volume.to_owned(),
            inventories: model.inventories.iter().map(|i| i.name.as_str().to_owned()).collect(),
            playbooks: model.playbooks.iter().map(|p| p.path.as_str().to_owned()).collect(),
        }
    }
}

impl OptionsTree for VolumeTree {
    fn volume(&self) -> String {
        self.volume.clone()
    }

    fn inventories(&self) -> Vec<String> {
        self.inventories.clone()
    }

    fn playbooks(&self) -> Vec<String> {
        self.playbooks.clone()
    }
}

/// The error of 5.4 that a refusal of the access layer gives (3.21). The `403 forbidden` has the use
/// action of the route in its member `action`. The body never holds the reason of the PDP.
pub fn refusal_error(refusal: &Refusal) -> ApiError {
    match refusal {
        Refusal::Unauthenticated => ApiError::new(Code::Unauthenticated),
        Refusal::Forbidden { action } => ApiError::forbidden(action),
        Refusal::ApprovalCannotWait => ApiError::new(Code::ApprovalCannotWait),
        Refusal::NotFound => ApiError::not_found(),
        Refusal::PdpUnavailable => ApiError::new(Code::PdpUnavailable),
    }
}

/// The answer of `GET` and `HEAD /.well-known/procurauth/actions` (3.12): the same bytes at each
/// read. The mode `open` has no document: `404 not_found`.
pub fn actions_answer(access: &AnyAccess) -> HandlerResult {
    let bytes = access.action_document().ok_or_else(ApiError::not_found)?;
    let mut response = bytes_response(StatusCode::OK, "application/json", bytes::Bytes::copy_from_slice(bytes));
    response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

/// The answer of `GET /.well-known/procurauth/resources` (3.16). `published` is the triple
/// `runner.enabled`, `runner.server_key_store` and `storage.read_only` that decides the actions (3.3). `raw_query` is the query string
/// as the client sent it, with no `?`. The mode `open` has no such route: `404 not_found`.
pub async fn resources_answer(
    access: &AnyAccess,
    mode: &ModeSettings,
    published: (bool, bool, bool),
    subject: &Subject,
    raw_query: &str,
    tree: &impl OptionsTree,
    cursor_key: &DerivedKey,
) -> HandlerResult {
    let ModeSettings::Authzen { options_max_questions, options_page_items, .. } = mode else {
        return Err(ApiError::not_found());
    };
    let settings = OptionsSettings {
        runner_enabled: published.0,
        server_key_store: published.1,
        read_only: published.2,
        max_questions: *options_max_questions,
        page_items: *options_page_items,
    };
    match options_route(access, subject, raw_query, tree, &settings, cursor_key).await {
        Ok(body) => Ok(json_response(StatusCode::OK, &body)),
        Err(OptionsError::InvalidRequest(_)) => Err(ApiError::new(Code::InvalidOptionsRequest)),
        Err(OptionsError::PdpUnavailable) => Err(ApiError::new(Code::PdpUnavailable)),
    }
}

/// The query string of a request, as the options route reads it: the bytes that the client sent
/// after the first `?`, not decoded (P 5.7).
pub fn raw_query(request: &Request) -> String {
    request.raw_query.clone()
}

/// GET /.well-known/procurauth/actions: the action document.
pub async fn actions(state: &State, _request: Request) -> HandlerResult {
    actions_answer(&state.access)
}

/// The inputs of the options route: the tree of the volume and the cursor key (2.27). The tree is
/// the folder model of the last good load. A refused file is not an item.
fn inputs(state: &State) -> Result<(VolumeTree, DerivedKey), ApiError> {
    let model = state.volume.model();
    Ok((VolumeTree::from_model(&state.volume_id, &model), state.cursor_key.clone()))
}

/// GET /.well-known/procurauth/resources: the children of a node.
pub async fn resources(state: &State, request: Request) -> HandlerResult {
    if !matches!(state.settings.mode, ModeSettings::Authzen { .. }) {
        return Err(ApiError::not_found());
    }
    let (tree, cursor_key) = inputs(state)?;
    resources_answer(
        &state.access,
        &state.settings.mode,
        (state.settings.runner_enabled(), state.settings.server_key_store(), state.settings.read_only),
        &request.subject,
        &raw_query(&request),
        &tree,
        &cursor_key,
    )
    .await
}
