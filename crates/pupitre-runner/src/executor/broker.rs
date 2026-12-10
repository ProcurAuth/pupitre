// SPDX-License-Identifier: MIT OR Apache-2.0
//! The start of the broker and of the signer of a run (4.22 steps 1 to 8), and the helpers that the
//! loop of the run follows (4.23, 4.24).
//!
//! The runner node starts its own binary two times, with the commands `ssh-signer` and `ssh-broker`
//! (6.26). It makes three socket pairs and no other path joins them:
//!
//! | Pair | Runner node | Other end |
//! | --- | --- | --- |
//! | Signer and broker | none | The standard output of the signer and of the broker |
//! | Signer and runner node | the relay socket | The standard input of the signer |
//! | Broker and runner node | the control socket | The standard input of the broker |
//!
//! The standard input of the signer carries its start frame (`signer::service`): the public key of
//! the run, the user and the pinned keys of each host, and the bounds. No private key exists in the
//! runner node, in the signer or in the broker: the page signs (4.24).

use std::collections::BTreeMap;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdStream;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use pupitre_core::run::{KexMethod, RunReason};
use pupitre_core::time::UtcMillis;
use pupitre_store::store::RunStore;
use tokio::io::{AsyncRead, AsyncReadExt};

use super::parts::{Failure, Helpers, RunCtx};
use super::pidfile;
use crate::broker::config::{SshFile, SshHost};
use crate::broker::known_hosts::{self, base64_decode};
use crate::child::broker as paths;
use crate::process::{ProcessIdentity, boot_id, read_stat};
use crate::relay::Relay;
use crate::relay::node::{Link, LinkConfig};
use crate::signer::engine::Limits;
use crate::signer::protocol::{PinnedHost, SignerInput};
use crate::signer::service::{Start, encode_start};

/// The time that the broker has to listen on its sockets and to write `ready` (4.22 step 6).
pub const READY_WAIT: Duration = Duration::from_secs(30);

/// The time that the signer waits for a reply of the relay after the deadline of the request in
/// the runner node. The runner node answers at the deadline (`runner.ssh_sign_timeout`), so the wait
/// of the signer ends the request only when the runner node is lost.
pub const SIGNER_WAIT_MARGIN: Duration = Duration::from_secs(10);

fn fail(reason: RunReason, line: impl Into<String>) -> Failure {
    Failure::new(reason, line)
}

fn spawn_failed(line: impl Into<String>) -> Failure {
    fail(RunReason::SpawnFailed, line)
}

/// The longest line of the standard error of the broker that the runner node reads (6.29). The broker writes the lines
/// `run.ssh` of 6.30, which are short. A longer line is not one of them.
const STDERR_LINE_MAX: usize = 16 * 1024;

/// The most bytes of the first plain line of the broker that the failure of its start shows.
const CAUSE_MAX: usize = 256;

/// 6.29: the standard error of the log has one JSON object on each line. The broker writes `run.ssh` lines to its
/// standard error, and a failure of its start writes one plain text line. This function reads the standard error of the
/// broker and writes each line that is a JSON object to `out`, with its line end. It never writes another line. The first
/// plain line, cut at `CAUSE_MAX` bytes, goes to `cause`, so the failure of the start can name it. The function ends when
/// the reader ends.
pub(crate) async fn forward_json_lines(
    mut reader: impl AsyncRead + Unpin,
    mut out: impl std::io::Write,
    cause: &std::sync::Mutex<Option<String>>,
) {
    let mut chunk = [0u8; 4096];
    let mut line: Vec<u8> = Vec::new();
    let mut too_long = false;
    loop {
        let n = match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        for byte in &chunk[..n] {
            if *byte == b'\n' {
                forward_line(&line, too_long, &mut out, cause);
                line.clear();
                too_long = false;
            } else if line.len() < STDERR_LINE_MAX {
                line.push(*byte);
            } else {
                too_long = true;
            }
        }
    }
    if !line.is_empty() || too_long {
        forward_line(&line, too_long, &mut out, cause);
    }
}

fn forward_line(line: &[u8], too_long: bool, out: &mut impl std::io::Write, cause: &std::sync::Mutex<Option<String>>) {
    use pupitre_core::json::{self, ReadLimits};
    let is_object = !too_long
        && line.first() == Some(&b'{')
        && json::parse(line, ReadLimits::bytes(STDERR_LINE_MAX)).is_ok_and(|v| v.as_object().is_some());
    if is_object {
        let mut text = line.to_vec();
        text.push(b'\n');
        let _ = out.write_all(&text);
        let _ = out.flush();
        return;
    }
    let mut slot = cause.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if slot.is_none() && !line.is_empty() {
        let shown: String = String::from_utf8_lossy(&line[..line.len().min(CAUSE_MAX)])
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        *slot = Some(shown);
    }
}

