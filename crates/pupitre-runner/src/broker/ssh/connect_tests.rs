// SPDX-License-Identifier: MIT OR Apache-2.0
//! The whole connection of the broker against the host of `testserver.rs`: the choice of the
//! method with each policy, the message `KEX` after each key exchange, and the downgrade of the
//! list of methods (4.22, 4.24). The key exchange with a real OpenSSH server is a test of
//! `tests/ci/broker-real.sh`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use pupitre_core::run::KexMethod::{
    self, Curve25519Sha256 as Curve, EcdhSha2Nistp256 as P256, Mlkem768X25519Sha256 as Mlkem,
};
use tokio::sync::Notify;

use super::conn::{self, ConnectError, SignerLink, Target, Timeouts};
use super::testserver::{ServerConfig, TestServer};
use crate::broker::control::{KexContext, KexReporter, read_frame};
use crate::settings::KexPolicy;
use crate::signer::protocol::{RelayMessage, SignRequest};

/// A signer that counts its requests, keeps the last one, and waits for a signal when it has one.
struct FakeSigner {
    requests: AtomicUsize,
    last: Mutex<Option<SignRequest>>,
    gate: Option<Arc<Notify>>,
    refuse: Option<&'static str>,
}

impl FakeSigner {
    fn new() -> Arc<FakeSigner> {
        Arc::new(FakeSigner { requests: AtomicUsize::new(0), last: Mutex::new(None), gate: None, refuse: None })
    }

    fn gated(gate: Arc<Notify>) -> Arc<FakeSigner> {
        Arc::new(FakeSigner { requests: AtomicUsize::new(0), last: Mutex::new(None), gate: Some(gate), refuse: None })
    }

    /// A signer that refuses each request with a reason of the closed list of the signer (4.23).
    fn refusing(reason: &'static str) -> Arc<FakeSigner> {
        Arc::new(FakeSigner { requests: AtomicUsize::new(0), last: Mutex::new(None), gate: None, refuse: Some(reason) })
    }

    fn count(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }
}

impl SignerLink for FakeSigner {
    async fn sign(&self, request: SignRequest) -> Result<Vec<u8>, String> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Some(request);
        if let Some(gate) = &self.gate {
            gate.notified().await;
        }
        match self.refuse {
            Some(reason) => Err(reason.to_string()),
            None => Ok(vec![0, 0, 0, 0]),
        }
    }
}

fn target(server: &TestServer) -> Target {
    Target {
        index: 3,
        address: server.addr.ip().to_string(),
        port: server.addr.port(),
        pinned: vec![server.host.blob()],
        user: "deploy".to_string(),
        public_key: vec![1, 2, 3],
        algorithm: "ssh-ed25519".to_string(),
    }
}

fn context(policy: KexPolicy) -> KexContext {
    KexContext { policy, reporter: Arc::new(KexReporter::new()) }
}

async fn connect(
    server: &TestServer,
    signer: &Arc<FakeSigner>,
    kex: &KexContext,
) -> Result<conn::Connection, ConnectError> {
    let timeout = Duration::from_secs(10);
    tokio::time::timeout(timeout, conn::connect(&target(server), signer.clone(), timeouts(), kex))
        .await
        .map_err(|_| ConnectError::Connect("test timeout".to_string()))?
}

fn timeouts() -> Timeouts {
    Timeouts { connect: Duration::from_secs(10), sign: Duration::from_secs(10) }
}

const BOTH: [KexMethod; 3] = [Mlkem, Curve, P256];
const CLASSICAL: [KexMethod; 2] = [Curve, P256];

/// 4.22 "The post-quantum method": with `prefer`, a host with the method gets it, the connection
/// authenticates, and the runner node gets the method of the host.
#[tokio::test]
async fn p4_22_prefer_uses_the_pq_method_of_a_host_that_has_it() {
    let server = TestServer::start(ServerConfig::with(&BOTH)).await;
    let (signer, kex) = (FakeSigner::new(), context(KexPolicy::Prefer));
    let connection = connect(&server, &signer, &kex).await.unwrap();
    assert!(connection.is_alive());
    assert_eq!(server.methods(), [Mlkem]);
    assert_eq!(kex.reporter.take(), [(3, Mlkem)]);
    assert_eq!(signer.count(), 1);
    let last = signer.last.lock().unwrap_or_else(PoisonError::into_inner).clone().unwrap();
    assert_eq!(last.index, 3);
    assert_eq!(last.host_key, server.host.blob());
}

/// 4.22: `prefer` with a host that has only classical methods gives the first classical method of
/// the list, and the record shows it.
#[tokio::test]
async fn p4_22_prefer_uses_a_classical_method_of_a_host_without_the_pq_method() {
    let server = TestServer::start(ServerConfig::with(&CLASSICAL)).await;
    let (signer, kex) = (FakeSigner::new(), context(KexPolicy::Prefer));
    connect(&server, &signer, &kex).await.unwrap();
    assert_eq!(server.methods(), [Curve]);
    assert_eq!(kex.reporter.take(), [(3, Curve)]);
    assert_eq!(signer.count(), 1);
    // The order of the broker decides, and not the order of the host (RFC 4253, 7.1).
    let server = TestServer::start(ServerConfig::with(&[P256, Curve])).await;
    let kex = context(KexPolicy::Prefer);
    connect(&server, &signer, &kex).await.unwrap();
    assert_eq!(server.methods(), [Curve]);
}

