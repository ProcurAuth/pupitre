// SPDX-License-Identifier: MIT OR Apache-2.0
//! The steps of a request of the main listener, in the order of 3.13.
//!
//! 1. The limits of the request line, the headers and the declared body size (7.10), then the
//!    check of the header `Host` (7.4).
//! 2. The write guard on each `POST`, `PUT`, `PATCH` and `DELETE` (7.4).
//! 3. The token check, in the mode `authzen`, on each route except the action document (3.4).
//! 4. A feature that is off (3.3).
//! 5. The body read, within its limit (7.10).
//!
//! The question `access` of a route with no action (3.20) comes after step 5. The handler does the
//! steps 6 to 11 with the helpers of `ctx`.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::{Bytes, BytesMut};
use http::header::{CACHE_CONTROL, CONTENT_LENGTH, HeaderMap, HeaderValue, TRANSFER_ENCODING};
use http::{Method, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::{Body as _, Incoming};
use pupitre_core::log_event::LogEvent;
use tokio::sync::{OwnedSemaphorePermit, TryAcquireError};

use super::conn::ConnShared;
use super::ctx::{authorize_access, drain_access_events, drain_store_notes};
use super::error::{ApiError, Code};
use super::handlers::{self, Request};
use super::headers::{self, X_REQUEST_ID, new_request_id};
use super::limits::{MAX_HEADER_BYTES, MAX_HEADERS, MAX_TARGET_BYTES};
use super::query::parse_named;
use super::response::{Response, error_response};
use super::routes::{self, BodyKind, Feature, Listener, Matched, Query, RouteId, Rule, rule_of};
use super::state::{ModeSettings, State};
use super::telemetry::Trace;
use crate::access::{Access, Granted, Subject};

/// What the steps give back: the label of the route and the answer.
struct Handled {
    label: &'static str,
    result: Result<Response, ApiError>,
}

impl Handled {
    fn error(label: &'static str, e: ApiError) -> Self {
        Handled { label, result: Err(e) }
    }
}

/// Step 1: the size of the request target and of the headers (7.10).
pub fn check_head_limits(uri: &http::Uri, headers: &HeaderMap) -> Result<(), ApiError> {
    let target = uri.path_and_query().map_or(uri.path().len(), |p| p.as_str().len());
    if target > MAX_TARGET_BYTES {
        return Err(ApiError::new(Code::UriTooLong));
    }
    let bytes: usize = headers.iter().map(|(n, v)| n.as_str().len() + v.as_bytes().len() + 4).sum();
    if headers.len() > MAX_HEADERS || bytes > MAX_HEADER_BYTES {
        return Err(ApiError::new(Code::HeadersTooLarge));
    }
    Ok(())
}

fn has_body(headers: &HeaderMap) -> bool {
    headers.contains_key(TRANSFER_ENCODING)
        || headers
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
            .is_some_and(|n| n > 0)
}

fn declared_length(headers: &HeaderMap) -> Option<u64> {
    headers.get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok())
}

/// Read a body within the limit and the time of 7.10.
async fn read_body(mut body: Incoming, limit: u64, timeout: Duration) -> Result<Bytes, ApiError> {
    let deadline = tokio::time::Instant::now() + timeout;
    let mut buf = BytesMut::new();
    loop {
        let frame = match tokio::time::timeout_at(deadline, body.frame()).await {
            Err(_) => return Err(ApiError::new(Code::RequestTimeout).closing()),
            Ok(None) => break,
            Ok(Some(Err(_))) => return Err(ApiError::bad_request().closing()),
            Ok(Some(Ok(frame))) => frame,
        };
        if let Ok(data) = frame.into_data() {
            if buf.len() as u64 + data.len() as u64 > limit {
                return Err(ApiError::new(Code::PayloadTooLarge).closing());
            }
            buf.extend_from_slice(&data);
        }
    }
    Ok(buf.freeze())
}

/// The place of a body (7.10): a permit of `server.max_inflight_bodies`.
fn take_place(state: &State) -> Result<OwnedSemaphorePermit, ApiError> {
    match state.bodies.clone().try_acquire_owned() {
        Ok(p) => Ok(p),
        Err(TryAcquireError::NoPermits | TryAcquireError::Closed) => Err(ApiError::new(Code::ServerBusy)),
    }
}

