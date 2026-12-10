// SPDX-License-Identifier: MIT OR Apache-2.0
//! The standard input of the broker, a socket pair that the runner node keeps open (4.22 steps 6
//! and 7, 4.24):
//!
//! 1. The broker writes the line `ready` and U+000A.
//! 2. The runner node writes one line `<pid> <start time>` and U+000A (64 bytes at most).
//! 3. Then only frames: `STATE` from the runner node, `KEX` from the broker. A frame is a
//!    `uint32` length and a body of 1 to 65,536 bytes (`signer::protocol`).
//!
//! The reader of the frames takes `STATE` only. Another type, a length outside the bounds or a
//! body of another form acts as the close of the pair. When the pair closes, the broker goes on
//! with the connections that it has (4.31): the relay state is `attached` from then on, so a new
//! connection reaches the signer, which has lost its relay too and refuses.

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use pupitre_core::run::KexMethod;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Notify, watch};

use crate::process::ProcessIdentity;
use crate::settings::KexPolicy;
use crate::signer::protocol::{MAX_MESSAGE, RelayMessage, RelayState};

/// The longest line of the child identity (4.22 step 7).
pub const MAX_IDENTITY_LINE: usize = 64;

/// The methods of the key exchanges of one host that no frame carries yet. The runner node keeps
/// the first method of a host, and a later classical method replaces a post-quantum method
/// (4.22). So the first method and the first classical method that follows it give the same
/// result as the whole list. A host and its methods are the only state: the memory has one entry
/// for each host of the run at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Pending {
    first: KexMethod,
    classical: Option<KexMethod>,
}

/// The methods of the key exchanges, on their way to the runner node (4.22 "The method of each
/// host"). A connection calls [`KexReporter::report`] after each key exchange, also a new one on an
/// open connection. One task writes the `KEX` frames.
#[derive(Debug, Default)]
pub struct KexReporter {
    pending: Mutex<BTreeMap<u32, Pending>>,
    wake: Notify,
    closed: std::sync::atomic::AtomicBool,
}

impl KexReporter {
    /// A reporter with no method.
    pub fn new() -> KexReporter {
        KexReporter::default()
    }

    /// One key exchange of the host at `index` ended with `method`.
    pub fn report(&self, index: u32, method: KexMethod) {
        if self.closed.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        {
            let mut map = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
            match map.get_mut(&index) {
                None => {
                    map.insert(index, Pending { first: method, classical: None });
                }
                Some(p) => {
                    if p.first.is_post_quantum() && p.classical.is_none() && !method.is_post_quantum() {
                        p.classical = Some(method);
                    }
                }
            }
        }
        self.wake.notify_one();
    }

    /// The pair closed: no frame goes out any more.
    pub fn close(&self) {
        self.closed.store(true, std::sync::atomic::Ordering::SeqCst);
        self.pending.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// The frames that wait, in the order of the hosts. Empty when nothing waits.
    pub(crate) fn take(&self) -> Vec<(u32, KexMethod)> {
        let map = std::mem::take(&mut *self.pending.lock().unwrap_or_else(PoisonError::into_inner));
        let mut out = Vec::new();
        for (index, p) in map {
            out.push((index, p.first));
            if let Some(c) = p.classical {
                out.push((index, c));
            }
        }
        out
    }

    /// Write each waiting frame, then wait for the next report. The answer is the error that
    /// ended the writer: the pair is closed.
    pub async fn write_frames<W: AsyncWrite + Unpin>(&self, out: &mut W) -> io::Error {
        loop {
            for (index, method) in self.take() {
                if let Err(e) = write_frame(out, &RelayMessage::Kex { index, method }.encode()).await {
                    self.close();
                    return e;
                }
            }
            self.wake.notified().await;
        }
    }
}

/// What a connection needs to report and to choose: the policy and the reporter.
#[derive(Debug, Clone)]
pub struct KexContext {
    /// `runner.ssh_kex_policy`
    pub policy: KexPolicy,
    /// The reporter of the broker.
    pub reporter: Arc<KexReporter>,
}

/// The state of the relay, as the last `STATE` gave it (4.22 "The state of the relay").
#[derive(Debug)]
pub struct RelayGate {
    tx: watch::Sender<RelayState>,
}

/// The relay gate says that the broker opens no connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunDone;

impl RelayGate {
    /// A gate with the state `attached`: the page that starts a run is attached (4.24), and the
    /// runner node sends each change of state.
    pub fn new() -> RelayGate {
        RelayGate { tx: watch::channel(RelayState::Attached).0 }
    }

