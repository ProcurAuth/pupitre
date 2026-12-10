// SPDX-License-Identifier: MIT OR Apache-2.0
//! One SSH connection of the broker to one host (4.22): the TCP connection, the key exchange,
//! the authentication with a signature of the signer, then the session channels (RFC 4254).
//!
//! After the authentication two tasks serve the connection. The reader task reads the packets.
//! The actor task owns the sending direction and the state of the channels. It answers the
//! requests of the host, follows the windows of each channel and runs each new key exchange.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::sync::{Notify, Semaphore, mpsc, oneshot};
use tokio::time::Instant;

use super::cipher::DirectionKey;
use super::kex::{self, Chosen, Ephemeral, KexError, Transcript};
use super::transport::{CLIENT_VERSION, PacketReader, PacketWriter, TransportError};
use crate::broker::control::KexContext;
use crate::signer::protocol::SignRequest;
use crate::signer::wire::{Reader, WireError, Writer};

// The message numbers of RFC 4250, 4.1.2.
const MSG_DISCONNECT: u8 = 1;
const MSG_IGNORE: u8 = 2;
const MSG_UNIMPLEMENTED: u8 = 3;
const MSG_DEBUG: u8 = 4;
const MSG_SERVICE_REQUEST: u8 = 5;
const MSG_SERVICE_ACCEPT: u8 = 6;
const MSG_USERAUTH_REQUEST: u8 = 50;
const MSG_USERAUTH_FAILURE: u8 = 51;
const MSG_USERAUTH_SUCCESS: u8 = 52;
const MSG_USERAUTH_BANNER: u8 = 53;
const MSG_GLOBAL_REQUEST: u8 = 80;
const MSG_REQUEST_SUCCESS: u8 = 81;
const MSG_REQUEST_FAILURE: u8 = 82;
const MSG_CHANNEL_OPEN: u8 = 90;
const MSG_CHANNEL_OPEN_CONFIRMATION: u8 = 91;
const MSG_CHANNEL_OPEN_FAILURE: u8 = 92;
const MSG_CHANNEL_WINDOW_ADJUST: u8 = 93;
const MSG_CHANNEL_DATA: u8 = 94;
const MSG_CHANNEL_EXTENDED_DATA: u8 = 95;
const MSG_CHANNEL_EOF: u8 = 96;
const MSG_CHANNEL_CLOSE: u8 = 97;
const MSG_CHANNEL_REQUEST: u8 = 98;
const MSG_CHANNEL_SUCCESS: u8 = 99;
const MSG_CHANNEL_FAILURE: u8 = 100;

/// The window that the broker gives a session channel, as OpenSSH (`CHAN_SES_WINDOW_DEFAULT`).
pub const LOCAL_WINDOW: u32 = 2 * 1024 * 1024;

/// The largest data packet that the broker accepts, as OpenSSH (`CHAN_SES_PACKET_DEFAULT`).
pub const LOCAL_MAX_PACKET: u32 = 32 * 1024;

/// A new key exchange after this count of bytes in one direction (RFC 4253, 9: 1 GiB).
const REKEY_BYTES: u64 = 1 << 30;

/// A new key exchange before the sequence numbers come near their wrap (strict mode).
const REKEY_PACKETS: u32 = 1 << 30;

/// The commands of the actor that the sessions send. The queue is bounded.
const COMMAND_QUEUE: usize = 256;

/// The packets that the reader keeps for the actor. The queue is bounded.
const PACKET_QUEUE: usize = 64;

/// The failure of a new connection, with its reason of the closed list of 4.22.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectError {
    /// `connect`: TCP, the version, the key exchange or the service.
    Connect(String),
    /// `kex`: the host has no key exchange method of the list of the broker.
    Kex(String),
    /// `host_key`: a host key that is not pinned, or a signature that does not verify.
    HostKey(String),
    /// `auth`: the signer refused, or the host refused the key of the run.
    Auth(String),
    /// `limit`: the signer refused because the run has too many open requests or signatures of the host
    /// (4.23, 4.24).
    Limit(String),
    /// `timeout`: the TCP connection, the version, the key exchange, the service request or the answer of the host to
    /// the authentication passed `runner.ssh_connect_timeout`.
    Timeout(String),
}

impl ConnectError {
    /// The reason of the closed list of 4.22 that the broker gives to the client, with the text of the cause.
    pub fn into_reason(self) -> (pupitre_core::run::BrokerReason, String) {
        use pupitre_core::run::BrokerReason;
        match self {
            ConnectError::Connect(t) => (BrokerReason::Connect, t),
            ConnectError::Kex(t) => (BrokerReason::Kex, t),
            ConnectError::HostKey(t) => (BrokerReason::HostKey, t),
            ConnectError::Auth(t) => (BrokerReason::Auth, t),
            ConnectError::Limit(t) => (BrokerReason::Limit, t),
            ConnectError::Timeout(t) => (BrokerReason::Timeout, t),
        }
    }
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConnectError::Connect(t)
            | ConnectError::Kex(t)
            | ConnectError::HostKey(t)
            | ConnectError::Auth(t)
            | ConnectError::Limit(t)
            | ConnectError::Timeout(t) => f.write_str(t),
        }
    }
}

impl From<TransportError> for ConnectError {
    fn from(e: TransportError) -> ConnectError {
        ConnectError::Connect(e.to_string())
    }
}

impl From<KexError> for ConnectError {
    fn from(e: KexError) -> ConnectError {
        match e {
            KexError::HostKey(t) => ConnectError::HostKey(t.to_string()),
            KexError::NoMethod(t) => ConnectError::Kex(t.to_string()),
            KexError::Protocol(t) => ConnectError::Connect(t.to_string()),
        }
    }
}

impl From<WireError> for ConnectError {
    fn from(_: WireError) -> ConnectError {
        ConnectError::Connect("a message of the host does not have its form".to_string())
    }
}

/// The access to the signer of the run: one request at a time on the socket pair.
pub trait SignerLink: Send + Sync + 'static {
    /// Ask a signature. `Err` holds the refusal of the signer, or the failure of the link.
    fn sign(&self, request: SignRequest) -> impl std::future::Future<Output = Result<Vec<u8>, String>> + Send;
}

/// What a connection needs to know of its host.
#[derive(Debug, Clone)]
pub struct Target {
    /// The index of the host in `ssh.json`.
    pub index: u32,
    /// The address of the host.
    pub address: String,
    /// The port of the host.
    pub port: u16,
    /// The pinned host keys of the host, in the SSH wire form.
    pub pinned: Vec<Vec<u8>>,
    /// The SSH user of the host (4.13).
    pub user: String,
    /// The public key of the run, in the SSH wire form.
    pub public_key: Vec<u8>,
    /// The signature algorithm of the key of the run.
    pub algorithm: String,
}

impl Target {
    /// The host key algorithms of the pinned keys, in the order of preference of the broker.
    fn host_key_algorithms(&self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        for name in ["ssh-ed25519", "ecdsa-sha2-nistp256", "ecdsa-sha2-nistp384", "rsa-sha2-512", "rsa-sha2-256"] {
            let some = self
                .pinned
                .iter()
                .any(|k| crate::signer::keys::PublicKey::parse(k).is_ok_and(|p| p.algorithms().contains(&name)));
            if some {
                out.push(name);
            }
        }
        out
    }
}