/// The token check of step 3. The values of the header come from the configuration.
fn authenticate(state: &State, headers: &HeaderMap) -> Result<Subject, ApiError> {
    let values: Vec<&[u8]> = match &state.settings.mode {
        ModeSettings::Open => Vec::new(),
        ModeSettings::Authzen { header, .. } => headers.get_all(header).iter().map(HeaderValue::as_bytes).collect(),
    };
    state.access.authenticate(&values).map_err(|r| handlers::procurauth::refusal_error(&r))
}

/// The method for the log and the spans. A token that is not a standard method is `other`: a
/// client controls the length of the token, and it must not make a long line of the log (7.9).
pub fn method_label(method: &Method) -> &'static str {
    match *method {
        Method::GET => "GET",
        Method::HEAD => "HEAD",
        Method::POST => "POST",
        Method::PUT => "PUT",
        Method::DELETE => "DELETE",
        Method::OPTIONS => "OPTIONS",
        Method::PATCH => "PATCH",
        Method::CONNECT => "CONNECT",
        Method::TRACE => "TRACE",
        _ => "other",
    }
}

fn is_write(method: &Method) -> bool {
    matches!(*method, Method::POST | Method::PUT | Method::PATCH | Method::DELETE)
}

/// The answer of a route with no rule (3.20): `403 forbidden` with the action `none`. The server asks
/// no question, and it writes the event `access.no_rule`. The router has a rule for each route
/// now, so this answer is the guard against a route that a later change adds with no rule.
pub fn refuse_no_rule(state: &State, method: &Method, route: &str, request_id: &str) -> ApiError {
    state.log.log(
        &LogEvent::AccessNoRule { method: method_label(method).to_string(), route: route.to_string() },
        Some(request_id),
    );
    ApiError::forbidden("none")
}

/// The rule of a route from a table of rules (3.20). A table that has no rule for the route fails
/// closed: the answer is the one of [`refuse_no_rule`]. The server calls it with `rule_of`, so a
/// test can give a table that lacks a rule.
pub fn rule_or_refuse(
    state: &State,
    table: impl Fn(RouteId) -> Option<Rule>,
    id: RouteId,
    method: &Method,
    route: &str,
    request_id: &str,
) -> Result<Rule, ApiError> {
    table(id).ok_or_else(|| refuse_no_rule(state, method, route, request_id))
}

/// The steps 1 to 5 of 3.13 for one request, then the handler.
async fn process(state: &Arc<State>, request_id: &str, trace: &Arc<Trace>, req: hyper::Request<Incoming>) -> Handled {
    let (parts, body) = req.into_parts();
    // Step 1: the limits of the head, the header `Host` and the route.
    if let Err(e) = check_head_limits(&parts.uri, &parts.headers) {
        return Handled::error("unmatched", e);
    }
    // The header `Host` is in the list of the configuration (7.4). It comes before each route,
    // also a `GET`, because a page that a rebound name serves reads the answers.
    if let Err(e) = super::guard::check_host(&state.settings.allowed_hosts, &parts.uri, &parts.headers) {
        return Handled::error("unmatched", if has_body(&parts.headers) { e.closing() } else { e });
    }
    // The server serves from the root. A proxy that serves it under a prefix removes the prefix first.
    let Some(rel) = parts.uri.path().strip_prefix('/') else {
        return Handled::error("unmatched", ApiError::not_found());
    };
    let (spec, params) = match routes::route(Listener::Main, &parts.method, rel) {
        Matched::MethodNotAllowed(allow) => return Handled::error("unmatched", ApiError::method_not_allowed(allow)),
        Matched::NotFound => return Handled::error("unmatched", ApiError::not_found()),
        Matched::Route(spec, params) => (spec, params),
    };
    let label: &'static str = spec.label.as_str();
    let fail = |e: ApiError| Handled { label, result: Err(e) };
    let raw_query = parts.uri.query().unwrap_or("").to_string();
    // A route that names its parameters gets them decoded one time (5.3). The options route reads
    // its own query string (3.16), and the page shell ignores it (5.28).
    let query = match spec.query {
        Query::Names(names) => match parse_named(&raw_query, names) {
            Ok(q) => q,
            Err(e) => return fail(e),
        },
        Query::Own => Vec::new(),
    };
    let body_present = has_body(&parts.headers);
    let max_body = state.settings.max_request_bytes;
    if spec.body == BodyKind::Json
        && let Some(n) = declared_length(&parts.headers)
        && n > max_body
    {
        return fail(ApiError::new(Code::PayloadTooLarge).closing());
    }
    // Step 2: the write guard (7.4).
    if is_write(&parts.method) {
        if let Err(e) = super::guard::cross_site_guard(&parts.headers) {
            return fail(e);
        }
        if body_present && let Err(e) = super::guard::check_content_type(&parts.headers) {
            return fail(e);
        }
    }
    // Step 3: the token (3.4).
    let rule = rule_of(spec.id);
    let mut subject = Subject::anonymous();
    if rule != Some(Rule::NoToken) {
        match authenticate(state, &parts.headers) {
            Ok(s) => subject = s,
            Err(e) => return fail(if body_present { e.closing() } else { e }),
        }
    }
    // A route with no rule gives `403 forbidden`, asks nothing and writes the event
    // `access.no_rule` (3.20).
    let rule = match rule_or_refuse(state, rule_of, spec.id, &parts.method, label, request_id) {
        Ok(rule) => rule,
        Err(e) => return fail(e),
    };
    // Step 4: a feature that is off gives `404` with no question (3.3).
    let off = match spec.feature {
        Feature::None => false,
        Feature::Runner => !state.settings.runner_enabled(),
        Feature::KeyStore => !state.settings.server_key_store(),
    };
    if off {
        return fail(ApiError::not_found());
    }
    // Step 5: the body (7.10).
    let mut bytes = Bytes::new();
    let mut _place = None;
    match spec.body {
        BodyKind::None => {
            if body_present {
                return fail(ApiError::bad_request().closing());
            }
        }
        BodyKind::Json => {
            match take_place(state) {
                Ok(p) => _place = Some(p),
                Err(e) => return fail(e),
            }
            match read_body(body, max_body, state.settings.body_read_timeout).await {
                Ok(b) => bytes = b,
                Err(e) => return fail(e),
            }
        }
    }
    let request = Request {
        params,
        query,
        headers: parts.headers,
        body: bytes,
        subject,
        granted: Granted::default(),
        request_id: request_id.to_string(),
        route: label,
        raw_query,
        trace: Some(trace.clone()),
    };
    // A route with no action asks the question `access` first (3.20).
    if matches!(rule, Rule::Access | Rule::Channel)
        && let Err(e) = authorize_access(state, &request).await
    {
        return fail(e);
    }
    let result = handlers::dispatch(state, spec.id, request).await;
    Handled { label, result }
}

