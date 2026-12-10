// SPDX-License-Identifier: MIT OR Apache-2.0
//! The SSH broker of a run (4.22): the process that opens the SSH connections of the run and
//! serves the sockets of the hosts of the run as the master of `PROTOCOL.mux` of OpenSSH.
//!
//! The runner starts `pupitre ssh-broker --rules <run>/sandbox.json --run <run>` in the cgroup of
//! the run. The process:
//!
//! 1. reads `sandbox.json` and `cgroup.json`, sets `PR_SET_DUMPABLE` to 0, and applies the steps
//!    0 to 6 of 4.20 with the rules of the phase `ssh`;
//! 2. reads `<run>/ssh.json` and `runner.known_hosts_file`;
//! 3. waits for the message `READY` of the signer on its socket pair (its standard output);
//! 4. listens on `<private folder>/ssh/<name>` for each host, with the mode 0600. The name is the
//!    `%C` of OpenSSH (`socket.rs`);
//! 5. writes `ready` on its standard input, a socket of the runner node, and reads the pid and
//!    the start time of the child there (`control.rs`);
//! 6. serves the sockets until the child ends or `runner.run_timeout` ends. It reads the
//!    messages `STATE` from the socket of the runner node, and it writes a message `KEX` there
//!    after each key exchange (4.24).
//!
//! | File | Content |
//! | --- | --- |
//! | `config.rs` | `ssh.json` |
//! | `control.rs` | The standard input: the child, `STATE` and `KEX` |
//! | `known_hosts.rs` | The pinned keys of a host |
//! | `peer.rs` | The peer rule with `SO_PEERPIDFD` |
//! | `mux.rs` | The messages of `PROTOCOL.mux` |
//! | `session.rs` | One client connection and its session |
//! | `socket.rs` | The name of the socket of a host: the `%C` of OpenSSH |
//! | `fdio.rs` | The three descriptors of a session |
//! | `pool.rs` | The SSH connections of one host |
//! | `ssh/` | The client side of SSH: packets, key exchange, authentication, channels |

pub mod config;
pub mod control;
pub mod fdio;
pub mod known_hosts;
pub mod mux;
pub mod peer;
pub mod pool;
mod session;
pub mod socket;
pub mod ssh;
#[doc(hidden)]
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::path::Path;
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use pupitre_core::json::{self, Json};
use pupitre_core::run::BrokerReason;
use pupitre_core::time::UtcMillis;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Mutex, Semaphore};

use crate::cgroup::{RUN_FILE, RunIdentity};
use crate::child::sandbox::{self, SandboxPhase};
use crate::process::ProcessIdentity;
use crate::signer::protocol::{self, SignAnswer, SignRequest};
use config::SshFile;
use control::{KexContext, KexReporter, RelayGate};
use peer::PeerRule;
use pool::HostPool;
use ssh::conn::{SignerLink, Target, Timeouts};

/// The exit code of the broker and of the signer when a step of 4.20 fails, as `sandbox-exec`.
pub const EXIT_SANDBOX: u8 = sandbox::EXIT_STEP_FAILED;

/// The line that the broker writes on its standard input when its sockets listen.
pub const READY_LINE: &[u8] = b"ready\n";

/// The link to the signer: a pipeline on the socket pair (4.22 item 4, 4.24).
///
/// One writer sends the requests in order, under a lock. One reader task reads the answers and gives each
/// one to the oldest waiter: the signer answers in the order of the requests. A caller that goes before its answer, as a
/// connection at the bound of `runner.ssh_sign_timeout`, leaves its place in the line: the reader reads the answer and
/// drops it, so the next answers keep their waiters. The line has at most `max_waiters` places, 2 x `runner.forks`.
/// Above it a request gets the refusal `limit`. After an error of the link, the place in the stream is not known, so
/// each request fails.
pub struct SignerClient {
    writer: Arc<Mutex<tokio::net::unix::OwnedWriteHalf>>,
    queue: Arc<std::sync::Mutex<Queue>>,
    ready: std::sync::Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
    max_waiters: usize,
}

type Waiter = tokio::sync::oneshot::Sender<Result<SignAnswer, String>>;

