// SPDX-License-Identifier: MIT OR Apache-2.0
//! The adoption after a restart (4.31), the runs of another node (4.32) and the cleanup (4.33).

mod executor_support;

use std::time::Duration;

use executor_support::*;
use pupitre_core::run::{RunReason, RunStatus};
use pupitre_runner::executor::MetricEvent;
use pupitre_runner::process::{Exit, StopSignal};
use pupitre_store::store::RunStore;

async fn setup() -> (VolumeFixture, Node) {
    let fx = VolumeFixture::new().await;
    let runs = fx.runs().await;
    let node = Node::new(fx.dir.path(), runs, fx.files.clone(), None);
    (fx, node)
}

const STATS_OK: &str = r#"{"v":1,"kind":"stats","hosts":{"web-01":{"changed":0,"failed":0,"ignored":0,"ok":3,"rescued":0,"skipped":0,"unreachable":0}}}"#;
const STATS_BAD: &str = r#"{"v":1,"kind":"stats","hosts":{"web-01":{"changed":0,"failed":1,"ignored":0,"ok":3,"rescued":0,"skipped":0,"unreachable":0}}}"#;

/// A run that a dead node left: `running`, with a pid file and a child that lives.
async fn left_alive(
    node: &Node,
    n: u64,
    events: &[&str],
) -> (pupitre_core::run::RunRecord, pupitre_runner::process::ProcessIdentity) {
    let me = node.seed_node_id();
    let record = create_run(node.runs(), n, None).await;
    let identity = node.process.plant(false);
    node.leave_running(&record.id, &me, Some(&identity)).await;
    let text: String = events.iter().map(|e| format!("{e}\n")).collect();
    std::fs::write(node.folders(&record.id).run.join("events.jsonl"), text).unwrap();
    (record, identity)
}

#[tokio::test]
async fn p4_31_a_child_that_lives_is_adopted_and_its_end_is_read_from_the_stats_event() {
    for (events, status, reason) in [
        (vec![STATS_OK], RunStatus::Passed, None),
        (vec![STATS_BAD], RunStatus::Failed, Some(RunReason::HostFailed)),
        (vec![], RunStatus::Failed, Some(RunReason::LostExit)),
    ] {
        let (_fx, mut node) = setup().await;
        let (record, identity) = left_alive(&node, 1, &events).await;
        node.start().await;
        until("the run is adopted", || async { is_event(&node.log(), "run.adopted") }).await;
        assert!(node.process.spawned().is_empty(), "an adopted run starts no child");
        node.process.finish(identity.pid, Exit::Code(0));
        let done = node.wait_status(&record.id, status).await;
        assert_eq!(done.reason, reason);
        assert_eq!(done.exit_code, None, "the exit code of an adopted child is not readable");
        assert!(node.process.signals().is_empty());
        assert!(!node.folders(&record.id).secrets.exists(), "the private folder goes at the end (4.33)");
        node.stop().await;
    }
}

/// 4.31: a run with no vault has no file `vault-pass`. The node adopts it. A run with a vault and no readable file
/// ends `lost`, because the output is not safe to store.
#[tokio::test]
async fn p4_31_the_file_vault_pass_is_read_only_for_a_run_with_a_vault() {
    let (_fx, mut node) = setup().await;
    let (plain, identity) = left_alive(&node, 1, &[STATS_OK]).await;
    std::fs::remove_file(node.folders(&plain.id).secrets.join("vault-pass")).unwrap();
    let me = node.node_id();
    let sealed = create_run(node.runs(), 2, Some(b"vault-password")).await;
    let other = node.process.plant(false);
    node.leave_running(&sealed.id, &me, Some(&other)).await;
    std::fs::remove_file(node.folders(&sealed.id).secrets.join("vault-pass")).unwrap();
    node.start().await;
    node.wait_status(&sealed.id, RunStatus::Lost).await;
    assert!(node.process.signals().contains(&(other.pid, StopSignal::Term)), "the child of the run with a vault stops");
    node.process.finish(identity.pid, Exit::Code(0));
    node.wait_status(&plain.id, RunStatus::Passed).await;
    assert!(is_event(&node.log(), "run.adopted"));
    // 6.30: the event `run.adopted` has the field `run` and no other field.
    let adopted: Vec<_> = node.log().into_iter().filter(|e| e.name() == "run.adopted").collect();
    assert_eq!(adopted.len(), 1);
    let names: Vec<&str> = adopted[0].fields().into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["run"]);
    node.stop().await;
}

