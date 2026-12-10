// SPDX-License-Identifier: MIT OR Apache-2.0
//! The process of the signer (4.22, 4.23): the sandbox, the start frame, and the loop between the
//! broker and the runner node.
//!
//! The signer has no path and no network. It has two sockets of two pairs (4.22 step 2):
//!
//! - The standard output is the socket of the broker: `READY`, `SIGN`, `SIGNATURE` and `REFUSED`.
//! - The standard input is the socket of the runner node: the start frame, then `RELAY_SIGN` from
//!   the signer and `RELAY_SIGNATURE`, `RELAY_REFUSED` and `STATE` from the runner node.
//!
//! The spec of 4.22 step 3 puts the input in a pipe on the standard input. The module forbids
//! `unsafe` code, so no code can set a third descriptor, and the standard input is the second pair.
//! The input is the first frame on it, and it holds no private key (4.23).
//!
//! The start frame is a `uint32` length and a body: three `uint32` (the cap of signatures of one
//! host, the bound of open requests and the time that the signer waits for a reply, in
//! milliseconds), then the bytes of [`SignerInput`] (`protocol.rs`).
//!
//! The loop uses threads of the standard library and no async runtime: the signer needs no socket
//! of its own, and the filter of its phase refuses a new socket (4.22).

use std::io::Read;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::engine::{Engine, Limits, Verdict};
use super::protocol::{
    MAX_INPUT, RelayMessage, RelayState, SignRequest, SignerInput, decode_input, encode_input, encode_ready,
    read_message, write_message,
};
use super::wire::{Reader, WireError, Writer};
use crate::SignerError;
use crate::child::sandbox::{self, SandboxPhase};

/// The longest wait for a reply that the signer accepts, in milliseconds: 24 hours.
const MAX_WAIT_MS: u32 = 24 * 60 * 60 * 1000;

/// What the runner node gives to the signer at its start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    /// The bounds of the engine.
    pub limits: Limits,
    /// The time that a request waits for the reply of the relay.
    pub wait: Duration,
    /// The public key of the run, the user and the pinned keys of each host.
    pub input: SignerInput,
}

/// The bytes of the start frame, with its length.
pub fn encode_start(start: &Start) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(start.limits.max_per_host)
        .u32(start.limits.max_open)
        .u32(u32::try_from(start.wait.as_millis()).unwrap_or(u32::MAX));
    w.raw(&encode_input(&start.input));
    let body = w.into_bytes();
    let mut out = u32::try_from(body.len()).unwrap_or(u32::MAX).to_be_bytes().to_vec();
    out.extend_from_slice(&body);
    out
}

/// Read the start frame with the strict rules of 2.10.
pub fn read_start(input: &mut impl Read) -> Result<Start, String> {
    let mut len = [0u8; 4];
    input.read_exact(&mut len).map_err(|e| format!("read the start frame: {e}"))?;
    let len = usize::try_from(u32::from_be_bytes(len)).unwrap_or(usize::MAX);
    if len > MAX_INPUT + 12 {
        return Err(format!("the start frame has {len} bytes, above {}", MAX_INPUT + 12));
    }
    // The length is a claim of the writer: the buffer grows with the bytes that arrive.
    let mut body = Vec::new();
    let got = input.take(len as u64).read_to_end(&mut body).map_err(|e| format!("read the start frame: {e}"))?;
    if got != len {
        return Err("read the start frame: the frame is cut".to_string());
    }
    parse_start(&body).map_err(|_| "the start frame is not valid".to_string())
}

fn parse_start(body: &[u8]) -> Result<Start, WireError> {
    let mut r = Reader::new(body);
    let (max_per_host, max_open, wait_ms) = (r.u32()?, r.u32()?, r.u32()?);
    if max_per_host == 0 || max_open == 0 || wait_ms == 0 || wait_ms > MAX_WAIT_MS {
        return Err(WireError);
    }
    let input = decode_input(r.rest())?;
    Ok(Start { limits: Limits { max_per_host, max_open }, wait: Duration::from_millis(u64::from(wait_ms)), input })
}

/// An event for the loop.
enum Event {
    Broker(Vec<u8>),
    BrokerEnd,
    Runner(Vec<u8>),
    RunnerEnd,
}

/// Read the frames of a socket in a thread, until the end or a frame that is not valid.
fn spawn_reader(
    stream: UnixStream,
    frame: fn(Vec<u8>) -> Event,
    end: fn() -> Event,
    tx: mpsc::Sender<Event>,
) -> std::io::Result<()> {
    std::thread::Builder::new().name("signer-reader".to_string()).spawn(move || {
        let mut stream = stream;
        while let Ok(Some(body)) = read_message(&mut stream) {
            if tx.send(frame(body)).is_err() {
                return;
            }
        }
        let _ = tx.send(end());
    })?;
    Ok(())
}