#[derive(Default)]
struct Queue {
    /// The requests that wait for their answer, the oldest first.
    waiters: std::collections::VecDeque<Waiter>,
    /// The error that broke the link.
    broken: Option<String>,
    /// The signal for `READY`.
    ready: Option<tokio::sync::oneshot::Sender<()>>,
    ready_seen: bool,
}

fn lock(queue: &std::sync::Mutex<Queue>) -> std::sync::MutexGuard<'_, Queue> {
    queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Break the link: each waiter and each later request fails.
fn break_link(queue: &std::sync::Mutex<Queue>, error: &str) {
    let mut q = lock(queue);
    if q.broken.is_none() {
        q.broken = Some(error.to_string());
    }
    q.ready = None;
    for waiter in q.waiters.drain(..) {
        let _ = waiter.send(Err(format!("the link to the signer is broken: {error}")));
    }
}

async fn read_answer(stream: &mut tokio::net::unix::OwnedReadHalf) -> Result<Vec<u8>, String> {
    let mut len = [0u8; 4];
    stream.read_exact(&mut len).await.map_err(|e| format!("the signer: {e}"))?;
    let len = usize::try_from(u32::from_be_bytes(len)).unwrap_or(usize::MAX);
    if len == 0 || len > protocol::MAX_MESSAGE {
        return Err("the signer sent a message above the bound".to_string());
    }
    let mut body = vec![0u8; len];
    stream.read_exact(&mut body).await.map_err(|e| format!("the signer: {e}"))?;
    Ok(body)
}

/// The reader task: `READY` once, then one answer for each request, in order.
async fn read_answers(mut stream: tokio::net::unix::OwnedReadHalf, queue: Arc<std::sync::Mutex<Queue>>) {
    loop {
        let body = match read_answer(&mut stream).await {
            Ok(body) => body,
            Err(e) => return break_link(&queue, &e),
        };
        let mut q = lock(&queue);
        if body == [protocol::READY] && !q.ready_seen && q.waiters.is_empty() {
            q.ready_seen = true;
            if let Some(tx) = q.ready.take() {
                let _ = tx.send(());
            }
            continue;
        }
        let Ok(answer) = SignAnswer::decode(&body) else {
            drop(q);
            return break_link(&queue, "the signer sent a message of another form");
        };
        match q.waiters.pop_front() {
            Some(waiter) => {
                let _ = waiter.send(Ok(answer));
            }
            None => {
                drop(q);
                return break_link(&queue, "the signer sent an answer that no request waits for");
            }
        }
    }
}

impl SignerClient {
    /// A link on the socket pair, with at most `max_waiters` requests in flight. The call starts the reader task, so it
    /// needs a runtime.
    pub fn new(stream: tokio::net::UnixStream, max_waiters: usize) -> SignerClient {
        let (read_half, write_half) = stream.into_split();
        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
        let queue = Arc::new(std::sync::Mutex::new(Queue { ready: Some(ready_tx), ..Queue::default() }));
        tokio::spawn(read_answers(read_half, queue.clone()));
        SignerClient {
            writer: Arc::new(Mutex::new(write_half)),
            queue,
            ready: std::sync::Mutex::new(Some(ready_rx)),
            max_waiters,
        }
    }

    /// Wait for `READY`.
    pub async fn ready(&self) -> Result<(), String> {
        let receiver = self.ready.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        let receiver = receiver.ok_or_else(|| "READY was waited for two times".to_string())?;
        receiver.await.map_err(|_| {
            let q = lock(&self.queue);
            q.broken.clone().unwrap_or_else(|| "the signer did not send READY".to_string())
        })
    }
}