/// The sockets of a run that wait for the pid of the child (4.22 step 7).
#[derive(Debug)]
struct Waiting {
    relay: Relay,
    config: LinkConfig,
    signer: StdStream,
    control: tokio::net::UnixStream,
    log: super::LogSink,
}

/// The signer and the broker of a run, and the link of the runner node to them.
#[derive(Debug)]
pub struct SshHelpers {
    /// The processes. The pid files name them for a stop after a restart (4.29).
    _signer: tokio::process::Child,
    _broker: tokio::process::Child,
    waiting: Option<Waiting>,
    link: Option<Link>,
    grace: Duration,
}

/// The public key of the record, in the SSH wire form: the second field of the line of OpenSSH.
fn public_blob(line: &str) -> Option<Vec<u8>> {
    base64_decode(line.split(' ').nth(1)?.as_bytes())
}

/// The address and the port of the key `addr:<address>:<port>` (2.18). The port follows the last colon.
fn address_of(key: &str) -> Option<(String, u16)> {
    let (address, port) = key.strip_prefix("addr:")?.rsplit_once(':')?;
    Some((address.to_string(), port.parse().ok().filter(|p| *p != 0)?))
}

/// What the start of the two processes needs, read before anything starts.
struct Plan {
    file: SshFile,
    input: SignerInput,
    hosts: Vec<String>,
}

async fn plan(ctx: &RunCtx<'_>, max_signatures_per_host: u32) -> Result<(Plan, Limits), Failure> {
    let record = ctx.record;
    let settings = ctx.settings;
    let key = record.key.as_ref().ok_or_else(|| spawn_failed("the run has SSH hosts and no key"))?;
    let public_key =
        public_blob(&key.public_key).ok_or_else(|| spawn_failed("the public key of the run is not valid"))?;
    let locks = ctx
        .runs
        .list_run_hosts(&record.id)
        .await
        .map_err(|e| spawn_failed(format!("read the hosts of the run: {e}")))?;
    let known = {
        let path = &settings.known_hosts_file;
        let size = tokio::fs::metadata(path).await.map(|m| m.len()).unwrap_or(u64::MAX);
        if size > known_hosts::MAX_FILE_BYTES {
            return Err(spawn_failed("the known hosts file cannot be read"));
        }
        tokio::fs::read(path).await.map_err(|e| spawn_failed(format!("read the known hosts file: {e}")))?
    };
    let mut hosts = Vec::new();
    let mut pinned = Vec::new();
    for (index, name) in record.hosts.iter().enumerate() {
        let Some(user) = record.users.get(name.as_str()) else { continue };
        let index = u32::try_from(index).map_err(|_| spawn_failed("the run has too many hosts"))?;
        let (address, port) = locks
            .iter()
            .find(|l| l.host_name == name.as_str())
            .and_then(|l| l.addr_key.as_deref())
            .and_then(address_of)
            .ok_or_else(|| spawn_failed(format!("the host {name} has no address")))?;
        hosts.push(SshHost { index, host: name.as_str().to_string(), address, port, user: user.clone() });
        pinned.push(PinnedHost { index, user: user.clone(), keys: known_hosts::pinned_keys(&known, name.as_str()) });
    }
    let run_end = UtcMillis(
        UtcMillis::now().0.saturating_add(u64::try_from(settings.run_timeout.as_millis()).unwrap_or(u64::MAX)),
    );
    let file = SshFile {
        run: record.id.to_string(),
        public_key: public_key.clone(),
        run_end,
        connect_timeout: settings.ssh_connect_timeout,
        sign_timeout: settings.ssh_sign_timeout,
        kex_policy: settings.ssh_kex_policy,
        max_sessions: settings.forks.saturating_mul(2),
        ports: settings.ssh_ports.clone(),
        known_hosts_file: settings.known_hosts_file.clone(),
        sockets: ctx.folders.ssh_dir(),
        hosts,
    };
    let limits = Limits { max_per_host: max_signatures_per_host, max_open: settings.forks.saturating_mul(2) };
    let all = record.hosts.iter().map(|h| h.as_str().to_string()).collect();
    Ok((Plan { file, input: SignerInput { run_key: public_key, hosts: pinned }, hosts: all }, limits))
}

