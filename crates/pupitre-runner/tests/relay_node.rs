// SPDX-License-Identifier: MIT OR Apache-2.0
//! The relay of the runner node (4.22 step 7, 4.24, 2.25) on both profiles: the counter `n`, the reply of
//! the page, the deadline of a request, the states and the loss of the page, `KEX`, and the read of at most
//! 200 requests in rising `n`. The tests on PostgreSQL are `ignored`: run them with `tests/ci/store-pg.sh`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pupitre_core::ids::RunId;
use pupitre_core::log_event::LogEvent;
use pupitre_core::run::KexMethod;
use pupitre_runner::Relay;
use pupitre_runner::executor::LogSink;
use pupitre_runner::relay::node::{Link, LinkConfig};
use pupitre_runner::relay::{MAX_REQUESTS_PER_ANSWER, RelayState};
use pupitre_runner::signer::protocol::{RelayMessage, read_message, write_message};
use pupitre_store::conformance::harness::{Profile, RunHarness, holds, local_host, run_record};
use pupitre_store::store::{AnyRunStore, RunStore};
use pupitre_store::types::{SignRefusal, SignReply, SignRequestRow};

const PERIOD: Duration = Duration::from_millis(20);

struct Lab {
    harness: RunHarness,
    store: Arc<AnyRunStore>,
    relay: Relay,
    run: RunId,
    /// The end of the signer.
    signer: UnixStream,
    /// The end of the broker.
    broker: UnixStream,
    link: Link,
    log: Arc<std::sync::Mutex<Vec<LogEvent>>>,
}

async fn make_run(store: &AnyRunStore, n: u64) -> RunId {
    let record = run_record(n, &["web-01", "web-02"]);
    store
        .create_run(&record, &holds(false, vec![local_host("web-01"), local_host("web-02")], 100), None)
        .await
        .expect("the run is created");
    record.id
}

async fn lab_with(profile: Profile, sign_timeout: Duration) -> Lab {
    let harness = RunHarness::open(profile).await;
    let store = Arc::new(harness.reopen(&pupitre_store::conformance::harness::SECRET).await.unwrap());
    let run = make_run(&store, 1).await;
    let relay = Relay::new(store.clone());
    let (signer, node_signer) = UnixStream::pair().unwrap();
    let (broker, node_broker) = UnixStream::pair().unwrap();
    for s in [&signer, &broker] {
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    }
    let (sink, log) = LogSink::memory();
    let mut config = LinkConfig::new(run, None, vec!["web-01".to_string(), "web-02".to_string()], sign_timeout);
    config.period = PERIOD;
    let link = Link::start(relay.clone(), config, node_signer, node_broker, sink).unwrap();
    Lab { harness, store, relay, run, signer, broker, link, log }
}

impl Lab {
    /// Move the clock of the store that the relay uses. In the profile `volume` it is the clock of this
    /// instance, because the memory of the relay belongs to it. In the profile `postgres` the stored times move back.
    async fn advance(&self, by: Duration) {
        match &*self.store {
            AnyRunStore::Sqlite(store) => store.advance_clock(by),
            AnyRunStore::Postgres(_) => self.harness.advance(by).await,
        }
    }
}

async fn lab(profile: Profile) -> Lab {
    lab_with(profile, Duration::from_secs(30)).await
}

