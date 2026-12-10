// SPDX-License-Identifier: MIT OR Apache-2.0
//! The part of the relay in the runner node (4.22 step 7, 4.24). One task of the runner node serves
//! the two sockets of a run:
//!
//! - The second pair of 4.22 joins the runner node and the signer. The task reads `RELAY_SIGN`,
//!   numbers nothing (the signer counts `n` from 1, and the task checks `last + 1`), writes the row
//!   of the request to the relay, and reads the reply of the page. It writes `RELAY_SIGNATURE` or
//!   `RELAY_REFUSED` to the signer.
//! - The standard input of the broker is a socket of the runner node. The task reads `KEX` from it and
//!   writes `STATE` to it.
//!
//! Every [`POLL_PERIOD`] the task reads the replies of the open requests and the state of the
//! relay (4.24). A request has the deadline `runner.ssh_sign_timeout`: after it the task answers the
//! signer with the refusal `unknown_run`. The state `detached` that lasts for `runner.signer_lost_grace`
//! ends the run (4.24), and [`Link::signer_lost`] tells it to the loop of the run.
//!
//! The task never holds a key. A sign request holds the data of one user authentication, and a
//! reply holds a signature: both are public values.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::os::unix::net::UnixStream as StdStream;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use pupitre_core::ids::RunId;
use pupitre_core::log_event::LogEvent;
use pupitre_core::run::KexMethod;
use pupitre_store::types::{Fence, SignRefusal, SignReply, SignRequestRow};
use tokio::net::UnixStream;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use super::{POLL_PERIOD, Relay, RelayState, kex};
use crate::broker::control::{read_frame, write_frame};
use crate::executor::LogSink;
use crate::signer::protocol::RelayMessage;

/// What the task needs to know about a run.
#[derive(Debug, Clone)]
pub struct LinkConfig {
    /// The run.
    pub run: RunId,
    /// The lease of the runner node: the writes of the relay are fenced (2.21).
    pub fence: Option<Fence>,
    /// The name of each SSH host, by its index in `ssh.json` (4.22 step 4).
    pub hosts: Vec<String>,
    /// `runner.ssh_sign_timeout`: the deadline of a request.
    pub sign_timeout: Duration,
    /// The period of the polls of the store.
    pub period: Duration,
}

impl LinkConfig {
    /// A configuration with the standard period of 200 ms.
    pub fn new(run: RunId, fence: Option<Fence>, hosts: Vec<String>, sign_timeout: Duration) -> LinkConfig {
        LinkConfig { run, fence, hosts, sign_timeout, period: POLL_PERIOD }
    }
}

/// The methods that the broker reported and the record does not hold yet.
#[derive(Debug, Default)]
struct Inbox {
    /// The method of each host with the rule of 4.22.
    methods: BTreeMap<String, KexMethod>,
    /// The hosts whose method changed since the last [`Link::take_kex`].
    changed: BTreeSet<String>,
    /// The count of the `KEX` frames for a host of the run since the start.
    frames: u64,
}

#[derive(Debug)]
struct Shared {
    inbox: Mutex<Inbox>,
    /// The time at which the relay became `detached`, or `None` while it is `attached`.
    detached: watch::Sender<Option<Instant>>,
    stop: watch::Sender<bool>,
}

/// The link of the runner node to the signer and to the broker of one run. A drop of the link
/// ends the task, after it sent `STATE` `done`.
#[derive(Debug)]
pub struct Link {
    shared: Arc<Shared>,
}

impl Link {
    /// Start the task on the two sockets: the socket of the signer and the socket of the broker. The
    /// call needs a Tokio runtime.
    pub fn start(
        relay: Relay,
        config: LinkConfig,
        signer: StdStream,
        broker: StdStream,
        log: LogSink,
    ) -> std::io::Result<Link> {
        for s in [&signer, &broker] {
            s.set_nonblocking(true)?;
        }
        let (signer, broker) = (UnixStream::from_std(signer)?, UnixStream::from_std(broker)?);
        let shared = Arc::new(Shared {
            inbox: Mutex::new(Inbox::default()),
            detached: watch::channel(None).0,
            stop: watch::channel(false).0,
        });
        tokio::spawn(task(relay, config, signer, broker, shared.clone(), log));
        Ok(Link { shared })
    }