/// The loop of the signer. It ends with `Ok` when the broker closes its socket. A socket of the
/// runner node that closes does not end it: the signer then refuses each request (4.24).
pub fn serve(start: Start, runner: UnixStream, broker: UnixStream) -> Result<(), String> {
    let mut engine = Engine::new(&start.input, start.limits).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel();
    let broker_read = broker.try_clone().map_err(|e| format!("the socket of the broker: {e}"))?;
    let runner_read = runner.try_clone().map_err(|e| format!("the socket of the runner node: {e}"))?;
    spawn_reader(broker_read, Event::Broker, || Event::BrokerEnd, tx.clone())
        .map_err(|e| format!("start the reader of the broker: {e}"))?;
    spawn_reader(runner_read, Event::Runner, || Event::RunnerEnd, tx)
        .map_err(|e| format!("start the reader of the runner node: {e}"))?;
    let mut broker = broker;
    let mut runner = runner;
    write_message(&mut broker, &encode_ready()).map_err(|e| format!("write READY: {e}"))?;

    let mut runner_open = true;
    // The time at which a request without a reply ends with a refusal.
    let mut deadlines: Vec<(u64, Instant)> = Vec::new();
    loop {
        let wait = deadlines.iter().map(|(_, at)| *at).min().map(|at| at.saturating_duration_since(Instant::now()));
        let event = match wait {
            Some(wait) => rx.recv_timeout(wait),
            None => rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        match event {
            Ok(Event::Broker(body)) => {
                let request = SignRequest::decode(&body).map_err(|_| "the broker sent a message that is not SIGN")?;
                match engine.request(&request) {
                    Verdict::Ask { n, message } => {
                        let sent = runner_open && write_message(&mut runner, &message.encode()).is_ok();
                        if sent {
                            deadlines.push((n, Instant::now() + start.wait));
                        } else {
                            // The relay is lost: nobody can sign. The request ends with a refusal.
                            runner_open = false;
                            engine.expire(n);
                        }
                    }
                    Verdict::Refuse(_) => {
                        if engine.overflowed() {
                            return Err("the broker sent more requests than the signer can answer in order".to_string());
                        }
                    }
                }
            }
            Ok(Event::Runner(body)) => match RelayMessage::decode(&body) {
                Ok(message @ (RelayMessage::Signature { n, .. } | RelayMessage::Refused { n, .. })) => {
                    engine.reply(&message);
                    deadlines.retain(|(d, _)| *d != n);
                }
                Ok(RelayMessage::State(state)) => {
                    if state == RelayState::Done {
                        engine.set_done();
                        deadlines.clear();
                    }
                }
                // A message of another type from the runner node has no meaning here: it is a defect.
                Ok(_) | Err(_) => return Err("the runner node sent a message that the signer cannot use".to_string()),
            },
            Ok(Event::RunnerEnd) => {
                runner_open = false;
                for n in engine.waiting() {
                    engine.expire(n);
                }
                deadlines.clear();
            }
            Ok(Event::BrokerEnd) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let now = Instant::now();
                for (n, at) in &deadlines {
                    if *at <= now {
                        engine.expire(*n);
                    }
                }
                deadlines.retain(|(_, at)| *at > now);
            }
        }
        while let Some(answer) = engine.next_answer() {
            write_message(&mut broker, &answer.encode()).map_err(|e| format!("write to the broker: {e}"))?;
        }
    }
}

/// The command `ssh-signer` (6.26): the steps of 4.20 for the phase `signer`, the start frame, then
/// the loop. The rules file is `<run>/sandbox.json`, so the folder of the run is its folder.
pub fn run_command(rules_path: &Path) -> Result<(), SignerError> {
    let fail = |code: u8, message: String| SignerError { code, message };
    let sandbox_failed = |message: String| fail(sandbox::EXIT_STEP_FAILED, message);
    let rules = sandbox::read_rules(rules_path).map_err(|e| sandbox_failed(format!("the rules are not valid: {e}")))?;
    let phase = rules
        .phase(SandboxPhase::Signer)
        .ok_or_else(|| sandbox_failed("the rules have no phase signer".to_string()))?;
    let run_dir = rules_path.parent().ok_or_else(|| sandbox_failed("the rules file has no folder".to_string()))?;
    // The memory of the signer holds the pinned keys and the checks: no process of the user reads it.
    crate::process::forbid_inspection().map_err(|e| sandbox_failed(e.to_string()))?;
    sandbox::apply_steps(rules.mode, phase, Some(run_dir)).map_err(|e| sandbox_failed(e.to_string()))?;

    let dup = |fd: std::os::fd::BorrowedFd<'_>, what: &str| {
        fd.try_clone_to_owned().map(UnixStream::from).map_err(|e| fail(1, format!("the socket of the {what}: {e}")))
    };
    let mut runner = dup(std::io::stdin().as_fd(), "runner node")?;
    let broker = dup(std::io::stdout().as_fd(), "broker")?;
    let start = read_start(&mut runner).map_err(|e| fail(1, e))?;
    serve(start, runner, broker).map_err(|e| fail(1, e))
}

#[cfg(test)]
mod tests;
