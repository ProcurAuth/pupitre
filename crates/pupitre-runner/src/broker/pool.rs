// SPDX-License-Identifier: MIT OR Apache-2.0
//! The SSH connections of one host (4.22 connection rules 1 and 5).
//!
//! - The broker opens a connection of a host at the first session of that host.
//! - One connection carries 8 sessions at one time at most, below the default `MaxSessions` of
//!   OpenSSH (10). For more sessions, the broker opens another connection to the same host.
//! - When a host refuses a channel, the connection takes no new session above its current count,
//!   and the session tries one time on a new connection.
//! - `MUX_C_STOP_LISTENING` and `MUX_C_TERMINATE` close the connections of the host when their
//!   sessions end. The next session opens a new connection (socket rule 3).

use std::sync::{Arc, Mutex};

use tokio::sync::watch;

use pupitre_core::run::BrokerReason;

use super::control::{KexContext, RelayGate};
use super::ssh::conn::{self, Connection, SignerLink, Target, Timeouts};
use crate::signer::protocol::RelayState;

/// The most sessions of one connection at one time (4.22 connection rule 5).
pub const SESSIONS_PER_CONNECTION: usize = 8;

#[derive(Clone)]
enum State {
    Opening,
    Ready(Connection),
    Failed(BrokerReason, String),
}

struct Slot {
    id: u64,
    sessions: usize,
    cap: usize,
    draining: bool,
    state: watch::Receiver<State>,
}

impl Slot {
    fn current(&self) -> State {
        self.state.borrow().clone()
    }

    /// True when a new session can use the slot.
    fn open_for_more(&self) -> bool {
        if self.draining || self.sessions >= self.cap {
            return false;
        }
        match self.current() {
            State::Opening => true,
            State::Ready(c) => c.is_alive(),
            State::Failed(..) => false,
        }
    }

    /// True when the slot can go: no session, and no use for an idle connection.
    fn removable(&self) -> bool {
        if self.sessions > 0 {
            return false;
        }
        match self.current() {
            State::Opening => false,
            // A connection that a host refused a channel on, and that has no session, takes no session any more
            // (`cap` is 0): it goes, and the pool closes its connection.
            State::Ready(c) => self.draining || self.cap == 0 || !c.is_alive(),
            State::Failed(..) => true,
        }
    }
}

struct Inner {
    next: u64,
    slots: Vec<Slot>,
}

/// The connections of one host.
pub struct HostPool<L: SignerLink> {
    target: Target,
    timeouts: Timeouts,
    signer: Arc<L>,
    kex: KexContext,
    gate: Arc<RelayGate>,
    inner: Mutex<Inner>,
}

/// One session on one connection. The drop gives the place back.
pub struct Lease<L: SignerLink> {
    pool: Arc<HostPool<L>>,
    slot: u64,
    /// The connection.
    pub conn: Connection,
}

impl<L: SignerLink> Drop for Lease<L> {
    fn drop(&mut self) {
        self.pool.release(self.slot);
    }
}

impl<L: SignerLink> HostPool<L> {
    /// The pool of a host.
    pub fn new(
        target: Target,
        timeouts: Timeouts,
        signer: Arc<L>,
        kex: KexContext,
        gate: Arc<RelayGate>,
    ) -> HostPool<L> {
        HostPool { target, timeouts, signer, kex, gate, inner: Mutex::new(Inner { next: 0, slots: Vec::new() }) }
    }