/// The state of one key exchange that runs on an open connection.
struct Rekey {
    ours: Vec<u8>,
    theirs: Option<Vec<u8>>,
    chosen: Option<Chosen>,
    ephemeral: Option<Ephemeral>,
    sent_newkeys: bool,
    /// The end of `runner.ssh_connect_timeout` from the start of the exchange: a host that does not
    /// end the exchange before it loses the connection.
    deadline: Instant,
}

/// The answers to messages of the host that wait while a key exchange of the broker runs: from its
/// `SSH_MSG_KEXINIT` to its `SSH_MSG_NEWKEYS`, the broker sends only messages of the key exchange
/// (RFC 4253, 7.1). Each such answer is a failure or a close, so counts hold them. The memory thus
/// does not grow with the count of messages of the host.
#[derive(Debug, Default)]
struct Waiting {
    /// `SSH_MSG_REQUEST_FAILURE`: one for each global request with `want reply`.
    global_failures: u64,
    /// For each channel, by the channel number of the host: the count of `SSH_MSG_CHANNEL_FAILURE`,
    /// then `SSH_MSG_CHANNEL_CLOSE` when the flag is true. Only a channel of the broker gets an
    /// answer, so the map has one entry for each channel at most.
    channels: BTreeMap<u32, (u64, bool)>,
}

/// The bounds of a new connection (4.22).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// `runner.ssh_connect_timeout`: the TCP connection, the version, the key exchange, the service request and the
    /// answer of the host to the authentication. It also bounds each later key exchange.
    pub connect: Duration,
    /// `runner.ssh_sign_timeout`: the wait for the signature of the run.
    pub sign: Duration,
}

/// Bound one step of a connection with `runner.ssh_connect_timeout`.
async fn within<T>(
    bound: Duration,
    what: &str,
    step: impl std::future::Future<Output = Result<T, ConnectError>>,
) -> Result<T, ConnectError> {
    match tokio::time::timeout(bound, step).await {
        Ok(result) => result,
        Err(_) => Err(ConnectError::Timeout(format!("{what} passed runner.ssh_connect_timeout"))),
    }
}

/// What the first part of a connection gives: the two directions with their keys, the exchange hash and the proof of
/// the host that the signer checks.
struct Handshake {
    reader: PacketReader,
    writer: PacketWriter,
    server_version: Vec<u8>,
    session_id: Vec<u8>,
    host_key: Vec<u8>,
    host_signature: Vec<u8>,
}

/// TCP, the versions, the key exchange in the strict mode with the check of the pinned host key, and the service
/// request (4.22, connection rules 1 and 2).
async fn handshake(target: &Target, kex: &KexContext) -> Result<Handshake, ConnectError> {
    let stream = TcpStream::connect((target.address.as_str(), target.port))
        .await
        .map_err(|e| ConnectError::Connect(format!("the TCP connection failed: {e}")))?;
    let _ = stream.set_nodelay(true);
    let (read_half, write_half) = stream.into_split();
    let mut reader = PacketReader::new(read_half);
    let mut writer = PacketWriter::new(write_half);
    writer.write_version().await?;
    let server_version = reader.read_version().await?;
    let algorithms = target.host_key_algorithms();
    if algorithms.is_empty() {
        return Err(ConnectError::HostKey("no pinned key of the host has a type of 4.22".to_string()));
    }
    let ours = kex::client_kexinit(&algorithms, true, kex.policy);
    writer.write_packet(&ours).await?;
    // Strict mode: the first message of the host MUST be its KEXINIT.
    let theirs = reader.read_packet().await?;
    if theirs[0] != kex::MSG_KEXINIT {
        return Err(ConnectError::Connect("the first message of the host is not SSH_MSG_KEXINIT".to_string()));
    }
    let chosen = kex::negotiate(&ours, &theirs)?;
    if !chosen.strict {
        return Err(ConnectError::Connect(
            "the host has no strict key exchange (kex-strict-s-v00@openssh.com)".to_string(),
        ));
    }
    let ephemeral = Ephemeral::new(chosen.kex)?;
    writer.write_packet(&ephemeral.init_message()).await?;
    let reply = reader.read_packet().await?;
    let transcript = Transcript {
        client_version: CLIENT_VERSION,
        server_version: &server_version,
        client_kexinit: &ours,
        server_kexinit: &theirs,
    };
    let exchange = kex::exchange(ephemeral, &reply, &transcript)?;
    exchange.check_host(&target.pinned, &chosen.host_key)?;
    let session_id = exchange.exchange_hash.clone();
    let (sealing, opening) = exchange.keys(&session_id, &chosen)?;
    writer.write_packet(&[kex::MSG_NEWKEYS]).await?;
    writer.new_key(sealing);
    let newkeys = reader.read_packet().await?;
    if newkeys != [kex::MSG_NEWKEYS] {
        return Err(ConnectError::Connect("expected SSH_MSG_NEWKEYS".to_string()));
    }
    reader.new_key(opening);
    // The key exchange ended: the runner node learns its method (4.22 "The method of each host").
    kex.reporter.report(target.index, exchange.method);

    let mut w = Writer::new();
    w.u8(MSG_SERVICE_REQUEST).text("ssh-userauth");
    writer.write_packet(&w.0).await?;
    let accept = read_skipping(&mut reader).await?;
    let mut r = Reader::new(&accept);
    if r.u8()? != MSG_SERVICE_ACCEPT || r.string()? != b"ssh-userauth" {
        return Err(ConnectError::Connect("the host did not accept the service ssh-userauth".to_string()));
    }
    Ok(Handshake {
        reader,
        writer,
        server_version,
        session_id,
        host_key: exchange.host_key.clone(),
        host_signature: exchange.signature.clone(),
    })
}

/// The answer of the host to the request of the authentication.
async fn authenticated(reader: &mut PacketReader) -> Result<(), ConnectError> {
    loop {
        let answer = read_skipping(reader).await?;
        match answer[0] {
            MSG_USERAUTH_SUCCESS => return Ok(()),
            MSG_USERAUTH_BANNER => continue,
            MSG_USERAUTH_FAILURE => {
                return Err(ConnectError::Auth("the host refused the key of the run".to_string()));
            }
            _ => return Err(ConnectError::Connect("an unexpected message during the authentication".to_string())),
        }
    }
}

/// Open a connection to a host: TCP, the versions, the key exchange in the strict mode, the
/// check of the pinned host key, and the authentication `publickey` with a signature of the
/// signer (4.22, connection rules 1 to 3).
///
/// `runner.ssh_connect_timeout` bounds the TCP connection, the version, the key exchange, the service request and the
/// answer of the host to the authentication: the reason is `timeout`. `runner.ssh_sign_timeout` bounds the wait for
/// the signature alone: the reason is `auth` (4.22 item 4). It also bounds each later key exchange.
pub async fn connect<L: SignerLink>(
    target: &Target,
    signer: Arc<L>,
    timeouts: Timeouts,
    kex: &KexContext,
) -> Result<Connection, ConnectError> {
    let first =
        within(timeouts.connect, "the connection, the key exchange or the service request", handshake(target, kex))
            .await?;
    let Handshake { mut reader, mut writer, server_version, session_id, host_key, host_signature } = first;

    // The authentication: the data of RFC 4252 7, signed by the signer.
    let mut body = Writer::new();
    body.u8(MSG_USERAUTH_REQUEST).text(&target.user).text("ssh-connection").text("publickey").bool(true);
    body.text(&target.algorithm).string(&target.public_key);
    let mut data = Writer::new();
    data.string(&session_id).raw(&body.0);
    let request = SignRequest {
        index: target.index,
        host_key,
        exchange_hash: session_id.clone(),
        host_signature,
        data: data.into_bytes(),
    };
    let asked = tokio::time::timeout(timeouts.sign, signer.sign(request)).await;
    let signature = match asked {
        Ok(result) => result.map_err(|reason| match reason.as_str() {
            "host_key" => ConnectError::HostKey("the signer refused the host key".to_string()),
            "limit" => ConnectError::Limit("the signer refused the request: the run is at a limit".to_string()),
            _ => ConnectError::Auth(format!("the signer refused the request: {reason}")),
        })?,
        Err(_) => {
            return Err(ConnectError::Auth("the signer gave no signature in runner.ssh_sign_timeout".to_string()));
        }
    };
    body.string(&signature);
    within(timeouts.connect, "the answer of the host to the authentication", async {
        writer.write_packet(&body.0).await?;
        authenticated(&mut reader).await
    })
    .await?;
    Ok(Connection::start(reader, writer, target.clone(), session_id, server_version, timeouts.connect, kex.clone()))
}

