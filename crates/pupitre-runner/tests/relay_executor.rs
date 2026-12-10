// SPDX-License-Identifier: MIT OR Apache-2.0
//! The runner loop and the helpers of a run (4.22 "The method of each host", 4.24, 4.28): the intake of
//! `KEX` into the member `kex` of the record, the throttled write, and the loss of the page. The
//! helpers are fakes: the real signer and broker are the work of `tests/ci/broker-real.sh`.

mod executor_support;

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use executor_support::*;
use pupitre_core::run::{KexMethod, RunReason, RunStatus};
use pupitre_runner::process::{Exit, StopSignal};

async fn setup() -> (VolumeFixture, Node) {
    let fx = VolumeFixture::new().await;
    let runs = fx.runs().await;
    let node = Node::new(fx.dir.path(), runs, fx.files.clone(), None);
    (fx, node)
}

async fn ssh_run(fx: &VolumeFixture, node: &Node, n: u64) -> pupitre_core::run::RunRecord {
    pin_hosts(fx.dir.path(), &["web-01"]);
    create_run_with(node.runs(), n, None, |r| {
        r.users.insert("web-01".to_string(), "deploy".to_string());
    })
    .await
}

/// The pid of the child that the helpers got in `attach`.
fn child_pid(node: &Node) -> u32 {
    node.parts.attached.lock().unwrap()[0]
}

async fn kex_of(node: &Node, id: &pupitre_core::ids::RunId) -> Option<std::collections::BTreeMap<String, KexMethod>> {
    node.run(id).await.kex
}

fn feed(node: &Node, host: &str, method: KexMethod) {
    node.parts.kex.lock().unwrap().insert(host.to_string(), method);
}

/// 4.22: the record keeps the first method of a host, and a classical method replaces a post-quantum
/// one. The helpers give the methods since the last call, and the loop merges them with the rule.
#[tokio::test]
async fn p4_22_the_record_keeps_the_first_method_and_a_classical_method_replaces_a_post_quantum_one() {
    let (fx, mut node) = setup().await;
    node.process.push(Script::runs());
    let record = ssh_run(&fx, &node, 1).await;
    node.start().await;
    node.wait_status(&record.id, RunStatus::Running).await;
    assert_eq!(kex_of(&node, &record.id).await, None, "no key exchange yet: the member is absent");
    feed(&node, "web-01", KexMethod::Mlkem768X25519Sha256);
    until("the first method is in the record", || async {
        kex_of(&node, &record.id).await.is_some_and(|k| k.get("web-01") == Some(&KexMethod::Mlkem768X25519Sha256))
    })
    .await;
    // Another host with a classical method first: it keeps it.
    feed(&node, "web-02", KexMethod::EcdhSha2Nistp256);
    until("the second host is in the record", || async {
        kex_of(&node, &record.id).await.is_some_and(|k| k.get("web-02") == Some(&KexMethod::EcdhSha2Nistp256))
    })
    .await;
    // A classical method after the post-quantum one replaces it (the write waits for its second).
    feed(&node, "web-01", KexMethod::Curve25519Sha256);
    until("the classical method replaces the post-quantum one", || async {
        kex_of(&node, &record.id).await.is_some_and(|k| k.get("web-01") == Some(&KexMethod::Curve25519Sha256))
    })
    .await;
    // A post-quantum method after a classical one, and another classical method, change nothing.
    feed(&node, "web-01", KexMethod::Mlkem768X25519Sha256);
    feed(&node, "web-02", KexMethod::Mlkem768X25519Sha256);
    tokio::time::sleep(Duration::from_millis(1300)).await;
    let kex = kex_of(&node, &record.id).await.unwrap();
    assert_eq!(kex["web-01"], KexMethod::Curve25519Sha256);
    assert_eq!(kex["web-02"], KexMethod::EcdhSha2Nistp256);
    node.process.finish(child_pid(&node), Exit::Code(0));
    node.wait_status(&record.id, RunStatus::Passed).await;
    node.stop().await;
}

/// 4.22: the member is written at most one time each second while it changes, and at the end of the
/// run. The test feeds a new host every 20 ms for about 2.2 s and counts the states of `kex` that
/// a reader of the store sees.
#[tokio::test]
async fn p4_22_the_member_kex_is_written_at_most_once_a_second_and_at_the_end() {
    let (fx, mut node) = setup().await;
    node.process.push(Script::runs());
    let record = ssh_run(&fx, &node, 1).await;
    node.start().await;
    node.wait_status(&record.id, RunStatus::Running).await;
    let started = Instant::now();
    let mut seen: BTreeSet<usize> = BTreeSet::new();
    let mut fed = 0;
    while started.elapsed() < Duration::from_millis(2200) {
        feed(&node, &format!("host-{fed:03}"), KexMethod::Curve25519Sha256);
        fed += 1;
        if let Some(kex) = node.run(&record.id).await.kex {
            seen.insert(kex.len());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let elapsed = started.elapsed().as_secs_f64();
    // Each distinct size is one write at least. Three writes at most in 2.2 s: at 0, 1 and 2 seconds.
    assert!(seen.len() <= 4 && !seen.is_empty(), "the reader saw {} states in {elapsed} s: {seen:?}", seen.len());
    // The last host went in after the last write: the end of the run writes it.
    feed(&node, "host-last", KexMethod::Mlkem768X25519Sha256);
    node.process.finish(child_pid(&node), Exit::Code(0));
    let done = node.wait_status(&record.id, RunStatus::Passed).await;
    let kex = done.kex.expect("the final record has the member kex");
    assert_eq!(kex.len(), fed + 1, "the final write holds each host");
    assert_eq!(kex["host-last"], KexMethod::Mlkem768X25519Sha256);
    node.stop().await;
}

/// 4.24, 4.28: the loss of the page ends the run `canceled` with the reason `signer_lost`, and the
/// record holds the methods that the broker reported before.
#[tokio::test]
async fn p4_28_a_run_that_ends_with_signer_lost_keeps_the_member_kex() {
    let (fx, mut node) = setup().await;
    node.process.push(Script::runs());
    let record = ssh_run(&fx, &node, 1).await;
    node.start().await;
    node.wait_status(&record.id, RunStatus::Running).await;
    feed(&node, "web-01", KexMethod::Mlkem768X25519Sha256);
    node.parts.lost.notify_one();
    let done = node.wait_status(&record.id, RunStatus::Canceled).await;
    assert_eq!(done.reason, Some(RunReason::SignerLost));
    assert_eq!(done.kex.unwrap()["web-01"], KexMethod::Mlkem768X25519Sha256);
    assert!(node.process.signals().iter().any(|(_, s)| *s == StopSignal::Term));
    node.stop().await;
}
