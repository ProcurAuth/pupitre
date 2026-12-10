// SPDX-License-Identifier: MIT OR Apache-2.0
//! One connection of a client on a socket of the broker (4.22 socket rules 1 to 5): the peer
//! rule, the hello, the alive check, the stop, and one session with its three descriptors.

use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags};
use tokio::io::{AsyncReadExt, AsyncWriteExt, Interest};
use tokio::net::UnixStream;

use super::fdio::SessionFd;
use super::mux::{self, ClientMessage, NewSession};
use super::ssh::conn::{self, ChanEvent, OpenError, SignerLink};
use pupitre_core::run::BrokerReason;

use super::Broker;

/// The error of a message above the bound of 4.22: the log line has the reason `limit`.
#[derive(Debug)]
struct Oversize;

impl std::fmt::Display for Oversize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a message of the client is above the bound")
    }
}

impl std::error::Error for Oversize {}

/// The reason of the log line for a failed read of a message (4.22 "The log line of a failure"): `limit` for a message
/// above the bound, else `request`.
fn read_reason(e: &io::Error) -> BrokerReason {
    if e.get_ref().is_some_and(|inner| inner.is::<Oversize>()) { BrokerReason::Limit } else { BrokerReason::Request }
}

/// Read one message of a client: its length, then its body. `None` at the end of the stream.
/// A message above the bound of 4.22 ends the connection.
async fn read_message(stream: &mut UnixStream) -> io::Result<Option<Vec<u8>>> {
    let mut len = [0u8; 4];
    match stream.read_exact(&mut len).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = usize::try_from(u32::from_be_bytes(len)).unwrap_or(usize::MAX);
    if len > mux::MAX_MESSAGE {
        return Err(io::Error::other(Oversize));
    }
    if len < 4 {
        return Err(io::Error::other("a message of the client is shorter than its type"));
    }
    let mut body = vec![0u8; len];
    // The exact read stops before the bytes of the descriptors, so their control messages stay.
    stream.read_exact(&mut body).await?;
    Ok(Some(body))
}

async fn write_message(stream: &mut UnixStream, body: &[u8]) -> io::Result<()> {
    stream.write_all(&mux::frame(body)).await
}

/// Read one descriptor that the client sends with one byte and `SCM_RIGHTS`.
fn recv_one_fd(socket: &impl AsFd) -> io::Result<OwnedFd> {
    let mut byte = [0u8; 1];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let got = rustix::net::recvmsg(
        socket,
        &mut [io::IoSliceMut::new(&mut byte)],
        &mut control,
        RecvFlags::CMSG_CLOEXEC | RecvFlags::DONTWAIT,
    )?;
    if got.bytes == 0 {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
    }
    let mut fds: Vec<OwnedFd> = Vec::new();
    for message in control.drain() {
        if let RecvAncillaryMessage::ScmRights(iter) = message {
            fds.extend(iter);
        }
    }
    if fds.len() != 1 {
        return Err(io::Error::other("expected exactly one descriptor"));
    }
    fds.pop().ok_or_else(|| io::Error::other("expected exactly one descriptor"))
}

async fn recv_fd(stream: &UnixStream) -> io::Result<OwnedFd> {
    stream.async_io(Interest::READABLE, || recv_one_fd(stream)).await
}

/// Serve one connection of a socket of the host at `pos` in `ssh.json`.
pub(crate) async fn serve<L: SignerLink>(mut stream: UnixStream, broker: Arc<Broker<L>>, pos: usize) {
    let host = broker.file.hosts[pos].host.clone();
    // Rule 1: a process of the run, or no answer.
    let Some(rule) = broker.rule.get() else { return };
    if let Err(refused) = super::peer::check(&stream, rule) {
        broker.log(&host, BrokerReason::Peer, &refused.0);
        return;
    }
    // The connections of the peers before their session have a bound too.
    let Ok(_control) = broker.controls.clone().try_acquire_owned() else {
        broker.log(&host, BrokerReason::Limit, "too many connections of clients wait for a session");
        return;
    };
    if write_message(&mut stream, &mux::hello()).await.is_err() {
        return;
    }
    match read_message(&mut stream).await {
        Ok(Some(body)) => match mux::parse_client(&body) {
            Ok(ClientMessage::Hello { version: mux::VERSION }) => {}
            _ => {
                broker.log(&host, BrokerReason::Request, "the first message is not MUX_MSG_HELLO of version 4");
                return;
            }
        },
        Err(e) if read_reason(&e) == BrokerReason::Limit => {
            broker.log(&host, BrokerReason::Limit, &e.to_string());
            return;
        }
        _ => return,
    }
    loop {
        let body = match read_message(&mut stream).await {
            Ok(Some(b)) => b,
            Ok(None) => return,
            Err(e) => {
                broker.log(&host, read_reason(&e), &e.to_string());
                return;
            }
        };
        let message = match mux::parse_client(&body) {
            Ok(m) => m,
            Err(_) => {
                broker.log(&host, BrokerReason::Request, "a message of the client does not have its form");
                return;
            }
        };
        match message {
            ClientMessage::AliveCheck { id } => {
                if write_message(&mut stream, &mux::alive(id, std::process::id())).await.is_err() {
                    return;
                }
            }
            ClientMessage::StopListening { id } | ClientMessage::Terminate { id } => {
                // Rule 3: the connections of the host close when their sessions end.
                broker.pools[pos].stop();
                if write_message(&mut stream, &mux::ok(id)).await.is_err() {
                    return;
                }
            }
            ClientMessage::NewSession(request) => {
                drop(_control);
                session(stream, broker, pos, request).await;
                return;
            }
            ClientMessage::Hello { .. } => {
                broker.log(&host, BrokerReason::Request, "a second MUX_MSG_HELLO");
                return;
            }
            ClientMessage::Other { kind, id } => {
                // Rule 4: a forward, the mode proxy and each other message.
                let _ = write_message(&mut stream, &mux::permission_denied(id, BrokerReason::Request.name())).await;
                broker.log(&host, BrokerReason::Request, &format!("the message 0x{kind:08x} is refused"));
                return;
            }
        }
    }
}