/// Read a packet, and skip `SSH_MSG_IGNORE` and `SSH_MSG_DEBUG`. A `SSH_MSG_DISCONNECT` ends
/// the connection.
async fn read_skipping(reader: &mut PacketReader) -> Result<Vec<u8>, ConnectError> {
    loop {
        let p = reader.read_packet().await?;
        match p[0] {
            MSG_IGNORE | MSG_DEBUG => continue,
            MSG_DISCONNECT => return Err(ConnectError::Connect("the host closed the connection".to_string())),
            _ => return Ok(p),
        }
    }
}

/// An event of a session channel, for its session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChanEvent {
    /// `SSH_MSG_CHANNEL_DATA`
    Data(Vec<u8>),
    /// `SSH_MSG_CHANNEL_EXTENDED_DATA` of the type 1 (`stderr`).
    ExtData(Vec<u8>),
    /// `SSH_MSG_CHANNEL_EOF`
    Eof,
    /// The request `exit-status`.
    ExitStatus(u32),
    /// The request `exit-signal`.
    ExitSignal,
    /// `SSH_MSG_CHANNEL_CLOSE`, or the end of the connection.
    Closed,
}

/// The failure of a new channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// The host refused the channel, for example at `MaxSessions` (4.22 connection rule 5).
    Refused,
    /// The connection is closed.
    Closed,
}

/// The events of one channel for its session (RFC 4254, 5 and 6). The data waits as bytes, so a
/// host that sends many small packets costs no memory above the window of the channel. Each other
/// event comes one time at most, or answers a request of the session. The bytes of the data and of
/// the extended data go to two descriptors of the client, so their order between the two does not
/// count.
#[derive(Default)]
struct Inbox {
    state: std::sync::Mutex<InboxState>,
    notify: Notify,
}

#[derive(Default)]
struct InboxState {
    data: Vec<u8>,
    ext_data: Vec<u8>,
    eof: bool,
    exit: Option<ChanEvent>,
    results: VecDeque<bool>,
    closed: bool,
    /// The session is gone: no event goes to it.
    gone: bool,
}

impl Inbox {
    fn with<T>(&self, f: impl FnOnce(&mut InboxState) -> T) -> T {
        let out = f(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner));
        self.notify.notify_one();
        out
    }

    fn push(&self, f: impl FnOnce(&mut InboxState)) {
        self.with(|s| {
            if !s.gone {
                f(s);
            }
        });
    }

    fn close(&self) {
        self.with(|s| s.closed = true);
    }

    /// The next event: the data first, then the end of the data, the exit, and the close.
    fn take_event(&self) -> Option<ChanEvent> {
        let mut s = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !s.data.is_empty() {
            return Some(ChanEvent::Data(std::mem::take(&mut s.data)));
        }
        if !s.ext_data.is_empty() {
            return Some(ChanEvent::ExtData(std::mem::take(&mut s.ext_data)));
        }
        if std::mem::take(&mut s.eof) {
            return Some(ChanEvent::Eof);
        }
        if let Some(exit) = s.exit.take() {
            return Some(exit);
        }
        s.closed.then_some(ChanEvent::Closed)
    }

    /// The next answer to a request: `Some(None)` when the channel is closed.
    fn take_result(&self) -> Option<Option<bool>> {
        let mut s = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        match s.results.pop_front() {
            Some(ok) => Some(Some(ok)),
            None => s.closed.then_some(None),
        }
    }
}

enum Cmd {
    Open { reply: oneshot::Sender<Result<Opened, OpenError>> },
    Request { id: u32, name: &'static str, want_reply: bool, data: Vec<u8> },
    Data { id: u32, bytes: Vec<u8> },
    Eof { id: u32 },
    Close { id: u32 },
    Consumed { id: u32, n: u32 },
    Disconnect,
}

struct Opened {
    id: u32,
    window: Arc<Semaphore>,
    max_packet: usize,
    inbox: Arc<Inbox>,
}

struct ChannelState {
    remote_id: u32,
    window: Arc<Semaphore>,
    inbox: Arc<Inbox>,
    local_window: u32,
    consumed: u32,
    sent_eof: bool,
    sent_close: bool,
    /// The host sent `SSH_MSG_CHANNEL_EOF`.
    got_eof: bool,
    /// The host sent `exit-status` or `exit-signal`.
    got_exit: bool,
    /// The requests of the session with `want reply` that wait for their answer.
    replies: u32,
    open: Option<oneshot::Sender<Result<Opened, OpenError>>>,
}

/// An open, authenticated connection. Its clones share it.
#[derive(Clone)]
pub struct Connection {
    cmd: mpsc::Sender<Cmd>,
    alive: Arc<AtomicBool>,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection").field("alive", &self.is_alive()).finish()
    }
}

impl Connection {
    fn start(
        reader: PacketReader,
        writer: PacketWriter,
        target: Target,
        session_id: Vec<u8>,
        server_version: Vec<u8>,
        kex_timeout: Duration,
        kex: KexContext,
    ) -> Connection {
        let (cmd_tx, cmd_rx) = mpsc::channel(COMMAND_QUEUE);
        let (packet_tx, packet_rx) = mpsc::channel(PACKET_QUEUE);
        let (keys_tx, keys_rx) = mpsc::unbounded_channel();
        let alive = Arc::new(AtomicBool::new(true));
        tokio::spawn(read_loop(reader, packet_tx, keys_rx));
        let actor = Actor {
            writer,
            target,
            session_id,
            channels: BTreeMap::new(),
            next_id: 0,
            rekey: None,
            waiting: Waiting::default(),
            keys_tx,
            server_version,
            received: 0,
            received_packets: 0,
            kex_timeout,
            kex,
        };
        tokio::spawn(actor.run(cmd_rx, packet_rx, alive.clone()));
        Connection { cmd: cmd_tx, alive }
    }

    /// True while the connection is open.
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// Open a session channel (RFC 4254, 6.1).
    pub async fn open_session(&self) -> Result<Channel, OpenError> {
        let (reply, rx) = oneshot::channel();
        self.cmd.send(Cmd::Open { reply }).await.map_err(|_| OpenError::Closed)?;
        let opened = rx.await.map_err(|_| OpenError::Closed)??;
        Ok(Channel {
            id: opened.id,
            cmd: self.cmd.clone(),
            window: opened.window,
            max_packet: opened.max_packet,
            inbox: opened.inbox,
        })
    }

    /// Close the connection with `SSH_MSG_DISCONNECT`.
    pub async fn disconnect(&self) {
        let _ = self.cmd.send(Cmd::Disconnect).await;
    }
}