    /// The host of the pool.
    pub fn target(&self) -> &Target {
        &self.target
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The count of connections, for the tests.
    pub fn connection_count(&self) -> usize {
        self.lock().slots.iter().filter(|s| matches!(s.current(), State::Ready(_) | State::Opening)).count()
    }

    fn release(&self, slot: u64) {
        let mut inner = self.lock();
        if let Some(s) = inner.slots.iter_mut().find(|s| s.id == slot) {
            s.sessions = s.sessions.saturating_sub(1);
        }
        self.prune(&mut inner);
    }

    /// Remove the slots that can go. A draining connection with no session closes.
    fn prune(&self, inner: &mut Inner) {
        let mut keep = Vec::with_capacity(inner.slots.len());
        for slot in inner.slots.drain(..) {
            if slot.removable() {
                if let State::Ready(c) = slot.current() {
                    tokio::spawn(async move { c.disconnect().await });
                }
            } else {
                keep.push(slot);
            }
        }
        inner.slots = keep;
    }

    /// Take a place for one session: a connection with a free place, or a new connection.
    /// With `fresh`, always a new connection (the retry after a refused channel).
    pub async fn acquire(self: &Arc<Self>, fresh: bool) -> Result<Lease<L>, (BrokerReason, String)> {
        for _ in 0..3 {
            // After `done` the broker accepts no new request (4.24, `STATE`).
            if self.gate.state() == RelayState::Done {
                return Err((BrokerReason::Connect, "the run is done".to_string()));
            }
            // While the relay is `detached`, the broker opens no connection: the session waits
            // (4.22 "The state of the relay"). A connection that is open takes the session at once.
            let needs_connection = {
                let mut inner = self.lock();
                self.prune(&mut inner);
                fresh || !inner.slots.iter().any(|s| s.open_for_more())
            };
            if needs_connection && self.gate.wait_open().await.is_err() {
                return Err((BrokerReason::Connect, "the run is done".to_string()));
            }
            let (id, mut rx) = {
                let mut inner = self.lock();
                self.prune(&mut inner);
                let found = if fresh { None } else { inner.slots.iter_mut().find(|s| s.open_for_more()) };
                match found {
                    Some(slot) => {
                        slot.sessions += 1;
                        (slot.id, slot.state.clone())
                    }
                    None => {
                        let id = inner.next;
                        inner.next += 1;
                        let (tx, rx) = watch::channel(State::Opening);
                        inner.slots.push(Slot {
                            id,
                            sessions: 1,
                            cap: SESSIONS_PER_CONNECTION,
                            draining: false,
                            state: rx.clone(),
                        });
                        let target = self.target.clone();
                        let signer = self.signer.clone();
                        let timeouts = self.timeouts;
                        let kex = self.kex.clone();
                        tokio::spawn(async move {
                            // `connect` bounds its own steps: the connection with `runner.ssh_connect_timeout` and the
                            // wait for the signature with `runner.ssh_sign_timeout` (4.22).
                            let state = match conn::connect(&target, signer, timeouts, &kex).await {
                                Ok(c) => State::Ready(c),
                                Err(error) => {
                                    let (reason, text) = error.into_reason();
                                    State::Failed(reason, text)
                                }
                            };
                            let _ = tx.send(state);
                        });
                        (id, rx)
                    }
                }
            };
            let state = loop {
                let current = rx.borrow().clone();
                if !matches!(current, State::Opening) {
                    break current;
                }
                if rx.changed().await.is_err() {
                    break State::Failed(BrokerReason::Connect, "the connection task ended".to_string());
                }
            };
            match state {
                State::Ready(c) if c.is_alive() => return Ok(Lease { pool: self.clone(), slot: id, conn: c }),
                State::Failed(reason, text) => {
                    self.release(id);
                    return Err((reason, text));
                }
                // The connection closed since it opened: give the place back and try again.
                _ => self.release(id),
            }
        }
        Err((BrokerReason::Connect, "the connections of the host closed".to_string()))
    }

    /// The host refused a channel on the connection of a lease: the connection takes no new
    /// session above the count of its other sessions.
    pub fn refused_channel(&self, lease: &Lease<L>) {
        let mut inner = self.lock();
        if let Some(s) = inner.slots.iter_mut().find(|s| s.id == lease.slot) {
            s.cap = s.sessions.saturating_sub(1);
        }
    }

    /// `MUX_C_STOP_LISTENING` and `MUX_C_TERMINATE`: each connection of the host closes when its
    /// sessions end. A new session opens a new connection.
    pub fn stop(&self) {
        let mut inner = self.lock();
        for s in inner.slots.iter_mut() {
            s.draining = true;
        }
        self.prune(&mut inner);
    }

    /// The end of the broker: each connection closes.
    pub async fn close_all(&self) {
        let conns: Vec<Connection> = {
            let mut inner = self.lock();
            inner
                .slots
                .drain(..)
                .filter_map(|s| match s.current() {
                    State::Ready(c) => Some(c),
                    _ => None,
                })
                .collect()
        };
        for c in conns {
            c.disconnect().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::broker::control::KexReporter;
    use crate::signer::protocol::SignRequest;

    struct NoSigner;

    impl SignerLink for NoSigner {
        async fn sign(&self, _request: SignRequest) -> Result<Vec<u8>, String> {
            Err("no signer".to_string())
        }
    }

    fn pool(gate: Arc<RelayGate>) -> Arc<HostPool<NoSigner>> {
        let target = Target {
            index: 0,
            address: "192.0.2.1".to_string(),
            port: 22,
            pinned: Vec::new(),
            user: "deploy".to_string(),
            public_key: Vec::new(),
            algorithm: "ssh-ed25519".to_string(),
        };
        let kex = KexContext { policy: crate::settings::KexPolicy::Prefer, reporter: Arc::new(KexReporter::new()) };
        Arc::new(HostPool::new(
            target,
            Timeouts { connect: Duration::from_secs(1), sign: Duration::from_secs(1) },
            Arc::new(NoSigner),
            kex,
            gate,
        ))
    }

    /// 4.24 (`STATE`): after `done`, the broker accepts no new session, with a connection
    /// or without.
    #[tokio::test]
    async fn p4_24_a_done_relay_refuses_each_new_session() {
        let gate = Arc::new(RelayGate::new());
        let pool = pool(gate.clone());
        gate.set(RelayState::Done);
        for fresh in [false, true] {
            let error = pool.acquire(fresh).await.err().unwrap();
            assert_eq!(error.0, BrokerReason::Connect);
        }
    }

    /// 4.22 "The state of the relay": while the relay is `detached`, a session that needs a
    /// connection waits. It does not fail, and it opens no connection. At `done` it ends.
    #[tokio::test]
    async fn p4_22_a_detached_relay_holds_a_session_that_needs_a_connection() {
        let gate = Arc::new(RelayGate::new());
        gate.set(RelayState::Detached);
        let pool = pool(gate.clone());
        let waiting = {
            let pool = pool.clone();
            tokio::spawn(async move { pool.acquire(false).await.err() })
        };
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!waiting.is_finished(), "the session waits while the relay is detached");
        gate.set(RelayState::Done);
        let error = tokio::time::timeout(Duration::from_secs(5), waiting).await.unwrap().unwrap().unwrap();
        assert_eq!(error.0, BrokerReason::Connect);
    }

    /// A signer that answers after a delay, with a signature that the test server accepts.
    struct SlowSigner(Duration);

    impl SignerLink for SlowSigner {
        async fn sign(&self, _request: SignRequest) -> Result<Vec<u8>, String> {
            tokio::time::sleep(self.0).await;
            Ok(vec![0, 0, 0, 0])
        }
    }

    fn pool_for(
        server: &crate::broker::ssh::testserver::TestServer,
        timeouts: Timeouts,
        signer: Arc<SlowSigner>,
    ) -> Arc<HostPool<SlowSigner>> {
        let target = Target {
            index: 3,
            address: server.addr.ip().to_string(),
            port: server.addr.port(),
            pinned: vec![server.host.blob()],
            user: "deploy".to_string(),
            public_key: vec![1, 2, 3],
            algorithm: "ssh-ed25519".to_string(),
        };
        let kex = KexContext { policy: crate::settings::KexPolicy::Prefer, reporter: Arc::new(KexReporter::new()) };
        Arc::new(HostPool::new(target, timeouts, signer, kex, Arc::new(RelayGate::new())))
    }

    /// 4.22 item 4: `runner.ssh_connect_timeout` does not bound the wait for the signature. With a connect bound of
    /// 1 s, a sign bound of 5 s and a signer that answers after 2 s, the pool gives a session. Before the fix the pool
    /// wrapped the whole connection in the connect bound and gave `timeout`.
    #[tokio::test]
    async fn p4_22_the_connect_bound_does_not_cut_the_wait_for_the_signature() {
        use crate::broker::ssh::testserver::{ServerConfig, TestServer};
        let server = TestServer::start(ServerConfig::with(&[pupitre_core::run::KexMethod::Curve25519Sha256])).await;
        let timeouts = Timeouts { connect: Duration::from_secs(1), sign: Duration::from_secs(5) };
        let pool = pool_for(&server, timeouts, Arc::new(SlowSigner(Duration::from_secs(2))));
        let lease = pool.acquire(false).await.map_err(|e| e.1).unwrap();
        assert!(lease.conn.is_alive());
    }

    /// 4.22 item 4: a signature that does not come in `runner.ssh_sign_timeout` gives the reason `auth`, and a host
    /// that does not answer in `runner.ssh_connect_timeout` gives the reason `timeout`.
    #[tokio::test]
    async fn p4_22_the_sign_bound_gives_auth_and_the_connect_bound_gives_timeout() {
        use crate::broker::ssh::testserver::{ServerConfig, TestServer};
        let server = TestServer::start(ServerConfig::with(&[pupitre_core::run::KexMethod::Curve25519Sha256])).await;
        let timeouts = Timeouts { connect: Duration::from_secs(5), sign: Duration::from_millis(300) };
        let pool = pool_for(&server, timeouts, Arc::new(SlowSigner(Duration::from_secs(3))));
        let error = pool.acquire(false).await.err().unwrap();
        assert_eq!(error.0, BrokerReason::Auth, "{error:?}");
        // A host that accepts the TCP connection and says nothing.
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = silent.local_addr().unwrap();
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((stream, _)) = silent.accept().await {
                held.push(stream);
            }
        });
        let mut quiet = TestServer::start(ServerConfig::with(&[pupitre_core::run::KexMethod::Curve25519Sha256])).await;
        quiet.addr = addr;
        let timeouts = Timeouts { connect: Duration::from_millis(300), sign: Duration::from_secs(5) };
        let pool = pool_for(&quiet, timeouts, Arc::new(SlowSigner(Duration::ZERO)));
        let error = pool.acquire(false).await.err().unwrap();
        assert_eq!(error.0, BrokerReason::Timeout, "{error:?}");
    }

    /// 4.22 connection rule 5: a host refuses the first channel, so the connection takes no session. When its
    /// session ends the pool removes the slot and closes the connection. Before the fix the slot stayed, with its idle
    /// connection, until the broker ended.
    #[tokio::test]
    async fn p4_22_a_connection_that_took_no_channel_goes_when_its_session_ends() {
        use crate::broker::ssh::testserver::{ServerConfig, TestServer};
        let server = TestServer::start(ServerConfig::with(&[pupitre_core::run::KexMethod::Curve25519Sha256])).await;
        let timeouts = Timeouts { connect: Duration::from_secs(5), sign: Duration::from_secs(5) };
        let pool = pool_for(&server, timeouts, Arc::new(SlowSigner(Duration::ZERO)));
        let lease = pool.acquire(false).await.map_err(|e| e.1).unwrap();
        assert_eq!(pool.connection_count(), 1);
        pool.refused_channel(&lease);
        drop(lease);
        assert_eq!(pool.connection_count(), 0, "the slot with no place and no session goes");
    }
}