/// Add the headers that each answer of the main listener has (5.3, 7.5).
pub fn finish(mut response: Response, request_id: &str, is_head: bool) -> Response {
    let h = response.headers_mut();
    headers::add_security_headers(h);
    if let Ok(v) = HeaderValue::from_str(request_id) {
        h.insert(X_REQUEST_ID, v);
    }
    if !h.contains_key(CACHE_CONTROL) {
        h.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    if is_head {
        // The same headers as the `GET`, with the length of its body, and no body (5.3).
        let len = response.body().size_hint().exact().unwrap_or(0);
        response.headers_mut().insert(CONTENT_LENGTH, HeaderValue::from(len));
        *response.body_mut() = Full::new(Bytes::new());
    }
    response
}

/// The end of a request, whatever the way: the clock of the connection and the count of the
/// requests in flight (7.10).
struct RequestGuard {
    state: Arc<State>,
    conn: Arc<ConnShared>,
}

impl Drop for RequestGuard {
    fn drop(&mut self) {
        self.conn.request_finished();
        self.state.request_ended();
    }
}

/// Run one request of the main listener through the steps of 3.13 and give its answer.
async fn run_request(
    state: Arc<State>,
    guard: RequestGuard,
    request_id: String,
    req: hyper::Request<Incoming>,
) -> Response {
    let started = Instant::now();
    let method = req.method().clone();
    let trace = Arc::new(state.telemetry.start_trace("http.request"));
    let handled = process(&state, &request_id, &trace, req).await;
    let response = match handled.result {
        Ok(r) => r,
        Err(e) => error_response(&e),
    };
    let response = finish(response, &request_id, method == Method::HEAD);
    let status = response.status().as_u16();
    let elapsed = started.elapsed();
    drain_access_events(&state, Some(&request_id));
    drain_store_notes(&state, Some(&request_id));
    state.metrics.http_request(handled.label, status, elapsed);
    trace.attr("route", handled.label);
    trace.attr("method", method_label(&method));
    trace.attr("status", status.to_string());
    trace.end(status >= StatusCode::INTERNAL_SERVER_ERROR.as_u16());
    state.log.log(
        &LogEvent::HttpRequest {
            method: method_label(&method).to_string(),
            route: handled.label.to_string(),
            status,
            duration_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        },
        Some(&request_id),
    );
    drop(guard);
    response
}

/// Run one request of the main listener through the steps of 3.13. It never fails: each fault is
/// an answer.
///
/// The request runs in its own task. A client that closes the connection drops this future, but
/// not the task: the write, the log and the metrics of the request stay complete (7.10). The count
/// of the requests in flight keeps the task inside `server.max_connections`.
pub async fn serve_request(
    state: Arc<State>,
    conn: Arc<ConnShared>,
    _peer: SocketAddr,
    req: hyper::Request<Incoming>,
) -> Result<Response, Infallible> {
    conn.request_started();
    state.request_begun();
    let guard = RequestGuard { state: state.clone(), conn };
    let request_id = new_request_id();
    let started = Instant::now();
    let method = req.method().clone();
    let task = tokio::spawn(run_request(state.clone(), guard, request_id.clone(), req));
    match task.await {
        Ok(response) => Ok(response),
        Err(e) => {
            // The task of the request ended with no answer. The release profile has `panic = "abort"`
            // (5.4), so a panic never comes here: it stops the process. This branch runs when a build
            // unwinds (tests, the dev profile), and when the runtime cancels the task.
            let detail = if e.is_panic() {
                "the task of the request panicked"
            } else {
                "the runtime cancelled the task of the request"
            };
            Ok(lost_request_answer(&state, &request_id, &method, started, detail))
        }
    }
}

/// The answer of a request whose task ended with no answer (5.4): `500 internal_error`. The task did not give the
/// route, so the route is `unmatched`. The function writes the event `server.internal_error` with the detail, the
/// event `http.request` with the status 500, and the metrics of the request, as a request that ended in a normal way.
pub fn lost_request_answer(
    state: &State,
    request_id: &str,
    method: &Method,
    started: Instant,
    detail: &str,
) -> Response {
    const ROUTE: &str = "unmatched";
    state
        .log
        .log(&LogEvent::ServerInternalError { route: ROUTE.to_string(), detail: detail.to_string() }, Some(request_id));
    let response = finish(error_response(&ApiError::new(Code::InternalError)), request_id, *method == Method::HEAD);
    let elapsed = started.elapsed();
    state.metrics.http_request(ROUTE, 500, elapsed);
    state.log.log(
        &LogEvent::HttpRequest {
            method: method_label(method).to_string(),
            route: ROUTE.to_string(),
            status: 500,
            duration_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        },
        Some(request_id),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limits_of_the_head_7_10() {
        let uri: http::Uri = "/api/session".parse().unwrap();
        let mut h = HeaderMap::new();
        assert!(check_head_limits(&uri, &h).is_ok());
        let long = format!("/{}", "a".repeat(MAX_TARGET_BYTES));
        assert_eq!(check_head_limits(&long.parse().unwrap(), &HeaderMap::new()).unwrap_err().code, Code::UriTooLong);
        let ok = format!("/{}", "a".repeat(MAX_TARGET_BYTES - 1));
        assert!(check_head_limits(&ok.parse().unwrap(), &HeaderMap::new()).is_ok());
        for i in 0..MAX_HEADERS {
            h.insert(
                http::HeaderName::from_bytes(format!("x-h{i}").as_bytes()).unwrap(),
                HeaderValue::from_static("v"),
            );
        }
        assert!(check_head_limits(&uri, &h).is_ok());
        h.insert(http::HeaderName::from_static("x-extra"), HeaderValue::from_static("v"));
        assert_eq!(check_head_limits(&uri, &h).unwrap_err().code, Code::HeadersTooLarge);
        let mut big = HeaderMap::new();
        big.insert(
            http::HeaderName::from_static("x-big"),
            HeaderValue::from_str(&"v".repeat(MAX_HEADER_BYTES)).unwrap(),
        );
        assert_eq!(check_head_limits(&uri, &big).unwrap_err().code, Code::HeadersTooLarge);
    }

    /// 7.10: the headers have 16,384 bytes at most. Each header counts its name, its value and 4 bytes for the colon,
    /// the space and the line end.
    #[test]
    fn p7_10_the_headers_are_bounded_at_16384_bytes() {
        let uri: http::Uri = "/api/session".parse().unwrap();
        let name = "x-big";
        let value_of = |total: usize| HeaderValue::from_str(&"v".repeat(total - name.len() - 4)).unwrap();
        for (total, ok) in [(MAX_HEADER_BYTES, true), (MAX_HEADER_BYTES + 1, false)] {
            let mut h = HeaderMap::new();
            h.insert(http::HeaderName::from_static("x-big"), value_of(total));
            assert_eq!(check_head_limits(&uri, &h).is_ok(), ok, "{total} bytes");
        }
    }
}
