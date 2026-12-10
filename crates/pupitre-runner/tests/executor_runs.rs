// SPDX-License-Identifier: MIT OR Apache-2.0
//! The runner loop on the profile `volume` (4.7, 4.8, 4.28 to 4.30, 4.34, 4.36) with a fake process
//! control and fake parts of a run.

mod executor_support;

use std::time::Duration;

use executor_support::*;
use pupitre_core::run::{RunReason, RunStatus};
use pupitre_runner::executor::{Failure, MetricEvent};
use pupitre_runner::process::{Exit, StopSignal};
use pupitre_store::store::RunStore;

const PASSWORD: &[u8] = b"vault-password";

async fn setup(ttl: Option<Duration>) -> (VolumeFixture, Node) {
    let fx = VolumeFixture::new().await;
    let runs = fx.runs().await;
    let node = Node::new(fx.dir.path(), runs, fx.files.clone(), ttl);
    (fx, node)
}

/// Make a run, start the node, and wait for the final status.
async fn run_to_end(node: &mut Node, n: u64, script: Script, status: RunStatus) -> pupitre_core::run::RunRecord {
    node.process.push(script);
    let record = create_run(node.runs(), n, None).await;
    node.start().await;
    let done = node.wait_status(&record.id, status).await;
    node.stop().await;
    done
}