async fn until<F, Fut>(what: &str, mut f: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let end = Instant::now() + Duration::from_secs(10);
    while !f().await {
        assert!(Instant::now() < end, "timeout: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn read(stream: &mut UnixStream) -> Option<RelayMessage> {
    read_message(stream).ok().flatten().map(|b| RelayMessage::decode(&b).unwrap())
}

/// The next message that is not a `STATE`: the states come at their own time.
fn read_skipping_states(stream: &mut UnixStream) -> Option<RelayMessage> {
    loop {
        match read(stream)? {
            RelayMessage::State(_) => continue,
            other => return Some(other),
        }
    }
}

fn read_state(stream: &mut UnixStream) -> RelayState {
    match read(stream).expect("a message") {
        RelayMessage::State(s) => s,
        other => panic!("expected STATE, found {other:?}"),
    }
}

fn send(stream: &mut UnixStream, message: &RelayMessage) {
    write_message(stream, &message.encode()).unwrap();
}

fn sign(n: u64, index: u32) -> RelayMessage {
    RelayMessage::Sign { n, index, data: vec![n as u8; 40] }
}

async fn request_reply(profile: Profile) {
    let mut lab = lab(profile).await;
    lab.relay.mark_poll(&lab.run).await.unwrap();
    send(&mut lab.signer, &sign(1, 1));
    until("the request is in the relay", || async { lab.relay.next_request(&lab.run, 0).await.unwrap().is_some() })
        .await;
    let row = lab.relay.next_request(&lab.run, 0).await.unwrap().unwrap();
    assert_eq!(row, SignRequestRow { n: 1, host_index: 1, data: vec![1; 40] });
    lab.relay.put_reply(&lab.run, 1, &SignReply::Signature(vec![9; 64])).await.unwrap();
    assert_eq!(read_skipping_states(&mut lab.signer), Some(RelayMessage::Signature { n: 1, sig: vec![9; 64] }));
    // The reply goes one time: the row is gone, and the page sees no request.
    assert_eq!(lab.relay.next_request(&lab.run, 0).await.unwrap(), None);
    // A refusal of the page goes back with its code.
    send(&mut lab.signer, &sign(2, 0));
    until("the second request is in the relay", || async {
        lab.relay.next_request(&lab.run, 1).await.unwrap().is_some()
    })
    .await;
    lab.relay.put_reply(&lab.run, 2, &SignReply::Refused(SignRefusal::Replay)).await.unwrap();
    assert_eq!(
        read_skipping_states(&mut lab.signer),
        Some(RelayMessage::Refused { n: 2, reason: SignRefusal::Replay })
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p4_24_a_sign_request_reaches_the_relay_and_the_reply_reaches_the_signer() {
    request_reply(Profile::Volume).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p4_24_a_sign_request_reaches_the_relay_and_the_reply_reaches_the_signer_on_postgres() {
    request_reply(Profile::Postgres).await;
}

async fn counter(profile: Profile) {
    let mut lab = lab(profile).await;
    // A number that is not last + 1 is a defect of the signer: the task ends, and no row is made.
    send(&mut lab.signer, &sign(2, 0));
    assert_eq!(read_skipping_states(&mut lab.signer), None, "the task closed the socket");
    assert_eq!(lab.relay.next_request(&lab.run, 0).await.unwrap(), None);
    // The same for a repeat of a number, on a new link.
    let mut lab = self::lab(profile).await;
    send(&mut lab.signer, &sign(1, 0));
    until("the first request", || async { lab.relay.next_request(&lab.run, 0).await.unwrap().is_some() }).await;
    send(&mut lab.signer, &sign(1, 0));
    assert_eq!(read_skipping_states(&mut lab.signer), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p4_24_the_counter_is_last_plus_one_and_another_number_ends_the_link() {
    counter(Profile::Volume).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p4_24_a_host_index_that_the_run_does_not_have_is_refused_with_unknown_run() {
    let mut lab = lab(Profile::Volume).await;
    send(&mut lab.signer, &sign(1, 7));
    assert_eq!(
        read_skipping_states(&mut lab.signer),
        Some(RelayMessage::Refused { n: 1, reason: SignRefusal::UnknownRun })
    );
    assert_eq!(lab.relay.next_request(&lab.run, 0).await.unwrap(), None);
}

async fn deadline(profile: Profile) {
    let mut lab = lab_with(profile, Duration::from_millis(250)).await;
    lab.relay.mark_poll(&lab.run).await.unwrap();
    let started = Instant::now();
    send(&mut lab.signer, &sign(1, 0));
    // Nobody replies: after the deadline the signer gets `unknown_run`.
    assert_eq!(
        read_skipping_states(&mut lab.signer),
        Some(RelayMessage::Refused { n: 1, reason: SignRefusal::UnknownRun })
    );
    assert!(started.elapsed() >= Duration::from_millis(200), "the refusal came before the deadline");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p4_24_a_request_without_a_reply_gets_unknown_run_at_the_deadline() {
    deadline(Profile::Volume).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p4_24_a_request_without_a_reply_gets_unknown_run_at_the_deadline_on_postgres() {
    deadline(Profile::Postgres).await;
}

async fn states(profile: Profile) {
    let mut lab = lab(profile).await;
    // No poll came: the relay is `detached`. The signer and the broker both get the state.
    assert_eq!(read_state(&mut lab.broker), RelayState::Detached);
    assert_eq!(read_state(&mut lab.signer), RelayState::Detached);
    lab.relay.mark_poll(&lab.run).await.unwrap();
    assert_eq!(read_state(&mut lab.broker), RelayState::Attached);
    assert_eq!(read_state(&mut lab.signer), RelayState::Attached);
    // 39 s after the poll the relay is `attached`, and after 40 s it is `detached` (4.24).
    lab.advance(Duration::from_secs(39)).await;
    tokio::time::sleep(PERIOD * 5).await;
    assert_eq!(lab.relay.state(&lab.run, false).await.unwrap(), RelayState::Attached);
    lab.advance(Duration::from_secs(2)).await;
    assert_eq!(read_state(&mut lab.broker), RelayState::Detached);
    assert_eq!(read_state(&mut lab.signer), RelayState::Detached);
    // A new poll attaches again.
    lab.relay.mark_poll(&lab.run).await.unwrap();
    assert_eq!(read_state(&mut lab.broker), RelayState::Attached);
    assert_eq!(read_state(&mut lab.signer), RelayState::Attached);
    let names: Vec<&str> =
        lab.log.lock().unwrap().iter().map(LogEvent::name).filter(|n| n.starts_with("relay.")).collect();
    assert_eq!(names, ["relay.detached", "relay.attached", "relay.detached", "relay.attached"]);
    // The end of the run: `done` for both, whatever the poll says.
    lab.link.finish();
    assert_eq!(read_state(&mut lab.broker), RelayState::Done);
    assert_eq!(read_state(&mut lab.signer), RelayState::Done);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p4_24_the_state_is_attached_for_40_s_after_a_poll_then_detached_and_done_at_the_end() {
    states(Profile::Volume).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p4_24_the_state_is_attached_for_40_s_after_a_poll_then_detached_and_done_at_the_end_on_postgres() {
    states(Profile::Postgres).await;
}

async fn loss_of_the_page(profile: Profile) {
    let lab = lab(profile).await;
    let grace = Duration::from_millis(400);
    // The page polls: the relay stays attached, and the loss never comes.
    let relay = lab.relay.clone();
    let run = lab.run;
    let poller = tokio::spawn(async move {
        loop {
            relay.mark_poll(&run).await.unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(1200), lab.link.signer_lost(grace)).await.is_err(),
        "an attached relay is never lost"
    );
    poller.abort();
    // The page stopped, but its last poll is less than 40 s old: still attached, so no loss yet.
    assert!(tokio::time::timeout(Duration::from_millis(800), lab.link.signer_lost(grace)).await.is_err());
    // After 40 s the relay is `detached`. The loss comes `grace` after that.
    lab.advance(Duration::from_secs(41)).await;
    let started = Instant::now();
    tokio::time::timeout(Duration::from_secs(5), lab.link.signer_lost(grace))
        .await
        .expect("the loss of the page comes after the grace");
    assert!(started.elapsed() >= grace - PERIOD, "the loss came before the grace: {:?}", started.elapsed());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p4_24_the_relay_detached_for_the_grace_gives_the_loss_of_the_page() {
    loss_of_the_page(Profile::Volume).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p4_24_the_relay_detached_for_the_grace_gives_the_loss_of_the_page_on_postgres() {
    loss_of_the_page(Profile::Postgres).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p4_22_kex_frames_fill_the_inbox_with_the_rule_of_the_method_of_each_host() {
    let mut lab = lab(Profile::Volume).await;
    let kex = |index: u32, method: KexMethod| RelayMessage::Kex { index, method };
    send(&mut lab.broker, &kex(0, KexMethod::Mlkem768X25519Sha256));
    send(&mut lab.broker, &kex(1, KexMethod::EcdhSha2Nistp384));
    send(&mut lab.broker, &kex(9, KexMethod::Curve25519Sha256));
    until("the methods arrive", || async {
        // The methods arrive one time: keep what the calls give.
        let got = lab.link.take_kex();
        if got.is_empty() {
            return false;
        }
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(got["web-01"], KexMethod::Mlkem768X25519Sha256);
        assert_eq!(got["web-02"], KexMethod::EcdhSha2Nistp384);
        true
    })
    .await;
    assert!(lab.link.take_kex().is_empty(), "a method is given one time");
    // A classical method replaces the post-quantum one, and the host gets one entry again.
    send(&mut lab.broker, &kex(0, KexMethod::Curve25519Sha256));
    send(&mut lab.broker, &kex(0, KexMethod::Mlkem768X25519Sha256));
    until("the replacement arrives", || async {
        let got = lab.link.take_kex();
        if got.is_empty() {
            return false;
        }
        assert_eq!(got["web-01"], KexMethod::Curve25519Sha256);
        true
    })
    .await;
    // The first method of web-02 stays.
    send(&mut lab.broker, &kex(1, KexMethod::Curve25519Sha256));
    tokio::time::sleep(PERIOD * 5).await;
    assert!(lab.link.take_kex().is_empty());
}

async fn page_read(profile: Profile) {
    let harness = RunHarness::open(profile).await;
    let store = Arc::new(harness.reopen(&pupitre_store::conformance::harness::SECRET).await.unwrap());
    let run = make_run(&store, 1).await;
    let relay = Relay::new(store);
    // The signer made the numbers 1 to 200. They arrive in a mixed order: the page gets rising `n`.
    let mut order: Vec<u64> = (1..=200).collect();
    order.reverse();
    for n in order {
        let row = SignRequestRow { n, host_index: 0, data: vec![n as u8] };
        relay.put_request(&run, &row, Duration::from_secs(60), None).await.unwrap();
    }
    let first = relay.open_requests(&run, 0).await.unwrap();
    assert_eq!(first.len(), MAX_REQUESTS_PER_ANSWER);
    assert_eq!(first.iter().map(|r| r.n).collect::<Vec<_>>(), (1..=200).collect::<Vec<_>>());
    // After a reply the request is not open. `after` moves the window.
    relay.put_reply(&run, 150, &SignReply::Signature(vec![1])).await.unwrap();
    let later = relay.open_requests(&run, 148).await.unwrap();
    assert_eq!(later.iter().map(|r| r.n).take(3).collect::<Vec<_>>(), [149, 151, 152]);
    assert_eq!(later.len(), 51);
    assert!(relay.open_requests(&run, 200).await.unwrap().is_empty());
    // The store refuses the 201st open request: the bound of 2.25.
    let extra = SignRequestRow { n: 201, host_index: 0, data: vec![1] };
    assert!(relay.put_request(&run, &extra, Duration::from_secs(60), None).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn p4_24_the_page_reads_at_most_200_requests_in_rising_n() {
    page_read(Profile::Volume).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs PostgreSQL: run tests/ci/store-pg.sh"]
async fn p4_24_the_page_reads_at_most_200_requests_in_rising_n_on_postgres() {
    page_read(Profile::Postgres).await;
}
