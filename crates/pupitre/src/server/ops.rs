// SPDX-License-Identifier: MIT OR Apache-2.0
//! The ops listener (5.1, 5.27): `/livez`, `/readyz` and `/metrics`. The routes have no base path,
//! no token, no question and no host check. The edge never reaches this listener (7.2). The
//! handlers of the three routes are in `handlers/ops.rs`.

use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bytes::Bytes;
use http::header::HeaderValue;
use http::{HeaderMap, Method};
use http_body_util::Full;
use hyper::body::{Body as _, Incoming};
use tokio::net::TcpListener;
use tokio::sync::watch;

use super::conn::{ConnShared, ConnTimes, run_connection};
use super::error::ApiError;
use super::handlers::{self, Request};
use super::headers::new_request_id;
use super::limits::{OPS_HEADER_TIMEOUT, OPS_MAX_CONNECTIONS};
use super::response::{Response, error_response};
use super::routes::{self, Listener, Matched};
use super::state::State;
use crate::access::{Granted, Subject};

/// The answer of one request of the ops listener. The path has its leading `/` removed.
async fn answer(state: &State, method: &Method, path: &str, has_body: bool) -> Response {
    let rel = path.strip_prefix('/').unwrap_or(path);
    match routes::route(Listener::Ops, method, rel) {
        Matched::NotFound => error_response(&ApiError::not_found()),
        Matched::MethodNotAllowed(allow) => error_response(&ApiError::method_not_allowed(allow)),
        Matched::Route(spec, params) => {
            if has_body {
                return error_response(&ApiError::bad_request().closing());
            }
            let request = Request {
                params,
                query: Vec::new(),
                headers: HeaderMap::new(),
                body: Bytes::new(),
                subject: Subject::anonymous(),
                granted: Granted::default(),
                request_id: new_request_id(),
                route: spec.label.as_str(),
                raw_query: String::new(),
                trace: None,
            };
            match handlers::dispatch(state, spec.id, request).await {
                Ok(r) => r,
                Err(e) => error_response(&e),
            }
        }
    }
}

/// Serve one request of the ops listener.
pub async fn serve_ops_request(
    state: Arc<State>,
    conn: Arc<ConnShared>,
    req: hyper::Request<Incoming>,
) -> Result<Response, Infallible> {
    conn.request_started();
    let (parts, body) = req.into_parts();
    let has_body = body.size_hint().exact().is_none_or(|n| n > 0);
    let mut response = answer(&state, &parts.method, parts.uri.path(), has_body).await;
    if parts.method == Method::HEAD {
        let len = response.body().size_hint().exact().unwrap_or(0);
        response.headers_mut().insert(http::header::CONTENT_LENGTH, HeaderValue::from(len));
        *response.body_mut() = Full::new(Bytes::new());
    }
    conn.request_finished();
    Ok(response)
}

/// The accept loop of `server.ops_listen`. It has a fixed cap of connections (7.10).
pub async fn ops_accept_loop(
    listener: TcpListener,
    state: Arc<State>,
    mut stop: watch::Receiver<bool>,
    close_connections: watch::Receiver<bool>,
) {
    let open = Arc::new(AtomicUsize::new(0));
    let times = ConnTimes { idle: Duration::from_secs(60), header: OPS_HEADER_TIMEOUT };
    loop {
        let accepted = tokio::select! {
            r = listener.accept() => r,
            _ = stop.changed() => {
                if *stop.borrow() { return; }
                continue;
            }
        };
        let Ok((stream, _peer)) = accepted else {
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        };
        if open.fetch_add(1, Ordering::SeqCst) >= OPS_MAX_CONNECTIONS {
            open.fetch_sub(1, Ordering::SeqCst);
            drop(stream);
            continue;
        }
        let shared = ConnShared::new();
        let st = state.clone();
        let sh = shared.clone();
        let close_rx = close_connections.clone();
        let counter = open.clone();
        tokio::spawn(async move {
            let handler = move |req: hyper::Request<Incoming>| serve_ops_request(st.clone(), sh.clone(), req);
            run_connection(stream, shared, handler, times, close_rx).await;
            counter.fetch_sub(1, Ordering::SeqCst);
        });
    }
}