/// One session channel.
pub struct Channel {
    id: u32,
    cmd: mpsc::Sender<Cmd>,
    window: Arc<Semaphore>,
    max_packet: usize,
    inbox: Arc<Inbox>,
}

impl Drop for Channel {
    fn drop(&mut self) {
        self.inbox.with(|s| s.gone = true);
    }
}

impl Channel {
    /// Send a channel request (RFC 4254, 6). With `want_reply`, wait for its answer: the other
    /// events stay for `next_event`.
    pub async fn request(&mut self, name: &'static str, want_reply: bool, data: Vec<u8>) -> Result<bool, OpenError> {
        self.cmd.send(Cmd::Request { id: self.id, name, want_reply, data }).await.map_err(|_| OpenError::Closed)?;
        if !want_reply {
            return Ok(true);
        }
        loop {
            match self.inbox.take_result() {
                Some(Some(ok)) => return Ok(ok),
                Some(None) => return Err(OpenError::Closed),
                None => self.inbox.notify.notified().await,
            }
        }
    }

    /// The next event. `Closed` at the end.
    pub async fn next_event(&mut self) -> ChanEvent {
        loop {
            if let Some(event) = self.inbox.take_event() {
                return event;
            }
            self.inbox.notify.notified().await;
        }
    }

    /// The part of the channel that sends the data and the end of the input. A task of its
    /// own uses it, so a full window of the host never stops the output of the session.
    pub fn sender(&self) -> ChannelSender {
        ChannelSender { id: self.id, cmd: self.cmd.clone(), window: self.window.clone(), max_packet: self.max_packet }
    }

    /// Tell the host that the session read `n` bytes, so the window grows again.
    pub async fn consumed(&self, n: usize) {
        let _ = self.cmd.send(Cmd::Consumed { id: self.id, n: u32::try_from(n).unwrap_or(u32::MAX) }).await;
    }

    /// `SSH_MSG_CHANNEL_EOF`
    pub async fn eof(&self) {
        let _ = self.cmd.send(Cmd::Eof { id: self.id }).await;
    }

    /// `SSH_MSG_CHANNEL_CLOSE`
    pub async fn close(&self) {
        let _ = self.cmd.send(Cmd::Close { id: self.id }).await;
    }
}

/// The sending part of a channel.
#[derive(Clone)]
pub struct ChannelSender {
    id: u32,
    cmd: mpsc::Sender<Cmd>,
    window: Arc<Semaphore>,
    max_packet: usize,
}

impl ChannelSender {
    /// Send data within the window of the host and its largest packet.
    pub async fn send_data(&self, mut bytes: &[u8]) -> Result<(), OpenError> {
        while !bytes.is_empty() {
            let first = self.window.acquire().await.map_err(|_| OpenError::Closed)?;
            first.forget();
            let mut n = 1usize;
            let want = bytes.len().min(self.max_packet);
            while n < want {
                match self.window.try_acquire() {
                    Ok(p) => {
                        p.forget();
                        n += 1;
                    }
                    Err(_) => break,
                }
                // Many single permits are slow: take the rest of the available ones at once.
                let more = self.window.available_permits().min(want - n);
                if more > 0
                    && let Ok(p) = self.window.try_acquire_many(u32::try_from(more).unwrap_or(u32::MAX))
                {
                    p.forget();
                    n += more;
                }
            }
            let (chunk, rest) = bytes.split_at(n);
            self.cmd.send(Cmd::Data { id: self.id, bytes: chunk.to_vec() }).await.map_err(|_| OpenError::Closed)?;
            bytes = rest;
        }
        Ok(())
    }

    /// `SSH_MSG_CHANNEL_EOF`
    pub async fn eof(&self) {
        let _ = self.cmd.send(Cmd::Eof { id: self.id }).await;
    }
}

/// The reader task: it reads each packet and gives it to the actor. After `SSH_MSG_NEWKEYS` it
/// waits for the new key of the actor.
async fn read_loop(
    mut reader: PacketReader,
    packets: mpsc::Sender<Result<Vec<u8>, String>>,
    mut keys: mpsc::UnboundedReceiver<DirectionKey>,
) {
    loop {
        let packet = match reader.read_packet().await {
            Ok(p) => p,
            Err(e) => {
                let _ = packets.send(Err(e.to_string())).await;
                return;
            }
        };
        let newkeys = packet == [kex::MSG_NEWKEYS];
        if packets.send(Ok(packet)).await.is_err() {
            return;
        }
        if newkeys {
            match keys.recv().await {
                Some(key) => reader.new_key(key),
                None => return,
            }
        }
    }
}

struct Actor {
    writer: PacketWriter,
    target: Target,
    session_id: Vec<u8>,
    channels: BTreeMap<u32, ChannelState>,
    next_id: u32,
    rekey: Option<Rekey>,
    waiting: Waiting,
    keys_tx: mpsc::UnboundedSender<DirectionKey>,
    server_version: Vec<u8>,
    received: u64,
    /// The count of the packets of the host since its last `SSH_MSG_NEWKEYS` (4.22 item 9).
    received_packets: u64,
    /// `runner.ssh_connect_timeout`: the bound of each new key exchange.
    kex_timeout: Duration,
    /// The policy of the method, and the reporter of each key exchange.
    kex: KexContext,
}

/// The time of a deadline, or never.
async fn until(deadline: Option<Instant>) {
    match deadline {
        Some(d) => tokio::time::sleep_until(d).await,
        None => std::future::pending().await,
    }
}

/// A message of a channel with the number of the channel of the host only.
fn channel_message(kind: u8, remote: u32) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(kind).u32(remote);
    w.into_bytes()
}

/// The end of the actor.
struct Stop;

impl Actor {
    async fn run(
        mut self,
        mut cmds: mpsc::Receiver<Cmd>,
        mut packets: mpsc::Receiver<Result<Vec<u8>, String>>,
        alive: Arc<AtomicBool>,
    ) {
        loop {
            // During a key exchange the actor sends no other message: the commands wait.
            let in_kex = self.sends_kex_only();
            let deadline = self.rekey.as_ref().map(|r| r.deadline);
            let result = tokio::select! {
                packet = packets.recv() => match packet {
                    Some(Ok(p)) => self.on_packet(&p).await,
                    _ => Err(Stop),
                },
                cmd = cmds.recv(), if !in_kex => match cmd {
                    Some(c) => self.on_command(c).await,
                    // No handle remains: nobody can use the connection any more.
                    None => Err(Stop),
                },
                // A key exchange that does not end within `runner.ssh_connect_timeout` ends the connection.
                () = until(deadline) => Err(Stop),
            };
            if result.is_err() {
                break;
            }
            if self.rekey.is_none() && self.rekey_due() && self.start_rekey().await.is_err() {
                break;
            }
        }
        alive.store(false, Ordering::SeqCst);
        for (_, ch) in std::mem::take(&mut self.channels) {
            if let Some(open) = ch.open {
                let _ = open.send(Err(OpenError::Closed));
            }
            ch.inbox.close();
            ch.window.close();
        }
        self.writer.shutdown().await;
    }

    /// True when a direction reached 2^30 bytes or 2^30 packets since its last key (RFC 4253, 9, and the strict mode of
    /// 4.22 item 9): a new key exchange starts before a sequence number comes near its wrap.
    fn rekey_due(&self) -> bool {
        self.writer.bytes >= REKEY_BYTES
            || self.received >= REKEY_BYTES
            || u64::from(self.writer.seq) >= u64::from(REKEY_PACKETS)
            || self.received_packets >= u64::from(REKEY_PACKETS)
    }