/// The end of a session for the client.
async fn refuse(
    stream: &mut UnixStream,
    broker: &Broker<impl SignerLink>,
    host: &str,
    id: u32,
    reason: BrokerReason,
    detail: &str,
) {
    let body = match reason {
        BrokerReason::Request => mux::permission_denied(id, reason.name()),
        _ => mux::failure(id, reason.name()),
    };
    let _ = write_message(stream, &body).await;
    broker.log(host, reason, detail);
}

async fn session<L: SignerLink>(mut stream: UnixStream, broker: Arc<Broker<L>>, pos: usize, request: NewSession) {
    let host = broker.file.hosts[pos].host.clone();
    let id = request.id;
    // Rule 4: no forward of an agent or of X11.
    if request.want_agent || request.want_x11 {
        refuse(
            &mut stream,
            &broker,
            &host,
            id,
            BrokerReason::Request,
            "a session asks for the forward of an agent or of X11",
        )
        .await;
        return;
    }
    // The three descriptors come at once after the message.
    let mut fds = Vec::with_capacity(3);
    for _ in 0..3 {
        match tokio::time::timeout(broker.file.connect_timeout, recv_fd(&stream)).await {
            Ok(Ok(fd)) => fds.push(fd),
            _ => {
                broker.log(&host, BrokerReason::Request, "the client did not send its three descriptors");
                return;
            }
        }
    }
    let stderr_fd = fds.pop();
    let stdout_fd = fds.pop();
    let stdin_fd = fds.pop();
    let (Some(stdin_fd), Some(stdout_fd), Some(stderr_fd)) = (stdin_fd, stdout_fd, stderr_fd) else { return };
    // Rule 5: 2 x runner.forks sessions of the run at one time.
    let Ok(_permit) = broker.sessions.clone().try_acquire_owned() else {
        refuse(&mut stream, &broker, &host, id, BrokerReason::Limit, "the run has 2 x runner.forks sessions").await;
        return;
    };
    let pool = broker.pools[pos].clone();
    // A host that refuses a channel gets one try on a new connection (connection rule 5).
    let mut fresh = false;
    let (lease, mut channel) = loop {
        let lease = match pool.acquire(fresh).await {
            Ok(l) => l,
            Err((reason, detail)) => {
                refuse(&mut stream, &broker, &host, id, reason, &detail).await;
                return;
            }
        };
        match lease.conn.open_session().await {
            Ok(ch) => break (lease, ch),
            Err(OpenError::Refused) if !fresh => {
                pool.refused_channel(&lease);
                fresh = true;
            }
            Err(OpenError::Refused) => {
                refuse(
                    &mut stream,
                    &broker,
                    &host,
                    id,
                    BrokerReason::Connect,
                    "the host refused the channel two times",
                )
                .await;
                return;
            }
            Err(OpenError::Closed) => {
                refuse(&mut stream, &broker, &host, id, BrokerReason::Connect, "the connection closed").await;
                return;
            }
        }
    };
    // The channel requests of the session (RFC 4254, 6).
    for env in &request.env {
        let Some(eq) = env.iter().position(|b| *b == b'=') else { continue };
        let (name, value) = (String::from_utf8_lossy(&env[..eq]), String::from_utf8_lossy(&env[eq + 1..]));
        let _ = channel.request("env", false, conn::env_request(&name, &value)).await;
    }
    let mut tty_failed = false;
    if request.want_tty {
        let term = String::from_utf8_lossy(&request.term).into_owned();
        match channel.request("pty-req", true, conn::pty_request(&term)).await {
            Ok(true) => {}
            Ok(false) => tty_failed = true,
            Err(_) => {
                refuse(&mut stream, &broker, &host, id, BrokerReason::Connect, "the connection closed").await;
                return;
            }
        }
    }
    let command = String::from_utf8_lossy(&request.command).into_owned();
    let started = if request.subsystem {
        channel.request("subsystem", true, conn::text_request(&command)).await
    } else if command.is_empty() {
        channel.request("shell", true, Vec::new()).await
    } else {
        channel.request("exec", true, conn::text_request(&command)).await
    };
    if started != Ok(true) {
        channel.close().await;
        refuse(&mut stream, &broker, &host, id, BrokerReason::Request, "the host refused the command or the subsystem")
            .await;
        return;
    }
    let session_id = broker.next_session.fetch_add(1, Ordering::SeqCst);
    if write_message(&mut stream, &mux::session_opened(id, session_id)).await.is_err() {
        channel.close().await;
        return;
    }
    if tty_failed && write_message(&mut stream, &mux::tty_alloc_fail(session_id)).await.is_err() {
        channel.close().await;
        return;
    }
    let status = relay(&mut stream, &mut channel, stdin_fd, stdout_fd, stderr_fd).await;
    if let Some(status) = status {
        let _ = write_message(&mut stream, &mux::exit_message(session_id, status)).await;
    }
    drop(lease);
}