fn identity_of(pid: Option<u32>) -> Result<ProcessIdentity, Failure> {
    let pid = pid.ok_or_else(|| spawn_failed("a process ended before its pid was read"))?;
    let (_, start_time) =
        read_stat(pid).ok_or_else(|| spawn_failed(format!("read /proc/{pid}/stat after the start")))?;
    let boot_id = boot_id().map_err(|e| spawn_failed(e.to_string()))?;
    Ok(ProcessIdentity { pid, start_time, boot_id })
}

/// Start one of the two processes with the binary `exe`. The two descriptors are its standard
/// input and its standard output. The standard error is the argument `stderr`. The process
/// keeps the process group of the runner node: it calls `setsid` itself (4.20 step 1).
fn start_process(
    exe: &Path,
    args: &[String],
    run_dir: &Path,
    stdin: StdStream,
    stdout: StdStream,
    stderr: Stdio,
) -> std::io::Result<tokio::process::Child> {
    let mut command = tokio::process::Command::new(exe);
    command
        .args(args)
        .env_clear()
        .current_dir(run_dir)
        .stdin(Stdio::from(OwnedFd::from(stdin)))
        .stdout(Stdio::from(OwnedFd::from(stdout)))
        .stderr(stderr)
        .kill_on_drop(false);
    command.spawn()
}

async fn stop_both(children: &mut [&mut tokio::process::Child]) {
    for child in children.iter_mut() {
        let _ = child.start_kill();
    }
    for child in children.iter_mut() {
        let _ = child.wait().await;
    }
}

impl SshHelpers {
    /// Start the signer and the broker (4.22 steps 1 to 8). The answer comes when the broker listens on
    /// the socket of each host. A failure kills the processes that started.
    ///
    /// The signer has no standard error (6.29): it writes no log line. The standard error of the broker is a pipe. The
    /// runner node writes each JSON line of it to its own standard error, and no plain text line (6.29). The first
    /// plain line of a broker that does not start goes to the failure of the start.
    pub async fn start(ctx: &RunCtx<'_>, max_signatures_per_host: u32) -> Result<SshHelpers, Failure> {
        SshHelpers::start_inner(ctx, max_signatures_per_host, Stdio::piped(), true).await
    }

    /// As [`SshHelpers::start`], with a given standard error for the broker, and no filter. A Real test reads the log
    /// lines of the broker (`run.ssh`, 6.30) through it.
    pub async fn start_with_broker_stderr(
        ctx: &RunCtx<'_>,
        max_signatures_per_host: u32,
        broker_stderr: Stdio,
    ) -> Result<SshHelpers, Failure> {
        SshHelpers::start_inner(ctx, max_signatures_per_host, broker_stderr, false).await
    }

