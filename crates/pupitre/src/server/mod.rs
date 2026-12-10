// SPDX-License-Identifier: MIT OR Apache-2.0
//! The HTTP server (section 5): the two listeners, the common rules, the routes, the host guard,
//! the headers, the limits, the log, the metrics, the spans and the folder model.
//!
//! | Module | Paragraphs |
//! | --- | --- |
//! | `routes`, `error` | 5.2, 5.4, 5.7, 3.12, 3.20 |
//! | `pipeline` | 3.13 |
//! | `ctx` | 3.13 steps 6 to 8, 3.14 |
//! | `handlers` | 5.8, 5.9, 5.14 to 5.18, 5.27 and the other routes |
//! | `guard`, `headers` | 7.4, 7.5, 5.5 |
//! | `conn`, `limits`, `ops` | 5.1, 5.27, 7.10 |
//! | `query` | 5.3, 5.6 |
//! | `volume` | 2.7, 2.17, 2.30 |
//! | `log`, `metrics`, `telemetry` | 6.29 to 6.32 |
//! | `startup` | the start order of `serve` |

mod conn;
pub mod ctx;
pub mod error;
pub mod guard;
pub mod handlers;
pub mod headers;
pub mod limits;
pub mod log;
pub mod metrics;
pub mod ops;
pub mod pipeline;
pub mod query;
pub mod response;
pub mod routes;
pub mod startup;
pub mod state;
pub mod telemetry;
pub mod vars_view;
pub mod volume;

use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use pupitre_core::log_event::LogEvent;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use self::ctx::drain_store_notes;
use crate::config::TelemetryConfig;
pub use state::{Parts, Settings, State};

/// An error that stops `serve`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServeError {
    /// The store, the access layer, the runner or a listener could not start. The text names the
    /// cause.
    Start(String),
}

impl fmt::Display for ServeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ServeError::Start(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for ServeError {}

/// A server that runs: the state, the bound addresses and the handles that the stop needs.
#[derive(Debug)]
pub struct Running {
    /// The shared state.
    pub state: Arc<State>,
    /// The bound address of `server.listen`.
    pub listen_addr: SocketAddr,
    /// The bound address of `server.ops_listen`.
    pub ops_addr: SocketAddr,
    stop_accept: watch::Sender<bool>,
    close_connections: watch::Sender<bool>,
    stop_tasks: watch::Sender<bool>,
    tasks: Vec<JoinHandle<()>>,
}

/// The poll task: it asks the store for changes at the period of the profile (2.17, 2.19) and
/// applies them to the model. A failed poll makes the check `store` of `/readyz` fail (5.27).
async fn poll_task(state: Arc<State>, interval: Duration, mut stop: watch::Receiver<bool>) {
    loop {
        tokio::select! {
            () = tokio::time::sleep(interval) => {}
            _ = stop.changed() => {
                if *stop.borrow() { return; }
                continue;
            }
        }
        let span = state.telemetry.start_trace("store.poll");
        let result = state.volume.refresh(&state.files, &state.log).await;
        span.end(result.is_err());
        // The runner node and the poll note rows with no request, so the poll drains these notes (6.30).
        drain_store_notes(&state, None);
        match result {
            Ok(()) => state.set_store_ok(true),
            Err(e) => {
                state.set_store_ok(false);
                state.metrics.store_error("poll");
                state
                    .log
                    .log(&LogEvent::VolumePollFailed { volume: state.volume_id.clone(), error: e.to_string() }, None);
            }
        }
    }
}

/// Start the two listeners and the tasks of the server from a state and two bound listeners.
/// The caller made the stores, the access layer and the first load of the model before (the start
/// order of `serve`).
pub async fn start(
    state: Arc<State>,
    main: TcpListener,
    ops: TcpListener,
    poll_interval: Duration,
    telemetry: Option<TelemetryConfig>,
) -> Result<Running, ServeError> {
    let listen_addr = main.local_addr().map_err(|e| ServeError::Start(format!("server.listen: {e}")))?;
    let ops_addr = ops.local_addr().map_err(|e| ServeError::Start(format!("server.ops_listen: {e}")))?;
    let (stop_accept, stop_accept_rx) = watch::channel(false);
    let (close_connections, close_rx) = watch::channel(false);
    let (stop_tasks, stop_tasks_rx) = watch::channel(false);
    let mut tasks = vec![
        tokio::spawn(conn::accept_loop(main, state.clone(), stop_accept_rx.clone(), close_rx.clone())),
        tokio::spawn(ops::ops_accept_loop(ops, state.clone(), stop_accept_rx, close_rx)),
        tokio::spawn(poll_task(state.clone(), poll_interval, stop_tasks_rx.clone())),
    ];
    if let Some(config) = telemetry {
        tasks.push(tokio::spawn(telemetry::export_task(
            state.telemetry.clone(),
            config,
            state.log.clone(),
            stop_tasks_rx,
        )));
    }
    state.log.log(
        &LogEvent::ServerStart {
            version: state.settings.version.to_string(),
            listen: listen_addr.to_string(),
            ops_listen: ops_addr.to_string(),
        },
        None,
    );
    // The notes of the open of the stores reach the log at the start, before the first request.
    drain_store_notes(&state, None);
    Ok(Running { state, listen_addr, ops_addr, stop_accept, close_connections, stop_tasks, tasks })
}

impl Running {
    /// The graceful stop: stop to accept, wait for the open connections at most
    /// `server.shutdown_grace`, then close them and stop the tasks (7.10).
    pub async fn stop(self, reason: &str) {
        let _ = self.stop_accept.send(true);
        let deadline = tokio::time::Instant::now() + self.state.settings.shutdown_grace;
        while self.state.open_connections() + self.state.inflight_requests() > 0
            && tokio::time::Instant::now() < deadline
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let _ = self.close_connections.send(true);
        let _ = self.stop_tasks.send(true);
        for task in self.tasks {
            let _ = tokio::time::timeout(Duration::from_secs(2), task).await;
        }
        // The runner loop stops last. The children of the runs stay alone (4.21).
        if let Some(runner) = self.state.take_runner() {
            runner.stop(self.state.settings.shutdown_grace).await;
        }
        self.state.log.log(&LogEvent::ServerStop { reason: reason.to_string() }, None);
    }
}
