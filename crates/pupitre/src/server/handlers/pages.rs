// SPDX-License-Identifier: MIT OR Apache-2.0
//! The page shell and the static files (5.28). The pipeline asks the question `access` before
//! each handler of this file (3.20).

use bytes::Bytes;
use http::StatusCode;
use http::header::{CACHE_CONTROL, HeaderValue};

use super::{HandlerResult, Request};
use crate::server::error::ApiError;
use crate::server::response::bytes_response;
use crate::server::state::State;
use crate::web_assets::{self, MARKER_BASE, MARKER_BUILD};

/// The value of `Cache-Control` of the shell (5.28).
pub const SHELL_CACHE: &str = "no-cache";

/// The value of `Cache-Control` of a file below `/static/<build>/` (5.28).
pub const STATIC_CACHE: &str = "private, max-age=31536000, immutable";

/// The shell of the page for the path of a request and the build id of this server (5.28). The
/// shell has no other data, and it ignores its query string (12.19).
pub fn render(state: &State, path: &str) -> String {
    web_assets::SHELL.replace(MARKER_BASE, &web_assets::base_of(path)).replace(MARKER_BUILD, &state.settings.build)
}

/// GET /: the page shell (5.28).
pub async fn shell(state: &State, _request: Request) -> HandlerResult {
    // The router gives the shell for the path `/` only, so the relative path to the root is `./`.
    let page = render(state, "/");
    let mut response = bytes_response(StatusCode::OK, "text/html; charset=utf-8", Bytes::from(page));
    response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static(SHELL_CACHE));
    Ok(response)
}

/// GET /static/{build}/{file}: one static file (5.28). Another build id, or a path that the list does
/// not hold, gives `404 not_found`.
pub async fn file(state: &State, request: Request) -> HandlerResult {
    let build = request.params.get("build").unwrap_or_default();
    let path = request.params.get("file").unwrap_or_default();
    if build != state.settings.build {
        return Err(ApiError::not_found());
    }
    let asset = web_assets::find(path).ok_or_else(ApiError::not_found)?;
    let mut response = bytes_response(StatusCode::OK, asset.content_type, Bytes::from_static(asset.bytes));
    response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static(STATIC_CACHE));
    Ok(response)
}