    async fn send(&mut self, payload: &[u8]) -> Result<(), Stop> {
        self.writer.write_packet(payload).await.map_err(|_| Stop)
    }

    /// True from the `SSH_MSG_KEXINIT` of the broker to its `SSH_MSG_NEWKEYS`: only messages of the
    /// key exchange go out (RFC 4253, 7.1).
    fn sends_kex_only(&self) -> bool {
        self.rekey.as_ref().is_some_and(|r| !r.sent_newkeys)
    }

    /// Send a message of a session. The loop takes no command while a key exchange of the broker
    /// runs, so such a message never waits. If it had to, the connection ends.
    async fn send_now(&mut self, payload: &[u8]) -> Result<(), Stop> {
        if self.sends_kex_only() {
            return Err(Stop);
        }
        self.send(payload).await
    }

    /// Answer a global request of the host with a failure, now or after the key exchange.
    async fn answer_global_failure(&mut self) -> Result<(), Stop> {
        if self.sends_kex_only() {
            self.waiting.global_failures = self.waiting.global_failures.saturating_add(1);
            return Ok(());
        }
        self.send(&[MSG_REQUEST_FAILURE]).await
    }

    /// Answer a channel request of the host with a failure, now or after the key exchange.
    async fn answer_channel_failure(&mut self, remote: u32) -> Result<(), Stop> {
        if self.sends_kex_only() {
            let entry = self.waiting.channels.entry(remote).or_default();
            entry.0 = entry.0.saturating_add(1);
            return Ok(());
        }
        self.send(&channel_message(MSG_CHANNEL_FAILURE, remote)).await
    }

    /// Close a channel, now or after the key exchange.
    async fn send_close(&mut self, remote: u32) -> Result<(), Stop> {
        if self.sends_kex_only() {
            self.waiting.channels.entry(remote).or_default().1 = true;
            return Ok(());
        }
        self.send(&channel_message(MSG_CHANNEL_CLOSE, remote)).await
    }

    async fn on_command(&mut self, cmd: Cmd) -> Result<(), Stop> {
        match cmd {
            Cmd::Open { reply } => {
                let id = self.next_id;
                self.next_id = self.next_id.wrapping_add(1);
                self.channels.insert(
                    id,
                    ChannelState {
                        remote_id: 0,
                        window: Arc::new(Semaphore::new(0)),
                        inbox: Arc::new(Inbox::default()),
                        local_window: LOCAL_WINDOW,
                        consumed: 0,
                        sent_eof: false,
                        sent_close: false,
                        got_eof: false,
                        got_exit: false,
                        replies: 0,
                        open: Some(reply),
                    },
                );
                let mut w = Writer::new();
                w.u8(MSG_CHANNEL_OPEN).text("session").u32(id).u32(LOCAL_WINDOW).u32(LOCAL_MAX_PACKET);
                self.send_now(&w.into_bytes()).await
            }
            Cmd::Request { id, name, want_reply, data } => {
                let Some(ch) = self.channels.get_mut(&id) else { return Ok(()) };
                if ch.sent_close || ch.open.is_some() {
                    return Ok(());
                }
                if want_reply {
                    ch.replies = ch.replies.saturating_add(1);
                }
                let mut w = Writer::new();
                w.u8(MSG_CHANNEL_REQUEST).u32(ch.remote_id).text(name).bool(want_reply).raw(&data);
                self.send_now(&w.into_bytes()).await
            }
            Cmd::Data { id, bytes } => {
                let Some(ch) = self.channels.get(&id) else { return Ok(()) };
                if ch.sent_eof || ch.sent_close {
                    return Ok(());
                }
                let mut w = Writer::new();
                w.u8(MSG_CHANNEL_DATA).u32(ch.remote_id).string(&bytes);
                self.send_now(&w.into_bytes()).await
            }
            Cmd::Eof { id } => {
                let Some(ch) = self.channels.get_mut(&id) else { return Ok(()) };
                if ch.sent_eof || ch.sent_close {
                    return Ok(());
                }
                ch.sent_eof = true;
                let remote = ch.remote_id;
                self.send_now(&channel_message(MSG_CHANNEL_EOF, remote)).await
            }
            Cmd::Close { id } => self.close_channel(id).await,
            Cmd::Consumed { id, n } => {
                let Some(ch) = self.channels.get_mut(&id) else { return Ok(()) };
                ch.consumed = ch.consumed.saturating_add(n);
                if ch.consumed >= LOCAL_WINDOW / 2 && !ch.sent_close {
                    let add = ch.consumed;
                    ch.consumed = 0;
                    ch.local_window = ch.local_window.saturating_add(add);
                    let mut w = Writer::new();
                    w.u8(MSG_CHANNEL_WINDOW_ADJUST).u32(ch.remote_id).u32(add);
                    return self.send_now(&w.into_bytes()).await;
                }
                Ok(())
            }
            Cmd::Disconnect => {
                let mut w = Writer::new();
                w.u8(MSG_DISCONNECT).u32(11).text("the broker closes the connection").text("");
                let _ = self.send(&w.0).await;
                Err(Stop)
            }
        }
    }

    async fn close_channel(&mut self, id: u32) -> Result<(), Stop> {
        let Some(ch) = self.channels.get_mut(&id) else { return Ok(()) };
        if ch.sent_close || ch.open.is_some() {
            return Ok(());
        }
        ch.sent_close = true;
        ch.window.close();
        let remote = ch.remote_id;
        self.send_close(remote).await
    }

    async fn on_packet(&mut self, p: &[u8]) -> Result<(), Stop> {
        self.received = self.received.saturating_add(p.len() as u64);
        self.received_packets = self.received_packets.saturating_add(1);
        let mut r = Reader::new(p);
        let kind = r.u8().map_err(|_| Stop)?;
        // RFC 4253, 7.1: from the `SSH_MSG_KEXINIT` of the host to its `SSH_MSG_NEWKEYS`, the host
        // sends only messages of the transport (1 to 19) and of the key exchange (20 to 49).
        if kind >= MSG_USERAUTH_REQUEST && self.rekey.as_ref().is_some_and(|r| r.theirs.is_some()) {
            return Err(Stop);
        }
        let result: Result<(), Stop> = match kind {
            MSG_IGNORE | MSG_DEBUG | MSG_UNIMPLEMENTED | MSG_REQUEST_SUCCESS | MSG_REQUEST_FAILURE => Ok(()),
            MSG_DISCONNECT => Err(Stop),
            kex::MSG_KEXINIT => self.on_kexinit(p).await,
            kex::MSG_KEX_ECDH_REPLY => self.on_reply(p).await,
            kex::MSG_NEWKEYS => self.on_newkeys(p).await,
            MSG_GLOBAL_REQUEST => {
                let _name = r.string().map_err(|_| Stop)?;
                if r.bool().map_err(|_| Stop)? { self.answer_global_failure().await } else { Ok(()) }
            }
            MSG_CHANNEL_OPEN => {
                // The broker accepts no channel that a host opens (4.22 connection rule 6). During a
                // key exchange of the broker no count can hold the answer, so the connection ends.
                if self.sends_kex_only() {
                    return Err(Stop);
                }
                let _kind = r.string().map_err(|_| Stop)?;
                let sender = r.u32().map_err(|_| Stop)?;
                let mut w = Writer::new();
                w.u8(MSG_CHANNEL_OPEN_FAILURE).u32(sender).u32(1).text("the broker accepts no channel").text("");
                self.send(&w.into_bytes()).await
            }
            _ if (MSG_CHANNEL_OPEN_CONFIRMATION..=MSG_CHANNEL_FAILURE).contains(&kind) => {
                self.on_channel(kind, r).await
            }
            _ => Err(Stop),
        };
        result
    }