#[tokio::test]
async fn p4_28_a_run_passes_and_the_record_gets_its_end() {
    let (_fx, mut node) = setup(None).await;
    let script = Script {
        output: b"hello\n".to_vec(),
        events: vec![
            r#"{"v":1,"kind":"play_start","play":"Web"}"#.to_string(),
            r#"{"v":1,"kind":"stats","hosts":{"web-01":{"changed":1,"failed":0,"ignored":0,"ok":2,"rescued":0,"skipped":0,"unreachable":0}}}"#.to_string(),
        ],
        exit: Some((Duration::from_millis(50), Exit::Code(0))),
        ..Script::default()
    };
    let done = run_to_end(&mut node, 1, script, RunStatus::Passed).await;
    assert_eq!(done.reason, None);
    assert_eq!(done.exit_code, Some(0));
    assert_eq!(done.node.as_deref(), Some(node.node_id().as_str()));
    assert!(done.started_at.is_some() && done.finished_at.is_some());
    assert!(done.run_hash.is_some());
    assert_eq!(done.stats.as_ref().map(|s| s["web-01"].changed), Some(1));
    assert_eq!(node.output(&done.id).await, "hello\n");
    let events = node.events(&done.id).await;
    assert_eq!(events.len(), 2);
    assert!(events[0].contains(r#""kind":"play_start""#) && events[0].contains(r#""seq":1"#), "{events:?}");
    assert_eq!(node.steps(), ["write_copy", "plan", "check_refused", "check_values", "prepare_child", "spawn"]);
    let log = node.log();
    assert!(is_event(&log, "run.started") && is_event(&log, "run.finished"));
}

#[tokio::test]
async fn p4_28_each_exit_code_gives_its_reason() {
    for (n, code, reason) in [
        (1, 2, RunReason::ExitCode),
        (2, 125, RunReason::SandboxFailed),
        (3, 126, RunReason::SpawnFailed),
        (4, 127, RunReason::SpawnFailed),
    ] {
        let (_fx, mut node) = setup(None).await;
        let done = run_to_end(&mut node, n, Script::exits(code), RunStatus::Failed).await;
        assert_eq!(done.reason, Some(reason), "exit {code}");
        assert_eq!(done.exit_code, Some(i64::from(code)));
    }
}

#[tokio::test]
async fn p4_28_a_child_that_ends_by_a_signal_fails_with_exit_code() {
    let (_fx, mut node) = setup(None).await;
    let script = Script { exit: Some((Duration::ZERO, Exit::Signal(11))), ..Script::default() };
    let done = run_to_end(&mut node, 1, script, RunStatus::Failed).await;
    assert_eq!(done.reason, Some(RunReason::ExitCode));
    assert_eq!(done.exit_code, None);
}

#[tokio::test]
async fn p4_28_a_spawn_that_fails_gives_spawn_failed() {
    let (_fx, mut node) = setup(None).await;
    let script = Script { fail_spawn: true, ..Script::default() };
    let done = run_to_end(&mut node, 1, script, RunStatus::Failed).await;
    assert_eq!(done.reason, Some(RunReason::SpawnFailed));
    assert!(node.output(&done.id).await.contains("start the child"));
}

#[tokio::test]
async fn p4_28_a_step_of_the_start_that_fails_ends_the_run_with_its_reason() {
    type Change = Box<dyn Fn(&FakeParts)>;
    let cases: Vec<(RunReason, Change, &str)> = vec![
        (
            RunReason::FileRefused,
            Box::new(|p| {
                p.set(|c| {
                    c.write_copy = Some(Failure::new(RunReason::FileRefused, "the file a.yml line 3 breaks the rule R"))
                })
            }),
            "a.yml",
        ),
        (
            RunReason::SnapshotFailed,
            Box::new(|p| p.set(|c| c.write_copy = Some(Failure::new(RunReason::SnapshotFailed, "no space")))),
            "no space",
        ),
        (
            RunReason::FileRefused,
            Box::new(|p| {
                p.set(|c| {
                    c.check_refused =
                        Some(Failure::new(RunReason::FileRefused, "the file b.yml line 7 breaks the rule R"))
                })
            }),
            "b.yml",
        ),
        (RunReason::SpawnFailed, Box::new(|p| p.set(|c| c.block_rules = true)), "write the rules of the sandbox"),
        (
            RunReason::InvalidValues,
            Box::new(|p| p.set(|c| c.check_values = Some("the variable env is not valid".into()))),
            "variable env",
        ),
        (
            RunReason::SandboxFailed,
            Box::new(|p| p.set(|c| c.prepare = Some(Failure::new(RunReason::SandboxFailed, "no landlock")))),
            "no landlock",
        ),
    ];
    for (i, (reason, change, text)) in cases.into_iter().enumerate() {
        let (_fx, mut node) = setup(None).await;
        change(&node.parts);
        let record = create_run(node.runs(), 1 + i as u64, None).await;
        node.start().await;
        let done = node.wait_status(&record.id, RunStatus::Failed).await;
        assert_eq!(done.reason, Some(reason));
        assert!(node.output(&done.id).await.contains(text), "{reason:?}");
        assert!(node.process.spawned().is_empty(), "no child after a fault of the start");
        node.stop().await;
    }
}

#[tokio::test]
async fn p4_8_the_sealed_inputs_leave_the_store_before_the_plan_and_no_secret_is_on_disk_then() {
    let (_fx, mut node) = setup(None).await;
    let record = create_run_with(node.runs(), 1, Some(PASSWORD), |_| {}).await;
    node.start().await;
    let done = node.wait_status(&record.id, RunStatus::Passed).await;
    node.stop().await;
    assert_eq!(
        node.steps(),
        ["open_inputs", "write_copy", "plan", "check_refused", "check_values", "prepare_child", "spawn"]
    );
    let saw = node.parts.config.lock().unwrap().plan_saw.clone();
    assert_eq!(saw.inputs_in_store, Some(false), "the plan step finds no sealed input in the store");
    assert!(!saw.secret_on_disk, "no file holds the vault password while the plan helper runs");
    assert_eq!(node.parts.config.lock().unwrap().vault_seen.as_deref(), Some(PASSWORD));
    assert!(node.runs().take_inputs(&done.id, None).await.unwrap().is_none());
    assert!(node.log().iter().any(|e| e.name() == "run.inputs_opened"));
    // 4.33: the private folder goes at the end of the run.
    assert!(!node.folders(&done.id).secrets.exists());
}

#[tokio::test]
async fn p4_9_the_sealed_inputs_have_three_failures() {
    // A blob that the seal cannot open.
    let (_fx, mut node) = setup(None).await;
    let r1 = create_run_with(node.runs(), 1, Some(fake_parts::UNREADABLE), |_| {}).await;
    // A password with fewer than 8 bytes.
    let r2 = create_run_with(node.runs(), 2, Some(b"short"), |_| {}).await;
    // A run with a vault password and no sealed input.
    let r3 = create_run_with(node.runs(), 3, None, |r| r.vault = true).await;
    // A sealed input for a run with no vault password.
    let r4 = create_run(node.runs(), 4, None).await;
    node.runs()
        .create_run(
            &{
                let mut r = pupitre_store::conformance::harness::run_record(5, &["web-01"]);
                r.vault = false;
                r
            },
            &pupitre_store::conformance::harness::holds(
                false,
                vec![pupitre_store::conformance::harness::local_host("web-01")],
                100,
            ),
            Some(&pupitre_store::types::SealedInput { key_id: "k".repeat(64), sealed: b"some-blob-bytes".to_vec() }),
        )
        .await
        .unwrap();
    node.start().await;
    for (id, reason) in [
        (r1.id, RunReason::SealedUnreadable),
        (r2.id, RunReason::SecretTooShort),
        (r3.id, RunReason::InputsExpired),
        (id(5), RunReason::SealedUnreadable),
    ] {
        let done = node.wait_status(&id, RunStatus::Failed).await;
        assert_eq!(done.reason, Some(reason));
    }
    node.wait_status(&r4.id, RunStatus::Passed).await;
    assert!(node.process.spawned().len() == 1, "only the run with no fault starts a child");
    node.stop().await;
}

/// 4.8 step 1, 7.13 item 33: a copy of an old `starting` record that someone puts again in the store does not run.
/// The profile `volume` has the bound of 2 minutes. The run ends `inputs_expired` with the event `run.inputs_expired`, and
/// it starts no child. A record that is younger than the bound runs.
#[tokio::test]
async fn p4_8_a_record_older_than_the_bound_of_the_claim_ends_inputs_expired() {
    use pupitre_core::time::UtcMillis;
    let (_fx, mut node) = setup(None).await;
    let now = UtcMillis::now().0;
    let old = create_run_with(node.runs(), 1, None, |r| r.created_at = UtcMillis(now - 3 * 60_000)).await;
    let young = create_run_with(node.runs(), 2, None, |r| r.created_at = UtcMillis(now - 60_000)).await;
    node.start().await;
    let done = node.wait_status(&old.id, RunStatus::Failed).await;
    assert_eq!(done.reason, Some(RunReason::InputsExpired));
    node.wait_status(&young.id, RunStatus::Passed).await;
    assert_eq!(node.process.spawned().len(), 1, "only the young record starts a child");
    assert_eq!(count_events(&node.log(), "run.inputs_expired"), 1);
    node.stop().await;
}

/// 4.9 step 5, 4.26: the password loses its ASCII white space at both ends before the rule of 8 bytes. The
/// stripped value goes to the vault password file and to the scrubber. `"   abcdefgh  "` runs. `"  abc   "` has 8 bytes
/// as sealed and 3 after the strip: `secret_too_short`.
#[tokio::test]
async fn p4_9_the_password_is_stripped_before_the_rule_of_8_bytes() {
    let (_fx, mut node) = setup(None).await;
    let runs = create_run_with(node.runs(), 1, Some(b"   abcdefgh  "), |_| {}).await;
    let short = create_run_with(node.runs(), 2, Some(b"  abc   "), |_| {}).await;
    node.start().await;
    node.wait_status(&runs.id, RunStatus::Passed).await;
    let done = node.wait_status(&short.id, RunStatus::Failed).await;
    assert_eq!(done.reason, Some(RunReason::SecretTooShort));
    assert_eq!(node.parts.config.lock().unwrap().vault_seen.as_deref(), Some(b"abcdefgh".as_slice()));
    node.stop().await;
}

#[tokio::test]
async fn p4_8_a_record_with_a_wrong_mac_ends_record_not_authentic_before_each_other_step() {
    let fx = VolumeFixture::new().await;
    let runs = fx.runs().await;
    let mut node = Node::new(fx.dir.path(), runs.clone(), fx.files.clone(), None);
    let record = create_run_with(&runs, 1, Some(PASSWORD), |_| {}).await;
    let mut changed = runs.get_run(&record.id).await.unwrap();
    changed.command.push_str(" --tags all");
    fx.harness.replace_record_outside(&record.id, &changed.canonical_bytes()).await.unwrap();
    node.start().await;
    let done = node.wait_status(&record.id, RunStatus::Failed).await;
    assert_eq!(done.reason, Some(RunReason::RecordNotAuthentic));
    // Step 1 is before the open of the sealed inputs, so no step of the run ran.
    assert!(node.steps().is_empty(), "{:?}", node.steps());
    // 6.30: the refusal writes `store.mac_invalid` with the result `mac`, one time for the run.
    let mac: Vec<_> = node.log().into_iter().filter(|e| e.name() == "store.mac_invalid").collect();
    assert_eq!(mac.len(), 1, "{mac:?}");
    assert_eq!(
        mac[0],
        pupitre_core::log_event::LogEvent::StoreMacInvalid { run: record.id.to_string(), result: "mac".to_string() }
    );
    node.stop().await;
}

#[tokio::test]
async fn p4_22_a_host_without_a_pinned_key_ends_the_run_host_key_missing() {
    let (fx, mut node) = setup(None).await;
    pin_hosts(fx.dir.path(), &["db-01"]);
    let record = create_run_with(node.runs(), 1, None, |r| {
        r.users.insert("web-01".to_string(), "deploy".to_string());
    })
    .await;
    node.start().await;
    let done = node.wait_status(&record.id, RunStatus::Failed).await;
    assert_eq!(done.reason, Some(RunReason::HostKeyMissing));
    assert!(node.output(&record.id).await.contains("web-01"));
    assert!(node.process.spawned().is_empty());
    node.stop().await;
}

#[tokio::test]
async fn p4_8_a_run_with_an_ssh_host_starts_its_helpers_before_the_child_and_gives_them_the_pid() {
    let (fx, mut node) = setup(None).await;
    pin_hosts(fx.dir.path(), &["web-01"]);
    let record = create_run_with(node.runs(), 1, None, |r| {
        r.users.insert("web-01".to_string(), "deploy".to_string());
    })
    .await;
    node.start().await;
    node.wait_status(&record.id, RunStatus::Passed).await;
    node.stop().await;
    assert_eq!(
        node.steps(),
        ["write_copy", "plan", "check_refused", "check_values", "prepare_child", "start_helpers", "spawn"]
    );
    assert_eq!(node.parts.attached.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn p4_8_a_failed_plan_does_not_stop_the_run_and_a_helper_that_cannot_start_does() {
    let (_fx, mut node) = setup(None).await;
    node.parts.set(|c| {
        c.plan = Some(pupitre_runner::PlanFailure { reason: pupitre_runner::PlanFailReason::SpawnFailed, limit: None })
    });
    let record = create_run(node.runs(), 1, None).await;
    node.start().await;
    node.wait_status(&record.id, RunStatus::Passed).await;
    assert!(node.log().iter().any(|e| e.name() == "plan.failed"));
    assert!(node.output(&record.id).await.contains("the plan of the run failed"));
    node.stop().await;
}

/// 6.31: the runner node gives its metrics hook one event for the plan of a run (step 5 of 4.8) and one for each run
/// that reaches a final status, after the store holds the final record. Before the hook existed, nothing counted them.
#[tokio::test]
async fn p6_31_the_metrics_hook_gets_the_plan_and_the_final_status_of_a_run() {
    let (_fx, mut node) = setup(None).await;
    let done = run_to_end(&mut node, 1, Script::passes(), RunStatus::Passed).await;
    let seen = node.metrics();
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert!(matches!(seen[0], MetricEvent::Plan { status: "complete", .. }), "{seen:?}");
    assert_eq!(seen[1], MetricEvent::RunFinished { mode: done.mode, status: RunStatus::Passed });
    // A plan that fails counts as `failed`, and a run that the Stop ends counts as `canceled`.
    let (_fx, mut node) = setup(None).await;
    node.parts.set(|c| {
        c.plan = Some(pupitre_runner::PlanFailure { reason: pupitre_runner::PlanFailReason::SpawnFailed, limit: None })
    });
    node.process.push(Script::runs());
    let record = create_run(node.runs(), 1, None).await;
    node.start().await;
    node.wait_status(&record.id, RunStatus::Running).await;
    assert!(node.runs().request_stop(&record.id).await.unwrap());
    node.wake.wake();
    node.wait_status(&record.id, RunStatus::Canceled).await;
    node.stop().await;
    let seen = node.metrics();
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert!(matches!(seen[0], MetricEvent::Plan { status: "failed", .. }), "{seen:?}");
    assert!(matches!(seen[1], MetricEvent::RunFinished { status: RunStatus::Canceled, .. }), "{seen:?}");
}

/// 6.31: a run with a plan that the helper marks `partial` counts as `partial`.
#[tokio::test]
async fn p6_31_a_partial_plan_counts_as_partial() {
    let (_fx, mut node) = setup(None).await;
    node.parts.set(|c| c.plan_bytes = Some(br#"{"status":"partial"}"#.to_vec()));
    run_to_end(&mut node, 1, Script::passes(), RunStatus::Passed).await;
    assert!(matches!(node.metrics()[0], MetricEvent::Plan { status: "partial", .. }), "{:?}", node.metrics());
}

#[tokio::test]
async fn p4_21_the_helpers_that_cannot_start_end_the_run_spawn_failed() {
    let (fx, mut node) = setup(None).await;
    pin_hosts(fx.dir.path(), &["web-01"]);
    node.parts.set(|c| c.start_helpers = Some(Failure::new(RunReason::SpawnFailed, "the broker does not start")));
    let record = create_run_with(node.runs(), 1, None, |r| {
        r.users.insert("web-01".to_string(), "deploy".to_string());
    })
    .await;
    node.start().await;
    let done = node.wait_status(&record.id, RunStatus::Failed).await;
    assert_eq!(done.reason, Some(RunReason::SpawnFailed));
    assert!(node.process.spawned().is_empty());
    node.stop().await;
}

#[tokio::test]
async fn p4_34_the_runner_starts_only_its_own_binary() {
    let (_fx, mut node) = setup(None).await;
    *node.parts.program.lock().unwrap() = "/bin/sh".into();
    let record = create_run(node.runs(), 1, None).await;
    node.start().await;
    let done = node.wait_status(&record.id, RunStatus::Failed).await;
    assert_eq!(done.reason, Some(RunReason::SpawnFailed));
    assert!(node.process.spawned().is_empty(), "the shell never starts");
    node.stop().await;
}

#[tokio::test]
async fn p4_25_a_task_with_a_module_outside_the_list_stops_the_run() {
    let (_fx, mut node) = setup(None).await;
    node.process.push(Script {
        events: vec![
            r#"{"v":1,"kind":"task_start","task":"ok","action":"ansible.builtin.copy"}"#.to_string(),
            r#"{"v":1,"kind":"task_start","task":"bad","action":"ansible.builtin.shell"}"#.to_string(),
        ],
        ..Script::runs()
    });
    let record = create_run(node.runs(), 1, None).await;
    node.start().await;
    let done = node.wait_status(&record.id, RunStatus::Failed).await;
    assert_eq!(done.reason, Some(RunReason::ModuleRefused));
    assert!(node.output(&record.id).await.contains("ansible.builtin.shell"));
    assert!(node.process.signals().iter().any(|(_, s)| *s == StopSignal::Term), "the child gets SIGTERM");
    assert!(node.log().iter().any(|e| e.name() == "run.module_refused"));
    node.stop().await;
}

#[tokio::test]
async fn p4_25_the_argument_check_of_a_role_is_permitted_and_a_line_that_the_reader_refuses_stops_the_run() {
    let (_fx, mut node) = setup(None).await;
    let ok = Script {
        events: vec![
            r#"{"v":1,"kind":"task_start","task":"check","action":"ansible.builtin.validate_argument_spec","argument_check":true}"#.to_string(),
        ],
        exit: Some((Duration::from_millis(30), Exit::Code(0))),
        ..Script::default()
    };
    node.process.push(ok);
    // A task_start line with a member outside the table: the module cannot be checked.
    node.process.push(Script {
        events: vec![r#"{"v":1,"kind":"task_start","task":"t","action":"ansible.builtin.copy","extra":1}"#.to_string()],
        ..Script::runs()
    });
    let a = create_run(node.runs(), 1, None).await;
    node.start().await;
    node.wait_status(&a.id, RunStatus::Passed).await;
    let b = create_run(node.runs(), 2, None).await;
    node.wake.wake();
    let done = node.wait_status(&b.id, RunStatus::Failed).await;
    assert_eq!(done.reason, Some(RunReason::ModuleRefused));
    node.stop().await;
}

#[tokio::test]
async fn p4_30_a_run_that_reaches_the_timeout_fails_with_timeout() {
    let (_fx, mut node) = setup(None).await;
    node.settings.run_timeout = Duration::from_millis(200);
    let done = run_to_end(&mut node, 1, Script::runs(), RunStatus::Failed).await;
    assert_eq!(done.reason, Some(RunReason::Timeout));
    assert!(node.process.signals().iter().any(|(_, s)| *s == StopSignal::Term));
}

#[tokio::test]
async fn p4_29_a_stop_request_ends_the_child_with_sigterm_and_the_run_is_canceled() {
    let (_fx, mut node) = setup(None).await;
    node.process.push(Script::runs());
    let record = create_run(node.runs(), 1, None).await;
    node.start().await;
    node.wait_status(&record.id, RunStatus::Running).await;
    assert!(node.runs().request_stop(&record.id).await.unwrap());
    node.wake.wake();
    let done = node.wait_status(&record.id, RunStatus::Canceled).await;
    assert_eq!(done.reason, None);
    let signals: Vec<_> = node.process.signals().into_iter().map(|(_, s)| s).collect();
    assert_eq!(signals, [StopSignal::Term], "a child that ends at SIGTERM gets no SIGKILL");
    // The route of the Stop writes the event `run.cancel` (6.30). The runner node writes none: one line for one Stop.
    assert_eq!(count_events(&node.log(), "run.cancel"), 0);
    node.stop().await;
}

#[tokio::test]
async fn p4_29_a_child_that_ignores_sigterm_gets_sigkill_after_the_grace() {
    let (_fx, mut node) = setup(None).await;
    node.process.push(Script { ignore_term: true, ..Script::runs() });
    let record = create_run(node.runs(), 1, None).await;
    node.start().await;
    node.wait_status(&record.id, RunStatus::Running).await;
    node.runs().request_stop(&record.id).await.unwrap();
    node.wake.wake();
    node.wait_status(&record.id, RunStatus::Canceled).await;
    let signals: Vec<_> = node.process.signals().into_iter().map(|(_, s)| s).collect();
    assert_eq!(signals, [StopSignal::Term, StopSignal::Kill]);
    node.stop().await;
}

#[tokio::test]
async fn p4_29_a_stop_during_the_start_cancels_the_run_before_the_child() {
    let (_fx, mut node) = setup(None).await;
    node.parts.set(|c| c.copy_delay = Some(Duration::from_millis(300)));
    let record = create_run(node.runs(), 1, None).await;
    node.start().await;
    until("the run is claimed", || async { node.run(&record.id).await.node.is_some() }).await;
    node.runs().request_stop(&record.id).await.unwrap();
    node.wake.wake();
    let done = node.wait_status(&record.id, RunStatus::Canceled).await;
    assert_eq!(done.reason, None);
    assert!(node.process.spawned().is_empty());
    node.stop().await;
}

#[tokio::test]
async fn p4_29_a_stop_before_the_start_deletes_the_sealed_inputs() {
    let (_fx, mut node) = setup(None).await;
    node.parts.set(|c| c.copy_delay = Some(Duration::from_millis(300)));
    // The run has sealed inputs. A Stop during step 3 ends the run: the inputs left the store at step 2.
    let record = create_run_with(node.runs(), 1, Some(PASSWORD), |_| {}).await;
    node.start().await;
    until("the run is claimed", || async { node.run(&record.id).await.node.is_some() }).await;
    node.runs().request_stop(&record.id).await.unwrap();
    node.wake.wake();
    node.wait_status(&record.id, RunStatus::Canceled).await;
    assert!(node.runs().take_inputs(&record.id, None).await.unwrap().is_none());
    node.stop().await;
}

#[tokio::test]
async fn p4_24_the_loss_of_the_page_cancels_the_run_with_signer_lost() {
    let (fx, mut node) = setup(None).await;
    pin_hosts(fx.dir.path(), &["web-01"]);
    node.process.push(Script::runs());
    let record = create_run_with(node.runs(), 1, None, |r| {
        r.users.insert("web-01".to_string(), "deploy".to_string());
    })
    .await;
    node.start().await;
    node.wait_status(&record.id, RunStatus::Running).await;
    node.parts.lost.notify_one();
    let done = node.wait_status(&record.id, RunStatus::Canceled).await;
    assert_eq!(done.reason, Some(RunReason::SignerLost));
    assert!(node.process.signals().iter().any(|(_, s)| *s == StopSignal::Term));
    assert!(node.log().iter().any(|e| e.name() == "run.signer_lost"));
    node.stop().await;
}

#[tokio::test]
async fn p4_27_the_output_is_scrubbed_and_the_bounds_set_the_marks() {
    let (_fx, mut node) = setup(None).await;
    node.settings.max_log_bytes = 100;
    node.settings.max_events = 2;
    let events: Vec<String> = (0..5).map(|i| format!(r#"{{"v":1,"kind":"play_start","play":"p{i}"}}"#)).collect();
    let script = Script {
        output: [b"the password is vault-password ok\n".as_slice(), &[b'x'; 300]].concat(),
        events,
        exit: Some((Duration::from_millis(50), Exit::Code(0))),
        ..Script::default()
    };
    node.process.push(script);
    let record = create_run_with(node.runs(), 1, Some(PASSWORD), |_| {}).await;
    node.start().await;
    let done = node.wait_status(&record.id, RunStatus::Passed).await;
    node.stop().await;
    let output = node.output(&record.id).await;
    assert!(!output.contains("vault-password"), "the scrubber hides the vault password: {output}");
    assert!(output.len() <= 100);
    assert_eq!(done.output_truncated, Some(true));
    assert_eq!(done.events_truncated, Some(true));
    assert_eq!(node.events(&record.id).await.len(), 2);
}

#[tokio::test]
async fn p4_27_a_line_above_the_bound_is_stored_as_invalid() {
    let (_fx, mut node) = setup(None).await;
    node.settings.max_event_bytes = 200;
    // The plugin writes the member `kind` first (4.25): a refused line of the kind `play_start` stops nothing.
    let long = format!(r#"{{"kind":"play_start","play":"{}","v":1}}"#, "a".repeat(400));
    let script = Script {
        events: vec![long, r#"{"v":1,"kind":"play_start","play":"b"}"#.to_string()],
        exit: Some((Duration::from_millis(50), Exit::Code(0))),
        ..Script::default()
    };
    let done = run_to_end(&mut node, 1, script, RunStatus::Passed).await;
    let events = node.events(&done.id).await;
    assert_eq!(events.len(), 2);
    assert!(events[0].contains(r#""kind":"invalid""#) && events[0].contains(r#""length":"#), "{}", events[0]);
    assert!(events[1].contains(r#""seq":2"#));
}

#[tokio::test]
async fn p4_36_the_transitions_of_the_table_are_the_only_valid_ones() {
    use RunStatus::{Canceled, Failed, Lost, Passed, Running, Starting};
    let all = [Starting, Running, Passed, Failed, Canceled, Lost];
    let table = [
        (Starting, Running),
        (Starting, Failed),
        (Starting, Canceled),
        (Starting, Lost),
        (Running, Passed),
        (Running, Failed),
        (Running, Canceled),
        (Running, Lost),
    ];
    for from in all {
        for to in all {
            assert_eq!(from.may_become(to), table.contains(&(from, to)), "{from:?} to {to:?}");
        }
    }
}

#[tokio::test]
async fn p4_7_a_fenced_write_after_a_lost_lease_stops_the_child_and_the_node_writes_no_end() {
    let (_fx, mut node) = setup(None).await;
    node.process.push(Script::runs());
    let record = create_run(node.runs(), 1, None).await;
    node.start().await;
    node.wait_status(&record.id, RunStatus::Running).await;
    // Another holder takes the lease: the generation of this node is old.
    let seal = pupitre_store::types::SealKey { key_id: "e".repeat(64), public_key: [9; 32] };
    node.runs().acquire_lease("intruder", Duration::from_secs(30), &seal).await.unwrap();
    // The child writes: the next flush carries the old fence.
    let folders = node.folders(&record.id);
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .open(folders.run.join("output.log"))
        .unwrap()
        .write_all(b"more\n")
        .unwrap();
    until("the child is stopped", || async { !node.process.signals().is_empty() }).await;
    assert!(node.process.signals().iter().any(|(_, s)| *s == StopSignal::Term));
    until("the lease loss is logged", || async { node.log().iter().any(|e| e.name() == "runner.lease_lost") }).await;
    // The old term wrote no end of its own (the end `failed` of a stopped child). The next term of the node
    // takes the lease again and finds the child gone (4.31).
    let done = node.wait_status(&record.id, RunStatus::Lost).await;
    assert_eq!(done.reason, Some(RunReason::ProcessGone));
    assert_eq!(done.exit_code, None);
    assert_eq!(count_events(&node.log(), "runner.seal_key"), 2, "one take of the lease for each term");
    assert_eq!(count_events(&node.log(), "runner.lease_lost"), 1);
    node.stop().await;
}

/// 4.31: the node takes the lease again while the old supervisor still stops a child that ignores `SIGTERM`. The
/// adoption of the new term skips the run, because it is active. When the supervisor ends, the node checks the run
/// again: the child is gone, so the run ends `lost`. Before the fix the run stayed `running`.
#[tokio::test]
async fn p4_31_a_run_left_by_a_supervisor_is_checked_again_by_the_new_term() {
    let (_fx, mut node) = setup(None).await;
    node.settings.cancel_grace = Duration::from_millis(1500);
    node.process.push(Script { ignore_term: true, ..Script::runs() });
    let record = create_run(node.runs(), 1, None).await;
    node.start().await;
    node.wait_status(&record.id, RunStatus::Running).await;
    let seal = pupitre_store::types::SealKey { key_id: "e".repeat(64), public_key: [9; 32] };
    node.runs().acquire_lease("intruder", Duration::from_secs(30), &seal).await.unwrap();
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .open(node.folders(&record.id).run.join("output.log"))
        .unwrap()
        .write_all(b"more\n")
        .unwrap();
    until("the node takes the lease again", || async { count_events(&node.log(), "runner.seal_key") == 2 }).await;
    let done = node.wait_status(&record.id, RunStatus::Lost).await;
    assert_eq!(done.reason, Some(RunReason::ProcessGone));
    node.stop().await;
}

#[tokio::test]
async fn p4_37_stop_of_the_handle_leaves_the_children_alone() {
    let (_fx, mut node) = setup(None).await;
    node.process.push(Script::runs());
    let record = create_run(node.runs(), 1, None).await;
    node.start().await;
    node.wait_status(&record.id, RunStatus::Running).await;
    node.stop().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(node.process.signals().is_empty(), "the stop of the node sends no signal");
    assert_eq!(node.run(&record.id).await.status, RunStatus::Running);
    assert!(node.folders(&record.id).run.join("pid").exists());
}

#[tokio::test]
async fn p4_7_the_loop_takes_a_run_with_no_node_and_not_a_run_of_another_node() {
    let (_fx, mut node) = setup(None).await;
    // A run that names another node is not for this node (4.32).
    let other = create_run_with(node.runs(), 1, None, |r| r.node = Some("another-node".to_string())).await;
    let free = create_run(node.runs(), 2, None).await;
    node.start().await;
    node.wait_status(&free.id, RunStatus::Passed).await;
    let lost = node.wait_status(&other.id, RunStatus::Lost).await;
    assert_eq!(lost.reason, Some(RunReason::NodeChanged));
    assert_eq!(node.steps().iter().filter(|s| *s == "write_copy").count(), 1, "the run of another node never starts");
    node.stop().await;
}

/// 4.8 step 5: the rules of the sandbox and the file of the cgroup exist before the helper starts.
/// The helper of the plan runs in the phase `plan` and joins the leaf of the run (4.21).
#[tokio::test]
async fn p4_8_step_5_writes_the_rules_and_the_cgroup_file_before_the_helper() {
    let (_fx, mut node) = setup(None).await;
    let record = create_run(node.runs(), 1, None).await;
    node.process.push(Script::passes());
    node.start().await;
    node.wait_status(&record.id, RunStatus::Passed).await;
    node.stop().await;
    let saw = node.parts.config.lock().unwrap().plan_saw.clone();
    assert!(saw.rules_written, "sandbox.json is there when the helper starts");
    assert!(saw.cgroup_written, "cgroup.json is there when the helper starts");
}

/// 4.8 step 5: the check of the refused files comes after the plan and before the check of the values.
/// A refusal ends the run `file_refused` and no later step runs.
#[tokio::test]
async fn p4_8_step_5_checks_the_refused_files_after_the_plan() {
    let (_fx, mut node) = setup(None).await;
    node.parts.set(|c| {
        c.check_refused = Some(Failure::new(RunReason::FileRefused, "the file b.yml line 7 breaks the rule R"))
    });
    let record = create_run(node.runs(), 1, None).await;
    node.start().await;
    let done = node.wait_status(&record.id, RunStatus::Failed).await;
    node.stop().await;
    assert_eq!(done.reason, Some(RunReason::FileRefused));
    assert_eq!(node.steps(), ["write_copy", "plan", "check_refused"]);
    assert!(node.output(&done.id).await.contains("b.yml"));
}

/// 4.8 step 5: a failed plan stops no run by itself. The check of the refused files still runs, and it
/// gets no plan.
#[tokio::test]
async fn p4_8_step_5_a_failed_plan_stops_no_run_and_the_check_still_runs() {
    let (_fx, mut node) = setup(None).await;
    node.parts.set(|c| {
        c.plan = Some(pupitre_runner::PlanFailure { reason: pupitre_runner::PlanFailReason::Timeout, limit: None })
    });
    node.process.push(Script::passes());
    let record = create_run(node.runs(), 1, None).await;
    node.start().await;
    node.wait_status(&record.id, RunStatus::Passed).await;
    node.stop().await;
    assert_eq!(node.steps(), ["write_copy", "plan", "check_refused", "check_values", "prepare_child", "spawn"]);
}