/// 4.31: a run with a vault and a file `vault-pass` of fewer than 8 bytes after the strip (empty, white space only,
/// or short) ends `lost`, and its child stops. Before the fix, the adoption gave the scrubber no value and stored the
/// output unscrubbed.
#[tokio::test]
async fn p4_31_a_vault_pass_file_of_fewer_than_8_bytes_ends_the_run_lost() {
    let (_fx, mut node) = setup().await;
    let me = node.seed_node_id();
    let mut children = Vec::new();
    for (n, content) in [(1u64, b"".as_slice()), (2, b" \t\r\n  "), (3, b"abcdefg\n")] {
        let record = create_run(node.runs(), n, Some(b"vault-password")).await;
        let identity = node.process.plant(false);
        node.leave_running(&record.id, &me, Some(&identity)).await;
        std::fs::write(node.folders(&record.id).secrets.join("vault-pass"), content).unwrap();
        children.push((record.id, identity));
    }
    node.start().await;
    for (id, identity) in &children {
        let done = node.wait_status(id, RunStatus::Lost).await;
        assert_eq!(done.reason, Some(RunReason::ProcessGone));
        assert!(node.process.signals().contains(&(identity.pid, StopSignal::Term)), "the child stops");
    }
    assert!(!is_event(&node.log(), "run.adopted"), "no run is adopted");
    node.stop().await;
}

/// R-R1B-10: the file `vault-pass` of a run holds the stripped password (4.9 step 5), and the adoption strips the white space at both
/// ends again with the function of the start. A file with a line end and spaces gives the same scrubber value, so the
/// output of the adopted run shows `[secret]` for the password. Before the fix the adoption removed one `\n` only.
#[tokio::test]
async fn p4_31_the_adoption_strips_the_vault_pass_file_as_the_start_does() {
    let (_fx, mut node) = setup().await;
    let me = node.seed_node_id();
    let record = create_run(node.runs(), 1, Some(b"vault-password")).await;
    let identity = node.process.plant(false);
    node.leave_running(&record.id, &me, Some(&identity)).await;
    let folders = node.folders(&record.id);
    std::fs::write(folders.secrets.join("vault-pass"), b"  abcdefgh \t\r\n").unwrap();
    std::fs::write(folders.run.join("events.jsonl"), format!("{STATS_OK}\n")).unwrap();
    std::fs::write(folders.run.join("output.log"), b"the password is abcdefgh here\n").unwrap();
    node.start().await;
    until("the run is adopted", || async { is_event(&node.log(), "run.adopted") }).await;
    node.process.finish(identity.pid, Exit::Code(0));
    node.wait_status(&record.id, RunStatus::Passed).await;
    assert_eq!(node.output(&record.id).await, "the password is [secret] here\n");
    node.stop().await;
}

