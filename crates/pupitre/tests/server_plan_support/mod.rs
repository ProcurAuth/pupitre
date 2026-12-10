// SPDX-License-Identifier: MIT OR Apache-2.0
//! Helpers of the tests of the routes of 5.10 to 5.13: a fixture with a fake helper in place of the
//! real one, an outline of the seed folder, and builders of run records.
//!
//! The fake helper reaches the server through `Parts` (`PlanHelper::Func`). A test-local registry has one
//! entry for each volume id, so a test can change the answer of its helper after the start, and the tests of
//! one binary do not disturb each other.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use pupitre::server::state::TestHelper;
use pupitre_core::folder::model::{HostName, InventoryName, RelPath, VolumeId};
use pupitre_core::plan::testkit::{outline, play, set, step_with_uses, text_value, use_of};
use pupitre_core::plan::types::{Outline, SetSource};
use pupitre_core::run::{HostStats, RunMode, RunRecord, RunStatus};
use pupitre_runner::PlanFailure;
use pupitre_store::conformance::harness::{run_id, run_record_in};

use crate::server_common::{Fixture, Opts, start_fixture};

fn registry() -> &'static Mutex<BTreeMap<String, TestHelper>> {
    static HELPERS: OnceLock<Mutex<BTreeMap<String, TestHelper>>> = OnceLock::new();
    HELPERS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// A helper that calls the function that `install` put for `id`. With no function, it fails with
/// `spawn_failed`.
pub fn forwarder(id: &str) -> TestHelper {
    let name = id.to_string();
    Arc::new(move |files, inventory, playbook| {
        let helper = registry().lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&name).cloned();
        match helper {
            Some(helper) => helper(files, inventory, playbook),
            None => Err(PlanFailure { reason: pupitre_runner::PlanFailReason::SpawnFailed, limit: None }),
        }
    })
}

/// The options of a fixture: the mode `open`, `runner.enabled = true`, the volume id `id` and the forwarder.
pub fn opts(id: &str) -> Opts {
    let name = id.to_string();
    Opts::open().runner().tweak(move |s| s.volume.id = name).helper(forwarder(id))
}

/// The options of `opts`, with the version of ansible-core that the start checks found (6.15).
pub fn opts_with_version(id: &str, version: &str) -> Opts {
    opts(id).ansible(version)
}

/// The outline of the seed folder: one play for the group `web`, one step that reads `release` and
/// one step that reads a name that no layer defines.
pub fn seed_outline() -> Outline {
    let steps = vec![
        step_with_uses("show the release", "playbooks/site.yml", 5, vec![use_of("release")]),
        step_with_uses("show a name that nobody defines", "playbooks/site.yml", 6, vec![use_of("nowhere")]),
    ];
    let sets = vec![set(1, SetSource::PlayVars, "playbooks/site.yml", vec![("mode", 4, text_value("fast"))])];
    outline(vec![play(1, "web", steps)], sets)
}

/// Put `result` in place of the helper of the volume `id`. The result counts the calls.
pub fn install(id: &str, result: Result<Outline, PlanFailure>) -> Arc<AtomicUsize> {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let helper: TestHelper = Arc::new(move |_files, _inventory, _playbook| {
        counter.fetch_add(1, Ordering::SeqCst);
        result.clone()
    });
    registry().lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(id.to_string(), helper);
    calls
}

/// A fixture with a helper that gives the outline of the seed folder.
pub async fn fixture_with_helper(id: &str) -> (Fixture, Arc<AtomicUsize>) {
    let calls = install(id, Ok(seed_outline()));
    (start_fixture(opts(id)).await, calls)
}

pub fn count(counter: &AtomicUsize) -> usize {
    counter.load(Ordering::SeqCst)
}

pub fn forget(id: &str) {
    registry().lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(id);
}

/// A run record of the pair `production`, `playbooks/site.yml`, in the volume `id`.
pub fn record(id: &str, n: u64, hosts: &[&str]) -> RunRecord {
    let mut r = run_record_in(n, "production", hosts);
    r.volume = VolumeId::parse(id).unwrap();
    r
}

pub fn finished(mut r: RunRecord, status: RunStatus, stats: &[(&str, HostStats)]) -> RunRecord {
    r.status = status;
    r.stats = Some(stats.iter().map(|(h, s)| ((*h).to_string(), *s)).collect());
    r
}

pub fn stats(ok: u64, changed: u64, failed: u64, unreachable: u64) -> HostStats {
    HostStats { changed, failed, ignored: 0, ok, rescued: 0, skipped: 0, unreachable }
}

pub fn run_of(n: u64) -> String {
    run_id(n).to_string()
}

pub fn inventory(name: &str) -> InventoryName {
    InventoryName::parse(name).unwrap()
}

pub fn host(name: &str) -> HostName {
    HostName::parse(name).unwrap()
}

pub fn path(text: &str) -> RelPath {
    RelPath::parse(text, 8).unwrap()
}

pub fn mode(apply: bool) -> RunMode {
    if apply { RunMode::Apply } else { RunMode::Check }
}

/// Store a run with the status of `target`. The store takes a record with the status `starting` only
/// (2.22), so the helper makes the changes of 4.36.
pub async fn store_run(f: &Fixture, target: RunRecord, holds: &pupitre_store::types::Holds) {
    use pupitre_store::RunStore;
    let status = target.status;
    // A host that has no row in `run_hosts` is not a host of the run for the store (2.18).
    let mut holds = holds.clone();
    if holds.hosts.is_empty() {
        holds.hosts = target
            .hosts
            .iter()
            .map(|h| pupitre_store::conformance::harness::ssh_host(h.as_str(), h.as_str()))
            .collect();
    }
    let holds = &holds;
    let mut first = target.clone();
    first.status = RunStatus::Starting;
    first.stats = None;
    f.state.runs.create_run(&first, holds, None).await.unwrap();
    let mut path: Vec<RunStatus> = Vec::new();
    match status {
        RunStatus::Starting => {}
        RunStatus::Running => path.push(RunStatus::Running),
        RunStatus::Passed => path.extend([RunStatus::Running, RunStatus::Passed]),
        other => path.push(other),
    }
    let mut at = RunStatus::Starting;
    for next in path {
        let mut step = target.clone();
        step.status = next;
        if next != status {
            step.stats = None;
        }
        f.state.runs.update_run(at, &step, None).await.unwrap();
        at = next;
    }
}