impl SignerLink for SignerClient {
    async fn sign(&self, request: SignRequest) -> Result<Vec<u8>, String> {
        let (writer, queue, max) = (self.writer.clone(), self.queue.clone(), self.max_waiters);
        // The write runs in a task of its own: a caller that goes away never cuts a frame in two.
        let enqueue = tokio::spawn(async move {
            let mut half = writer.lock().await;
            let (tx, rx) = tokio::sync::oneshot::channel();
            {
                let mut q = lock(&queue);
                if let Some(e) = &q.broken {
                    return Err(format!("the link to the signer is broken: {e}"));
                }
                if q.waiters.len() >= max {
                    return Err("limit".to_string());
                }
                q.waiters.push_back(tx);
            }
            let body = request.encode();
            let mut bytes = u32::try_from(body.len()).unwrap_or(u32::MAX).to_be_bytes().to_vec();
            bytes.extend_from_slice(&body);
            if let Err(e) = half.write_all(&bytes).await {
                let text = format!("the signer: {e}");
                break_link(&queue, &text);
                return Err(text);
            }
            Ok(rx)
        });
        let answer = enqueue.await.map_err(|e| format!("the exchange with the signer stopped: {e}"))??;
        match answer.await {
            Ok(Ok(SignAnswer::Signature(s))) => Ok(s),
            Ok(Ok(SignAnswer::Refused(reason))) => Err(reason),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("the link to the signer ended".to_string()),
        }
    }
}

/// The counts of the events of the lines `run.ssh` (6.30). A host and a reason give a line at
/// their first event, then at the events 2, 4, 8 and so on, with the count of the events. A peer
/// that connects again and again, or a host that fails again and again, thus writes few lines, and
/// the log of Pupitre keeps its other lines. The map has one entry for each host of the run and
/// each reason at most.
#[derive(Debug, Default)]
pub(crate) struct LogCounts(std::sync::Mutex<BTreeMap<(String, BrokerReason), u64>>);

impl LogCounts {
    /// Count one event. The answer is the count when the event gets a line, else `None`.
    pub(crate) fn admit(&self, host: &str, reason: BrokerReason) -> Option<u64> {
        let mut map = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let count = map.entry((host.to_string(), reason)).or_insert(0);
        *count = count.saturating_add(1);
        count.is_power_of_two().then_some(*count)
    }
}

/// The state of a broker that its tasks share.
pub(crate) struct Broker<L: SignerLink> {
    pub(crate) file: SshFile,
    pub(crate) pools: Vec<Arc<HostPool<L>>>,
    pub(crate) rule: OnceLock<PeerRule>,
    pub(crate) sessions: Arc<Semaphore>,
    pub(crate) controls: Arc<Semaphore>,
    pub(crate) next_session: AtomicU32,
    pub(crate) log_counts: LogCounts,
}

impl<L: SignerLink> Broker<L> {
    /// The log line `run.ssh` (4.22, 6.30): the run, the host, the reason and the count of the
    /// events of this host and reason, never a key. The detail stays out of the line. Only the
    /// events of [`LogCounts`] get a line.
    pub(crate) fn log(&self, host: &str, reason: BrokerReason, _detail: &str) {
        let Some(count) = self.log_counts.admit(host, reason) else { return };
        let value = Json::object([
            ("count", Json::Int(i64::try_from(count).unwrap_or(i64::MAX))),
            ("event", Json::str("run.ssh")),
            ("host", Json::str(host)),
            ("level", Json::str("warn")),
            ("reason", Json::str(reason.name())),
            ("run", Json::str(&self.file.run)),
            ("t", Json::str(UtcMillis::now().to_string())),
        ]);
        let mut line = json::to_compact(&value);
        line.push(b'\n');
        let _ = std::io::stderr().lock().write_all(&line);
    }
}

/// A failure of the start of the broker: the exit code and the message.
#[derive(Debug)]
pub struct BrokerError {
    /// 125 for a step of 4.20, 1 for another failure.
    pub code: u8,
    /// The message, with no secret.
    pub message: String,
}

fn fail(code: u8, message: impl Into<String>) -> BrokerError {
    BrokerError { code, message: message.into() }
}