    async fn on_channel(&mut self, kind: u8, mut r: Reader<'_>) -> Result<(), Stop> {
        let id = r.u32().map_err(|_| Stop)?;
        let Some(ch) = self.channels.get_mut(&id) else {
            // A message for a channel that the broker removed after its close.
            return Ok(());
        };
        // RFC 4254, 5.1: before its open confirmation, a channel gets the confirmation or the
        // failure only.
        if ch.open.is_some() != matches!(kind, MSG_CHANNEL_OPEN_CONFIRMATION | MSG_CHANNEL_OPEN_FAILURE) {
            return Err(Stop);
        }
        match kind {
            MSG_CHANNEL_OPEN_CONFIRMATION => {
                let remote = r.u32().map_err(|_| Stop)?;
                let window = r.u32().map_err(|_| Stop)?;
                let max_packet = r.u32().map_err(|_| Stop)?;
                let Some(open) = ch.open.take() else { return Err(Stop) };
                ch.remote_id = remote;
                ch.window.add_permits(usize::try_from(window).unwrap_or(0));
                let max_packet = usize::try_from(max_packet.clamp(1, LOCAL_MAX_PACKET)).unwrap_or(1024);
                if open.send(Ok(Opened { id, window: ch.window.clone(), max_packet, inbox: ch.inbox.clone() })).is_err()
                {
                    // The session went before the confirmation: the channel closes at once.
                    return self.close_channel(id).await;
                }
                Ok(())
            }
            MSG_CHANNEL_OPEN_FAILURE => {
                if let Some(open) = ch.open.take() {
                    let _ = open.send(Err(OpenError::Refused));
                }
                self.channels.remove(&id);
                Ok(())
            }
            MSG_CHANNEL_WINDOW_ADJUST => {
                let add = usize::try_from(r.u32().map_err(|_| Stop)?).map_err(|_| Stop)?;
                // A window above 2^32 - 1 bytes breaks the protocol (RFC 4254, 5.2).
                if ch.window.available_permits().saturating_add(add) > u32::MAX as usize {
                    return Err(Stop);
                }
                if !ch.window.is_closed() {
                    ch.window.add_permits(add);
                }
                Ok(())
            }
            MSG_CHANNEL_DATA | MSG_CHANNEL_EXTENDED_DATA => {
                let stderr = if kind == MSG_CHANNEL_EXTENDED_DATA { Some(r.u32().map_err(|_| Stop)?) } else { None };
                let data = r.string().map_err(|_| Stop)?;
                let len = u32::try_from(data.len()).map_err(|_| Stop)?;
                // A host that sends above the window or the largest packet, or after the end of its
                // data, breaks the protocol (RFC 4254, 5.2 and 5.3).
                if len > ch.local_window || len > LOCAL_MAX_PACKET || ch.got_eof {
                    return Err(Stop);
                }
                ch.local_window -= len;
                match stderr {
                    None => ch.inbox.push(|s| s.data.extend_from_slice(data)),
                    Some(1) => ch.inbox.push(|s| s.ext_data.extend_from_slice(data)),
                    // Another type of data: the window counts it, and the session gets nothing.
                    Some(_) => ch.consumed = ch.consumed.saturating_add(len),
                }
                Ok(())
            }
            MSG_CHANNEL_EOF => {
                // One end of the data of the host (RFC 4254, 5.3).
                if ch.got_eof {
                    return Err(Stop);
                }
                ch.got_eof = true;
                ch.inbox.push(|s| s.eof = true);
                Ok(())
            }
            MSG_CHANNEL_CLOSE => {
                ch.inbox.close();
                let sent = ch.sent_close;
                ch.window.close();
                let remote = ch.remote_id;
                self.channels.remove(&id);
                if !sent {
                    return self.send_close(remote).await;
                }
                Ok(())
            }
            MSG_CHANNEL_REQUEST => {
                let name = r.string().map_err(|_| Stop)?;
                let want_reply = r.bool().map_err(|_| Stop)?;
                let exit = match name {
                    b"exit-status" => Some(ChanEvent::ExitStatus(r.u32().map_err(|_| Stop)?)),
                    b"exit-signal" => Some(ChanEvent::ExitSignal),
                    _ => None,
                };
                if let Some(exit) = exit {
                    // One exit for a channel (RFC 4254, 6.10).
                    if ch.got_exit {
                        return Err(Stop);
                    }
                    ch.got_exit = true;
                    ch.inbox.push(|s| s.exit = Some(exit));
                }
                if want_reply {
                    let remote = ch.remote_id;
                    return self.answer_channel_failure(remote).await;
                }
                Ok(())
            }
            MSG_CHANNEL_SUCCESS | MSG_CHANNEL_FAILURE => {
                // Only an answer to a request of the session with `want reply` (RFC 4254, 5.4).
                if ch.replies == 0 {
                    return Err(Stop);
                }
                ch.replies -= 1;
                ch.inbox.push(|s| s.results.push_back(kind == MSG_CHANNEL_SUCCESS));
                Ok(())
            }
            _ => Err(Stop),
        }
    }

    // A key exchange on an open connection (RFC 4253, 9).

    async fn start_rekey(&mut self) -> Result<(), Stop> {
        let algorithms = self.target.host_key_algorithms();
        let ours = kex::client_kexinit(&algorithms, false, self.kex.policy);
        self.send(&ours).await?;
        let deadline = Instant::now() + self.kex_timeout;
        self.rekey = Some(Rekey { ours, theirs: None, chosen: None, ephemeral: None, sent_newkeys: false, deadline });
        Ok(())
    }

    async fn on_kexinit(&mut self, p: &[u8]) -> Result<(), Stop> {
        if self.rekey.is_none() {
            self.start_rekey().await?;
        }
        let Some(rekey) = self.rekey.as_mut() else { return Err(Stop) };
        if rekey.theirs.is_some() {
            return Err(Stop);
        }
        let chosen = kex::negotiate(&rekey.ours, p).map_err(|_| Stop)?;
        let ephemeral = Ephemeral::new(chosen.kex).map_err(|_| Stop)?;
        let init = ephemeral.init_message();
        rekey.theirs = Some(p.to_vec());
        rekey.chosen = Some(chosen);
        rekey.ephemeral = Some(ephemeral);
        self.send(&init).await
    }

    async fn on_reply(&mut self, p: &[u8]) -> Result<(), Stop> {
        let Some(rekey) = self.rekey.as_mut() else { return Err(Stop) };
        let (Some(theirs), Some(chosen), Some(ephemeral)) =
            (rekey.theirs.clone(), rekey.chosen.clone(), rekey.ephemeral.take())
        else {
            return Err(Stop);
        };
        let ours = rekey.ours.clone();
        let transcript = Transcript {
            client_version: CLIENT_VERSION,
            server_version: &self.server_version,
            client_kexinit: &ours,
            server_kexinit: &theirs,
        };
        let exchange = kex::exchange(ephemeral, p, &transcript).map_err(|_| Stop)?;
        // Each key exchange checks the pinned host key again (4.22 connection rule 2).
        exchange.check_host(&self.target.pinned, &chosen.host_key).map_err(|_| Stop)?;
        let (sealing, opening) = exchange.keys(&self.session_id, &chosen).map_err(|_| Stop)?;
        self.keys_tx.send(opening).map_err(|_| Stop)?;
        self.send(&[kex::MSG_NEWKEYS]).await?;
        self.writer.new_key(sealing);
        if let Some(r) = self.rekey.as_mut() {
            r.sent_newkeys = true;
        }
        // The answers that waited go out with the new key.
        let waiting = std::mem::take(&mut self.waiting);
        for _ in 0..waiting.global_failures {
            self.send(&[MSG_REQUEST_FAILURE]).await?;
        }
        for (remote, (failures, close)) in waiting.channels {
            for _ in 0..failures {
                self.send(&channel_message(MSG_CHANNEL_FAILURE, remote)).await?;
            }
            if close {
                self.send(&channel_message(MSG_CHANNEL_CLOSE, remote)).await?;
            }
        }
        Ok(())
    }