    /// The methods of the key exchanges since the last call, one entry for each host that changed,
    /// with the rule of 4.22 applied (the first method, and a classical method after a
    /// post-quantum one).
    pub fn take_kex(&self) -> BTreeMap<String, KexMethod> {
        let mut inbox = self.shared.inbox.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = std::mem::take(&mut inbox.changed);
        changed.into_iter().filter_map(|h| inbox.methods.get(&h).map(|m| (h, *m))).collect()
    }

    /// The count of the `KEX` frames that the broker sent for a host of the run, with the frames that the rule of 4.22
    /// drops. A key exchange on an open connection sends one more frame (4.24).
    pub fn kex_frames(&self) -> u64 {
        self.shared.inbox.lock().unwrap_or_else(PoisonError::into_inner).frames
    }

    /// Finish when the relay stayed `detached` for `grace` (4.24). Never finish while the relay is
    /// `attached`, and never when the task ended.
    pub async fn signer_lost(&self, grace: Duration) {
        let mut rx = self.shared.detached.subscribe();
        loop {
            let since = *rx.borrow_and_update();
            match since {
                None => {
                    if rx.changed().await.is_err() {
                        std::future::pending::<()>().await;
                    }
                }
                Some(at) => {
                    tokio::select! {
                        () = tokio::time::sleep_until(at + grace) => return,
                        changed = rx.changed() => {
                            if changed.is_err() {
                                std::future::pending::<()>().await;
                            }
                        }
                    }
                }
            }
        }
    }

    /// Tell the task to send `STATE` `done` and to end (4.24).
    pub fn finish(&self) {
        self.shared.stop.send_replace(true);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.finish();
    }
}

/// The frames of a socket, read by a task of their own: a read of a frame is not safe to cancel.
fn frames(mut read: tokio::net::unix::OwnedReadHalf) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel(16);
    tokio::spawn(async move {
        while let Ok(Some(body)) = read_frame(&mut read).await {
            if tx.send(body).await.is_err() {
                return;
            }
        }
    });
    rx
}

async fn receive(rx: &mut Option<mpsc::Receiver<Vec<u8>>>) -> Option<Vec<u8>> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

struct Task {
    relay: Relay,
    config: LinkConfig,
    shared: Arc<Shared>,
    log: LogSink,
    /// The writer to the signer.
    signer: tokio::net::unix::OwnedWriteHalf,
    /// The writer to the broker. `None` after a failed write: the broker is gone.
    broker: Option<tokio::net::unix::OwnedWriteHalf>,
    /// The requests that wait for a reply, with their deadline.
    waiting: BTreeMap<u64, Instant>,
    /// The last number that the signer gave.
    last_n: u64,
    state: Option<RelayState>,
}

impl Task {
    /// Write to the signer. An error means that the signer is gone.
    async fn send_to_signer(&mut self, message: &RelayMessage) -> Result<(), ()> {
        write_frame(&mut self.signer, &message.encode()).await.map_err(|_| ())
    }

    async fn send_to_broker(&mut self, message: &RelayMessage) {
        if let Some(out) = self.broker.as_mut()
            && write_frame(out, &message.encode()).await.is_err()
        {
            self.broker = None;
        }
    }

    /// A `RELAY_SIGN` of the signer (4.24). The number must be `last + 1`: another number is a defect of
    /// the signer, and the task ends.
    async fn sign(&mut self, n: u64, index: u32, data: Vec<u8>) -> Result<(), ()> {
        if n != self.last_n.wrapping_add(1) {
            self.log.store_error("relay", &format!("the signer sent n = {n} after {}", self.last_n));
            return Err(());
        }
        self.last_n = n;
        let refused = RelayMessage::Refused { n, reason: SignRefusal::UnknownRun };
        if usize::try_from(index).map_or(true, |i| i >= self.config.hosts.len()) {
            return self.send_to_signer(&refused).await;
        }
        let row = SignRequestRow { n, host_index: index, data };
        let put = self.relay.put_request(&self.config.run, &row, self.config.sign_timeout, self.config.fence.as_ref());
        match put.await {
            Ok(()) => {
                self.waiting.insert(n, Instant::now() + self.config.sign_timeout);
                Ok(())
            }
            Err(e) => {
                self.log.store_error("put_sign_request", &e);
                self.send_to_signer(&refused).await
            }
        }
    }