    /// The state that `STATE` gave. The state `done` stays.
    pub fn set(&self, state: RelayState) {
        self.tx.send_if_modified(|current| {
            if *current == RelayState::Done || *current == state {
                return false;
            }
            *current = state;
            true
        });
    }

    /// The pair with the runner node closed: a waiting session goes on (see the module text).
    pub fn control_lost(&self) {
        self.set(RelayState::Attached);
    }

    /// The state now.
    pub fn state(&self) -> RelayState {
        *self.tx.borrow()
    }

    /// Wait until the broker may open a connection. While the relay is `detached`, a session that
    /// needs a connection waits here. After `done` the answer is [`RunDone`].
    pub async fn wait_open(&self) -> Result<(), RunDone> {
        let mut rx = self.tx.subscribe();
        loop {
            match *rx.borrow_and_update() {
                RelayState::Attached => return Ok(()),
                RelayState::Done => return Err(RunDone),
                RelayState::Detached => {}
            }
            // The sender lives as long as the gate, so a change always comes or the task ends.
            if rx.changed().await.is_err() {
                return Err(RunDone);
            }
        }
    }
}

impl Default for RelayGate {
    fn default() -> RelayGate {
        RelayGate::new()
    }
}

/// Write one frame: the length, then the body.
pub async fn write_frame<W: AsyncWrite + Unpin>(out: &mut W, body: &[u8]) -> io::Result<()> {
    if body.is_empty() || body.len() > MAX_MESSAGE {
        return Err(io::Error::other("a frame is empty or above the bound"));
    }
    let mut bytes = u32::try_from(body.len()).unwrap_or(u32::MAX).to_be_bytes().to_vec();
    bytes.extend_from_slice(body);
    out.write_all(&bytes).await?;
    out.flush().await
}

/// Read one frame. `None` at the end of the stream before a frame. A length of 0 or above 65,536
/// is an error.
pub async fn read_frame<R: AsyncRead + Unpin>(input: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut len = [0u8; 4];
    match input.read_exact(&mut len).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = usize::try_from(u32::from_be_bytes(len)).unwrap_or(usize::MAX);
    if len == 0 || len > MAX_MESSAGE {
        return Err(io::Error::other("a frame is empty or above the bound"));
    }
    let mut body = vec![0u8; len];
    input.read_exact(&mut body).await?;
    Ok(Some(body))
}

/// Read the line `<pid> <start time>` of the runner node: one byte at a time, so no byte of the
/// frames after it is read.
pub async fn read_identity<R: AsyncRead + Unpin>(input: &mut R) -> Result<ProcessIdentity, String> {
    let mut line = Vec::new();
    loop {
        if line.len() >= MAX_IDENTITY_LINE {
            return Err(format!("the line of the child has more than {MAX_IDENTITY_LINE} bytes"));
        }
        let mut byte = [0u8; 1];
        input.read_exact(&mut byte).await.map_err(|e| format!("read the child: {e}"))?;
        line.push(byte[0]);
        if byte[0] == b'\n' {
            break;
        }
    }
    parse_identity(&line).ok_or_else(|| "the line of the child is not valid".to_string())
}

/// The line `<pid> <start time>` and U+000A, in decimal.
pub fn parse_identity(line: &[u8]) -> Option<ProcessIdentity> {
    let text = std::str::from_utf8(line).ok()?.strip_suffix('\n')?;
    let (pid, start) = text.split_once(' ')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(pid) || !digits(start) {
        return None;
    }
    Some(ProcessIdentity { pid: pid.parse().ok()?, start_time: start.parse().ok()?, boot_id: String::new() })
}

/// Read the frames of the runner node until the pair closes. `STATE` sets the gate. Any other
/// frame, or a frame of another form, ends the reader as the close of the pair does.
pub async fn read_states<R: AsyncRead + Unpin>(input: &mut R, gate: &RelayGate) {
    while let Ok(Some(body)) = read_frame(input).await {
        match RelayMessage::decode(&body) {
            Ok(RelayMessage::State(state)) => gate.set(state),
            _ => break,
        }
    }
    gate.control_lost();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_of(message: &RelayMessage) -> Vec<u8> {
        let body = message.encode();
        let mut out = u32::try_from(body.len()).unwrap().to_be_bytes().to_vec();
        out.extend_from_slice(&body);
        out
    }

    /// 4.22 step 7: the line of the child ends at U+000A, and the frames after it stay
    /// in the stream.
    #[tokio::test]
    async fn p4_22_the_identity_line_leaves_the_frames_after_it() {
        let mut bytes = b"4242 987654\n".to_vec();
        bytes.extend(frame_of(&RelayMessage::State(RelayState::Detached)));
        let mut cursor = std::io::Cursor::new(bytes);
        let child = read_identity(&mut cursor).await.unwrap();
        assert_eq!((child.pid, child.start_time), (4242, 987_654));
        let frame = read_frame(&mut cursor).await.unwrap().unwrap();
        assert_eq!(RelayMessage::decode(&frame).unwrap(), RelayMessage::State(RelayState::Detached));
        assert_eq!(read_frame(&mut cursor).await.unwrap(), None);
    }

    /// 4.22 step 7: 64 bytes at most; decimal only; one space.
    #[tokio::test]
    async fn p4_22_a_wrong_identity_line_is_refused() {
        for bad in ["4242\n", "x 1\n", "1 x\n", "1  2\n", "-1 2\n", "1 2 3\n", " 1 2\n", "1 2"] {
            let mut cursor = std::io::Cursor::new(bad.as_bytes().to_vec());
            assert!(read_identity(&mut cursor).await.is_err(), "{bad:?}");
        }
        let long = format!("1 {}\n", "2".repeat(MAX_IDENTITY_LINE));
        assert!(read_identity(&mut std::io::Cursor::new(long.into_bytes())).await.is_err());
        let exact = format!("1 {}\n", "2".repeat(MAX_IDENTITY_LINE - 3));
        assert_eq!(exact.len(), MAX_IDENTITY_LINE);
        // 61 digits do not fit a u64: the line has the right length and the wrong value.
        assert!(read_identity(&mut std::io::Cursor::new(exact.into_bytes())).await.is_err());
    }

    /// 4.24: STATE changes the gate. A session that needs a connection waits while the state is
    /// `detached`, goes on at `attached`, and `done` stays.
    #[tokio::test]
    async fn p4_24_detached_holds_a_new_connection_and_done_stays() {
        let gate = Arc::new(RelayGate::new());
        assert_eq!(gate.wait_open().await, Ok(()));
        gate.set(RelayState::Detached);
        let waiting = {
            let gate = gate.clone();
            tokio::spawn(async move { gate.wait_open().await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!waiting.is_finished(), "a detached relay holds the session");
        gate.set(RelayState::Attached);
        assert_eq!(waiting.await.unwrap(), Ok(()));
        gate.set(RelayState::Done);
        gate.set(RelayState::Attached);
        assert_eq!(gate.state(), RelayState::Done);
        assert_eq!(gate.wait_open().await, Err(RunDone));
        // A waiting session ends at `done` too.
        let gate = Arc::new(RelayGate::new());
        gate.set(RelayState::Detached);
        let waiting = {
            let gate = gate.clone();
            tokio::spawn(async move { gate.wait_open().await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        gate.set(RelayState::Done);
        assert_eq!(waiting.await.unwrap(), Err(RunDone));
    }

    /// 4.24: the reader takes STATE frames. A KEX frame, a signer frame, a frame of another form
    /// and the end of the stream end the reader, and a waiting session goes on (4.31).
    #[tokio::test]
    async fn p4_24_the_reader_takes_state_and_nothing_else() {
        let ok = [frame_of(&RelayMessage::State(RelayState::Detached))].concat();
        let gate = RelayGate::new();
        read_states(&mut std::io::Cursor::new(ok), &gate).await;
        // The end of the stream: the relay is attached again.
        assert_eq!(gate.state(), RelayState::Attached);
        let order =
            [frame_of(&RelayMessage::State(RelayState::Detached)), frame_of(&RelayMessage::State(RelayState::Done))]
                .concat();
        let gate = RelayGate::new();
        read_states(&mut std::io::Cursor::new(order), &gate).await;
        assert_eq!(gate.state(), RelayState::Done);
        for bad in [
            frame_of(&RelayMessage::Kex { index: 0, method: KexMethod::Curve25519Sha256 }),
            frame_of(&RelayMessage::Sign { n: 1, index: 0, data: vec![1] }),
            vec![0, 0, 0, 1, 1],
            vec![0, 0, 0, 0],
            vec![0, 1, 0, 1],
            vec![0, 0, 0, 3, 8, 0, 0],
        ] {
            let gate = RelayGate::new();
            gate.set(RelayState::Detached);
            read_states(&mut std::io::Cursor::new(bad.clone()), &gate).await;
            assert_eq!(gate.state(), RelayState::Attached, "{bad:?}");
        }
    }

    /// 4.22 "The method of each host": the frames give the same record as the whole list of the
    /// methods of a host. The first method, then the first classical method after a
    /// post-quantum one.
    #[test]
    fn p4_22_the_pending_methods_give_the_record_of_the_whole_list() {
        use KexMethod::{Curve25519Sha256 as C, EcdhSha2Nistp256 as E, Mlkem768X25519Sha256 as Q};
        let reporter = KexReporter::new();
        for (index, method) in [(2, Q), (2, Q), (2, E), (2, C), (2, Q), (0, C), (0, Q), (0, E), (1, Q), (1, Q)] {
            reporter.report(index, method);
        }
        assert_eq!(reporter.take(), [(0, C), (1, Q), (2, Q), (2, E)]);
        assert!(reporter.take().is_empty());
        reporter.close();
        reporter.report(0, C);
        assert!(reporter.take().is_empty());
    }

    /// 4.22, 4.24: the writer sends a KEX frame for a report and a new one for a later report.
    #[tokio::test]
    async fn p4_24_each_report_goes_out_as_a_kex_frame() {
        let reporter = Arc::new(KexReporter::new());
        let (mut ours, mut theirs) = tokio::io::duplex(4096);
        let writer = {
            let reporter = reporter.clone();
            tokio::spawn(async move { reporter.write_frames(&mut ours).await })
        };
        reporter.report(3, KexMethod::Mlkem768X25519Sha256);
        let body = read_frame(&mut theirs).await.unwrap().unwrap();
        assert_eq!(
            RelayMessage::decode(&body).unwrap(),
            RelayMessage::Kex { index: 3, method: KexMethod::Mlkem768X25519Sha256 }
        );
        // A re-key of the same host and method is a new frame.
        reporter.report(3, KexMethod::Mlkem768X25519Sha256);
        let body = read_frame(&mut theirs).await.unwrap().unwrap();
        assert_eq!(
            RelayMessage::decode(&body).unwrap(),
            RelayMessage::Kex { index: 3, method: KexMethod::Mlkem768X25519Sha256 }
        );
        // The runner node closes its end: the writer ends, and later reports go nowhere.
        drop(theirs);
        reporter.report(3, KexMethod::Curve25519Sha256);
        let error = tokio::time::timeout(std::time::Duration::from_secs(5), writer).await.unwrap().unwrap();
        assert!(matches!(error.kind(), io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset), "{error}");
        reporter.report(4, KexMethod::Curve25519Sha256);
        assert!(reporter.take().is_empty());
    }
}