    async fn start_inner(
        ctx: &RunCtx<'_>,
        max_signatures_per_host: u32,
        broker_stderr: Stdio,
        filter: bool,
    ) -> Result<SshHelpers, Failure> {
        let (plan, limits) = plan(ctx, max_signatures_per_host).await?;
        let folders = ctx.folders;
        let exe = &ctx.options.own_binary;
        crate::disk::write_file(&paths::ssh_file(folders), &plan.file.to_canonical(), 0o600)
            .map_err(|e| spawn_failed(format!("write ssh.json: {e}")))?;

        let pair =
            |what: &str| StdStream::pair().map_err(|e| spawn_failed(format!("the socket pair of the {what}: {e}")));
        let (signer_out, broker_out) = pair("signer and broker")?;
        let (relay_node, signer_in) = pair("signer and runner node")?;
        let (control_node, broker_in) = pair("broker and runner node")?;

        let (program, args) = paths::signer_command(exe, folders);
        let mut signer = start_process(&program, &args, &folders.run, signer_in, signer_out, Stdio::null())
            .map_err(|e| spawn_failed(format!("start the signer: {e}")))?;
        let (program, args) = paths::broker_command(exe, folders);
        let mut broker = match start_process(&program, &args, &folders.run, broker_in, broker_out, broker_stderr) {
            Ok(child) => child,
            Err(e) => {
                stop_both(&mut [&mut signer]).await;
                return Err(spawn_failed(format!("start the broker: {e}")));
            }
        };
        // The reader of the standard error of the broker: it ends when the broker ends.
        let cause = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
        let forwarder = match (filter, broker.stderr.take()) {
            (true, Some(pipe)) => {
                let cause = cause.clone();
                Some(tokio::spawn(async move { forward_json_lines(pipe, std::io::stderr(), &cause).await }))
            }
            _ => None,
        };
        let started = async {
            let signer_id = identity_of(signer.id())?;
            let broker_id = identity_of(broker.id())?;
            // The pid files come before the wait: a restart finds the processes, also when this wait fails (4.29).
            for (path, id, phase) in [
                (paths::signer_pid_file(folders), &signer_id, "signer"),
                (paths::broker_pid_file(folders), &broker_id, "ssh"),
            ] {
                pidfile::write(&path, id, phase).map_err(|e| spawn_failed(format!("write {}: {e}", path.display())))?;
            }
            // Step 3: the start frame goes to the signer. The write waits for the signer to read.
            let frame = encode_start(&Start {
                limits,
                wait: ctx.settings.ssh_sign_timeout + SIGNER_WAIT_MARGIN,
                input: plan.input,
            });
            let relay_node = tokio::task::spawn_blocking(move || {
                let mut relay_node = relay_node;
                std::io::Write::write_all(&mut relay_node, &frame).map(|()| relay_node)
            })
            .await
            .map_err(|e| spawn_failed(format!("write the input of the signer: {e}")))?
            .map_err(|e| spawn_failed(format!("write the input of the signer: {e}")))?;
            // Step 6: the broker writes `ready` when each socket listens.
            control_node.set_nonblocking(true).map_err(|e| spawn_failed(format!("the socket of the broker: {e}")))?;
            let mut control = tokio::net::UnixStream::from_std(control_node)
                .map_err(|e| spawn_failed(format!("the socket of the broker: {e}")))?;
            let mut line = [0u8; crate::broker::READY_LINE.len()];
            match tokio::time::timeout(READY_WAIT, control.read_exact(&mut line)).await {
                Ok(Ok(_)) if line == *crate::broker::READY_LINE => {}
                _ => return Err(spawn_failed("the SSH broker of the run did not start")),
            }
            Ok::<_, Failure>((relay_node, control))
        }
        .await;
        let (relay_node, control) = match started {
            Ok(pair) => pair,
            Err(failure) => {
                // The exit code tells a step of the sandbox (125) from another failure.
                let sandbox = [&mut signer, &mut broker].into_iter().any(|c| {
                    matches!(c.try_wait(), Ok(Some(status)) if status.code() == Some(i32::from(crate::broker::EXIT_SANDBOX)))
                });
                stop_both(&mut [&mut signer, &mut broker]).await;
                // The pipe closes when the broker ends: the first plain line is in `cause` then.
                if let Some(task) = forwarder {
                    let _ = tokio::time::timeout(Duration::from_secs(2), task).await;
                }
                let first = cause.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                let named = |line: String| match &first {
                    Some(text) => format!("{line}: the broker wrote: {text}"),
                    None => line,
                };
                return Err(if sandbox {
                    fail(
                        RunReason::SandboxFailed,
                        named("a step of the sandbox of the SSH broker or of the signer failed".to_string()),
                    )
                } else {
                    Failure { reason: failure.reason, lines: failure.lines.into_iter().map(named).collect() }
                });
            }
        };
        let config = LinkConfig::new(ctx.record.id, Some(ctx.fence.clone()), plan.hosts, ctx.settings.ssh_sign_timeout);
        Ok(SshHelpers {
            _signer: signer,
            _broker: broker,
            waiting: Some(Waiting {
                relay: Relay::new(ctx.runs.clone()),
                config,
                signer: relay_node,
                control,
                log: ctx.log.clone(),
            }),
            link: None,
            grace: ctx.settings.signer_lost_grace,
        })
    }
}

impl SshHelpers {
    /// The count of the `KEX` frames of the broker since the attach, or 0 before it (4.24).
    pub fn kex_frames(&self) -> u64 {
        self.link.as_ref().map_or(0, Link::kex_frames)
    }

    /// The link of the relay, after the attach.
    pub fn link(&self) -> Option<&Link> {
        self.link.as_ref()
    }
}