    /// The replies of the page and the requests past their deadline.
    async fn replies(&mut self) -> Result<(), ()> {
        let numbers: Vec<u64> = self.waiting.keys().copied().collect();
        for n in numbers {
            let reply = match self.relay.take_reply(&self.config.run, n).await {
                Ok(reply) => reply,
                Err(e) => {
                    self.log.store_error("take_sign_reply", &e);
                    None
                }
            };
            let message = match reply {
                Some(SignReply::Signature(sig)) => RelayMessage::Signature { n, sig },
                Some(SignReply::Refused(reason)) => RelayMessage::Refused { n, reason },
                None if self.waiting.get(&n).is_some_and(|at| *at <= Instant::now()) => {
                    RelayMessage::Refused { n, reason: SignRefusal::UnknownRun }
                }
                None => continue,
            };
            self.waiting.remove(&n);
            self.send_to_signer(&message).await?;
        }
        Ok(())
    }

    /// The state of the relay: send each change to the signer and to the broker (4.24).
    async fn states(&mut self) -> Result<(), ()> {
        let state = match self.relay.state(&self.config.run, false).await {
            Ok(state) => state,
            Err(e) => {
                self.log.store_error("read_relay_poll", &e);
                return Ok(());
            }
        };
        if self.state == Some(state) {
            return Ok(());
        }
        self.state = Some(state);
        let run = self.config.run;
        self.shared.detached.send_replace(match state {
            RelayState::Detached => Some(Instant::now()),
            _ => None,
        });
        match state {
            RelayState::Attached => self.log.emit(LogEvent::RelayAttached { run }),
            _ => self.log.emit(LogEvent::RelayDetached { run }),
        }
        let message = RelayMessage::State(state);
        self.send_to_broker(&message).await;
        self.send_to_signer(&message).await
    }

    fn kex(&self, index: u32, method: KexMethod) {
        let Some(host) = usize::try_from(index).ok().and_then(|i| self.config.hosts.get(i)) else { return };
        let mut inbox = self.shared.inbox.lock().unwrap_or_else(PoisonError::into_inner);
        inbox.frames += 1;
        if kex::merge(&mut inbox.methods, host, method) {
            inbox.changed.insert(host.clone());
        }
    }
}

async fn task(
    relay: Relay,
    config: LinkConfig,
    signer: UnixStream,
    broker: UnixStream,
    shared: Arc<Shared>,
    log: LogSink,
) {
    let (signer_read, signer_write) = signer.into_split();
    let (broker_read, broker_write) = broker.into_split();
    let mut signer_rx = Some(frames(signer_read));
    let mut broker_rx = Some(frames(broker_read));
    let mut stop = shared.stop.subscribe();
    let mut tick = tokio::time::interval(config.period);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut task = Task {
        relay,
        config,
        shared,
        log,
        signer: signer_write,
        broker: Some(broker_write),
        waiting: BTreeMap::new(),
        last_n: 0,
        state: None,
    };
    loop {
        let step: Result<(), ()> = tokio::select! {
            frame = receive(&mut signer_rx) => match frame.map(|b| RelayMessage::decode(&b)) {
                Some(Ok(RelayMessage::Sign { n, index, data })) => task.sign(n, index, data).await,
                // The signer closed its socket, or sent a message that is not RELAY_SIGN.
                _ => Err(()),
            },
            frame = receive(&mut broker_rx) => {
                match frame.map(|b| RelayMessage::decode(&b)) {
                    Some(Ok(RelayMessage::Kex { index, method })) => task.kex(index, method),
                    // The pair of the broker closed or the broker sent another frame: no `KEX` comes more.
                    _ => broker_rx = None,
                }
                Ok(())
            },
            _ = tick.tick() => match task.replies().await {
                Ok(()) => task.states().await,
                Err(()) => Err(()),
            },
            _ = stop.changed() => {
                let done = RelayMessage::State(RelayState::Done);
                task.send_to_broker(&done).await;
                let _ = task.send_to_signer(&done).await;
                return;
            }
        };
        if step.is_err() {
            // The signer is gone: the broker gets no more signatures, and the relay has no state to tell.
            task.shared.detached.send_replace(None);
            return;
        }
    }
}