    /// The `SSH_MSG_NEWKEYS` of the host. Its payload is the one byte of the message and nothing else: the reader task
    /// switches the key of its direction on this exact payload only, so another payload would leave the two tasks with
    /// two states of the key exchange (4.22 item 9).
    async fn on_newkeys(&mut self, payload: &[u8]) -> Result<(), Stop> {
        if payload != [kex::MSG_NEWKEYS] {
            return Err(Stop);
        }
        match &self.rekey {
            Some(r) if r.sent_newkeys => {
                // The new key exchange ended. Its method goes to the runner node, also a method
                // that the connection used before (4.22 "The method of each host").
                if let Some(chosen) = &r.chosen {
                    self.kex.reporter.report(self.target.index, chosen.kex);
                }
                self.rekey = None;
                self.received = 0;
                self.received_packets = 0;
                Ok(())
            }
            _ => Err(Stop),
        }
    }
}

/// The data of the request `pty-req` (RFC 4254, 6.2): the terminal type, 80 by 24 characters,
/// and no terminal mode.
pub fn pty_request(term: &str) -> Vec<u8> {
    let mut w = Writer::new();
    w.text(term).u32(80).u32(24).u32(0).u32(0).string(&[0]);
    w.into_bytes()
}

/// The data of the request `env` (RFC 4254, 6.4).
pub fn env_request(name: &str, value: &str) -> Vec<u8> {
    let mut w = Writer::new();
    w.text(name).text(value);
    w.into_bytes()
}

