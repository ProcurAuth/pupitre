// SPDX-License-Identifier: MIT OR Apache-2.0
//! The node id, the seal key and the lease of the runner node on the profile `volume` (4.7, 2.21, 7.8, 4.37).

mod executor_support;

use std::time::Duration;

use executor_support::*;
use pupitre_core::log_event::LogEvent;
use pupitre_core::run::RunStatus;
use pupitre_runner::ExecutorError;
use pupitre_runner::executor::is_uuid;
use pupitre_store::store::RunStore;
use pupitre_store::types::{LeaseOutcome, SealKey};

async fn setup() -> (VolumeFixture, Node) {
    let fx = VolumeFixture::new().await;
    let runs = fx.runs().await;
    let node = Node::new(fx.dir.path(), runs, fx.files.clone(), None);
    (fx, node)
}

#[tokio::test]
async fn p4_7_the_node_id_is_a_uuid_in_a_file_with_the_mode_0600_and_stays_after_a_restart() {
    use std::os::unix::fs::PermissionsExt;
    let (_fx, mut node) = setup().await;
    node.start().await;
    let first = node.node_id();
    assert!(is_uuid(&first), "{first}");
    let path = node.settings.work_dir.join("node-id");
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    node.stop().await;
    node.start().await;
    assert_eq!(node.node_id(), first, "the same id after a restart");
    node.stop().await;
}

#[tokio::test]
async fn p4_7_a_node_id_file_that_is_not_a_uuid_stops_the_start() {
    let (_fx, node) = setup().await;
    std::fs::write(node.settings.work_dir.join("node-id"), "not-a-uuid\n").unwrap();
    let result = pupitre_runner::executor::start_executor_with(
        node.settings.clone(),
        node.stores.clone(),
        node.wake.clone(),
        node.process.clone(),
        node.parts.clone(),
        options(&node.root, node.sink.clone()),
    )
    .await;
    let Err(ExecutorError(text)) = result else { panic!("the start must stop") };
    assert!(text.starts_with("runner.work_dir: expected a UUID in the file node-id"), "{text}");
}

#[tokio::test]
async fn p4_37_start_executor_runs_the_checks_of_7_8_before_it_serves() {
    let (_fx, node) = setup().await;
    // The known hosts file of the settings does not exist.
    let result =
        pupitre_runner::start_executor(node.settings.clone(), node.stores.clone(), node.wake.clone(), 16).await;
    let Err(ExecutorError(text)) = result else { panic!("the start must stop") };
    assert!(text.starts_with("runner.known_hosts_file: "), "{text}");
}

#[tokio::test]
async fn p4_7_the_node_makes_its_seal_key_at_start_and_a_lease_move_makes_another() {
    let (_fx, mut node) = setup().await;
    node.start().await;
    assert_eq!(node.parts.config.lock().unwrap().keys, 1, "one key at the take of the lease");
    let log = node.log();
    let key_ids: Vec<&String> = log
        .iter()
        .filter_map(|e| match e {
            LogEvent::RunnerSealKey { seal_key_id } => Some(seal_key_id),
            _ => None,
        })
        .collect();
    assert_eq!(key_ids.len(), 1);
    assert_eq!(key_ids[0].len(), 64, "the key id is 64 characters");
    let stored = node.runs().read_seal_key().await.unwrap();
    assert_eq!(stored.map(|k| k.key_id), Some(key_ids[0].clone()), "the lease holds the public key (2.21)");
    // Another holder takes the lease. The node takes it back at its next write that the store refuses.
    let seal = SealKey { key_id: "e".repeat(64), public_key: [9; 32] };
    node.runs().acquire_lease("intruder", Duration::from_secs(30), &seal).await.unwrap();
    node.process.push(Script::passes());
    let record = create_run(node.runs(), 1, None).await;
    node.wake.wake();
    node.wait_status(&record.id, RunStatus::Passed).await;
    // The memory lease of the profile `volume` has no lease time: the event `runner.lease_taken` is not written (6.30).
    assert_eq!(count_events(&node.log(), "runner.seal_key"), 2);
    assert_eq!(node.parts.config.lock().unwrap().keys, 2, "a new term makes a new seal key");
    node.stop().await;
}

/// 6.30: the event `runner.lease_taken` needs a lease time. The profile `volume` has none: its memory lease is
/// no event, and the node still writes `runner.seal_key` at the take. A node with `runner.lease_ttl` writes both.
#[tokio::test]
async fn p6_30_the_event_lease_taken_is_written_only_with_a_lease_time() {
    let (_fx, mut node) = setup().await;
    node.start().await;
    assert_eq!(count_events(&node.log(), "runner.lease_taken"), 0);
    assert_eq!(count_events(&node.log(), "runner.seal_key"), 1);
    node.stop().await;
    let fx = VolumeFixture::new().await;
    let runs = fx.runs().await;
    let mut node = Node::new(fx.dir.path(), runs, fx.files.clone(), Some(Duration::from_secs(3)));
    node.start().await;
    assert_eq!(count_events(&node.log(), "runner.lease_taken"), 1);
    assert_eq!(count_events(&node.log(), "runner.seal_key"), 1);
    node.stop().await;
}

#[tokio::test]
async fn p4_7_the_stop_gives_the_lease_back_and_the_generation_never_goes_back() {
    let (_fx, mut node) = setup().await;
    node.start().await;
    node.stop().await;
    // The lease is free, so another holder gets the next generation.
    let seal = SealKey { key_id: "e".repeat(64), public_key: [9; 32] };
    let LeaseOutcome::Acquired { generation } =
        node.runs().acquire_lease("other", Duration::from_secs(30), &seal).await.unwrap()
    else {
        panic!("the lease is free after the stop")
    };
    assert_eq!(generation, 2);
    assert_eq!(node.runs().read_seal_key().await.unwrap().map(|k| k.key_id), Some("e".repeat(64)));
}

#[tokio::test]
async fn p4_7_a_stop_of_the_handle_waits_at_most_the_grace() {
    let (_fx, mut node) = setup().await;
    node.start().await;
    let started = std::time::Instant::now();
    node.handle.take().unwrap().stop(Duration::from_secs(5)).await;
    assert!(started.elapsed() < Duration::from_secs(2), "the loop ends at once");
}

#[tokio::test]
async fn p4_7_a_wake_starts_the_steps_before_the_poll_period() {
    let (_fx, mut node) = setup().await;
    node.start().await;
    let record = create_run(node.runs(), 1, None).await;
    // The poll period of the tests is 30 ms: a wake or the poll takes the run quickly.
    node.wake.wake();
    node.wait_status(&record.id, RunStatus::Passed).await;
    node.stop().await;
}