impl Helpers for SshHelpers {
    /// Step 7 of 4.22: write the pid and the start time of the child to the broker. The runner node keeps
    /// the socket for `STATE` and `KEX`, and the task of the relay starts.
    fn attach(&mut self, child: &ProcessIdentity) -> Result<(), String> {
        let waiting = self.waiting.take().ok_or_else(|| "the helpers are attached already".to_string())?;
        let line = crate::broker::child_line(child);
        match waiting.control.try_write(&line) {
            Ok(n) if n == line.len() => {}
            Ok(_) => return Err("the socket of the broker took part of the line".to_string()),
            Err(e) => return Err(format!("write to the broker: {e}")),
        }
        let control = waiting.control.into_std().map_err(|e| format!("the socket of the broker: {e}"))?;
        self.link = Some(
            Link::start(waiting.relay, waiting.config, waiting.signer, control, waiting.log)
                .map_err(|e| format!("start the relay: {e}"))?,
        );
        Ok(())
    }

    async fn signer_lost(&mut self) {
        match &self.link {
            Some(link) => link.signer_lost(self.grace).await,
            None => std::future::pending::<()>().await,
        }
    }

    fn take_kex(&mut self) -> BTreeMap<String, KexMethod> {
        self.link.as_ref().map(Link::take_kex).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p4_22_the_address_and_the_port_come_from_the_lock_key() {
        assert_eq!(address_of("addr:203.0.113.10:22"), Some(("203.0.113.10".to_string(), 22)));
        assert_eq!(address_of("addr:2001:db8::1:2222"), Some(("2001:db8::1".to_string(), 2222)));
        for bad in ["name:web-01", "addr:host", "addr:host:0", "addr:host:65536", "addr:host:x", "203.0.113.10:22"] {
            assert_eq!(address_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn p4_22_the_public_blob_is_the_second_field_of_the_line() {
        let blob =
            public_blob("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJPijFwJ1n24q7RPsOrCMwaT4O+MAAqvFkMCpuqK8sLE").unwrap();
        assert!(crate::signer::keys::PublicKey::parse(&blob).is_ok());
        assert_eq!(public_blob("ssh-ed25519"), None);
        assert_eq!(public_blob("ssh-ed25519 !!!!"), None);
    }

    async fn forwarded(input: &[u8]) -> (String, Option<String>) {
        let cause = std::sync::Mutex::new(None);
        let mut out = Vec::new();
        forward_json_lines(std::io::Cursor::new(input.to_vec()), &mut out, &cause).await;
        (String::from_utf8(out).unwrap(), cause.into_inner().unwrap())
    }

    /// 6.29: the runner node writes the JSON lines of the broker to its standard error, and no plain text. The first
    /// plain line is the cause for the failure of the start.
    #[tokio::test]
    async fn p6_29_only_json_lines_of_the_broker_reach_the_log() {
        let json = br#"{"event":"run.ssh","run":"r","host":"h","reason":"kex","count":1}"#;
        let mut text = Vec::new();
        text.extend_from_slice(b"ssh-broker: sandbox_failed: no rule\n");
        text.extend_from_slice(json);
        text.extend_from_slice(b"\nsecond plain line\n[1,2]\n{not json}\n");
        text.extend_from_slice(json);
        let (out, cause) = forwarded(&text).await;
        // The last line has no line end: it still goes through, with one.
        assert_eq!(out, format!("{0}\n{0}\n", std::str::from_utf8(json).unwrap()));
        assert_eq!(cause.as_deref(), Some("ssh-broker: sandbox_failed: no rule"));
        // A text with no JSON line gives no line at all.
        let (out, cause) = forwarded(b"plain\n").await;
        assert_eq!((out.as_str(), cause.as_deref()), ("", Some("plain")));
        let (out, cause) = forwarded(b"").await;
        assert_eq!((out.as_str(), cause), ("", None));
    }

    /// 6.29: a line above the bound is not a log line, also when it starts like a JSON object. The cause is cut and has
    /// no control character.
    #[tokio::test]
    async fn p6_29_a_long_line_is_dropped_and_the_cause_is_cut_and_clean() {
        let mut long = br#"{"event":""#.to_vec();
        long.extend(std::iter::repeat_n(b'a', 2 * STDERR_LINE_MAX));
        long.extend_from_slice(b"\"}\n");
        let (out, cause) = forwarded(&long).await;
        assert_eq!(out, "");
        assert!(cause.unwrap().len() <= CAUSE_MAX);
        let mut text = b"bad \x1b[31m text \xff\n".to_vec();
        text.extend_from_slice(&long);
        let (_, cause) = forwarded(&text).await;
        let cause = cause.unwrap();
        assert!(!cause.chars().any(char::is_control), "{cause:?}");
        assert!(cause.starts_with("bad "));
    }
}