#[tokio::test]
async fn p4_31_the_pump_of_an_adopted_run_reads_from_the_offsets_that_the_store_holds() {
    let (_fx, mut node) = setup().await;
    let first = r#"{"v":1,"kind":"play_start","play":"a"}"#;
    let second = r#"{"v":1,"kind":"play_start","play":"b"}"#;
    let (record, identity) = left_alive(&node, 1, &[first, second, STATS_OK]).await;
    std::fs::write(node.folders(&record.id).run.join("output.log"), b"line one\nline two\n").unwrap();
    // The store holds the first output line and the first event.
    node.runs().append_output(&record.id, 0, b"line one\n", None).await.unwrap();
    node.runs()
        .append_events(
            &record.id,
            1,
            &[br#"{"kind":"play_start","play":"a","seq":1,"t":"2026-01-01T00:00:00.000Z","v":1}"#.to_vec()],
            None,
        )
        .await
        .unwrap();
    node.start().await;
    until("the run is adopted", || async { is_event(&node.log(), "run.adopted") }).await;
    node.process.finish(identity.pid, Exit::Code(0));
    node.wait_status(&record.id, RunStatus::Passed).await;
    assert_eq!(node.output(&record.id).await, "line one\nline two\n");
    let events = node.events(&record.id).await;
    assert_eq!(events.len(), 3, "{events:?}");
    assert!(events[1].contains(r#""play":"b""#) && events[1].contains(r#""seq":2"#));
    node.stop().await;
}

#[tokio::test]
async fn p4_31_a_child_that_is_gone_ends_the_run_lost_with_process_gone() {
    let (_fx, mut node) = setup().await;
    let me = node.seed_node_id();
    // No pid file.
    let a = create_run(node.runs(), 1, None).await;
    node.leave_running(&a.id, &me, None).await;
    // A pid file and a process that ended.
    let b = create_run(node.runs(), 2, None).await;
    let dead = node.process.plant(false);
    node.process.finish(dead.pid, Exit::Code(0));
    node.leave_running(&b.id, &me, Some(&dead)).await;
    // The boot id is another one: the machine restarted.
    let c = create_run(node.runs(), 3, None).await;
    let mut other_boot = node.process.plant(false);
    other_boot.boot_id = "boot-0".to_string();
    node.leave_running(&c.id, &me, Some(&other_boot)).await;
    node.start().await;
    for run in [&a, &b, &c] {
        let done = node.wait_status(&run.id, RunStatus::Lost).await;
        assert_eq!(done.reason, Some(RunReason::ProcessGone));
        assert!(done.finished_at.is_some());
    }
    assert!(is_event(&node.log(), "run.lost"));
    assert!(node.process.spawned().is_empty());
    // 6.31: each run that ends `lost` here counts for the metrics, with its final status.
    let lost: Vec<_> = node.metrics().into_iter().filter(|m| matches!(m, MetricEvent::RunFinished { .. })).collect();
    assert_eq!(lost.len(), 3, "{lost:?}");
    assert!(lost.iter().all(|m| matches!(m, MetricEvent::RunFinished { status: RunStatus::Lost, .. })), "{lost:?}");
    node.stop().await;
}

#[tokio::test]
async fn p4_31_the_broker_and_the_signer_of_a_lost_run_stop() {
    let (_fx, mut node) = setup().await;
    let me = node.seed_node_id();
    let run = create_run(node.runs(), 1, None).await;
    node.leave_running(&run.id, &me, None).await;
    let broker = node.process.plant(false);
    let signer = node.process.plant(false);
    write_pid(&node.folders(&run.id).run.join("broker.pid"), &broker);
    write_pid(&node.folders(&run.id).run.join("signer.pid"), &signer);
    node.start().await;
    node.wait_status(&run.id, RunStatus::Lost).await;
    let signals = node.process.signals();
    assert!(signals.contains(&(broker.pid, StopSignal::Term)) && signals.contains(&(signer.pid, StopSignal::Term)));
    node.stop().await;
}

#[tokio::test]
async fn p4_31_a_record_with_a_wrong_mac_is_not_adopted_and_its_child_stops() {
    let (fx, mut node) = setup().await;
    let (record, identity) = left_alive(&node, 1, &[STATS_OK]).await;
    let mut changed = node.run(&record.id).await;
    changed.command.push_str(" --tags all");
    fx.harness.replace_record_outside(&record.id, &changed.canonical_bytes()).await.unwrap();
    node.start().await;
    let done = node.wait_status(&record.id, RunStatus::Failed).await;
    assert_eq!(done.reason, Some(RunReason::RecordNotAuthentic));
    assert!(node.process.signals().contains(&(identity.pid, StopSignal::Term)), "the child of the pid file stops");
    assert!(!is_event(&node.log(), "run.adopted"));
    // 6.30: the refusal at the adoption writes `store.mac_invalid` with the result `mac`.
    let mac: Vec<_> = node.log().into_iter().filter(|e| e.name() == "store.mac_invalid").collect();
    assert_eq!(
        mac,
        [pupitre_core::log_event::LogEvent::StoreMacInvalid { run: record.id.to_string(), result: "mac".to_string() }]
    );
    node.stop().await;
}

#[tokio::test]
async fn p4_31_a_starting_run_with_a_pid_file_is_adopted_and_one_without_is_started() {
    let (_fx, mut node) = setup().await;
    let me = node.seed_node_id();
    let a = create_run(node.runs(), 1, None).await;
    let identity = node.process.plant(false);
    let mut with_node = node.run(&a.id).await;
    with_node.node = Some(me.clone());
    node.runs().update_run(RunStatus::Starting, &with_node, None).await.unwrap();
    std::fs::create_dir_all(node.folders(&a.id).run).unwrap();
    write_pid(&node.folders(&a.id).run.join("pid"), &identity);
    std::fs::write(node.folders(&a.id).run.join("events.jsonl"), format!("{STATS_OK}\n")).unwrap();
    std::fs::create_dir_all(&node.folders(&a.id).secrets).unwrap();
    std::fs::write(node.folders(&a.id).secrets.join("vault-pass"), b"x").unwrap();
    // A run of this node with no pid file (the node stopped before the child): the loop takes it again.
    let b = create_run(node.runs(), 2, None).await;
    let mut with_node = node.run(&b.id).await;
    with_node.node = Some(me);
    node.runs().update_run(RunStatus::Starting, &with_node, None).await.unwrap();
    node.start().await;
    node.wait_status(&b.id, RunStatus::Passed).await;
    // The adopted run `starting` goes to `running` at once.
    node.wait_status(&a.id, RunStatus::Running).await;
    node.process.finish(identity.pid, Exit::Code(0));
    node.wait_status(&a.id, RunStatus::Passed).await;
    node.stop().await;
}

/// 4.17, 4.31: the run hash is final at step 4 of 4.8. A restart between the start of the child and the write of
/// `running` leaves a `starting` run. The adoption gives the hash of `<run>/manifest.json` to the record.
#[tokio::test]
async fn p4_31_an_adopted_starting_run_gets_the_run_hash_of_its_manifest() {
    let (_fx, mut node) = setup().await;
    let me = node.seed_node_id();
    let a = create_run(node.runs(), 1, None).await;
    let identity = node.process.plant(false);
    let mut with_node = node.run(&a.id).await;
    with_node.node = Some(me);
    node.runs().update_run(RunStatus::Starting, &with_node, None).await.unwrap();
    let folders = node.folders(&a.id);
    std::fs::create_dir_all(&folders.run).unwrap();
    write_pid(&folders.run.join("pid"), &identity);
    let manifest = br#"{"files":{},"format":1}"#;
    std::fs::write(folders.manifest(), manifest).unwrap();
    std::fs::write(folders.run.join("events.jsonl"), format!("{STATS_OK}\n")).unwrap();
    std::fs::create_dir_all(&folders.secrets).unwrap();
    node.start().await;
    let running = node.wait_status(&a.id, RunStatus::Running).await;
    let expected = pupitre_core::manifest::hash_of_bytes(manifest).to_string();
    assert_eq!(running.run_hash.as_deref(), Some(expected.as_str()));
    node.process.finish(identity.pid, Exit::Code(0));
    let done = node.wait_status(&a.id, RunStatus::Passed).await;
    assert_eq!(done.run_hash.as_deref(), Some(expected.as_str()), "the end keeps the hash");
    node.stop().await;
}

#[tokio::test]
async fn p4_32_a_run_of_another_node_ends_lost_with_node_changed_after_the_grace() {
    let (_fx, mut node) = setup().await;
    let record = create_run(node.runs(), 1, None).await;
    let identity = node.process.plant(false);
    node.leave_running(&record.id, "another-node", Some(&identity)).await;
    node.start().await;
    let done = node.wait_status(&record.id, RunStatus::Lost).await;
    assert_eq!(done.reason, Some(RunReason::NodeChanged));
    assert!(node.process.signals().is_empty(), "the processes of another node are not on this machine");
    node.stop().await;
}

/// 6.30: a run of another node whose record has no valid MAC ends `failed` with `record_not_authentic` at the
/// sweep of 4.32, and the sweep writes `store.mac_invalid` with the result `mac`.
#[tokio::test]
async fn p4_32_a_run_of_another_node_with_a_wrong_mac_ends_failed_and_writes_the_event() {
    let (fx, mut node) = setup().await;
    let record = create_run(node.runs(), 1, None).await;
    node.leave_running(&record.id, "another-node", None).await;
    let mut changed = node.run(&record.id).await;
    changed.command.push_str(" --tags all");
    fx.harness.replace_record_outside(&record.id, &changed.canonical_bytes()).await.unwrap();
    node.start().await;
    let done = node.wait_status(&record.id, RunStatus::Failed).await;
    assert_eq!(done.reason, Some(RunReason::RecordNotAuthentic));
    let mac: Vec<_> = node.log().into_iter().filter(|e| e.name() == "store.mac_invalid").collect();
    assert_eq!(
        mac,
        [pupitre_core::log_event::LogEvent::StoreMacInvalid { run: record.id.to_string(), result: "mac".to_string() }]
    );
    node.stop().await;
}

#[tokio::test]
async fn p4_32_the_grace_is_the_lease_time_plus_the_cancel_grace() {
    let (_fx, mut node) = setup().await;
    node.settings.cancel_grace = Duration::from_millis(800);
    let record = create_run(node.runs(), 1, None).await;
    node.leave_running(&record.id, "another-node", None).await;
    node.start().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(node.run(&record.id).await.status, RunStatus::Running, "the run stays until the grace ends");
    node.wait_status(&record.id, RunStatus::Lost).await;
    node.stop().await;
}

#[tokio::test]
async fn p4_33_the_start_removes_the_private_folders_the_plan_folders_and_the_folders_of_unknown_runs() {
    let (_fx, mut node) = setup().await;
    let (adopted, identity) = left_alive(&node, 1, &[STATS_OK]).await;
    let secrets = node.settings.secrets_dir.clone();
    let runs_dir = node.settings.work_dir.join("runs");
    // A private folder of a run that nobody follows.
    let stale = secrets.join(id(9).to_string());
    std::fs::create_dir_all(stale.join("ssh")).unwrap();
    // The folder of a run that the store does not hold.
    let unknown = runs_dir.join(id(8).to_string());
    std::fs::create_dir_all(unknown.join("snapshot")).unwrap();
    // The folder of a run that the store holds, and that waits for a runner node.
    let waiting = create_run_with(node.runs(), 2, None, |r| r.node = Some("another-node".to_string())).await;
    let kept = runs_dir.join(waiting.id.to_string());
    std::fs::create_dir_all(&kept).unwrap();
    // A plan folder that a stop of the process left.
    let plan = node.settings.work_dir.join("plans/old");
    std::fs::create_dir_all(&plan).unwrap();
    node.start().await;
    until("the run is adopted", || async { is_event(&node.log(), "run.adopted") }).await;
    assert!(!stale.exists(), "the private folder of no adopted run goes");
    assert!(!unknown.exists(), "the folder of a run that the store lacks goes");
    assert!(kept.exists(), "the folder of a run that the store holds stays");
    assert!(node.folders(&adopted.id).secrets.exists(), "the private folder of an adopted run stays");
    assert!(!plan.exists(), "the plan folder goes");
    node.process.finish(identity.pid, Exit::Code(0));
    node.stop().await;
}

/// 4.31: a folder below `<runner.work_dir>/runs` whose run the store does not give is not adopted. The node
/// stops its child, its broker and its signer, then removes the folder. A folder of a run that the store holds stays.
#[tokio::test]
async fn p4_31_the_processes_of_a_folder_with_no_run_stop_and_the_folder_goes() {
    let (_fx, mut node) = setup().await;
    let child = node.process.plant(false);
    let broker = node.process.plant(false);
    let signer = node.process.plant(false);
    let unknown = node.folders(&id(8));
    std::fs::create_dir_all(&unknown.run).unwrap();
    write_pid(&unknown.run.join("pid"), &child);
    write_pid(&unknown.run.join("broker.pid"), &broker);
    write_pid(&unknown.run.join("signer.pid"), &signer);
    // A run of the store, for another node: its folder stays, and no process of it stops.
    let waiting = create_run_with(node.runs(), 2, None, |r| r.node = Some("another-node".to_string())).await;
    let kept = node.folders(&waiting.id).run;
    std::fs::create_dir_all(&kept).unwrap();
    let bystander = node.process.plant(false);
    write_pid(&kept.join("pid"), &bystander);
    node.start().await;
    until("the folder goes", || async { !unknown.run.exists() }).await;
    let signals = node.process.signals();
    for pid in [child.pid, broker.pid, signer.pid] {
        assert!(signals.contains(&(pid, StopSignal::Term)), "the process {pid} stops: {signals:?}");
    }
    assert!(!signals.iter().any(|(pid, _)| *pid == bystander.pid));
    assert!(kept.exists());
    node.stop().await;
}

#[tokio::test]
async fn p4_33_the_shared_memory_keeps_the_entries_while_a_run_is_active_and_removes_them_after() {
    let (_fx, mut node) = setup().await;
    let (record, identity) = left_alive(&node, 1, &[STATS_OK]).await;
    let shm = node.root.join("shm");
    std::fs::write(shm.join("entry-a"), b"x").unwrap();
    node.start().await;
    until("the run is adopted", || async { is_event(&node.log(), "run.adopted") }).await;
    // The run started long ago: the new entry has a change time after its start. It stays.
    assert!(shm.join("entry-a").exists());
    node.process.finish(identity.pid, Exit::Code(0));
    node.wait_status(&record.id, RunStatus::Passed).await;
    // With no active run, each entry of the user goes after the end of the run.
    until("the entry goes", || async { !shm.join("entry-a").exists() }).await;
    node.stop().await;
}

#[tokio::test]
async fn p4_33_the_cleanup_after_a_run_keeps_the_newest_runs_and_removes_the_folders_of_the_others() {
    let (_fx, mut node) = setup().await;
    node.settings.runs_keep = 1;
    node.start().await;
    let mut ids = Vec::new();
    for n in 1..=3 {
        let record = create_run(node.runs(), n, None).await;
        node.wake.wake();
        node.wait_status(&record.id, RunStatus::Passed).await;
        ids.push(record.id);
    }
    until("the old runs go", || async { node.runs().get_run(&ids[0]).await.is_err() }).await;
    assert!(node.runs().get_run(&ids[2]).await.is_ok(), "the newest run stays");
    until("the folder of the old run goes", || async { !node.folders(&ids[0]).run.exists() }).await;
    assert!(node.folders(&ids[2]).run.exists());
    node.stop().await;
}