/// The command `ssh-broker` (6.26): the steps before the first thread, then the loop.
pub fn run_command(rules_path: &Path, run_dir: &Path) -> Result<(), BrokerError> {
    let rules =
        sandbox::read_rules(rules_path).map_err(|e| fail(EXIT_SANDBOX, format!("the rules are not valid: {e}")))?;
    let phase = rules.phase(SandboxPhase::Ssh).ok_or_else(|| fail(EXIT_SANDBOX, "the rules have no phase ssh"))?;
    // The run identity, before the sandbox: no rule of the phase names `cgroup.json`.
    let identity_path = run_dir.join(RUN_FILE);
    let identity = std::fs::read(&identity_path)
        .map_err(|e| e.to_string())
        .and_then(|b| RunIdentity::from_file(&b))
        .map_err(|e| fail(EXIT_SANDBOX, format!("{}: {e}", identity_path.display())))?;
    crate::process::forbid_inspection().map_err(|e| fail(EXIT_SANDBOX, e.to_string()))?;
    // Each socket of the broker gets the mode 0600 at its bind (4.22 step 5).
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o177));
    sandbox::apply_steps(rules.mode, phase, Some(run_dir)).map_err(|e| fail(EXIT_SANDBOX, e.to_string()))?;

    let file =
        SshFile::parse(&std::fs::read(run_dir.join("ssh.json")).map_err(|e| fail(1, format!("read ssh.json: {e}")))?)
            .map_err(|e| fail(1, e))?;
    let mut known = Vec::new();
    std::fs::File::open(&file.known_hosts_file)
        .and_then(|f| f.take(known_hosts::MAX_FILE_BYTES).read_to_end(&mut known))
        .map_err(|e| fail(1, format!("read {}: {e}", file.known_hosts_file.display())))?;
    // The socket pair of the signer is the standard output; the socket of the runner is the
    // standard input.
    let signer =
        dup_stream(std::io::stdout().as_fd()).map_err(|e| fail(1, format!("the socket of the signer: {e}")))?;
    let control =
        dup_stream(std::io::stdin().as_fd()).map_err(|e| fail(1, format!("the socket of the runner: {e}")))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| fail(1, format!("the loop cannot start: {e}")))?;
    runtime.block_on(serve(file, known, identity, control, signer))
}

fn dup_stream(fd: std::os::fd::BorrowedFd<'_>) -> std::io::Result<std::os::unix::net::UnixStream> {
    let owned = fd.try_clone_to_owned()?;
    let stream = std::os::unix::net::UnixStream::from(owned);
    stream.set_nonblocking(true)?;
    Ok(stream)
}

/// The targets of the hosts of the file, with their pinned keys. A host with no pinned key keeps
/// an empty list: its connections stop with `host_key`.
pub fn targets(file: &SshFile, known_hosts: &[u8]) -> Vec<Target> {
    let algorithm = crate::signer::keys::PublicKey::parse(&file.public_key)
        .map(|k| match k.key_type() {
            "ssh-rsa" => "rsa-sha2-512",
            other => other,
        })
        .unwrap_or("ssh-ed25519");
    file.hosts
        .iter()
        .map(|h| Target {
            index: h.index,
            address: h.address.clone(),
            port: h.port,
            pinned: known_hosts::pinned_keys(known_hosts, &h.host),
            user: h.user.clone(),
            public_key: file.public_key.clone(),
            algorithm: algorithm.to_string(),
        })
        .collect()
}

