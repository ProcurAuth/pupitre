// SPDX-License-Identifier: MIT OR Apache-2.0
//! The loop of the runner node (4.7): the lease, the start of a run (4.8), the follow of the child
//! (4.27), the end (4.28), Stop (4.29), the timeout (4.30), the adoption (4.31), the runs of another
//! node (4.32) and the cleanup (4.33).
//!
//! | File | Role |
//! | --- | --- |
//! | `shared.rs` | The options, the periods and the state that the tasks share |
//! | `parts.rs` | The seam to the parts of a run that other modules own: the copy, the plan, the child, the helpers |
//! | `copy.rs`, `values.rs` | Steps 3 and 4 (the files of the run, the analysis, the copy), the check of the refused files, and step 6 |
//! | `checks.rs` | The checks at start (7.8) and the node id |
//! | `lease.rs` | The take, the renew and the loss of the lease |
//! | `runloop.rs` | The steps of 4.7: Stop requests, claim, run of another node |
//! | `start.rs` | The steps 0 to 9 of 4.8 |
//! | `supervise.rs` | The follow of the child, the end of the run and its reasons |
//! | `pump.rs` | The output and the events (4.25 to 4.27) |
//! | `adopt.rs` | The adoption after a restart and the runs of another node |
//! | `cleanup.rs` | The cleanup of 4.33 |
//! | `broker.rs` | The start of the signer and of the broker, and the helpers of a run (4.22 to 4.24) |
//! | `pidfile.rs`, `log.rs` | The pid files and the log events |

mod adopt;
pub mod broker;
pub mod checks;
mod cleanup;
mod copy;
mod lease;
pub mod log;
pub mod parts;
mod pidfile;
mod pump;
mod runloop;
mod shared;
mod start;
mod supervise;
mod values;

use std::sync::{Arc, Mutex};
use std::time::Duration;

pub use checks::{
    check_helper_instance, check_helper_instance_with_exe, check_instance, check_instance_with_exe, check_runner_node,
    check_runner_node_with_exe, is_uuid, node_id, parse_core_version, probe_unprintable, python_path_of,
};
pub use log::LogSink;
pub use parts::{Copied, Failure, Helpers, NoHelpers, Policy, RunCtx, RunParts, SystemParts};
pub use shared::{MetricEvent, MetricsHook, OWN_BINARY, Options, Timing};

use crate::process::{ProcessControl, SystemProcess};
use crate::settings::Settings;
use crate::{ExecutorError, Stores, Wake};
use shared::{Shared, StopFlag};

/// The handle of the loop of the runner node (4.37).
#[derive(Debug)]
pub struct RunnerHandle {
    stop: Arc<StopFlag>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    ansible_version: String,
}

impl RunnerHandle {
    /// The version `X.Y.Z` of ansible-core that the start checks found (6.15). The text is empty for a handle
    /// that a test made with [`start_executor_with`], because that entry runs no check.
    pub fn ansible_version(&self) -> &str {
        &self.ansible_version
    }

    /// Stop the loop and wait at most `grace` for it. The children stay alone (4.21).
    pub async fn stop(self, grace: Duration) {
        self.stop.set();
        let task = self.task.lock().ok().and_then(|mut t| t.take());
        if let Some(mut task) = task
            && tokio::time::timeout(grace, &mut task).await.is_err()
        {
            task.abort();
        }
    }
}

/// Run the checks of 7.8, take the runner lease, adopt the runs, and start the loop of 4.7. The
/// runner node starts its own binary only (4.34).
///
/// This entry has no policy for the analysis (4.8 step 3): each run ends `file_refused` at the check
/// of the refused files. A server that runs runs calls [`start_executor_configured`]. The cap of signatures of one host in the
/// signer is `limits.max_signatures_per_host` (6.14): the caller gives it, and the signer has no default.
pub async fn start_executor(
    settings: Settings,
    stores: Stores,
    wake: Wake,
    max_signatures_per_host: u32,
) -> Result<RunnerHandle, ExecutorError> {
    let version = check_runner_node(&settings)?;
    let options = Options { unprintable: Some(probe_unprintable(&settings.helper())?), ..Options::default() };
    // 7.8: a child of the same user cannot read the environment of this process.
    crate::process::forbid_inspection().map_err(|e| ExecutorError(e.to_string()))?;
    let mut handle =
        start_executor_with(settings, stores, wake, SystemProcess, SystemParts::new(max_signatures_per_host), options)
            .await?;
    handle.ansible_version = version;
    Ok(handle)
}

/// The same start as [`start_executor`], with the policy of the analysis and the options of the loop
/// (4.7, 4.8 step 3). The server builds the [`Policy`] from the keys of `playbooks`, `limits` and
/// `storage.volume`, and the [`Options`] from `playbooks.modules`, the poll period of the store and
/// its own logger ([`LogSink::Func`]). The checks of 7.8 are the same.
pub async fn start_executor_configured(
    settings: Settings,
    stores: Stores,
    wake: Wake,
    policy: Policy,
    mut options: Options,
) -> Result<RunnerHandle, ExecutorError> {
    let version = check_runner_node(&settings)?;
    // 4.26: the table of `str.isprintable()` of the interpreter of the runs, for the `repr` form of the scrubber.
    options.unprintable = Some(probe_unprintable(&settings.helper())?);
    // 7.8: a child of the same user cannot read the environment of this process.
    crate::process::forbid_inspection().map_err(|e| ExecutorError(e.to_string()))?;
    let mut handle =
        start_executor_with(settings, stores, wake, SystemProcess, SystemParts::with_policy(policy), options).await?;
    handle.ansible_version = version;
    Ok(handle)
}

/// `start_executor` with the process steps, the parts of a run and the options given. A test gives a
/// fake process control. The checks of 7.8 are the work of `start_executor`.
pub async fn start_executor_with<P, X>(
    settings: Settings,
    stores: Stores,
    wake: Wake,
    process: P,
    parts: X,
    options: Options,
) -> Result<RunnerHandle, ExecutorError>
where
    P: ProcessControl + 'static,
    P::Child: 'static,
    X: RunParts,
{
    let node_id = node_id(&settings)?;
    // 10.3, 4.33: a folder that a stop of the process left, before the first run.
    crate::plan::remove_stale_plans(&settings)
        .map_err(|e| ExecutorError(format!("runner.work_dir: cannot remove the plan folders: {e}")))?;
    let stop = Arc::new(StopFlag::default());
    let shared = Arc::new(Shared {
        settings,
        stores,
        process,
        parts,
        node_id,
        options,
        wake,
        active: Mutex::new(std::collections::BTreeMap::new()),
        stop: stop.clone(),
        lease: Mutex::new(None),
        seal_key_id: Mutex::new(None),
    });
    let mut runner = runloop::Runner::new(shared);
    // The take of the lease and the adoption come before the handle (4.37).
    runner.ensure_lease().await;
    let task = tokio::spawn(runner.run());
    Ok(RunnerHandle { stop, task: Mutex::new(Some(task)), ansible_version: String::new() })
}