/// The data of the requests `exec` and `subsystem` (RFC 4254, 6.5).
pub fn text_request(text: &str) -> Vec<u8> {
    let mut w = Writer::new();
    w.text(text);
    w.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `SSH_MSG_KEXINIT` of a host with the strict mode.
    fn host_kexinit() -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(kex::MSG_KEXINIT).raw(&[1; 16]);
        w.name_list(&["curve25519-sha256", "kex-strict-s-v00@openssh.com"]).name_list(&["ssh-ed25519"]);
        w.name_list(&["chacha20-poly1305@openssh.com"]).name_list(&["chacha20-poly1305@openssh.com"]);
        w.name_list(&["hmac-sha2-256"]).name_list(&["hmac-sha2-256"]);
        w.name_list(&["none"]).name_list(&["none"]);
        w.name_list(&[]).name_list(&[]);
        w.bool(false).u32(0);
        w.into_bytes()
    }

    fn global_request() -> Vec<u8> {
        let mut g = Writer::new();
        g.u8(MSG_GLOBAL_REQUEST).text("keepalive@openssh.com").bool(true);
        g.into_bytes()
    }

    /// An actor on a TCP connection to this process. The other end stays open while the test runs.
    async fn actor() -> (Actor, tokio::net::TcpStream, mpsc::UnboundedReceiver<DirectionKey>) {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = TcpStream::connect(l.local_addr().unwrap()).await.unwrap();
        let (server, _) = l.accept().await.unwrap();
        let (_r, w) = client.into_split();
        let pinned = {
            let mut w = Writer::new();
            w.text("ssh-ed25519").string(&[7; 32]);
            w.into_bytes()
        };
        let (keys_tx, keys_rx) = mpsc::unbounded_channel();
        let actor = Actor {
            writer: PacketWriter::new(w),
            target: Target {
                index: 0,
                address: "host".into(),
                port: 22,
                pinned: vec![pinned],
                user: "deploy".into(),
                public_key: Vec::new(),
                algorithm: "ssh-ed25519".into(),
            },
            session_id: vec![1; 32],
            channels: BTreeMap::new(),
            next_id: 0,
            rekey: None,
            waiting: Waiting::default(),
            keys_tx,
            server_version: b"SSH-2.0-host".to_vec(),
            received: 0,
            received_packets: 0,
            kex_timeout: Duration::from_secs(10),
            kex: KexContext {
                policy: crate::settings::KexPolicy::Prefer,
                reporter: Arc::new(crate::broker::control::KexReporter::new()),
            },
        };
        (actor, server, keys_rx)
    }

    /// RFC 4253, 7.1: between the `SSH_MSG_KEXINIT` of a host and its `SSH_MSG_NEWKEYS`, the host
    /// sends only messages of the transport and of the key exchange. A global request there ends the
    /// connection, so a host that holds its key exchange cannot make answers wait in memory.
    #[tokio::test]
    async fn a_host_message_inside_its_key_exchange_ends_the_connection() {
        let (mut actor, _server, _keys) = actor().await;
        assert!(actor.on_packet(&host_kexinit()).await.is_ok());
        assert!(actor.on_packet(&[MSG_IGNORE, 0, 0, 0, 0]).await.is_ok(), "the transport messages pass");
        assert!(actor.on_packet(&global_request()).await.is_err());
    }

    /// 4.22 item 9: the reader task switches the key of its direction on the exact payload `[21]`. The actor
    /// ends a key exchange on this payload only. A host that sends `[21, 0]` ends the connection. Before the fix the
    /// actor ended its exchange on any packet of this type, and the two tasks disagreed on the key.
    #[tokio::test]
    async fn p4_22_a_newkeys_packet_with_a_tail_ends_the_connection() {
        let (mut actor, _server, _keys) = actor().await;
        let rekey = || Rekey {
            ours: Vec::new(),
            theirs: None,
            chosen: None,
            ephemeral: None,
            sent_newkeys: true,
            deadline: Instant::now() + Duration::from_secs(5),
        };
        actor.rekey = Some(rekey());
        assert!(actor.on_packet(&[kex::MSG_NEWKEYS, 0]).await.is_err());
        actor.rekey = Some(rekey());
        assert!(actor.on_packet(&[kex::MSG_NEWKEYS]).await.is_ok());
        assert!(actor.rekey.is_none());
    }

    /// 4.22 item 9: a new key exchange starts at 2^30 packets that the host sent, as at 2^30 packets that the
    /// broker sent. The count restarts at the `SSH_MSG_NEWKEYS` of the host.
    #[tokio::test]
    async fn p4_22_a_new_key_exchange_starts_after_two_pow_30_packets_of_the_host() {
        let (mut actor, _server, _keys) = actor().await;
        assert!(!actor.rekey_due());
        actor.received_packets = u64::from(REKEY_PACKETS) - 1;
        assert!(!actor.rekey_due());
        assert!(actor.on_packet(&[MSG_IGNORE, 0, 0, 0, 0]).await.is_ok());
        assert_eq!(actor.received_packets, u64::from(REKEY_PACKETS));
        assert!(actor.rekey_due());
        actor.received_packets = 0;
        actor.writer.seq = REKEY_PACKETS;
        assert!(actor.rekey_due());
    }

    /// RFC 4254, 5.1: a host sends no message of a channel before its open confirmation. Such a
    /// message ends the connection, so the events of a channel that no session reads yet cannot
    /// grow.
    #[tokio::test]
    async fn a_channel_message_before_the_confirmation_ends_the_connection() {
        let (mut actor, _server, _keys) = actor().await;
        let (reply, _rx) = oneshot::channel();
        assert!(actor.on_command(Cmd::Open { reply }).await.is_ok());
        assert!(actor.on_packet(&[MSG_CHANNEL_EOF, 0, 0, 0, 0]).await.is_err());
    }

    /// The channel 0 of the broker, confirmed by the host with its number 5, and the session side.
    async fn confirmed(actor: &mut Actor) -> Channel {
        let (reply, rx) = oneshot::channel();
        assert!(actor.on_command(Cmd::Open { reply }).await.is_ok());
        let mut w = Writer::new();
        w.u8(MSG_CHANNEL_OPEN_CONFIRMATION).u32(0).u32(5).u32(1 << 20).u32(LOCAL_MAX_PACKET);
        assert!(actor.on_packet(&w.into_bytes()).await.is_ok());
        let opened = rx.await.unwrap().unwrap();
        let (cmd, _) = mpsc::channel(1);
        Channel { id: opened.id, cmd, window: opened.window, max_packet: opened.max_packet, inbox: opened.inbox }
    }

    fn data(kind: u8, bytes: &[u8]) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(kind).u32(0);
        if kind == MSG_CHANNEL_EXTENDED_DATA {
            w.u32(1);
        }
        w.string(bytes);
        w.into_bytes()
    }

    fn exit_status(code: u32) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(MSG_CHANNEL_REQUEST).u32(0).text("exit-status").bool(false).u32(code);
        w.into_bytes()
    }

    /// RFC 4253, 7.1: while a key exchange of the broker runs, the answers to the host wait as
    /// counts: many requests of the host cost no memory for each one. A channel that the host
    /// opens then ends the connection, because no count can hold its answer.
    #[tokio::test]
    async fn answers_during_a_key_exchange_of_the_broker_wait_as_counts() {
        let (mut actor, _server, _keys) = actor().await;
        let _channel = confirmed(&mut actor).await;
        assert!(actor.start_rekey().await.is_ok());
        let mut request = Writer::new();
        request.u8(MSG_CHANNEL_REQUEST).u32(0).text("keepalive@openssh.com").bool(true);
        let request = request.into_bytes();
        for _ in 0..100_000 {
            assert!(actor.on_packet(&global_request()).await.is_ok());
            assert!(actor.on_packet(&request).await.is_ok());
        }
        assert_eq!(actor.waiting.global_failures, 100_000);
        assert_eq!(actor.waiting.channels.get(&5), Some(&(100_000, false)));
        assert!(actor.on_packet(&[MSG_CHANNEL_CLOSE, 0, 0, 0, 0]).await.is_ok());
        assert_eq!(actor.waiting.channels.get(&5), Some(&(100_000, true)), "the close of the host waits too");
        assert!(actor.channels.is_empty());
        let mut open = Writer::new();
        open.u8(MSG_CHANNEL_OPEN).text("session").u32(9).u32(0).u32(0);
        assert!(actor.on_packet(&open.into_bytes()).await.is_err());
    }

    /// 4.22 connection rule 4: `runner.ssh_connect_timeout` also bounds each new key exchange. A
    /// host that starts one and never ends it loses the connection.
    #[tokio::test]
    async fn a_key_exchange_that_does_not_end_in_time_ends_the_connection() {
        let (mut actor, _server, _keys) = actor().await;
        actor.kex_timeout = Duration::from_millis(400);
        let (_cmd_tx, cmd_rx) = mpsc::channel(1);
        let (packet_tx, packet_rx) = mpsc::channel(4);
        let alive = Arc::new(AtomicBool::new(true));
        let task = tokio::spawn(actor.run(cmd_rx, packet_rx, alive.clone()));
        packet_tx.send(Ok(host_kexinit())).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(alive.load(Ordering::SeqCst), "the exchange runs");
        tokio::time::timeout(Duration::from_secs(5), task).await.expect("the connection ends at the bound").unwrap();
        assert!(!alive.load(Ordering::SeqCst));
        drop(packet_tx);
    }

    /// RFC 4254, 5.3, 5.4 and 6.10: one end of the data, one exit, an answer only to a request of
    /// the session, and no data after the end. Each other message ends the connection.
    #[tokio::test]
    async fn the_events_of_a_channel_come_one_time() {
        for (first, second) in [
            (vec![MSG_CHANNEL_EOF, 0, 0, 0, 0], vec![MSG_CHANNEL_EOF, 0, 0, 0, 0]),
            (vec![MSG_CHANNEL_EOF, 0, 0, 0, 0], data(MSG_CHANNEL_DATA, b"late")),
            (exit_status(0), exit_status(1)),
            (vec![MSG_IGNORE, 0, 0, 0, 0], vec![MSG_CHANNEL_SUCCESS, 0, 0, 0, 0]),
        ] {
            let (mut actor, _server, _keys) = actor().await;
            let _channel = confirmed(&mut actor).await;
            assert!(actor.on_packet(&first).await.is_ok());
            assert!(actor.on_packet(&second).await.is_err(), "{second:?}");
        }
        // An answer to a request of the session with `want reply` passes.
        let (mut actor, _server, _keys) = actor().await;
        let channel = confirmed(&mut actor).await;
        let cmd = Cmd::Request { id: 0, name: "exec", want_reply: true, data: text_request("true") };
        assert!(actor.on_command(cmd).await.is_ok());
        assert!(actor.on_packet(&[MSG_CHANNEL_SUCCESS, 0, 0, 0, 0]).await.is_ok());
        assert_eq!(channel.inbox.take_result(), Some(Some(true)));
        assert!(channel.inbox.take_event().is_none());
        assert!(actor.on_packet(&[MSG_CHANNEL_FAILURE, 0, 0, 0, 0]).await.is_err());
    }

    /// The data of a channel waits as bytes: 100,000 packets of one byte give one event, and an
    /// empty packet gives none. The end of the data, the exit and the close come after the data.
    #[tokio::test]
    async fn the_data_of_a_channel_waits_as_bytes() {
        let (mut actor, _server, _keys) = actor().await;
        let mut channel = confirmed(&mut actor).await;
        for i in 0..100_000u32 {
            let kind = if i % 2 == 0 { MSG_CHANNEL_DATA } else { MSG_CHANNEL_EXTENDED_DATA };
            assert!(actor.on_packet(&data(kind, b"x")).await.is_ok());
            assert!(actor.on_packet(&data(MSG_CHANNEL_DATA, b"")).await.is_ok());
        }
        assert!(actor.on_packet(&[MSG_CHANNEL_EOF, 0, 0, 0, 0]).await.is_ok());
        assert!(actor.on_packet(&exit_status(3)).await.is_ok());
        assert!(actor.on_packet(&[MSG_CHANNEL_CLOSE, 0, 0, 0, 0]).await.is_ok());
        assert_eq!(channel.next_event().await, ChanEvent::Data(vec![b'x'; 50_000]));
        assert_eq!(channel.next_event().await, ChanEvent::ExtData(vec![b'x'; 50_000]));
        assert_eq!(channel.next_event().await, ChanEvent::Eof);
        assert_eq!(channel.next_event().await, ChanEvent::ExitStatus(3));
        assert_eq!(channel.next_event().await, ChanEvent::Closed);
        assert_eq!(channel.next_event().await, ChanEvent::Closed);
    }
}