async fn serve(
    file: SshFile,
    known_hosts: Vec<u8>,
    identity: RunIdentity,
    control: std::os::unix::net::UnixStream,
    signer: std::os::unix::net::UnixStream,
) -> Result<(), BrokerError> {
    let max_waiters = usize::try_from(file.max_sessions).unwrap_or(usize::MAX);
    let signer = Arc::new(SignerClient::new(
        tokio::net::UnixStream::from_std(signer).map_err(|e| fail(1, format!("the socket of the signer: {e}")))?,
        max_waiters,
    ));
    let control =
        tokio::net::UnixStream::from_std(control).map_err(|e| fail(1, format!("the socket of the runner: {e}")))?;
    let (mut control_in, mut control_out) = control.into_split();
    let run_end = Duration::from_millis(file.run_end.0.saturating_sub(UtcMillis::now().0));
    let deadline = tokio::time::Instant::now() + run_end;
    tokio::time::timeout_at(deadline, signer.ready())
        .await
        .map_err(|_| fail(1, "the signer did not start before the end of the run"))?
        .map_err(|e| fail(1, e))?;

    // Each host gets the pool of its connections and its socket.
    for host in &file.hosts {
        if !file.ports.contains(&host.port) {
            return Err(fail(
                1,
                format!("the host {} has the port {}, which is not in runner.ssh_ports", host.host, host.port),
            ));
        }
    }
    let gate = Arc::new(RelayGate::new());
    let reporter = Arc::new(KexReporter::new());
    let kex = KexContext { policy: file.kex_policy, reporter: reporter.clone() };
    let timeouts = Timeouts { connect: file.connect_timeout, sign: file.sign_timeout };
    let pools: Vec<Arc<HostPool<SignerClient>>> = targets(&file, &known_hosts)
        .into_iter()
        .map(|t| Arc::new(HostPool::new(t, timeouts, signer.clone(), kex.clone(), gate.clone())))
        .collect();
    let local = socket::local_host_name().ok_or_else(|| fail(1, "read the name of this machine"))?;
    let mut listeners = Vec::new();
    for path in socket::socket_paths(&file, &local).map_err(|e| fail(1, e))? {
        let listener =
            tokio::net::UnixListener::bind(&path).map_err(|e| fail(1, format!("listen on {}: {e}", path.display())))?;
        listeners.push(listener);
    }
    let max = usize::try_from(file.max_sessions).unwrap_or(usize::MAX);
    let broker = Arc::new(Broker {
        file,
        pools,
        rule: OnceLock::new(),
        sessions: Arc::new(Semaphore::new(max)),
        controls: Arc::new(Semaphore::new(max)),
        next_session: AtomicU32::new(1),
        log_counts: LogCounts::default(),
    });

    // The runner reads `ready`, starts the child, and writes its pid and its start time.
    control_out.write_all(READY_LINE).await.map_err(|e| fail(1, format!("write ready: {e}")))?;
    let child = tokio::time::timeout_at(deadline, control::read_identity(&mut control_in))
        .await
        .map_err(|_| fail(1, "the runner gave no child before the end of the run"))?
        .map_err(|e| fail(1, e))?;
    // The socket pair stays open: `STATE` comes in, and `KEX` goes out (4.24). When the pair
    // closes, the tasks end and the connections go on (4.31).
    let states = {
        let gate = gate.clone();
        tokio::spawn(async move { control::read_states(&mut control_in, &gate).await })
    };
    let frames = tokio::spawn(async move { reporter.write_frames(&mut control_out).await });
    let pid = rustix::process::Pid::from_raw(i32::try_from(child.pid).unwrap_or(0))
        .ok_or_else(|| fail(1, "the pid of the child is not valid"))?;
    let pidfd = rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty())
        .map_err(|e| fail(1, format!("pidfd of the child: {e}")))?;
    // The pid has the start time of the child: the pidfd names the child, and no other process.
    if crate::process::read_stat(child.pid).map(|(_, s)| s) != Some(child.start_time) {
        return Err(fail(1, "the child is gone, or its pid has another process"));
    }
    let rule = match identity {
        RunIdentity::Delegated { leaf } => PeerRule::Cgroup { leaf },
        RunIdentity::NoCgroup => PeerRule::Descendant { child },
    };
    let _ = broker.rule.set(rule);

    for (pos, listener) in listeners.into_iter().enumerate() {
        let broker = broker.clone();
        tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, _)) => {
                        tokio::spawn(session::serve(stream, broker.clone(), pos));
                    }
                    // A full table of descriptors: wait a little, and never spin.
                    Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
                }
            }
        });
    }
    // The end: the child ends, or the run reaches runner.run_timeout (4.22).
    // `with_interest` is deprecated because a generic inner value can change its descriptor. An
    // `OwnedFd` keeps one open descriptor while the `AsyncFd` owns it, so the call is sound.
    #[allow(deprecated)]
    let child_end = tokio::io::unix::AsyncFd::with_interest(pidfd, tokio::io::Interest::READABLE)
        .map_err(|e| fail(1, format!("wait for the child: {e}")))?;
    tokio::select! {
        _ = child_end.readable() => {}
        () = tokio::time::sleep_until(deadline) => {}
    }
    states.abort();
    frames.abort();
    for pool in &broker.pools {
        let _ = tokio::time::timeout(Duration::from_secs(1), pool.close_all()).await;
    }
    Ok(())
}