/// 4.22: `require` with a host that has the method gives the method.
#[tokio::test]
async fn p4_22_require_uses_the_pq_method() {
    let server = TestServer::start(ServerConfig::with(&BOTH)).await;
    let (signer, kex) = (FakeSigner::new(), context(KexPolicy::Require));
    connect(&server, &signer, &kex).await.unwrap();
    assert_eq!(server.methods(), [Mlkem]);
    assert_eq!(kex.reporter.take(), [(3, Mlkem)]);
}

/// 4.22 (last paragraph of "The SSH connections" and 8.12): `require` with a host without the
/// method gives the reason `kex`. The host sees no key exchange, and the signer gets no request.
#[tokio::test]
async fn p4_22_require_with_a_classical_host_gives_the_reason_kex_and_no_sign_request() {
    let server = TestServer::start(ServerConfig::with(&CLASSICAL)).await;
    let (signer, kex) = (FakeSigner::new(), context(KexPolicy::Require));
    let error = connect(&server, &signer, &kex).await.err().unwrap();
    assert!(matches!(error, ConnectError::Kex(_)), "{error:?}");
    assert_eq!(signer.count(), 0);
    assert!(server.methods().is_empty());
    assert!(kex.reporter.take().is_empty(), "no key exchange, so no KEX");
}

/// 4.22 (8.12, the proxy of the downgrade): a proxy removes the name of the PQ method from the
/// lists of both sides. The host still has the method, so the two sides hash different lists, and
/// the signature of the host does not verify: the reason is `host_key` and the signer gets no
/// request.
#[tokio::test]
async fn p4_22_a_proxy_that_hides_the_pq_method_gives_host_key_and_no_sign_request() {
    let mut config = ServerConfig::with(&BOTH);
    config.proxy_hides_pq = true;
    let server = TestServer::start(config).await;
    let (signer, kex) = (FakeSigner::new(), context(KexPolicy::Prefer));
    let error = connect(&server, &signer, &kex).await.err().unwrap();
    assert!(matches!(error, ConnectError::HostKey(_)), "{error:?}");
    assert_eq!(signer.count(), 0);
    assert!(kex.reporter.take().is_empty(), "the exchange failed, so no KEX");
}

/// 4.22 "The method of each host", 4.24: the broker sends `KEX` after the first key exchange and
/// after each key exchange that the host starts later on the open connection, also with the same
/// method. The frames go out on the pair of the runner node.
#[tokio::test]
async fn p4_24_kex_goes_out_after_the_first_key_exchange_and_after_a_rekey() {
    let mut config = ServerConfig::with(&BOTH);
    config.rekeys = 1;
    let server = TestServer::start(config).await;
    let gate = Arc::new(Notify::new());
    let (signer, kex) = (FakeSigner::gated(gate.clone()), context(KexPolicy::Prefer));
    let (mut ours, mut theirs) = tokio::io::duplex(4096);
    let writer = {
        let reporter = kex.reporter.clone();
        tokio::spawn(async move { reporter.write_frames(&mut ours).await })
    };
    let connecting = {
        let (target, signer, kex) = (target(&server), signer.clone(), kex.clone());
        tokio::spawn(async move { conn::connect(&target, signer, timeouts(), &kex).await })
    };
    // The first frame comes before the authentication: the signer still waits.
    let first = tokio::time::timeout(Duration::from_secs(10), read_frame(&mut theirs)).await.unwrap().unwrap().unwrap();
    assert_eq!(RelayMessage::decode(&first).unwrap(), RelayMessage::Kex { index: 3, method: Mlkem });
    gate.notify_one();
    let connection = connecting.await.unwrap().unwrap();
    // The host starts a second key exchange after the authentication.
    let second =
        tokio::time::timeout(Duration::from_secs(10), read_frame(&mut theirs)).await.unwrap().unwrap().unwrap();
    assert_eq!(RelayMessage::decode(&second).unwrap(), RelayMessage::Kex { index: 3, method: Mlkem });
    // The test server logs a method after it reads the NEWKEYS of the broker: this can come after the frame.
    for _ in 0..200 {
        if server.methods().len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(server.methods(), [Mlkem, Mlkem]);
    assert!(connection.is_alive());
    writer.abort();
}

/// 4.22 "The post-quantum method" items 2 and 3 and 4.22 "The SSH connections": a wrong length or
/// a zero secret (a failure of the form of the key exchange) gives the reason `connect`, a host
/// without a method gives `kex`, and a key or a signature that fails gives `host_key`.
#[test]
fn p4_22_the_failures_of_the_key_exchange_map_to_their_reasons() {
    use super::kex::KexError;
    assert!(matches!(ConnectError::from(KexError::Protocol("a length")), ConnectError::Connect(_)));
    assert!(matches!(ConnectError::from(KexError::NoMethod("none")), ConnectError::Kex(_)));
    assert!(matches!(ConnectError::from(KexError::HostKey("not pinned")), ConnectError::HostKey(_)));
}

/// 4.23, 4.24: the reason of a refusal of the signer is the reason of the broker. `limit` stays `limit`, and
/// is not `auth`. `host_key` stays `host_key`. Another reason is `auth`.
#[tokio::test]
async fn p4_24_a_refusal_of_the_signer_keeps_its_reason() {
    for (reason, expected) in [("limit", "limit"), ("host_key", "host_key"), ("auth", "auth")] {
        let server = TestServer::start(ServerConfig::with(&BOTH)).await;
        let (signer, kex) = (FakeSigner::refusing(reason), context(KexPolicy::Prefer));
        let error = connect(&server, &signer, &kex).await.err().unwrap();
        assert_eq!(error.into_reason().0.name(), expected, "the reason {reason}");
        assert_eq!(signer.count(), 1);
    }
}