/// Move the data of a session until the channel closes. The answer is the exit status, when
/// the host gave one.
async fn relay(
    control: &mut UnixStream,
    channel: &mut conn::Channel,
    stdin_fd: OwnedFd,
    stdout_fd: OwnedFd,
    stderr_fd: OwnedFd,
) -> Option<u32> {
    // The input goes in a task of its own: a full window of the host never stops the output.
    let input = SessionFd::new(stdin_fd);
    let sender = channel.sender();
    let forward = tokio::spawn(async move {
        loop {
            match input.read().await {
                Ok(bytes) if !bytes.is_empty() => {
                    if sender.send_data(&bytes).await.is_err() {
                        return;
                    }
                }
                _ => {
                    sender.eof().await;
                    return;
                }
            }
        }
    });
    let mut output = Some(SessionFd::new(stdout_fd));
    let errors = SessionFd::new(stderr_fd);
    let mut status = None;
    let mut probe = [0u8; 1];
    let end = loop {
        tokio::select! {
            event = channel.next_event() => {
                match event {
                    ChanEvent::Data(bytes) => {
                        let n = bytes.len();
                        if let Some(out) = &output
                            && out.write_all(&bytes).await.is_err()
                        {
                            output = None;
                        }
                        channel.consumed(n).await;
                    }
                    ChanEvent::ExtData(bytes) => {
                        let n = bytes.len();
                        let _ = errors.write_all(&bytes).await;
                        channel.consumed(n).await;
                    }
                    // The end of the output of the host: the client sees the end of its input.
                    ChanEvent::Eof => output = None,
                    ChanEvent::ExitStatus(s) => status = Some(s),
                    ChanEvent::ExitSignal => status = None,
                    ChanEvent::Closed => break status,
                }
            }
            // The client sends nothing during a session: a byte or the end means that it is gone.
            _ = control.read(&mut probe) => {
                channel.close().await;
                // Wait for the close of the host, with the data that it still sends.
                while !matches!(channel.next_event().await, ChanEvent::Closed) {}
                break None;
            }
        }
    };
    forward.abort();
    let _ = forward.await;
    drop(output);
    drop(errors);
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4.22: a message of a client above 262,144 bytes ends the connection with the log reason `limit`. A message
    /// that is too short for its type is a `request`. Before the fix both gave `request`.
    #[tokio::test]
    async fn p4_22_a_mux_message_above_the_bound_has_the_reason_limit() {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        client.write_all(&u32::try_from(mux::MAX_MESSAGE + 1).unwrap().to_be_bytes()).await.unwrap();
        let error = read_message(&mut server).await.unwrap_err();
        assert_eq!(read_reason(&error), BrokerReason::Limit);
        client.write_all(&2u32.to_be_bytes()).await.unwrap();
        let error = read_message(&mut server).await.unwrap_err();
        assert_eq!(read_reason(&error), BrokerReason::Request);
        // A message at the bound is read.
        let send = async {
            client.write_all(&u32::try_from(mux::MAX_MESSAGE).unwrap().to_be_bytes()).await.unwrap();
            client.write_all(&vec![7u8; mux::MAX_MESSAGE]).await.unwrap();
        };
        let (_, read) = tokio::join!(send, read_message(&mut server));
        assert_eq!(read.unwrap().unwrap().len(), mux::MAX_MESSAGE);
    }
}