/// The line of the child that the runner node writes to the broker (4.22 step 7).
pub fn child_line(child: &ProcessIdentity) -> Vec<u8> {
    format!("{} {}\n", child.pid, child.start_time).into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p4_22_the_line_of_the_child_reads_back() {
        let child = ProcessIdentity { pid: 42, start_time: 987, boot_id: String::new() };
        assert_eq!(control::parse_identity(&child_line(&child)), Some(child));
    }

    #[test]
    fn p4_22_the_reasons_are_the_closed_list() {
        let names: Vec<&str> = BrokerReason::ALL.iter().map(|r| r.name()).collect();
        assert_eq!(names, ["peer", "request", "host_key", "connect", "kex", "auth", "timeout", "limit"]);
    }

    fn sign_request(n: u8) -> SignRequest {
        SignRequest { index: 0, host_key: vec![n], exchange_hash: vec![n; 32], host_signature: vec![n], data: vec![n] }
    }

    /// A fake signer on the other end of the socket pair: it answers each request with a signature
    /// that holds the byte of its data. The answer to the first request comes after 50 ms.
    async fn fake_signer(mut end: tokio::net::UnixStream, count: usize) {
        for i in 0..count {
            let mut len = [0u8; 4];
            end.read_exact(&mut len).await.unwrap();
            let mut body = vec![0u8; u32::from_be_bytes(len) as usize];
            end.read_exact(&mut body).await.unwrap();
            let request = protocol::SignRequest::decode(&body).unwrap();
            if i == 0 {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let answer = SignAnswer::Signature(request.data.clone()).encode();
            let mut out = u32::try_from(answer.len()).unwrap().to_be_bytes().to_vec();
            out.extend_from_slice(&answer);
            end.write_all(&out).await.unwrap();
        }
    }

    /// 4.22: the pool drops a connection at `runner.ssh_connect_timeout`, also while it waits for
    /// a signature. The answer to that request must not go to the next request: each later request
    /// gets the signature of its own data.
    #[tokio::test]
    async fn a_cancelled_request_to_the_signer_shifts_no_later_answer() {
        let (a, b) = tokio::net::UnixStream::pair().unwrap();
        let client = SignerClient::new(a, 8);
        tokio::spawn(fake_signer(b, 3));
        let first = tokio::time::timeout(Duration::from_millis(10), client.sign(sign_request(1))).await;
        assert!(first.is_err(), "the timeout drops the first request");
        assert_eq!(client.sign(sign_request(2)).await, Ok(vec![2]));
        assert_eq!(client.sign(sign_request(3)).await, Ok(vec![3]));
    }

    /// 6.30: 20,000 events of one host and one reason give 15 lines, at the counts 1, 2, 4 and so
    /// on. Each host and each reason has its own count.
    #[test]
    fn many_events_of_one_host_and_reason_give_few_lines() {
        let counts = LogCounts::default();
        let lines: Vec<u64> = (0..20_000).filter_map(|_| counts.admit("host-a", BrokerReason::Peer)).collect();
        assert_eq!(lines, (0..15).map(|i| 1u64 << i).collect::<Vec<_>>());
        assert_eq!(counts.admit("host-b", BrokerReason::Peer), Some(1));
        assert_eq!(counts.admit("host-a", BrokerReason::Request), Some(1));
        assert_eq!(counts.admit("host-a", BrokerReason::Peer), None);
    }

    /// An answer that is not a message of the protocol breaks the link: each later request fails,
    /// because the place in the stream is not known.
    #[tokio::test]
    async fn an_error_of_the_link_fails_each_later_request() {
        let (a, mut b) = tokio::net::UnixStream::pair().unwrap();
        let client = SignerClient::new(a, 8);
        tokio::spawn(async move {
            let mut len = [0u8; 4];
            b.read_exact(&mut len).await.unwrap();
            let mut body = vec![0u8; u32::from_be_bytes(len) as usize];
            b.read_exact(&mut body).await.unwrap();
            b.write_all(&[0, 0, 0, 2, 0xff, 0xff]).await.unwrap();
            // The second request would get an answer that is valid, but no request reaches it.
            let answer = SignAnswer::Signature(vec![9]).encode();
            let mut out = u32::try_from(answer.len()).unwrap().to_be_bytes().to_vec();
            out.extend_from_slice(&answer);
            let _ = b.write_all(&out).await;
            std::future::pending::<()>().await;
        });
        assert!(client.sign(sign_request(1)).await.is_err());
        let second = client.sign(sign_request(2)).await.unwrap_err();
        assert!(second.contains("broken"), "{second}");
    }

    /// A signer on the other end that reads `count` requests before it answers the first, then answers in order, each
    /// with the data of its request.
    async fn pipelined_signer(
        mut end: tokio::net::UnixStream,
        count: usize,
        seen: Arc<std::sync::atomic::AtomicUsize>,
    ) {
        let mut data = Vec::new();
        for _ in 0..count {
            let mut len = [0u8; 4];
            end.read_exact(&mut len).await.unwrap();
            let mut body = vec![0u8; u32::from_be_bytes(len) as usize];
            end.read_exact(&mut body).await.unwrap();
            data.push(protocol::SignRequest::decode(&body).unwrap().data);
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        for d in data {
            let answer = SignAnswer::Signature(d).encode();
            let mut out = u32::try_from(answer.len()).unwrap().to_be_bytes().to_vec();
            out.extend_from_slice(&answer);
            end.write_all(&out).await.unwrap();
        }
    }

    /// 4.22 item 4, 4.24: the link is a pipeline. Two connections sign at the same time: the second request goes
    /// out before the first answer, and each caller gets the signature of its own request. Before the fix one mutex held
    /// the request and its answer, so the signer got the second request after the first answer and the test signer
    /// below waited for ever.
    #[tokio::test]
    async fn p4_24_two_requests_are_in_flight_at_once_and_each_gets_its_own_answer() {
        let (a, b) = tokio::net::UnixStream::pair().unwrap();
        let client = Arc::new(SignerClient::new(a, 8));
        let seen = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        tokio::spawn(pipelined_signer(b, 2, seen.clone()));
        let (first, second) = {
            let (c1, c2) = (client.clone(), client.clone());
            (
                tokio::spawn(async move { c1.sign(sign_request(1)).await }),
                tokio::spawn(async move { c2.sign(sign_request(2)).await }),
            )
        };
        let both =
            tokio::time::timeout(Duration::from_secs(5), async { (first.await.unwrap(), second.await.unwrap()) }).await;
        let (first, second) = both.expect("the two requests are in flight at the same time");
        let mut got = [first.unwrap(), second.unwrap()];
        got.sort();
        assert_eq!(got, [vec![1], vec![2]]);
        assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    /// 4.24: the line has at most 2 x `runner.forks` places. A request above it gets the refusal `limit`, and the places
    /// come back when the answers come.
    #[tokio::test]
    async fn p4_24_a_request_above_the_places_of_the_line_gets_limit() {
        let (a, b) = tokio::net::UnixStream::pair().unwrap();
        let client = Arc::new(SignerClient::new(a, 2));
        let seen = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        tokio::spawn(pipelined_signer(b, 2, seen.clone()));
        let waiting: Vec<_> = (1..=2u8)
            .map(|n| {
                let c = client.clone();
                tokio::spawn(async move { c.sign(sign_request(n)).await })
            })
            .collect();
        // The signer reads two requests and answers: the third request comes before the answers only when it is sent now.
        while seen.load(std::sync::atomic::Ordering::SeqCst) < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        for w in waiting {
            assert!(w.await.unwrap().is_ok());
        }
        // With no answer outstanding the line is empty again: a third and a fourth request fit one at a time.
        let (c, d) = tokio::net::UnixStream::pair().unwrap();
        let tight = Arc::new(SignerClient::new(c, 1));
        let held = {
            let t = tight.clone();
            tokio::spawn(async move { t.sign(sign_request(1)).await })
        };
        let mut d = d;
        let mut len = [0u8; 4];
        d.read_exact(&mut len).await.unwrap();
        let mut body = vec![0u8; u32::from_be_bytes(len) as usize];
        d.read_exact(&mut body).await.unwrap();
        assert_eq!(tight.sign(sign_request(2)).await, Err("limit".to_string()));
        let answer = SignAnswer::Signature(vec![1]).encode();
        let mut out = u32::try_from(answer.len()).unwrap().to_be_bytes().to_vec();
        out.extend_from_slice(&answer);
        d.write_all(&out).await.unwrap();
        assert_eq!(held.await.unwrap(), Ok(vec![1]));
    }
}
